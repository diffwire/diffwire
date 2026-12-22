//! Systems without limits yet. Nothing is parsed there, rather than parsed without them.

use std::{io, process::ExitStatus};
use tokio::process::{Child, Command};

use super::Crash;

pub fn hide_window(_: &mut Command) {}

pub fn silence_error_dialogs() {}

pub struct Limits;

impl Limits {
    pub fn apply(_: &Child) -> io::Result<Self> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "this system cannot limit the parser yet",
        ))
    }
}

pub fn crash(_: ExitStatus) -> Crash {
    Crash::Other
}
