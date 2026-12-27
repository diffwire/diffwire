//! Everything that reads what publishers wrote. Only a parse worker runs this code: the rest of
//! the app sends it a job through `worker::Parser`, because hostile text can crash a parser or
//! exhaust it. The modules here are private, and Clippy refuses these parsers elsewhere
//! (`clippy.toml`), so new code cannot get around that by accident.

mod adapters;
mod content;
mod discovery;
mod jobs;
mod models;
mod pages;
mod tidy;

/// Entries that one response may list.
const MAX_ENTRIES: usize = diffwire_core::MAX_SOURCE_RELEASES;
/// How long one note may be once converted. A longer one keeps only its first words.
const MAX_NOTE_BYTES: usize = 2 * 1024 * 1024;

pub use adapters::{
    Files, Seen, article_expansion, is_product_slug, keep_newest, lists_lazy_details,
};
pub use content::link;
pub use jobs::*;
pub use pages::visible;
