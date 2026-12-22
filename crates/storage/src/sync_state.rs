use crate::{
    Database, Result,
    db::{optional_stamp, read_stamp, stamp},
    releases::start_of,
};
use diffwire_core::{
    MAX_MESSAGE_BYTES, Settings, SourceHealthStatus, SyncState, https_url, shorten,
};
use jiff::Timestamp;
use rusqlite::{OptionalExtension, params};
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpCache {
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub last_fetched: Option<Timestamp>,
}

pub(super) fn save_meta(db: &rusqlite::Connection, key: &str, value: &str) -> Result<()> {
    db.prepare_cached(
        "INSERT INTO app_meta(key,value) VALUES(?,?)
         ON CONFLICT(key) DO UPDATE SET value=excluded.value",
    )?
    .execute([key, value])?;
    Ok(())
}

impl Database {
    pub fn http_caches(&self) -> Result<HashMap<String, HttpCache>> {
        let mut stmt = self
            .0
            .prepare_cached("SELECT url,etag,last_modified,last_fetched FROM http_cache")?;
        let mut rows = stmt.query([])?;
        let mut result = HashMap::new();
        while let Some(row) = rows.next()? {
            result.insert(
                row.get(0)?,
                HttpCache {
                    etag: row.get(1)?,
                    last_modified: row.get(2)?,
                    last_fetched: optional_stamp(row, 3)?,
                },
            );
        }
        Ok(result)
    }

    pub fn save_http_cache(&mut self, url: &str, cache: &HttpCache) -> Result<()> {
        self.0
            .prepare_cached(
                "INSERT INTO http_cache(url,etag,last_modified,last_fetched) VALUES(?,?,?,?)
            ON CONFLICT(url) DO UPDATE SET etag=excluded.etag,
             last_modified=excluded.last_modified,last_fetched=excluded.last_fetched",
            )?
            .execute(params![
                https_url(url)?.as_str(),
                cache.etag,
                cache.last_modified,
                cache.last_fetched.map(stamp)
            ])?;
        Ok(())
    }

    /// When each host that limits requests may be asked again.
    pub fn cooldowns(&self) -> Result<HashMap<String, Timestamp>> {
        let mut stmt = self
            .0
            .prepare_cached("SELECT host,until FROM host_cooldowns")?;
        let mut rows = stmt.query([])?;
        let mut result = HashMap::new();
        while let Some(row) = rows.next()? {
            result.insert(row.get(0)?, read_stamp(row, 1)?);
        }
        Ok(result)
    }

    /// Replace the remembered cooldowns with these.
    pub fn save_cooldowns(&mut self, cooldowns: &HashMap<String, Timestamp>) -> Result<()> {
        let tx = self.0.transaction()?;
        tx.execute("DELETE FROM host_cooldowns", [])?;
        for (host, until) in cooldowns {
            tx.prepare_cached("INSERT INTO host_cooldowns(host,until) VALUES(?,?)")?
                .execute([host, &stamp(*until)])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Both a successful fetch and a 304 use Ok. Failures leave last_success_at and releases untouched.
    pub fn record_check(
        &mut self,
        id: &str,
        at: Timestamp,
        status: SourceHealthStatus,
        error: Option<&str>,
    ) -> Result<()> {
        write_check(&self.0, id, at, status, error)
    }

    pub fn sync_states(&self) -> Result<Vec<SyncState>> {
        let mut stmt = self.0.prepare_cached(&format!(
            "SELECT s.id,last_checked_at,last_success_at,
             coalesce(last_status,'never'),{}
             FROM sources s LEFT JOIN source_sync_state st ON s.id=st.source_id ORDER BY s.id",
            start_of("last_error", MAX_MESSAGE_BYTES)
        ))?;
        let mut rows = stmt.query([])?;
        let mut result = Vec::new();
        while let Some(row) = rows.next()? {
            result.push(SyncState {
                source_id: row.get(0)?,
                last_checked_at: optional_stamp(row, 1)?,
                last_success_at: optional_stamp(row, 2)?,
                last_status: row.get::<_, String>(3)?.parse()?,
                last_error: row
                    .get::<_, Option<String>>(4)?
                    .map(|error| shorten(error, MAX_MESSAGE_BYTES)),
            });
        }
        Ok(result)
    }

    fn timestamp(&self, key: &str) -> Result<Option<Timestamp>> {
        let stored: Option<String> = self
            .0
            .prepare_cached("SELECT value FROM app_meta WHERE key=?")?
            .query_row([key], |row| row.get(0))
            .optional()?;
        Ok(stored.map(|value| value.parse()).transpose()?)
    }

    pub fn settings(&self) -> Result<Settings> {
        let mut settings = Settings::default();
        let mut stmt = self.0.prepare_cached("SELECT key,value FROM app_meta")?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            settings.apply_entry(&row.get::<_, String>(0)?, &row.get::<_, String>(1)?)?;
        }
        Ok(settings)
    }

    pub fn save_settings(&mut self, settings: &Settings) -> Result<()> {
        let tx = self.0.transaction()?;
        for (key, value) in settings.entries() {
            save_meta(&tx, key, value)?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn last_visit(&self) -> Result<Option<Timestamp>> {
        self.timestamp("last_visit_at")
    }

    pub fn set_last_visit(&mut self, at: Timestamp) -> Result<()> {
        save_meta(&self.0, "last_visit_at", &stamp(at))
    }

    pub fn global_last_checked(&self) -> Result<Option<Timestamp>> {
        self.timestamp("global_last_checked_at")
    }

    pub fn set_global_last_checked(&mut self, at: Timestamp) -> Result<()> {
        save_meta(&self.0, "global_last_checked_at", &stamp(at))
    }

    pub fn onboarding_complete(&self) -> Result<bool> {
        let stored: Option<String> = self
            .0
            .prepare_cached("SELECT value FROM app_meta WHERE key='onboarding_complete'")?
            .query_row([], |row| row.get(0))
            .optional()?;
        Ok(stored.as_deref() == Some("true"))
    }
}

#[derive(Default)]
pub struct Ingestion {
    /// The address that was read. Receipts from before this was recorded have none.
    pub endpoint: Option<String>,
    pub fingerprint: String,
    pub blobs: BTreeMap<String, String>,
    /// Items seen but not stored, which join the baseline: hidden builds on a first sync,
    /// and directory files left out as history.
    pub unstored_ids: Vec<String>,
    /// Daily notes that may lack posts the feed no longer lists.
    pub partial_days: HashSet<String>,
    /// The releases were read again only because the parser changed.
    pub reparsed: bool,
}

impl Database {
    /// Combined scopes obey exactly the same visibility rules as the feed.
    pub fn refresh_targets(&self, category: Option<&str>) -> Result<HashSet<String>> {
        Ok(self
            .0
            .prepare_cached(
                "SELECT id FROM combined_sources WHERE ?1 IS NULL OR id IN
                 (SELECT source_id FROM category_memberships WHERE category_id=?1)",
            )?
            .query_map([category], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn ingestions(&self) -> Result<HashMap<String, Ingestion>> {
        let mut stmt = self
            .0
            .prepare_cached("SELECT source_id,fingerprint,blobs_json,endpoint FROM ingestion")?;
        let mut rows = stmt.query([])?;
        let mut map = HashMap::new();
        while let Some(row) = rows.next()? {
            map.insert(
                row.get(0)?,
                Ingestion {
                    fingerprint: row.get(1)?,
                    blobs: serde_json::from_str(&row.get::<_, String>(2)?)?,
                    endpoint: row.get(3)?,
                    ..Default::default()
                },
            );
        }
        Ok(map)
    }

    /// A receipt is only valid if both the releases and check were committed.
    pub fn commit_ingestion(
        &mut self,
        id: &str,
        releases: &[diffwire_core::Release],
        receipt: &Ingestion,
        at: Timestamp,
        warning: Option<&str>,
    ) -> Result<usize> {
        let cutoff = diffwire_core::retention_cutoff(at)?;
        let show_prereleases = self.show_prereleases()?;
        let (retained, expired): (Vec<&diffwire_core::Release>, Vec<_>) =
            releases.iter().partition(|release| {
                release.published_at_estimated || release.published_at.0 >= cutoff
            });
        let tx = self.0.transaction()?;
        // A corrected archive date can move a previously cached estimate outside retention.
        if !expired.is_empty() {
            let ids: Vec<_> = expired.iter().map(|r| &r.external_id).collect();
            tx.execute("DELETE FROM releases WHERE source_id=? AND external_id IN (SELECT value FROM json_each(?))", params![id, serde_json::to_string(&ids)?])?;
        }
        let new_count = crate::releases::ingest_releases(
            &tx,
            id,
            retained.into_iter().cloned().collect(),
            at,
            show_prereleases,
            receipt,
        )?;
        tx.prepare_cached(
            "INSERT INTO ingestion(source_id,fingerprint,blobs_json,endpoint) VALUES(?,?,?,?)
             ON CONFLICT(source_id) DO UPDATE SET fingerprint=excluded.fingerprint,
                blobs_json=excluded.blobs_json,endpoint=excluded.endpoint",
        )?
        .execute(params![
            id,
            receipt.fingerprint,
            serde_json::to_string(&receipt.blobs)?,
            receipt.endpoint
        ])?;
        write_check(&tx, id, at, SourceHealthStatus::Ok, warning)?;
        tx.commit()?;
        Ok(new_count)
    }
}

fn write_check(
    connection: &rusqlite::Connection,
    id: &str,
    at: Timestamp,
    status: SourceHealthStatus,
    error: Option<&str>,
) -> Result<()> {
    let checked = stamp(at);
    let success = status == SourceHealthStatus::Ok;
    connection
        .prepare_cached(include_str!("../queries/upsert_source_sync_state.sql"))?
        .execute(params![
            id,
            checked,
            success.then_some(&checked),
            status.as_str(),
            error.map(|error| shorten(error.to_owned(), MAX_MESSAGE_BYTES))
        ])?;
    Ok(())
}
