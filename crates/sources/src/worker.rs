//! Runs `parse` in a separate process: this same program, started with `FLAG`. Text from
//! publishers can crash a parser, or make it take minutes or gigabytes. Only the worker then
//! ends, and the job it was doing fails.

#[cfg_attr(windows, path = "worker/windows.rs")]
#[cfg_attr(not(windows), path = "worker/unsupported.rs")]
mod platform;
mod process;
#[cfg(test)]
mod tests;

use crate::{
    Failure, Result, malformed,
    parse::{Job, Request},
};
use process::Worker;
use std::{sync::OnceLock, time::Duration};
use tokio::{sync::Mutex, task::spawn_blocking};

/// The argument that makes the program a worker.
const FLAG: &str = "parse-worker";
/// The most memory a worker may use.
const MAX_MEMORY: usize = 256 * 1024 * 1024;
/// How long one job may take once a worker has started, from sending it to having read the whole reply.
const DEADLINE: Duration = Duration::from_secs(10);
/// A page, with up to 32 MiB of articles read for it.
pub const MAX_REQUEST_BYTES: usize = 64 * 1024 * 1024;
pub const MAX_REPLY_BYTES: usize = 32 * 1024 * 1024;

/// Turn this process into a worker, and never return, if that is what it was started for.
/// Call this first in `main`, before anything opens a window or a file.
pub fn run_if_worker() {
    let mut args = std::env::args_os().skip(1);
    if args.next().is_some_and(|arg| arg == FLAG) && args.next().is_none() {
        process::serve();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Crash {
    StackOverflow,
    OutOfMemory,
    Other,
}

/// Why a job ended without a reply.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
enum Stopped {
    #[error("Skipped: this took too long to read")]
    TimedOut,
    #[error("Skipped: {}", match .0 {
        Crash::StackOverflow => "this is nested too deeply to read",
        Crash::OutOfMemory => "this needs too much memory to read",
        Crash::Other => "reading this failed unexpectedly",
    })]
    Crashed(Crash),
    #[error("Skipped: reading this gave no usable result")]
    BadReply,
    #[error("Could not start the parser: {0}")]
    NotStarted(String),
}

/// Who waits for a job. Each has a worker of its own, so that a slow source does not hold up
/// opening a note.
#[derive(Clone, Copy)]
pub enum Lane {
    Refresh,
    User,
}

/// One worker, started for its first job and replaced after a failure.
#[derive(Default)]
struct Slot(Mutex<Option<Worker>>);

impl Slot {
    async fn exchange<R: Send + 'static>(
        &self,
        request: Vec<u8>,
        deadline: Duration,
        read: impl FnOnce(&[u8]) -> Option<R> + Send + 'static,
    ) -> std::result::Result<R, Stopped> {
        let start = async || {
            Worker::start()
                .await
                .map_err(|error| Stopped::NotStarted(error.to_string()))
        };
        let mut slot = self.0.lock().await;
        // Taken out while it works: a failed or cancelled job drops the worker, which ends it.
        let (mut worker, reused) = match slot.take() {
            Some(worker) => (worker, true),
            None => (start().await?, false),
        };
        let reply = match worker.ask(&request, deadline).await {
            // Something else ended it while it was idle, such as security software.
            Err(Stopped::Crashed(_)) if reused && !worker.started_job() => {
                worker = start().await?;
                worker.ask(&request, deadline).await?
            }
            reply => reply?,
        };
        drop(request);
        let result = spawn_blocking(move || read(&reply))
            .await
            .ok()
            .flatten()
            .ok_or(Stopped::BadReply)?;
        *slot = Some(worker);
        Ok(result)
    }
}

/// The only way to parse what publishers wrote.
pub struct Parser {
    refresh: Slot,
    user: Slot,
    deadline: Duration,
    /// Use real workers. Tests of everything around them answer in this process instead.
    #[cfg(test)]
    isolated: bool,
}

impl Default for Parser {
    fn default() -> Self {
        Self {
            refresh: Slot::default(),
            user: Slot::default(),
            deadline: DEADLINE,
            #[cfg(test)]
            isolated: false,
        }
    }
}

impl Parser {
    #[cfg(test)]
    pub fn isolated(deadline: Duration) -> Self {
        Self {
            isolated: true,
            deadline,
            ..Self::default()
        }
    }

    #[cfg(test)]
    pub async fn has_worker(&self) -> bool {
        self.refresh.0.lock().await.is_some() || self.user.0.lock().await.is_some()
    }

    /// Related jobs that give up together.
    pub fn batch(&self, lane: Lane) -> Batch<'_> {
        Batch {
            parser: self,
            lane,
            stopped: OnceLock::new(),
        }
    }

    async fn exchange<R: Send + 'static>(
        &self,
        lane: Lane,
        request: Vec<u8>,
        read: impl FnOnce(&[u8]) -> Option<R> + Send + 'static,
    ) -> std::result::Result<R, Stopped> {
        #[cfg(test)]
        if !self.isolated {
            return spawn_blocking(move || read(&crate::parse::answer(request)))
                .await
                .map_err(|_| Stopped::Crashed(Crash::Other))?
                .ok_or(Stopped::BadReply);
        }
        let slot = match lane {
            Lane::Refresh => &self.refresh,
            Lane::User => &self.user,
        };
        slot.exchange(request, self.deadline, read).await
    }
}

/// Jobs on the same input. Once one of them has stopped its worker, the others fail the same
/// way without a try, so that one page costs at most one deadline.
pub struct Batch<'a> {
    parser: &'a Parser,
    lane: Lane,
    stopped: OnceLock<Failure>,
}

impl Batch<'_> {
    pub async fn run<J: Job>(&self, job: J) -> Result<J::Reply> {
        if let Some(failure) = self.stopped.get() {
            return Err(failure.clone());
        }
        let request = spawn_blocking(move || serde_json::to_vec(&job.into() as &Request))
            .await
            .map_err(malformed)?
            .map_err(malformed)?;
        if request.len() > MAX_REQUEST_BYTES {
            return Err(malformed("too much text to read at once"));
        }
        let read = |reply: &[u8]| serde_json::from_slice::<Result<J::Reply>>(reply).ok();
        self.parser
            .exchange(self.lane, request, read)
            .await
            .unwrap_or_else(|stopped| {
                let failure = malformed(stopped);
                Err(self.stopped.get_or_init(|| failure).clone())
            })
    }
}
