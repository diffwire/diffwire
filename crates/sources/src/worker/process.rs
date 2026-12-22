//! One worker process, and the messages it exchanges with the app: a little-endian `u32`
//! length followed by that many bytes, in both directions. The worker also sends an empty
//! message when it is ready, and one each time it has read a request and starts on it.

use super::{Crash, FLAG, MAX_REPLY_BYTES, MAX_REQUEST_BYTES, Stopped, platform};
use std::{
    io::{self, Read, Write},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::{Child, ChildStdin, ChildStdout, Command},
    task::spawn_blocking,
    time::timeout,
};

/// Rust's own threads have 2 MiB. Nesting is limited to fit in far less than this.
const STACK_BYTES: usize = 8 * 1024 * 1024;
/// How long a worker may take to start. Security software can hold up a program it has not
/// seen before, which must not count as a page that took too long.
const START_TIMEOUT: Duration = Duration::from_secs(60);
/// How long a worker that closed its pipes may take to say why it ended.
const EXIT_TIMEOUT: Duration = Duration::from_secs(2);

pub struct Worker {
    child: Child,
    requests: ChildStdin,
    replies: ChildStdout,
    /// Whether it began the last job it was asked to do.
    started_job: bool,
    /// Held for its effect: closing it ends the process.
    _limits: platform::Limits,
}

impl Worker {
    /// Start this program as a worker, and wait until it is ready.
    pub async fn start() -> io::Result<Self> {
        let mut worker = spawn_blocking(Self::spawn).await??;
        match timeout(START_TIMEOUT, worker.replies.read_u32_le()).await?? {
            0 => Ok(worker),
            _ => Err(io::ErrorKind::InvalidData.into()),
        }
    }

    /// The process is ended again if its limits cannot be applied, before it has been given
    /// anything to read.
    fn spawn() -> io::Result<Self> {
        let mut command = Command::new(std::env::current_exe()?);
        command
            .arg(FLAG)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        platform::hide_window(&mut command);
        let mut child = command.spawn()?;
        let limits = platform::Limits::apply(&child)?;
        let (Some(requests), Some(replies)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(io::Error::other("the worker has no pipes"));
        };
        Ok(Self {
            child,
            requests,
            replies,
            started_job: false,
            _limits: limits,
        })
    }

    /// Send one request and wait for its reply. A worker that fails is of no further use.
    pub async fn ask(&mut self, request: &[u8], deadline: Duration) -> Result<Vec<u8>, Stopped> {
        self.started_job = false;
        let (requests, replies) = (&mut self.requests, &mut self.replies);
        let send = async {
            requests.write_all(&frame_length(request)?).await?;
            requests.write_all(request).await?;
            requests.flush().await
        };
        let receive = async {
            if replies.read_u32_le().await? != 0 {
                return Err(io::ErrorKind::InvalidData.into());
            }
            self.started_job = true;
            let length = replies.read_u32_le().await? as usize;
            if length > MAX_REPLY_BYTES {
                return Err(io::ErrorKind::InvalidData.into());
            }
            let mut reply = vec![0; length];
            replies.read_exact(&mut reply).await?;
            Ok(reply)
        };
        // Both at once: a worker that never reads must not leave the app stuck writing.
        match timeout(deadline, async { tokio::try_join!(send, receive) }).await {
            Err(_) => Err(Stopped::TimedOut),
            Ok(Ok(((), reply))) => Ok(reply),
            Ok(Err(error)) if error.kind() == io::ErrorKind::InvalidData => Err(Stopped::BadReply),
            Ok(Err(_)) => Err(Stopped::Crashed(
                match timeout(EXIT_TIMEOUT, self.child.wait()).await {
                    Ok(Ok(status)) => platform::crash(status),
                    _ => Crash::Other,
                },
            )),
        }
    }

    /// Whether the last job can be what ended the worker.
    pub fn started_job(&self) -> bool {
        self.started_job
    }

    #[cfg(test)]
    pub fn kill(&mut self) {
        self.child.start_kill().unwrap();
    }

    #[cfg(test)]
    pub fn id(&self) -> u32 {
        self.child.id().unwrap()
    }

    #[cfg(all(test, windows))]
    pub fn peak_memory(&self) -> usize {
        self._limits.peak_memory()
    }
}

fn frame_length(message: &[u8]) -> io::Result<[u8; 4]> {
    let length = u32::try_from(message.len()).map_err(io::Error::other)?;
    Ok(length.to_le_bytes())
}

/// Say that this worker is ready, then answer requests until the app closes the pipe.
fn answer_all(mut requests: impl Read, mut replies: impl Write) -> io::Result<()> {
    replies.write_all(&frame_length(&[])?)?;
    replies.flush()?;
    loop {
        let mut length = [0; 4];
        match requests.read_exact(&mut length) {
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(()),
            result => result?,
        }
        let length = u32::from_le_bytes(length) as usize;
        if length > MAX_REQUEST_BYTES {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut request = vec![0; length];
        requests.read_exact(&mut request)?;
        replies.write_all(&frame_length(&[])?)?;
        replies.flush()?;
        let reply = crate::parse::answer(request);
        replies.write_all(&frame_length(&reply)?)?;
        replies.write_all(&reply)?;
        replies.flush()?;
    }
}

/// Be a worker for the rest of this process.
pub fn serve() -> ! {
    platform::silence_error_dialogs();
    // A panic would abort a release build, which Windows treats as a crash to report.
    std::panic::set_hook(Box::new(|_| std::process::exit(1)));
    let answered = std::thread::Builder::new()
        .stack_size(STACK_BYTES)
        .spawn(|| answer_all(io::stdin().lock(), io::stdout().lock()))
        .is_ok_and(|worker| matches!(worker.join(), Ok(Ok(()))));
    std::process::exit(i32::from(!answered))
}
