use diffwire_core::*;
use diffwire_storage::Database;
use jiff::Timestamp;

pub fn at(second: i64) -> Timestamp {
    Timestamp::from_second(second).unwrap()
}

pub fn category(id: &str, parent: Option<&str>, sort_order: i32) -> Category {
    Category {
        id: id.into(),
        label: id.into(),
        parent: parent.map(str::to_owned),
        sort_order,
        followed: true,
    }
}

pub fn source(id: &str, tags: &[&str]) -> Source {
    Source {
        id: id.into(),
        name: id.into(),
        vendor: "Publisher".into(),
        categories: tags.iter().map(|s| s.to_string()).collect(),
        official: false,
        starter: false,
        official_web_url: "https://publisher.example/".into(),
        url: Some("https://mirror.example/feed".into()),
        adapter: Adapter::RssAtom,
        repo: None,
        refresh_minutes: None,
        followed: true,
        selectors: None,
        product_filter: None,
    }
}

pub fn defaults() -> Catalog {
    Catalog {
        categories: vec![
            category("root", None, 1),
            category("middle", Some("root"), 2),
            category("leaf", Some("middle"), 3),
            category("other", None, 4),
        ],
        sources: vec![
            source("a", &["leaf", "root"]),
            source("b", &["leaf"]),
            source("c", &["other"]),
        ],
    }
}

pub fn note(source: &str, id: &str, second: i64, title: &str) -> Release {
    Release {
        source_id: source.into(),
        external_id: id.into(),
        version: None,
        channel: ReleaseChannel::Stable,
        title: title.into(),
        published_at: WireTimestamp(at(second)),
        published_at_estimated: false,
        published_time_known: true,
        fetched_at: WireTimestamp(at(100)),
        url: "https://publisher.example/notes".into(),
        body_markdown: "**update**".into(),
        body_plain: "update".into(),
        github_body_at_limit: false,
        content_hash: "hash".into(),
    }
}

pub fn populated() -> Database {
    let mut db = Database::in_memory(&defaults(), at(0)).unwrap();
    db.upsert_releases(
        &[
            note("a", "1", 10, "alpha"),
            note("a", "2", 20, "beta"),
            note("b", "1", 30, "alpha"),
            note("c", "1", 40, "alpha"),
        ],
        at(100),
    )
    .unwrap();
    db
}

/// Import text the way the app does: preview it, then apply the result.
#[allow(dead_code)]
pub fn import(
    db: &mut Database,
    input: &str,
    format: CatalogFormat,
    mode: ImportMode,
) -> diffwire_storage::Result<()> {
    db.apply_catalog(&Database::preview_catalog(input, format)?, mode)
}
