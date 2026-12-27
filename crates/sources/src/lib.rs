//! Static network ingestion. The shell owns a single RefreshService.
use std::sync::{Mutex, MutexGuard};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

mod client;
mod cooldown;
mod discover;
mod net;
#[allow(
    clippy::disallowed_methods,
    reason = "the parsers that only a parse worker may use"
)]
mod parse;
mod refresh;
mod worker;

use diffwire_core::SourceHealthStatus as Status;
pub use refresh::{Error, Event, RefreshService, model_tracker};
pub use worker::run_if_worker;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct Failure {
    status: Status,
    message: String,
}
impl Failure {
    fn new(status: Status, message: impl Into<String>) -> Self {
        Self {
            status,
            // Errors can quote what the publisher wrote.
            message: diffwire_core::shorten(message.into(), diffwire_core::MAX_MESSAGE_BYTES),
        }
    }
}
type Result<T> = std::result::Result<T, Failure>;
fn malformed(reason: impl std::fmt::Display) -> Failure {
    Failure::new(Status::ParseError, reason.to_string())
}
fn digest(value: impl AsRef<[u8]>) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(value))
}
