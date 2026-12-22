use crate::Result;
use diffwire_core::{Adapter, Catalog};
use jiff::Timestamp;
use rusqlite::Connection;
use rusqlite_migration::{M, Migrations};
use std::path::Path;

use std::sync::LazyLock;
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
        M::up_with_hook(
            include_str!("../migrations/011_publication.sql"),
            merge_daily,
        ),
        // Reserved for the pre-release split catalog. Consolidate after baseline creation.
        M::up("SELECT 1;"),
        M::up_with_hook(
            include_str!("../migrations/013_release_tags.sql"),
            rename_bundled,
        ),
        M::up(include_str!("../migrations/014_sync_baseline.sql")),
        M::up_with_hook(
            include_str!("../migrations/015_build_products.sql"),
            replace_subscriptions,
        ),
        M::up(include_str!("../migrations/016_daily_archive.sql")),
        M::up(include_str!("../migrations/017_browsers_category.sql")),
        M::up_with_hook("SELECT 1;", add_library_parsing),
        M::up_with_hook("SELECT 1;", group_daily_posts),
        M::up(include_str!("../migrations/020_pruned_ids.sql")),
        M::up_with_hook(
            include_str!("../migrations/021_release_provenance.sql"),
            record_provenance,
        ),
        M::up(include_str!("../migrations/022_ingestion_endpoint.sql")),
        M::up(include_str!("../migrations/023_release_content_index.sql")),
        M::up(include_str!("../migrations/024_host_cooldowns.sql")),
    ]
});
static MIGRATIONS: LazyLock<Migrations<'static>> = LazyLock::new(|| Migrations::from_slice(&STEPS));

fn merge_daily(tx: &rusqlite::Transaction<'_>) -> rusqlite_migration::HookResult {
    let library =
        Catalog::bundled().map_err(|e| rusqlite_migration::HookError::Hook(e.to_string()))?;
    for source in library
        .sources
        .iter()
        .filter(|s| s.product_filter.as_ref().is_some_and(|f| f.group_daily))
    {
        tx.execute(
            "UPDATE sources SET adapter_config_json=json_patch(adapter_config_json,
                json_object('product_filter',json_object('group_daily',json('true'))))
             WHERE id=? AND origin='bundled' AND adapter='rss_atom'",
            [&source.id],
        )?;
    }
    tx.execute_batch(include_str!("../queries/merge_daily.sql"))?;
    Ok(())
}

/// Give unmodified bundled sources the parsing settings their library entry now carries.
fn add_library_parsing(tx: &rusqlite::Transaction<'_>) -> rusqlite_migration::HookResult {
    let library =
        Catalog::bundled().map_err(|e| rusqlite_migration::HookError::Hook(e.to_string()))?;
    for source in &library.sources {
        let Some(filter) = &source.product_filter else {
            continue;
        };
        let hook = |e: serde_json::Error| rusqlite_migration::HookError::Hook(e.to_string());
        let mut patch = serde_json::Map::new();
        if let Some(articles) = &filter.article_expansion {
            patch.insert(
                "article_expansion".into(),
                serde_json::to_value(articles).map_err(hook)?,
            );
        }
        if let Some(bulletin) = &filter.security_bulletin {
            patch.insert(
                "security_bulletin".into(),
                serde_json::to_value(bulletin).map_err(hook)?,
            );
        }
        if patch.is_empty() {
            continue;
        }
        tx.execute(
            "UPDATE sources SET adapter_config_json=json_patch(adapter_config_json,
                json_object('product_filter',json(?2)))
             WHERE id=?1 AND origin='bundled' AND user_modified=0 AND adapter='rss_atom'",
            rusqlite::params![source.id, serde_json::Value::Object(patch).to_string()],
        )?;
    }
    Ok(())
}

/// Fold the separate posts of sources that the library now groups by day into daily notes.
fn group_daily_posts(tx: &rusqlite::Transaction<'_>) -> rusqlite_migration::HookResult {
    let hook = |error: String| rusqlite_migration::HookError::Hook(error);
    let library = Catalog::bundled().map_err(|e| hook(e.to_string()))?;
    for source in library.sources.iter().filter(|source| {
        source.adapter == Adapter::HtmlScraper
            && source
                .product_filter
                .as_ref()
                .is_some_and(|filter| filter.group_daily)
    }) {
        let updated = tx.execute(
            "UPDATE sources SET adapter_config_json=json_patch(adapter_config_json,
                json_object('product_filter',json_object('group_daily',json('true'))))
             WHERE id=? AND origin='bundled' AND user_modified=0 AND adapter='html_scraper'",
            [&source.id],
        )?;
        if updated > 0 {
            crate::releases::merge_days(tx, source).map_err(|e| hook(e.to_string()))?;
        }
    }
    Ok(())
}

/// A changed website is no longer Official. Notes stored so far take their source's status,
/// because nothing recorded where they came from.
fn record_provenance(tx: &rusqlite::Transaction<'_>) -> rusqlite_migration::HookResult {
    let library =
        Catalog::bundled().map_err(|e| rusqlite_migration::HookError::Hook(e.to_string()))?;
    for source in &library.sources {
        tx.execute(
            "UPDATE sources SET official=0
             WHERE id=? AND user_modified AND official_web_url<>?",
            [&source.id, &source.official_web_url],
        )?;
    }
    tx.execute(
        "UPDATE releases SET official=(SELECT official FROM sources WHERE id=source_id)",
        [],
    )?;
    Ok(())
}

#[derive(serde::Deserialize)]
struct LibraryUpgrades {
    replacements: std::collections::BTreeMap<String, String>,
    renames: Vec<String>,
}

fn library_upgrades() -> std::result::Result<LibraryUpgrades, rusqlite_migration::HookError> {
    serde_json::from_str(include_str!("../../core/assets/library-upgrades.json"))
        .map_err(|e| rusqlite_migration::HookError::Hook(e.to_string()))
}

fn replace_subscriptions(tx: &rusqlite::Transaction<'_>) -> rusqlite_migration::HookResult {
    let mut selected = std::collections::BTreeSet::new();
    let mut paused = std::collections::BTreeSet::new();
    for (old, new) in library_upgrades()?.replacements {
        let followed: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM replacement_candidates WHERE id=? AND followed)",
            [&old],
            |r| r.get(0),
        )?;
        let removed = tx.execute(
            "DELETE FROM sources WHERE id=? AND id IN (SELECT id FROM replacement_candidates)",
            [&old],
        )?;
        if followed {
            selected.insert(new);
        } else if removed > 0 && old == new {
            paused.insert(new);
        }
    }
    let replacements = selected.union(&paused).cloned().collect::<Vec<_>>();
    if !replacements.is_empty() {
        Database::insert_library_sources(tx, &replacements, &[], false)
            .map_err(|e| rusqlite_migration::HookError::Hook(e.to_string()))?;
    }
    for id in paused.difference(&selected) {
        tx.execute("UPDATE sources SET followed=0 WHERE id=?", [id])?;
    }
    tx.execute_batch("DROP TABLE replacement_candidates")?;
    Ok(())
}

fn rename_bundled(tx: &rusqlite::Transaction<'_>) -> rusqlite_migration::HookResult {
    let library =
        Catalog::bundled().map_err(|e| rusqlite_migration::HookError::Hook(e.to_string()))?;
    let renames = library_upgrades()?.renames;
    for source in library.sources.iter().filter(|s| renames.contains(&s.id)) {
        tx.execute(
            "UPDATE sources SET name=?1 WHERE id=?2 AND origin='bundled' AND user_modified=0",
            rusqlite::params![source.name, source.id],
        )?;
    }
    Ok(())
}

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
        db.backfill_channels()?;
        // Housekeeping can wait. A full disk must not stop the notes from opening.
        let pruned = db.prune_expired(at).map(drop);
        for result in [pruned, db.tidy().map(drop)] {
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
    fn replacement_preserves_edited_and_custom_subscriptions() {
        let mut conn = Connection::open_in_memory().unwrap();
        Migrations::from_slice(&STEPS[..10])
            .to_latest(&mut conn)
            .unwrap();
        conn.execute_batch("INSERT INTO sources(id,name,vendor,official,official_web_url,fetch_url,adapter,adapter_config_json,origin,user_modified,followed)
         VALUES ('cursor','Renamed','Vendor',1,'https://example.org','https://cursor.com/changelog/rss.xml','rss_atom','{}','bundled',1,1),
         ('custom','Mine','Vendor',0,'https://example.org','https://cursor.com/changelog/rss.xml','rss_atom','{}','user',0,1);").unwrap();
        MIGRATIONS.to_latest(&mut conn).unwrap();
        let sources = Database(conn).catalog().unwrap().sources;
        assert_eq!(sources.len(), 2);
        assert!(
            sources
                .iter()
                .any(|s| s.id == "cursor" && s.name == "Renamed")
        );
        assert!(sources.iter().any(|s| s.id == "custom" && s.name == "Mine"));
    }

    #[test]
    fn unfollowed_cursor_is_removed_without_replacement() {
        let mut conn = Connection::open_in_memory().unwrap();
        Migrations::from_slice(&STEPS[..10])
            .to_latest(&mut conn)
            .unwrap();
        conn.execute_batch("INSERT INTO sources(id,name,vendor,official,official_web_url,fetch_url,adapter,adapter_config_json,origin,user_modified,followed)
 VALUES ('cursor','Old','Vendor',1,'https://example.org','https://example.org/rss','rss_atom','{}','bundled',0,0),
 ('grok-build','Old','Vendor',1,'https://example.org','https://example.org/rss','rss_atom','{}','bundled',0,1);").unwrap();
        MIGRATIONS.to_latest(&mut conn).unwrap();
        let sources = Database(conn).catalog().unwrap().sources;
        assert_eq!(sources.len(), 1);
        assert_eq!(
            sources[0].name,
            Catalog::bundled()
                .unwrap()
                .sources
                .iter()
                .find(|s| s.id == "grok-build")
                .unwrap()
                .name
        );
    }

    #[test]
    fn merged_subscriptions_restart_sync_once_and_preserve_pause() {
        for (cursor, build) in [(true, true), (true, false), (false, true), (false, false)] {
            let mut conn = Connection::open_in_memory().unwrap();
            conn.pragma_update(None, "foreign_keys", true).unwrap();
            Migrations::from_slice(&STEPS[..14])
                .to_latest(&mut conn)
                .unwrap();
            for (id, followed, url) in [
                ("cursor", cursor, "https://cursor.com/changelog/rss.xml"),
                (
                    "grok-build",
                    build,
                    "https://api.github.com/repos/xai-org/grok-build/contents/crates/codegen/xai-grok-shell/changelogs",
                ),
            ] {
                conn.execute("INSERT INTO sources(id,name,vendor,official,official_web_url,fetch_url,adapter,adapter_config_json,origin,user_modified,followed) VALUES (?1,'Old','Vendor',1,?2,?2,'rss_atom','{}','bundled',0,?3)",rusqlite::params![id,url,followed]).unwrap();
                conn.execute(
                    "INSERT INTO sync_baseline(source_id,external_ids_json) VALUES (?, '[]')",
                    [id],
                )
                .unwrap();
            }
            MIGRATIONS.to_latest(&mut conn).unwrap();
            assert_eq!(
                conn.query_row("SELECT count(*) FROM sync_baseline", [], |r| r
                    .get::<_, i64>(0))
                    .unwrap(),
                0
            );
            let sources = Database(conn).catalog().unwrap().sources;
            assert_eq!(sources.len(), 1);
            assert_eq!(sources[0].id, "grok-build");
            assert_eq!(sources[0].followed, cursor || build);
            assert_eq!(
                sources[0].url.as_deref(),
                Some("https://grok.com/product/build/changelog")
            );
        }
    }

    #[test]
    fn library_parsing_reaches_only_unmodified_bundled_sources() {
        let mut conn = Connection::open_in_memory().unwrap();
        Migrations::from_slice(&STEPS[..17])
            .to_latest(&mut conn)
            .unwrap();
        for (id, modified, config) in [
            (
                "vscode",
                0,
                r#"{"product_filter":{"heading_regex":"^Visual"}}"#,
            ),
            (
                "chrome",
                1,
                r#"{"product_filter":{"heading_regex":"^Stable"}}"#,
            ),
        ] {
            conn.execute(
                "INSERT INTO sources(id,name,vendor,official,official_web_url,fetch_url,adapter,adapter_config_json,origin,user_modified)
                 VALUES (?1,'Name','Vendor',1,'https://example.org','https://example.org/feed','rss_atom',?2,'bundled',?3)",
                rusqlite::params![id, config, modified],
            )
            .unwrap();
        }
        MIGRATIONS.to_latest(&mut conn).unwrap();
        let sources = Database(conn).catalog().unwrap().sources;
        let filter = |id: &str| {
            sources
                .iter()
                .find(|s| s.id == id)
                .and_then(|s| s.product_filter.clone())
                .unwrap()
        };
        let vscode = filter("vscode");
        assert!(vscode.article_expansion.is_some() && vscode.security_bulletin.is_none());
        assert_eq!(vscode.heading_regex.as_deref(), Some("^Visual"));
        let chrome = filter("chrome");
        assert!(chrome.article_expansion.is_none() && chrome.security_bulletin.is_none());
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
    fn upgrade_keeps_daily_read_state_and_replaces_cursor() {
        let mut conn = Connection::open_in_memory().unwrap();
        Migrations::from_slice(&STEPS[..10])
            .to_latest(&mut conn)
            .unwrap();
        conn.execute_batch("INSERT INTO sources(id,name,vendor,official,official_web_url,fetch_url,adapter,adapter_config_json,origin,user_modified)
            VALUES ('cursor','Cursor','Cursor',1,'https://cursor.com/changelog','https://cursor.com/changelog/rss.xml','rss_atom','{}','bundled',0),
                   ('custom-terminal','Custom terminal','xAI',0,'https://example.org','https://example.org/feed','rss_atom','{}','bundled',1),
                   ('anthropic-api','Renamed','Anthropic',1,'https://example.org','https://example.org/edited','rss_atom','{}','bundled',1);").unwrap();
        let at: Timestamp = "2026-12-18T00:00:00Z".parse().unwrap();
        conn.execute("INSERT INTO releases(id,source_id,external_id,title,published_at,fetched_at,first_seen_at,url,body_plain,body_markdown,content_hash,read_at) VALUES('old','cursor','old','Old',?1,?1,?1,'https://example.org','old','old','',?1)",[stamp(at)]).unwrap();
        conn.execute("INSERT INTO releases(id,source_id,external_id,title,published_at,fetched_at,first_seen_at,url,body_plain,body_markdown,content_hash,read_at) VALUES('canonical','anthropic-api','https://platform.claude.com/docs/en/release-notes/overview#2026-12-18','Daily',?1,?1,?1,'https://example.org','existing','existing','',?1)",[stamp(at)]).unwrap();
        for (id, read_at) in [("first", Some(stamp(at))), ("second", None)] {
            conn.execute("INSERT INTO releases(id,source_id,external_id,title,published_at,fetched_at,first_seen_at,url,body_plain,body_markdown,content_hash,read_at)
                 VALUES(?1,'anthropic-api','https://platform.claude.com/docs/en/release-notes/overview#'||?1,'Platform — December 18, 2026',?2,?2,?2,'https://example.org',?1,?1,'',?3)",
                 rusqlite::params![id,stamp(at),read_at]).unwrap();
        }
        MIGRATIONS.to_latest(&mut conn).unwrap();
        let db = Database(conn);
        let catalog = db.catalog().unwrap();
        assert!(!catalog.sources.iter().any(|s| s.id == "cursor"));
        assert_eq!(
            db.0.query_row(
                "SELECT count(*) FROM releases WHERE source_id IN ('cursor','grok-build')",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
            0
        );
        let desktop = catalog
            .sources
            .iter()
            .find(|s| s.id == "grok-build")
            .unwrap();
        let bundled = Catalog::bundled()
            .unwrap()
            .sources
            .into_iter()
            .find(|s| s.id == "grok-build")
            .unwrap();
        assert_eq!(desktop.name, bundled.name);
        assert_eq!(desktop.selectors, bundled.selectors);
        assert_eq!(desktop.url, bundled.url);
        assert_eq!(desktop.adapter, bundled.adapter);
        assert!(catalog.sources.iter().any(|s| s.name == "Custom terminal"));
        let rows = db
            .feed(&diffwire_core::FeedFilter {
                source_id: Some("anthropic-api".into()),
                ..Default::default()
            })
            .unwrap()
            .rows;
        assert_eq!(rows.len(), 1);
        assert!(rows[0].external_id.ends_with("#2026-12-18"));
        assert!(!rows[0].published_time_known && rows[0].read_at.is_none());
        let body: String =
            db.0.query_row("SELECT body_plain FROM releases", [], |r| r.get(0))
                .unwrap();
        assert_eq!(body, "existing first second");
        assert_eq!(rows[0].id, "canonical");
        let mut db = db;
        db.set_release_read("canonical", true, at).unwrap();
        let mut day = db.get_release("canonical").unwrap().release;
        db.upsert_releases(&[day.clone()], at).unwrap();
        assert!(db.get_release("canonical").unwrap().read_at.is_some());
        day.body_plain.push_str(" new bullet");
        day.body_markdown.push_str("\n- new bullet");
        db.upsert_releases(&[day], at).unwrap();
        assert!(db.get_release("canonical").unwrap().read_at.is_none());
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
    fn vacuum_preserves_fts_keys_across_deletion_gaps() {
        let mut db =
            Database::in_memory(&Catalog::bundled().unwrap(), Timestamp::UNIX_EPOCH).unwrap();
        let ids = db.catalog().unwrap().sources;
        for (source, title) in ids.iter().zip(["discard", "survivor"]) {
            db.0.execute("INSERT INTO releases(id,source_id,external_id,title,published_at,fetched_at,first_seen_at,url,body_plain,body_markdown,content_hash)
                         VALUES(?1,?2,?1,?1,?3,?3,?3,'https://example.org','','','')",
                         rusqlite::params![title,source.id,stamp(Timestamp::UNIX_EPOCH)]).unwrap();
        }
        db.delete_source(&ids[0].id).unwrap();
        db.0.execute_batch("VACUUM").unwrap();
        let key: i64 =
            db.0.query_row(
                "SELECT release_key FROM releases WHERE id='survivor'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(key, 2);
        let filter = diffwire_core::FeedFilter {
            search: Some("survivor".into()),
            ..Default::default()
        };
        assert_eq!(db.feed(&filter).unwrap().rows[0].id, "survivor");
    }

    #[test]
    fn upgrade_backfill_matches_fresh_ingestion_and_runs_once() {
        let dir = tempfile::tempdir().unwrap();
        let upgraded_path = dir.path().join("upgraded.db");
        let now: Timestamp = "2026-12-19T00:00:00Z".parse().unwrap();
        let stamped = stamp(now);
        let cases: &[(&str, Option<&str>, &str, diffwire_core::ReleaseChannel)] = &[
            (
                "t3-nightly",
                Some("0.1.17-nightly.20261217.6386"),
                "T3 Code Nightly 0.1.17-nightly.20261217.6386 (180b54c5c5e6)",
                diffwire_core::ReleaseChannel::Nightly,
            ),
            (
                "title-nightly",
                None,
                "T3 Code Nightly 0.1.17-nightly.20261218.7000",
                diffwire_core::ReleaseChannel::Nightly,
            ),
            (
                "beta-ver",
                Some("1.2.0-beta.2"),
                "1.2.0-beta.2",
                diffwire_core::ReleaseChannel::Beta,
            ),
            (
                "chatgpt-sites",
                None,
                "ChatGPT Sites public beta",
                diffwire_core::ReleaseChannel::Stable,
            ),
            (
                "chatgpt-skills",
                None,
                "Skills beta for ChatGPT Enterprise and Edu",
                diffwire_core::ReleaseChannel::Stable,
            ),
            (
                "chatgpt-sf",
                None,
                "Updated Salesforce workflows in ChatGPT (beta)",
                diffwire_core::ReleaseChannel::Stable,
            ),
            (
                "chatgpt-removed",
                None,
                "Beta label removed from the Apps Directory and app creation flow",
                diffwire_core::ReleaseChannel::Stable,
            ),
            (
                "codex-gitlab",
                None,
                "GitLab support in Codex cloud (Beta)",
                diffwire_core::ReleaseChannel::Stable,
            ),
            (
                "codex-signin",
                None,
                "Sign in with ChatGPT (beta)",
                diffwire_core::ReleaseChannel::Stable,
            ),
            (
                "stable",
                Some("1.4.313"),
                "1.4.313",
                diffwire_core::ReleaseChannel::Stable,
            ),
        ];

        // Populate a pre-007 database on disk.
        {
            let mut conn = Connection::open(&upgraded_path).unwrap();
            Migrations::from_slice(&STEPS[..6])
                .to_latest(&mut conn)
                .unwrap();
            conn.execute(
                "INSERT INTO sources(id,name,vendor,official,official_web_url,fetch_url,adapter,adapter_config_json)
                 VALUES('s','S','V',1,'https://example.org','https://example.org/feed','rss_atom','{}')",
                [],
            )
            .unwrap();
            for (id, version, title, _) in cases {
                conn.execute(
                    "INSERT INTO releases(id,source_id,external_id,version,title,published_at,fetched_at,first_seen_at,url,body_plain,body_markdown,content_hash)
                     VALUES(?1,'s',?1,?2,?3,?4,?4,?4,'https://example.org','','','')",
                    rusqlite::params![id, version, title, stamped],
                )
                .unwrap();
            }
        }

        // Open through Database::open to run migration 007 + one-time Rust backfill.
        let mut upgraded = Database::open(&upgraded_path, now).unwrap();
        let mut fresh = Database::in_memory(&Catalog::bundled().unwrap(), now).unwrap();
        let source_id = fresh.catalog().unwrap().sources[0].id.clone();
        let batch: Vec<_> = cases
            .iter()
            .map(|(id, version, title, _)| diffwire_core::Release {
                source_id: source_id.clone(),
                external_id: (*id).into(),
                version: version.map(str::to_owned),
                channel: diffwire_core::ReleaseChannel::detect(*version, title, false),
                title: (*title).into(),
                published_at: diffwire_core::WireTimestamp(now),
                published_at_estimated: false,
                published_time_known: true,
                fetched_at: diffwire_core::WireTimestamp(now),
                url: "https://example.org".into(),
                body_markdown: String::new(),
                body_plain: String::new(),
                github_body_at_limit: false,
                content_hash: (*id).into(),
            })
            .collect();
        fresh.upsert_releases(&batch, now).unwrap();

        for (id, _, _, expected) in cases {
            let upgraded_ch: String = upgraded
                .0
                .query_row("SELECT channel FROM releases WHERE id=?1", [id], |r| {
                    r.get(0)
                })
                .unwrap();
            let fresh_ch: String = fresh
                .0
                .query_row(
                    "SELECT channel FROM releases WHERE external_id=?1",
                    [id],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(upgraded_ch, fresh_ch, "upgraded vs fresh mismatch for {id}");
            assert_eq!(upgraded_ch, expected.as_str(), "row {id}");
        }

        // Subsequent opens skip backfill so GitHub prerelease-flagged rows stay intact.
        upgraded
            .upsert_releases(
                &[diffwire_core::Release {
                    source_id: "s".into(),
                    external_id: "gh-flagged".into(),
                    version: Some("1.5.0".into()),
                    channel: diffwire_core::ReleaseChannel::Prerelease,
                    title: "1.5.0".into(),
                    published_at: diffwire_core::WireTimestamp(now),
                    published_at_estimated: false,
                    published_time_known: true,
                    fetched_at: diffwire_core::WireTimestamp(now),
                    url: "https://example.org".into(),
                    body_markdown: String::new(),
                    body_plain: String::new(),
                    github_body_at_limit: false,
                    content_hash: "gh-flagged".into(),
                }],
                now,
            )
            .unwrap();
        drop(upgraded);
        let reopened = Database::open(&upgraded_path, now).unwrap();
        let flagged: String = reopened
            .0
            .query_row(
                "SELECT channel FROM releases WHERE external_id='gh-flagged'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(flagged, "prerelease");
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
