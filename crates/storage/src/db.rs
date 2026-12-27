use crate::Result;
use diffwire_core::Catalog;
use jiff::Timestamp;
use rusqlite::Connection;
use rusqlite_migration::{M, Migrations};
use std::path::Path;

use std::sync::LazyLock;
/// Every public version has run the first 24 of these. Steps 11, 13, 15, 18, 19 and 21 also changed
/// the data of earlier private builds, which is no longer supported.
static STEPS: LazyLock<Vec<M<'static>>> = LazyLock::new(|| {
    vec![
        M::up(include_str!("../migrations/001_initial.sql")),
        M::up(include_str!("../migrations/002_ingestion.sql")),
        M::up(include_str!("../migrations/003_dates.sql")),
        M::up(include_str!("../migrations/004_feed_category.sql")),
        M::up(include_str!("../migrations/005_tidy_categories.sql")),
        M::up(include_str!("../migrations/006_cleanup_releases.sql")),
        M::up(include_str!("../migrations/007_release_channels.sql")),
        M::up(include_str!("../migrations/008_search_index.sql")),
        M::up(include_str!("../migrations/009_grok_bot_changelog.sql")),
        M::up(include_str!("../migrations/010_onboarding.sql")),
        M::up(include_str!("../migrations/011_publication.sql")),
        // Reserved for the pre-release split catalog. Consolidate after baseline creation.
        M::up("SELECT 1;"),
        M::up(include_str!("../migrations/013_release_tags.sql")),
        M::up(include_str!("../migrations/014_sync_baseline.sql")),
        M::up(concat!(
            include_str!("../migrations/015_build_products.sql"),
            "DROP TABLE replacement_candidates;"
        )),
        M::up(include_str!("../migrations/016_daily_archive.sql")),
        M::up(include_str!("../migrations/017_browsers_category.sql")),
        M::up("SELECT 1;"),
        M::up("SELECT 1;"),
        M::up(include_str!("../migrations/020_pruned_ids.sql")),
        M::up(include_str!("../migrations/021_release_provenance.sql")),
        M::up(include_str!("../migrations/022_ingestion_endpoint.sql")),
        M::up(include_str!("../migrations/023_release_content_index.sql")),
        M::up(include_str!("../migrations/024_host_cooldowns.sql")),
        M::up(include_str!("../migrations/025_model_tracker.sql")),
        M::up(include_str!("../migrations/026_model_changes.sql")),
    ]
});
static MIGRATIONS: LazyLock<Migrations<'static>> = LazyLock::new(|| Migrations::from_slice(&STEPS));

/// Reclaim space via `VACUUM` once freelist bytes pass this absolute floor.
const TIDY_MIN_FREE_BYTES: u64 = 1024 * 1024;
/// Or once freelist pages reach this percentage of the database (above the ratio byte floor).
const TIDY_MIN_FREE_PERCENT: u64 = 25;
const TIDY_MIN_RATIO_BYTES: u64 = 64 * 1024;

pub struct Database(pub(crate) Connection);

impl Database {
    pub fn open(path: impl AsRef<Path>, at: Timestamp) -> Result<Self> {
        Self::initialize(Connection::open(path)?, None, at)
    }

    /// For tests: a throwaway database with this catalog as its bundled entries.
    pub fn in_memory(defaults: &Catalog, at: Timestamp) -> Result<Self> {
        Self::initialize(Connection::open_in_memory()?, Some(defaults), at)
    }

    fn initialize(mut conn: Connection, defaults: Option<&Catalog>, at: Timestamp) -> Result<Self> {
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.pragma_update(None, "foreign_keys", true)?;
        // SQLite keeps its memory journal for in-memory databases.
        let mode: String = conn.query_row("PRAGMA journal_mode=WAL", [], |row| row.get(0))?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        MIGRATIONS.to_latest(&mut conn)?;
        tracing::debug!(journal=%mode,"Storage migrated");
        let mut db = Self(conn);
        if let Some(catalog) = defaults {
            db.fill(catalog)?;
        }
        // Housekeeping can wait. A full disk must not stop the notes from opening.
        let pruned = db.prune_expired(at).map(drop);
        for result in [pruned, db.prune_model_changes(at), db.tidy().map(drop)] {
            if let Err(error) = result {
                tracing::warn!(%error, "Startup housekeeping failed");
            }
        }
        Ok(db)
    }

    /// Reclaim unused database pages when meaningful free space has accumulated.
    /// Call only when no refresh is running.
    pub fn tidy(&mut self) -> Result<bool> {
        let pragma = |name: &str| -> Result<u64> {
            let value: i64 = self
                .0
                .query_row(&format!("PRAGMA {name}"), [], |row| row.get(0))?;
            Ok(u64::try_from(value).unwrap_or(0))
        };
        let page_size = pragma("page_size")?;
        let page_count = pragma("page_count")?;
        let freelist_count = pragma("freelist_count")?;
        let free_bytes = freelist_count.saturating_mul(page_size);
        let should_vacuum = free_bytes >= TIDY_MIN_FREE_BYTES
            || (page_count > 0
                && free_bytes >= TIDY_MIN_RATIO_BYTES
                && freelist_count.saturating_mul(100) / page_count >= TIDY_MIN_FREE_PERCENT);
        if !should_vacuum {
            return Ok(false);
        }
        tracing::info!(
            free_bytes,
            freelist_count,
            page_count,
            "Vacuuming database to reclaim space"
        );
        self.0.execute_batch("VACUUM")?;
        Ok(true)
    }
}

// Fixed precision preserves chronological order under SQLite TEXT comparison,
// including whole seconds followed by a fractional timestamp.
pub(crate) fn stamp(at: Timestamp) -> String {
    format!("{at:.9}")
}

pub(crate) fn read_stamp<T: std::str::FromStr<Err = jiff::Error>>(
    row: &rusqlite::Row<'_>,
    column: usize,
) -> Result<T> {
    Ok(row.get::<_, String>(column)?.parse()?)
}

pub(crate) fn optional_stamp<T: std::str::FromStr<Err = jiff::Error>>(
    row: &rusqlite::Row<'_>,
    column: usize,
) -> Result<Option<T>> {
    Ok(row
        .get::<_, Option<String>>(column)?
        .map(|value| value.parse())
        .transpose()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn migrations_are_repeatable() {
        let mut conn = Connection::open_in_memory().unwrap();
        MIGRATIONS.validate().unwrap();
        for _ in 0..2 {
            MIGRATIONS.to_latest(&mut conn).unwrap();
        }
        assert_eq!(
            conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i32>(0))
                .unwrap(),
            STEPS.len() as i32
        );
    }

    #[test]
    fn migration_026_keeps_the_model_cache_and_only_compares_an_enabled_tracker() {
        for enabled in [false, true] {
            let mut conn = Connection::open_in_memory().unwrap();
            Migrations::from_slice(&STEPS[..25])
                .to_latest(&mut conn)
                .unwrap();
            if enabled {
                conn.execute(
                    "INSERT INTO app_meta(key,value) VALUES('track_models','on')",
                    [],
                )
                .unwrap();
            }
            let item = r#"[{"id":"a","lab":"lab","name":"A","summary":"A","checked":"2026-12-27","evidence":[]}]"#;
            conn.execute(
                "INSERT INTO tracker_lists(name,items_json,reader) VALUES('rumours',?,'1')",
                [item],
            )
            .unwrap();
            MIGRATIONS.to_latest(&mut conn).unwrap();
            let db = Database(conn);
            let list = crate::TrackerList::Rumours;
            assert_eq!(db.tracker_check(list).unwrap().reader.is_some(), enabled);
            let rumours = db.tracker_items::<diffwire_core::Rumour>(list).unwrap();
            assert_eq!(rumours[0].released_as, None);
            assert!(db.model_changes(Timestamp::UNIX_EPOCH).unwrap().is_empty());
        }
    }

    #[test]
    fn release_tag_upgrade_keeps_custom_endpoints() {
        let mut conn = Connection::open_in_memory().unwrap();
        Migrations::from_slice(&STEPS[..12])
            .to_latest(&mut conn)
            .unwrap();
        conn.execute_batch(r#"INSERT INTO sources(id,name,vendor,official,official_web_url,fetch_url,adapter,adapter_config_json,origin,user_modified)
        VALUES ('cline','My extension','Vendor',1,'https://example.org','https://api.github.com/repos/cline/cline/releases','github_releases',
            '{"repo":"cline/cline","product_filter":{"include_keywords":[],"exclude_keywords":["sdk/"]}}','bundled',1),
            ('orca','Custom','Vendor',0,'https://example.org','https://api.github.com/repos/stablyai/orca/releases','github_releases',
            '{"repo":"stablyai/orca","product_filter":{"include_keywords":[],"exclude_keywords":["mine"]}}','bundled',1);"#).unwrap();
        MIGRATIONS.to_latest(&mut conn).unwrap();
        let catalog = Database(conn).catalog().unwrap();
        let extension = catalog.sources.iter().find(|s| s.id == "cline").unwrap();
        assert_eq!(extension.name, "My extension");
        assert!(
            extension.same_endpoint(
                &Catalog::bundled()
                    .unwrap()
                    .sources
                    .into_iter()
                    .find(|s| s.id == "cline")
                    .unwrap()
            )
        );
        let custom = catalog.sources.iter().find(|s| s.id == "orca").unwrap();
        assert_eq!(
            custom.product_filter.as_ref().unwrap().exclude_keywords,
            ["mine"]
        );
        assert_eq!(custom.product_filter.as_ref().unwrap().tag_regex, None);
    }

    #[test]
    fn archive_upgrade_merges_only_verified_summaries_and_preserves_unread() {
        let mut conn = Connection::open_in_memory().unwrap();
        Migrations::from_slice(&STEPS[..15])
            .to_latest(&mut conn)
            .unwrap();
        conn.execute_batch(r#"INSERT INTO sources(id,name,vendor,official,official_web_url,fetch_url,adapter,adapter_config_json,origin,user_modified)
            VALUES ('daily','Daily','Vendor',1,'https://example.org','https://example.org','html_scraper','{"selectors":{"entry":"article[id]"}}','bundled',0);"#).unwrap();
        let at = "2026-12-14T00:00:00Z";
        for (id, body, read) in [
            (
                "2026-12-14",
                "Saying yes in chat approves a card. Extra text.",
                Some(at),
            ),
            (
                "/log#v1.11.2",
                "Saying yes in chat approves a card. And 32 more.",
                None,
            ),
            ("/log#v1.11.1", "Different text. And 2 more.", Some(at)),
        ] {
            conn.execute("INSERT INTO releases(id,source_id,external_id,title,published_at,fetched_at,first_seen_at,url,body_plain,body_markdown,content_hash,read_at)
            VALUES (?1,'daily',?1,'Title',?2,?2,?2,'https://example.org',?3,?3,'',?4)",rusqlite::params![id,at,body,read]).unwrap();
        }
        MIGRATIONS.to_latest(&mut conn).unwrap();
        assert_eq!(
            conn.query_row("SELECT count(*), count(read_at) FROM releases", [], |r| Ok(
                (r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)
            ))
            .unwrap(),
            (2, 1)
        );
        assert_eq!(
            conn.query_row("SELECT newest_published_at FROM sync_baseline", [], |r| {
                r.get::<_, String>(0)
            })
            .unwrap(),
            at
        );
    }

    #[test]
    fn a_damaged_database_is_refused_and_left_alone() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("notes.db");
        let damaged = vec![7; 20_000];
        std::fs::write(&path, &damaged).unwrap();
        assert!(Database::open(&path, Timestamp::UNIX_EPOCH).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), damaged);
    }

    #[test]
    fn a_newer_database_is_refused_by_name() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notes.db");
        Connection::open(&path)
            .unwrap()
            .pragma_update(None, "user_version", STEPS.len() as i64 + 1)
            .unwrap();
        let opened = Database::open(&path, Timestamp::UNIX_EPOCH);
        assert!(matches!(opened, Err(crate::Error::NewerDatabase)));
    }

    #[test]
    fn failed_housekeeping_does_not_stop_the_database_opening() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notes.db");
        let db = Database::open(&path, Timestamp::UNIX_EPOCH).unwrap();
        db.0.execute_batch(
            "INSERT INTO sources(id,name,vendor,official,official_web_url,fetch_url,adapter,adapter_config_json)
             VALUES('a','a','a',0,'https://example.org','https://example.org','rss_atom','{}');
             INSERT INTO releases(id,source_id,external_id,title,published_at,fetched_at,first_seen_at,url,body_plain,body_markdown,content_hash)
             VALUES('old','a','old','old','1970-01-01T00:00:00Z','1970-01-01T00:00:00Z','1970-01-01T00:00:00Z','https://example.org','','','');
             CREATE TRIGGER refuse BEFORE DELETE ON releases BEGIN SELECT RAISE(ABORT,'disk full'); END;",
        )
        .unwrap();
        drop(db);
        let now = "2026-12-22T00:00:00Z".parse().unwrap();
        let mut db = Database::open(&path, now).unwrap();
        assert!(db.prune_expired(now).is_err());
        assert!(db.get_release("old").is_ok());
    }

    #[test]
    fn wal_reopen_preserves_edits_and_tombstones() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notes.db");
        let mut db = Database::open(&path, Timestamp::UNIX_EPOCH).unwrap();
        let mode: String =
            db.0.query_row("PRAGMA journal_mode", [], |r| r.get(0))
                .unwrap();
        assert_eq!(mode, "wal");
        db.add_library_sources(&["claude-code".into(), "chatgpt".into()], &[], true)
            .unwrap();
        let mut original = db.catalog().unwrap();
        let deleted = original.sources.pop().unwrap();
        db.delete_source(&deleted.id).unwrap();
        let source = &mut original.sources[0];
        let flags = |db: &Database| {
            db.0.query_row(
                "SELECT origin,user_modified FROM sources WHERE id=?",
                [&source.id],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, bool>(1)?)),
            )
            .unwrap()
        };
        assert_eq!(flags(&db), ("bundled".into(), false));
        source.followed = false;
        db.save_source(source).unwrap();
        assert_eq!(flags(&db), ("bundled".into(), false));
        source.name = "Renamed".into();
        db.save_source(source).unwrap();
        assert_eq!(flags(&db), ("bundled".into(), true));
        drop(db);
        assert_eq!(
            Database::open(path, Timestamp::UNIX_EPOCH)
                .unwrap()
                .catalog()
                .unwrap(),
            original
        );
    }

    #[test]
    fn startup_prunes_expired_and_tidy_reclaims_space_keeping_fts_consistent() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("retention.db");
        let old: Timestamp = "2025-01-01T00:00:00Z".parse().unwrap();
        let recent: Timestamp = "2026-11-01T00:00:00Z".parse().unwrap();
        let now: Timestamp = "2026-12-19T00:00:00Z".parse().unwrap();
        {
            let mut db = Database::open(&path, old).unwrap();
            db.add_library_sources(&["claude-code".into()], &[], true)
                .unwrap();
            let source_id = db.catalog().unwrap().sources[0].id.clone();
            let big = "expired payload ".repeat(800);
            let mut batch = Vec::new();
            for i in 0..20 {
                batch.push(diffwire_core::Release {
                    source_id: source_id.clone(),
                    external_id: format!("old-{i}"),
                    version: Some(format!("0.1.{i}")),
                    channel: diffwire_core::ReleaseChannel::Stable,
                    title: format!("Legacy release {i}"),
                    published_at: diffwire_core::WireTimestamp(old),
                    published_at_estimated: false,
                    published_time_known: true,
                    fetched_at: diffwire_core::WireTimestamp(old),
                    url: "https://example.org/old".into(),
                    body_markdown: big.clone(),
                    body_plain: big.clone(),
                    github_body_at_limit: false,
                    content_hash: format!("old-{i}"),
                });
            }
            batch.push(diffwire_core::Release {
                source_id,
                external_id: "keep".into(),
                version: Some("2.0.0".into()),
                channel: diffwire_core::ReleaseChannel::Stable,
                title: "Recent survivor".into(),
                published_at: diffwire_core::WireTimestamp(recent),
                published_at_estimated: false,
                published_time_known: true,
                fetched_at: diffwire_core::WireTimestamp(recent),
                url: "https://example.org/keep".into(),
                body_markdown: "fresh notes".into(),
                body_plain: "fresh notes".into(),
                github_body_at_limit: false,
                content_hash: "keep".into(),
            });
            db.upsert_releases(&batch, old).unwrap();
            assert!(!db.tidy().unwrap());
        }
        // Reopening at `now` prunes expired rows and vacuums reclaimed pages.
        let db = Database::open(&path, now).unwrap();
        let freelist: i64 =
            db.0.query_row("PRAGMA freelist_count", [], |r| r.get(0))
                .unwrap();
        assert_eq!(freelist, 0);
        let rows = db.feed(&diffwire_core::FeedFilter::default()).unwrap().rows;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].external_id, "keep");
        assert!(
            db.feed(&diffwire_core::FeedFilter {
                search: Some("Legacy".into()),
                ..Default::default()
            })
            .unwrap()
            .rows
            .is_empty()
        );
        assert_eq!(
            db.feed(&diffwire_core::FeedFilter {
                search: Some("survivor".into()),
                ..Default::default()
            })
            .unwrap()
            .rows
            .len(),
            1
        );
        db.0.execute(
            "INSERT INTO releases_fts(releases_fts) VALUES('integrity-check')",
            [],
        )
        .unwrap();
    }

    #[test]
    fn migration_008_rebuilds_fts_and_triggers_preserve_integrity_on_rename_and_delete() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pre008.db");
        let now: Timestamp = "2026-12-19T12:00:00Z".parse().unwrap();
        let stamped = stamp(now);
        {
            let mut conn = Connection::open(&path).unwrap();
            Migrations::from_slice(&STEPS[..7])
                .to_latest(&mut conn)
                .unwrap();
            conn.execute(
                "INSERT INTO sources(id,name,vendor,official,official_web_url,fetch_url,adapter,adapter_config_json)
                 VALUES('grok-bot','Grok Bot','xAI',1,'https://grok.com','https://grok.com/changelog','rss_atom','{}')",
                [],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO releases(id,source_id,external_id,version,channel,title,published_at,fetched_at,first_seen_at,url,body_plain,body_markdown,content_hash)
                 VALUES('r1','grok-bot','e1','1.13.1','stable','Read aloud',?1,?1,?1,'https://grok.com','It''s C++ ready.','It''s C++ ready.','h1')",
                [&stamped],
            )
            .unwrap();
        }

        let mut db = Database::open(&path, now).unwrap();
        let check_integrity = |db: &Database| {
            db.0.execute(
                "INSERT INTO releases_fts(releases_fts) VALUES('integrity-check')",
                [],
            )
            .unwrap();
        };
        check_integrity(&db);

        // Pre-existing row is immediately searchable by version, source name, apostrophe word, and C++.
        for q in ["1.13.1", "grok bot", "it's", "c++"] {
            let rows = db
                .feed(&diffwire_core::FeedFilter {
                    search: Some(q.into()),
                    ..Default::default()
                })
                .unwrap()
                .rows;
            assert_eq!(rows.len(), 1, "expected hit for {q}");
            assert_eq!(rows[0].id, "r1", "query {q}");
        }

        // Rename source -> FTS updates and stays consistent.
        let mut src = db
            .catalog()
            .unwrap()
            .sources
            .into_iter()
            .find(|s| s.id == "grok-bot")
            .unwrap();
        src.name = "Grok Assistant".into();
        db.save_source(&src).unwrap();
        check_integrity(&db);
        assert!(
            db.feed(&diffwire_core::FeedFilter {
                search: Some("grok bot".into()),
                ..Default::default()
            })
            .unwrap()
            .rows
            .is_empty()
        );
        assert_eq!(
            db.feed(&diffwire_core::FeedFilter {
                search: Some("grok assistant".into()),
                ..Default::default()
            })
            .unwrap()
            .rows
            .len(),
            1
        );

        // Deleting a source with releases keeps FTS consistent via sources_before_delete.
        db.delete_source("grok-bot").unwrap();
        check_integrity(&db);
        assert!(
            db.feed(&diffwire_core::FeedFilter {
                search: Some("1.13.1".into()),
                ..Default::default()
            })
            .unwrap()
            .rows
            .is_empty()
        );
    }
}
