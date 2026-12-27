//! SQLite is the runtime catalog, settings and offline feed store.
mod catalog;
mod db;
mod releases;
mod sync_state;
mod tracker;

pub use db::Database;
pub use releases::{repeat_id, shared_id};
pub use sync_state::{HttpCache, Ingestion};
pub use tracker::{TrackerCheck, TrackerList, TrackerUpdate};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Domain(#[from] diffwire_core::AppError),
    #[error(transparent)]
    Sql(#[from] rusqlite::Error),
    #[error(
        "These notes were saved by a newer version of Diffwire. Install the latest version to open them."
    )]
    NewerDatabase,
    #[error(transparent)]
    Migration(rusqlite_migration::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error("invalid stored timestamp: {0}")]
    Time(#[from] jiff::Error),
}

impl From<rusqlite_migration::Error> for Error {
    fn from(error: rusqlite_migration::Error) -> Self {
        use rusqlite_migration::{Error::MigrationDefinition, MigrationDefinitionError};
        match error {
            MigrationDefinition(MigrationDefinitionError::DatabaseTooFarAhead) => {
                Self::NewerDatabase
            }
            error => Self::Migration(error),
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;
