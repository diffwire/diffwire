//! What Windows enforces on a parse worker.

use std::{
    io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle},
    process::ExitStatus,
    ptr::null,
};
use tokio::process::{Child, Command};
use windows_sys::Win32::{
    Foundation::{STATUS_STACK_BUFFER_OVERRUN, STATUS_STACK_OVERFLOW},
    System::{
        Diagnostics::Debug::{
            SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX, SEM_NOOPENFILEERRORBOX, SetErrorMode,
        },
        JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_ACTIVE_PROCESS,
            JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOB_OBJECT_LIMIT_PROCESS_MEMORY, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JobObjectExtendedLimitInformation, SetInformationJobObject,
        },
        Threading::CREATE_NO_WINDOW,
    },
};

use super::{Crash, MAX_MEMORY};

pub fn hide_window(command: &mut Command) {
    command.creation_flags(CREATE_NO_WINDOW);
}

/// The worker reports its own failures, so Windows must not show a message about them.
pub fn silence_error_dialogs() {
    // SAFETY: the call only sets flags of this process.
    unsafe {
        SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX | SEM_NOOPENFILEERRORBOX)
    };
}

/// A job object holding one worker. Closing it, as Windows does when the app ends for any
/// reason, ends the worker.
pub struct Limits(OwnedHandle);

impl Limits {
    pub fn apply(child: &Child) -> io::Result<Self> {
        let process = child
            .raw_handle()
            .ok_or_else(|| io::Error::other("the process has already ended"))?;
        // SAFETY: both arguments may be null, for an unnamed job that no child inherits.
        let job = checked(unsafe { CreateJobObjectW(null(), null()) })?;
        // SAFETY: the handle was just created, is valid, and has no other owner.
        let job = Self(unsafe { OwnedHandle::from_raw_handle(job) });
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
            | JOB_OBJECT_LIMIT_PROCESS_MEMORY
            | JOB_OBJECT_LIMIT_ACTIVE_PROCESS
            | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION;
        limits.BasicLimitInformation.ActiveProcessLimit = 1;
        limits.ProcessMemoryLimit = MAX_MEMORY;
        // SAFETY: the pointer and size describe `limits`, which outlives the call.
        succeeded(unsafe {
            SetInformationJobObject(
                job.0.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size_of_val(&limits) as u32,
            )
        })?;
        // SAFETY: `child` keeps its process handle open during the call.
        succeeded(unsafe { AssignProcessToJobObject(job.0.as_raw_handle(), process) })?;
        Ok(job)
    }

    /// The most memory the worker has held at once.
    #[cfg(test)]
    pub fn peak_memory(&self) -> usize {
        use windows_sys::Win32::System::JobObjects::QueryInformationJobObject;
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        // SAFETY: the pointer and size describe `info`, and the returned length may be null.
        let result = unsafe {
            QueryInformationJobObject(
                self.0.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                (&raw mut info).cast(),
                size_of_val(&info) as u32,
                std::ptr::null_mut(),
            )
        };
        succeeded(result).unwrap();
        info.PeakProcessMemoryUsed
    }
}

fn checked(handle: RawHandle) -> io::Result<RawHandle> {
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    Ok(handle)
}

fn succeeded(result: i32) -> io::Result<()> {
    if result == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub fn crash(status: ExitStatus) -> Crash {
    match status.code() {
        Some(STATUS_STACK_OVERFLOW) => Crash::StackOverflow,
        // How Rust aborts. Panics exit normally, which leaves an allocation that was refused.
        Some(STATUS_STACK_BUFFER_OVERRUN) => Crash::OutOfMemory,
        _ => Crash::Other,
    }
}
