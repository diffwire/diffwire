mod catalog;
mod channel;
mod daily;
mod limits;
mod model;
pub mod search;
pub mod sync;
mod title;
mod url;

pub use catalog::*;
pub use daily::{Wording, daily_notes, day_id, gains_bullet};
pub use limits::*;
pub use model::*;
pub use title::{canonical_version, tidy_title};
pub use url::{GITHUB_API_HOST, GITHUB_PAGE_SIZE, https_url};

#[derive(Debug, thiserror::Error, serde::Serialize)]
#[serde(tag = "kind", content = "detail")]
pub enum AppError {
    #[error("expected an absolute HTTPS URL without credentials")]
    UnsafeUrl,
    #[error("invalid catalog: {0}")]
    Catalog(String),
    #[error("source {id} · {field}: {reason}")]
    SourceField {
        id: String,
        field: &'static str,
        reason: String,
    },
    #[error("catalog format error: {0}")]
    Format(String),
    #[error("invalid {field} value {value:?}")]
    InvalidValue { field: &'static str, value: String },
}
