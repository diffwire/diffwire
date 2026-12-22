use crate::{
    Database, Ingestion, Result,
    db::{optional_stamp, read_stamp, stamp},
};
use diffwire_core::{
    FIRST_SYNC_RELEASES, FeedBound, FeedCursor, FeedFilter, FeedSnapshot, MAX_ID_BYTES,
    MAX_SOURCE_RELEASES, MAX_TITLE_BYTES, MAX_VERSION_BYTES, Release, ReleaseChannel,
    ReleaseSummary, ShowPrereleases, Source, StoredRelease, UnreadCounts, daily_notes,
    gains_bullet, https_url, shorten,
};
use jiff::Timestamp;
use rusqlite::{OptionalExtension, params, params_from_iter};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    mem::take,
};

const FEED_ORDER: &str = "undated_backfill,published_at DESC,id";
/// Releases with one title and date that are kept of a source.
const MAX_REPEATS: usize = 50;
/// The text kept of one source. A single response has at most half of this.
const MAX_SOURCE_BYTES: usize = 64 * 1024 * 1024;
/// Identities remembered of releases that were not stored, before the ones that the source
/// no longer lists are forgotten.
const MAX_BASELINE_IDS: usize = 50_000;
/// The length of a SHA-256 hash in hexadecimal.
const HASH_LEN: usize = 64;
/// An id with both suffixes that `repeat_id` adds.
const MAX_STORED_ID_BYTES: usize = MAX_ID_BYTES + 2 * (1 + HASH_LEN);

#[derive(Default)]
struct Baseline {
    newest: Option<Timestamp>,
    ids: HashSet<String>,
    /// Undated notes that retention removed while the publisher may still list them.
    pruned: HashSet<String>,
}

impl Baseline {
    /// First-sync receipts list every identity, so out-of-order publishers still
    /// surface new entries. Date-only receipts come from migrations for older caches.
    fn covers(&self, release: &Release) -> bool {
        let lists = |ids: &HashSet<String>| {
            ids.contains(&release.external_id)
                || (!is_repeat(release) && ids.contains(&shared_id(release)))
        };
        if lists(&self.pruned) {
            return true;
        }
        if !self.ids.is_empty() {
            return lists(&self.ids);
        }
        !release.published_at_estimated
            && self
                .newest
                .is_some_and(|date| release.published_at.0 < date)
    }

    /// Forget what the source no longer lists, once that is too much to remember.
    fn trim(&mut self, releases: &[Release], receipt: &Ingestion) -> bool {
        if self.ids.len() + self.pruned.len() <= MAX_BASELINE_IDS {
            return false;
        }
        let listed: HashSet<String> = releases
            .iter()
            .flat_map(identities)
            // A directory's files, by name.
            .chain(receipt.blobs.keys().cloned())
            .chain(receipt.unstored_ids.iter().cloned())
            .collect();
        self.ids.retain(|id| listed.contains(id));
        self.pruned.retain(|id| listed.contains(id));
        true
    }
}

/// The identity of a release whose own id is shared with others, such as feed items
/// that all link to one page. A release keeps it when it stops or starts sharing.
pub fn shared_id(release: &Release) -> String {
    // An estimated date changes on every fetch.
    let day = (!release.published_at_estimated).then_some(release.published_at.0);
    let hash = hex::encode(Sha256::digest(format!("{day:?}:{}", release.title)));
    format!("{}#{hash}", own_id(&release.external_id))
}

/// The identity of a release that also shares its title and date. Only its content tells
/// it apart, because its position changes as the publisher adds and drops entries.
pub fn repeat_id(release: &Release) -> String {
    format!("{}.{}", shared_id(release), release.content_hash)
}

fn is_repeat(release: &Release) -> bool {
    release.external_id == repeat_id(release)
}

fn identities(release: &Release) -> [String; 3] {
    [
        release.external_id.clone(),
        shared_id(release),
        repeat_id(release),
    ]
}

/// The id without a suffix that `shared_id` or `repeat_id` added.
fn own_id(id: &str) -> &str {
    match id.rsplit_once('#') {
        Some((own, suffix))
            if suffix
                .split('.')
                .next()
                .is_some_and(|hash| hash.len() == HASH_LEN && hex::decode(hash).is_ok()) =>
        {
            own
        }
        _ => id,
    }
}

/// An id that several releases shared belongs to none of them, so a release that is now
/// alone with it keeps its own identity instead of taking over another's.
fn keep_shared_ids(
    tx: &rusqlite::Transaction<'_>,
    source_id: &str,
    releases: &mut [Release],
) -> Result<()> {
    let mut shared = HashSet::new();
    let mut stored = tx.prepare_cached(
        "SELECT external_id FROM releases WHERE source_id=? AND external_id LIKE '%#%'",
    )?;
    let mut rows = stored.query([source_id])?;
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        let own = own_id(&id);
        if own.len() == id.len() {
            continue;
        }
        shared.insert(own.to_owned());
        if let Some((title_and_date, _content)) = id[own.len()..].split_once('.') {
            shared.insert(format!("{own}{title_and_date}"));
        }
    }
    for release in releases {
        for distinct_id in [shared_id, repeat_id] {
            if shared.contains(&release.external_id) {
                release.external_id = distinct_id(release);
            }
        }
    }
    Ok(())
}

/// A new parser can find releases, or give them ids, that the old one did not. Add the
/// ones the publisher already had to the baseline, so they do not arrive as news.
fn baseline_after_reparse(
    tx: &rusqlite::Transaction<'_>,
    source_id: &str,
    releases: &[Release],
    baseline: Option<Baseline>,
) -> Result<Baseline> {
    let stored: HashSet<String> = tx
        .prepare_cached("SELECT external_id FROM releases WHERE source_id=?")?
        .query_map([source_id], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let newest_stored: Option<String> = tx.query_row(
        "SELECT MAX(published_at) FROM releases WHERE source_id=? AND NOT published_at_estimated",
        [source_id],
        |row| row.get(0),
    )?;
    let mut baseline = baseline.unwrap_or_default();
    let newest = newest_stored
        .map(|date| date.parse::<Timestamp>())
        .transpose()?
        .max(baseline.newest);
    // Publishers list the newest first. Dates alone can mislead: a day's note may be
    // older than the time its predecessor was published.
    let first_known = releases.iter().position(|release| {
        stored.contains(&release.external_id)
            || stored.contains(own_id(&release.external_id))
            || baseline.covers(release)
    });
    let history = releases.iter().enumerate().filter(|(index, release)| {
        first_known.is_none_or(|known| *index >= known)
            && (release.published_at_estimated
                || newest.is_none_or(|newest| release.published_at.0 <= newest))
    });
    let ids: Vec<_> = history
        .flat_map(|(_, release)| identities(release))
        .collect();
    baseline.ids.extend(ids);
    Ok(baseline)
}

fn save_baseline(
    tx: &rusqlite::Transaction<'_>,
    source_id: &str,
    baseline: &Baseline,
) -> Result<()> {
    tx.execute(
        "INSERT INTO sync_baseline(source_id,newest_published_at,external_ids_json,pruned_ids_json)
                VALUES(?,?,?,?)
         ON CONFLICT(source_id) DO UPDATE SET external_ids_json=excluded.external_ids_json,
                pruned_ids_json=excluded.pruned_ids_json",
        params![
            source_id,
            baseline.newest.map(stamp),
            serde_json::to_string(&baseline.ids)?,
            serde_json::to_string(&baseline.pruned)?
        ],
    )?;
    Ok(())
}

/// Leave out the last of too many releases with one title and date.
fn limit_repeats(releases: &mut Vec<Release>) {
    let mut counts: HashMap<(String, Timestamp), usize> = HashMap::new();
    releases.retain(|release| {
        if release.published_at_estimated {
            return true;
        }
        let key = (release.title.clone(), release.published_at.0);
        let count = counts.entry(key).or_default();
        *count += 1;
        *count <= MAX_REPEATS
    });
}

/// Keep a source from growing without end when it lists other releases on every refresh.
fn trim_source(tx: &rusqlite::Transaction<'_>, source_id: &str) -> Result<()> {
    let removed = tx.execute(
        include_str!("../queries/trim_source.sql"),
        params![
            source_id,
            MAX_REPEATS as i64,
            MAX_SOURCE_RELEASES as i64,
            MAX_SOURCE_BYTES as i64
        ],
    )?;
    if removed > 0 {
        tracing::info!(
            removed,
            source_id,
            "Removed releases over the source's limit"
        );
    }
    Ok(())
}

const FIRST_SYNC_SQL: &str = "SELECT NOT EXISTS(SELECT 1 FROM ingestion WHERE source_id=?1)
            AND NOT EXISTS(SELECT 1 FROM releases WHERE source_id=?1)";

/// Receipts survive retention, and pre-receipt caches keep their original read state.
pub(crate) fn ingest_releases(
    tx: &rusqlite::Transaction<'_>,
    source_id: &str,
    mut releases: Vec<Release>,
    at: Timestamp,
    show_prereleases: bool,
    receipt: &Ingestion,
) -> Result<usize> {
    let initial: bool = tx.query_row(FIRST_SYNC_SQL, [source_id], |row| row.get(0))?;
    if initial {
        // Keep identities even for hidden builds and estimates that change on every fetch.
        let newest = releases
            .iter()
            .filter(|r| !r.published_at_estimated)
            .map(|r| r.published_at.0)
            .max();
        let ids: Vec<_> = releases
            .iter()
            .flat_map(identities)
            .chain(receipt.unstored_ids.iter().cloned())
            .collect();
        tx.execute(
            "INSERT INTO sync_baseline(source_id,newest_published_at,external_ids_json)
                    VALUES(?,?,?)
             ON CONFLICT(source_id) DO UPDATE SET newest_published_at=excluded.newest_published_at,
                    external_ids_json=excluded.external_ids_json",
            params![source_id, newest.map(stamp), serde_json::to_string(&ids)?],
        )?;
        limit_repeats(&mut releases);
        // Match FEED_ORDER, including undated backfill and deterministic ties.
        releases.sort_by_cached_key(|r| {
            (
                r.published_at_estimated,
                std::cmp::Reverse(r.published_at.0),
                release_id(r),
            )
        });
        let mut seen = HashSet::new();
        releases.retain(|r| seen.insert(r.external_id.clone()));
        let mut visible = 0;
        releases.retain(|r| {
            if !show_prereleases && r.channel.is_prerelease() {
                return true;
            }
            visible += 1;
            visible <= FIRST_SYNC_RELEASES
        });
        write_releases(tx, &releases, at, None, &receipt.partial_days)?;
        trim_source(tx, source_id)?;
        tx.execute(
            "UPDATE releases SET read_at=? WHERE source_id=?",
            params![stamp(at), source_id],
        )?;
        return Ok(0);
    }
    keep_shared_ids(tx, source_id, &mut releases)?;
    let mut baseline = tx
        .query_row(
            "SELECT newest_published_at,external_ids_json,pruned_ids_json FROM sync_baseline WHERE source_id=?",
            [source_id],
            |row| {
                Ok((
                    row.get::<_, Option<String>>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            },
        )
        .optional()?
        .map(|(date, ids, pruned)| -> Result<_> {
            Ok(Baseline {
                newest: date.map(|s| s.parse()).transpose()?,
                ids: serde_json::from_str(&ids)?,
                pruned: serde_json::from_str(&pruned)?,
            })
        })
        .transpose()?;
    let mut changed = receipt.reparsed;
    if receipt.reparsed {
        baseline = Some(baseline_after_reparse(tx, source_id, &releases, baseline)?);
    }
    // Files left out as history join it too, so a later edit is not news.
    if !receipt.unstored_ids.is_empty() {
        let baseline = baseline.get_or_insert_default();
        baseline.ids.extend(receipt.unstored_ids.iter().cloned());
        changed = true;
    }
    if let Some(baseline) = &mut baseline {
        changed |= baseline.trim(&releases, receipt);
        if changed {
            save_baseline(tx, source_id, baseline)?;
        }
    }
    limit_repeats(&mut releases);
    let inserted = write_releases(tx, &releases, at, baseline.as_ref(), &receipt.partial_days)?;
    trim_source(tx, source_id)?;
    Ok(inserted
        .into_iter()
        .filter(|channel| show_prereleases || !channel.is_prerelease())
        .count())
}

// Only fixed SQL fragments are composed. Separate statement shapes let SQLite
// use partial unread indexes and avoid a recursive traversal for global feeds.
fn predicate(filter: &FeedFilter, show_prereleases: bool) -> (String, Vec<String>) {
    let mut clauses = Vec::new();
    let mut values = Vec::new();
    if let Some(id) = &filter.source_id {
        // Explicit selection can still show an unfollowed source's cached history.
        clauses.push("source_id = ?");
        values.push(id.clone());
    } else {
        clauses.push("source_id IN (SELECT id FROM combined_sources)");
    }
    if !show_prereleases {
        clauses.push("channel = 'stable'");
    }
    if filter.unread_only {
        clauses.push("read_at IS NULL");
    }
    if let Some(id) = &filter.category_id {
        clauses
            .push("source_id IN (SELECT source_id FROM category_memberships WHERE category_id=?)");
        values.push(id.clone());
    }
    if let Some(fts) = filter
        .search
        .as_deref()
        .and_then(diffwire_core::search::fts5_query)
    {
        clauses.push("release_key IN (SELECT rowid FROM releases_fts WHERE releases_fts MATCH ?)");
        values.push(fts);
    }
    (clauses.join(" AND "), values)
}

fn ceiling(bound: &FeedBound) -> Result<i64> {
    bound.ceiling.parse().map_err(|_| {
        diffwire_core::AppError::InvalidValue {
            field: "ceiling",
            value: bound.ceiling.clone(),
        }
        .into()
    })
}

fn bounded_unread_predicate(
    bound: &FeedBound,
    show_prereleases: bool,
) -> Result<Option<(String, Vec<String>)>> {
    if ceiling(bound)? <= 0 {
        return Ok(None);
    }
    let (mut where_clause, mut values) = predicate(&bound.filter, show_prereleases);
    if !bound.filter.unread_only {
        where_clause.push_str(" AND read_at IS NULL");
    }
    where_clause.push_str(" AND release_key <= CAST(? AS INTEGER)");
    values.push(bound.ceiling.clone());
    Ok(Some((where_clause, values)))
}

/// A row keeps its id when its release is renamed, so another release can own the usual one.
fn unused_release_id(tx: &rusqlite::Transaction<'_>, release: &Release) -> Result<String> {
    let mut taken = tx.prepare_cached("SELECT 1 FROM releases WHERE id=?")?;
    let mut id = release_id(release);
    while taken.exists([&id])? {
        id = hex::encode(Sha256::digest(&id));
    }
    Ok(id)
}

fn release_id(release: &Release) -> String {
    // A length prefix disambiguates pairs even when IDs contain separators.
    let hash = Sha256::new()
        .chain_update((release.source_id.len() as u64).to_be_bytes())
        .chain_update(&release.source_id)
        .chain_update(&release.external_id)
        .finalize();
    hex::encode(hash)
}

impl Database {
    pub fn upsert_releases(&mut self, releases: &[Release], at: Timestamp) -> Result<()> {
        let tx = self.0.transaction()?;
        write_releases(&tx, releases, at, None, &HashSet::new())?;
        tx.commit()?;
        Ok(())
    }
}

fn write_releases(
    tx: &rusqlite::Transaction<'_>,
    releases: &[Release],
    at: Timestamp,
    baseline: Option<&Baseline>,
    partial_days: &HashSet<String>,
) -> Result<Vec<ReleaseChannel>> {
    let first_seen_at = stamp(at);
    let mut inserted = Vec::new();
    // Decide once, before inserting any row, even for mixed-source batches.
    let estimated: HashSet<_> = releases
        .iter()
        .filter(|release| release.published_at_estimated)
        .map(|release| &release.source_id)
        .collect();
    let initial: HashSet<String> = if estimated.is_empty() {
        Default::default()
    } else {
        tx.prepare_cached(
            "SELECT value FROM json_each(?) AS incoming
              WHERE NOT EXISTS (SELECT 1 FROM releases WHERE source_id=incoming.value)",
        )?
        .query_map([serde_json::to_string(&estimated)?], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?
    };
    {
        let mut find_external = tx.prepare_cached(
            "SELECT release_key, read_at IS NOT NULL FROM releases WHERE source_id = ?1 AND external_id = ?2",
        )?;
        let mut find_migrated = tx.prepare_cached(
            "SELECT release_key, read_at IS NOT NULL, external_id FROM releases
              WHERE source_id = ?1
                AND title = ?2
                AND published_at = ?3
                AND content_hash = ?4
                AND published_at_estimated = 0
              ORDER BY release_key ASC",
        )?;
        // A feed's day keeps its page while its text grows.
        let mut find_day = tx.prepare_cached(
            "SELECT release_key, read_at IS NOT NULL, external_id FROM releases
              WHERE source_id = ?1
                AND title = ?2
                AND published_at = ?3
                AND url = ?4
                AND published_at_estimated = 0
              ORDER BY release_key ASC",
        )?;
        let grouped_feeds: HashSet<String> = tx
            .prepare_cached(
                "SELECT id FROM sources WHERE adapter='rss_atom'
                    AND json_extract(adapter_config_json,'$.product_filter.group_daily')",
            )?
            .query_map([], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let mut find_shared = tx.prepare_cached(
            "SELECT release_key, read_at IS NOT NULL, external_id FROM releases
              WHERE source_id = ?1
                AND (external_id = ?2 OR (external_id = ?3 AND title = ?4
                    AND (published_at = ?5 OR published_at_estimated)))
                AND (NOT ?6 OR content_hash = ?7)
              ORDER BY release_key ASC",
        )?;
        let mut update_identity =
            tx.prepare_cached("UPDATE releases SET external_id = ?1 WHERE release_key = ?2")?;
        let mut daily_note = tx.prepare_cached(
            "SELECT s.adapter, r.title, r.body_markdown FROM releases r JOIN sources s ON s.id=r.source_id
              WHERE r.release_key = ?
                AND json_extract(s.adapter_config_json,'$.product_filter.group_daily')",
        )?;
        let mut upsert = tx.prepare_cached(include_str!("../queries/upsert_releases.sql"))?;
        // A release that is still listed under its own id cannot be an older form of another.
        let listed: HashSet<_> = releases
            .iter()
            .map(|release| (release.source_id.as_str(), release.external_id.as_str()))
            .collect();
        for release in releases {
            https_url(&release.url)?;
            let published_at = stamp(release.published_at.0);
            let fetched_at = stamp(release.fetched_at.0);
            let same_id = find_external
                .query_row(params![release.source_id, release.external_id], |row| {
                    Ok((row.get::<_, i64>(0)?, row.get::<_, bool>(1)?))
                })
                .optional()?;
            let unlisted = |mut rows: rusqlite::Rows<'_>| -> Result<Option<(i64, bool)>> {
                while let Some(row) = rows.next()? {
                    let id: String = row.get(2)?;
                    if !listed.contains(&(release.source_id.as_str(), id.as_str())) {
                        return Ok(Some((row.get(0)?, row.get(1)?)));
                    }
                }
                Ok(None)
            };
            let mut existing = same_id;
            if existing.is_none() && !release.published_at_estimated {
                existing = unlisted(find_migrated.query(params![
                    release.source_id,
                    release.title,
                    published_at,
                    release.content_hash
                ])?)?;
                if existing.is_none() && grouped_feeds.contains(&release.source_id) {
                    existing = unlisted(find_day.query(params![
                        release.source_id,
                        release.title,
                        published_at,
                        release.url
                    ])?)?;
                }
            }
            if existing.is_none() {
                existing = unlisted(find_shared.query(params![
                    release.source_id,
                    shared_id(release),
                    own_id(&release.external_id),
                    release.title,
                    published_at,
                    is_repeat(release),
                    release.content_hash
                ])?)?;
            }
            if same_id.is_none()
                && let Some((key, _)) = existing
            {
                update_identity.execute(params![release.external_id, key])?;
            }
            if existing.is_none() && baseline.is_some_and(|b| b.covers(release)) {
                continue;
            }
            // Only a note that was read can become unread again.
            let earlier = match existing {
                Some((key, true)) => daily_note
                    .query_row([key], |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, String>(2)?,
                        ))
                    })
                    .optional()?,
                _ => None,
            };
            let gained = match earlier {
                Some((adapter, title, body)) => gains_bullet(
                    adapter.parse()?,
                    (&title, &body),
                    (&release.title, &release.body_markdown),
                ),
                None => false,
            };
            let unread = upsert
                .query_row(
                    params![
                        // Only a new row takes this; an updated one keeps its id.
                        unused_release_id(tx, release)?,
                        release.source_id,
                        release.external_id,
                        release.version,
                        release.channel.as_str(),
                        release.title,
                        published_at,
                        fetched_at,
                        release.url,
                        release.body_markdown,
                        release.body_plain,
                        release.content_hash,
                        first_seen_at,
                        release.published_at_estimated,
                        release.published_at_estimated && initial.contains(&release.source_id),
                        release.published_time_known,
                        release.github_body_at_limit,
                        partial_days.contains(&release.external_id),
                        gained
                    ],
                    |row| row.get(0),
                )
                .optional()?
                // Nothing changed.
                .unwrap_or(false);
            if unread && existing.is_none_or(|(_, was_read)| was_read) {
                inserted.push(release.channel);
            }
        }
    }
    tracing::debug!(
        batch_size = releases.len(),
        inserted = inserted.len(),
        "Stored releases"
    );
    Ok(inserted)
}

/// A page without dates lists its entries for good, so remember the ones about to expire.
/// Otherwise the next refresh would bring them back as new.
fn remember_undated(tx: &rusqlite::Transaction<'_>, cutoff: &str) -> Result<()> {
    let mut expired = HashMap::<String, HashSet<String>>::new();
    let mut select = tx.prepare(&format!(
        "SELECT {STORED_RELEASE_COLUMNS} FROM releases
          WHERE published_at_estimated AND first_seen_at < ?"
    ))?;
    let mut rows = select.query([cutoff])?;
    while let Some(row) = rows.next()? {
        let release = stored_release(row)?.release;
        let ids = identities(&release);
        expired.entry(release.source_id).or_default().extend(ids);
    }
    for (source_id, ids) in expired {
        tx.execute(
            "INSERT INTO sync_baseline(source_id,external_ids_json,pruned_ids_json)
                    VALUES(?1,'[]',?2)
             ON CONFLICT(source_id) DO UPDATE SET pruned_ids_json=(
                    SELECT json_group_array(value) FROM (
                        SELECT value FROM json_each(sync_baseline.pruned_ids_json)
                        UNION SELECT value FROM json_each(excluded.pruned_ids_json)))",
            params![source_id, serde_json::to_string(&ids)?],
        )?;
    }
    Ok(())
}

/// Enough of a column for `shorten` to cut it, or to see that it fits. Text stored before there
/// were limits can be megabytes long.
pub(crate) fn start_of(column: &str, limit: usize) -> String {
    format!("substr({column},1,{})", limit + 1)
}

/// Both the source and the address the text was fetched from have to be Official.
const OFFICIAL_RELEASE: &str =
    "(official AND (SELECT official FROM sources WHERE id=releases.source_id))";

const STORED_RELEASE_COLUMNS: &str = "id,source_id,external_id,version,channel,title,published_at,
     fetched_at,url,body_markdown,body_plain,content_hash,read_at,first_seen_at,
     published_at_estimated,published_time_known,github_body_at_limit";

fn stored_release(row: &rusqlite::Row<'_>) -> Result<StoredRelease> {
    Ok(StoredRelease {
        first_seen_at: read_stamp(row, 13)?,
        id: row.get(0)?,
        release: Release {
            source_id: row.get(1)?,
            external_id: row.get(2)?,
            version: row.get(3)?,
            channel: row.get::<_, String>(4)?.parse()?,
            title: row.get(5)?,
            published_at: read_stamp(row, 6)?,
            published_at_estimated: row.get(14)?,
            published_time_known: row.get(15)?,
            fetched_at: read_stamp(row, 7)?,
            url: row.get(8)?,
            body_markdown: row.get(9)?,
            body_plain: row.get(10)?,
            content_hash: row.get(11)?,
            github_body_at_limit: row.get(16)?,
        },
        read_at: optional_stamp(row, 12)?,
    })
}

/// Combine a source's stored posts into daily notes. A day stays unread if any post was.
pub(crate) fn merge_days(tx: &rusqlite::Transaction<'_>, source: &Source) -> Result<()> {
    let mut select = tx.prepare(&format!(
        "SELECT {STORED_RELEASE_COLUMNS} FROM releases
          WHERE source_id=? AND NOT published_at_estimated ORDER BY release_key"
    ))?;
    let mut rows = select.query([&source.id])?;
    let mut posts = Vec::new();
    while let Some(row) = rows.next()? {
        posts.push(stored_release(row)?);
    }
    let day = |release: &Release| release.published_at.0.strftime("%Y-%m-%d").to_string();
    let notes = daily_notes(
        posts.iter().map(|post| post.release.clone()).collect(),
        &source.official_web_url,
    );
    for note in notes {
        let mut merged = posts
            .iter()
            .filter(|post| day(&post.release) == note.external_id);
        let Some(keeper) = merged.next() else {
            continue;
        };
        let mut read_at = keeper.read_at;
        for post in merged {
            read_at = read_at
                .zip(post.read_at)
                .map(|(a, b)| if b.0 > a.0 { b } else { a });
            tx.execute("DELETE FROM releases WHERE id=?", [&post.id])?;
        }
        tx.execute(
            "UPDATE releases SET external_id=?2,version=?3,channel=?4,title=?5,url=?6,
                    body_markdown=?7,body_plain=?8,content_hash=?9,read_at=?10
              WHERE id=?1",
            params![
                keeper.id,
                note.external_id,
                note.version,
                note.channel.as_str(),
                note.title,
                note.url,
                note.body_markdown,
                note.body_plain,
                note.content_hash,
                read_at.map(|at| stamp(at.0))
            ],
        )?;
    }
    Ok(())
}

impl Database {
    pub const PAGE_SIZE: u16 = 40;

    /// True until a source has an ingestion receipt or any stored release.
    pub fn is_first_sync(&self, source_id: &str) -> Result<bool> {
        Ok(self
            .0
            .prepare_cached(FIRST_SYNC_SQL)?
            .query_row([source_id], |row| row.get(0))?)
    }

    pub(crate) fn show_prereleases(&self) -> Result<bool> {
        Ok(self.settings()?.show_prereleases == ShowPrereleases::On)
    }

    /// One-time backfill for rows stored before `releases.channel` existed,
    /// using the single Rust `ReleaseChannel::detect` implementation.
    pub(crate) fn backfill_channels(&mut self) -> Result<()> {
        const FLAG: &str = "channels_backfilled_v1";
        let already: Option<String> = self
            .0
            .prepare_cached("SELECT value FROM app_meta WHERE key = ?1")?
            .query_row([FLAG], |row| row.get(0))
            .optional()?;
        if already.is_some() {
            return Ok(());
        }
        let tx = self.0.transaction()?;
        let rows: Vec<(i64, Option<String>, String, String)> = {
            let mut stmt =
                tx.prepare_cached("SELECT release_key, version, title, channel FROM releases")?;
            let mapped = stmt.query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })?;
            mapped.collect::<rusqlite::Result<_>>()?
        };
        {
            let mut update =
                tx.prepare_cached("UPDATE releases SET channel = ?1 WHERE release_key = ?2")?;
            for (release_key, version, title, current) in rows {
                let detected = ReleaseChannel::detect(version.as_deref(), &title, false);
                if detected.as_str() != current {
                    update.execute(params![detected.as_str(), release_key])?;
                }
            }
        }
        tx.prepare_cached(
            "INSERT INTO app_meta(key, value) VALUES (?1, '1')
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        )?
        .execute([FLAG])?;
        tx.commit()?;
        Ok(())
    }

    pub fn prune_expired(&mut self, at: Timestamp) -> Result<usize> {
        let cutoff = stamp(diffwire_core::retention_cutoff(at)?);
        let tx = self.0.transaction()?;
        remember_undated(&tx, &cutoff)?;
        let removed = tx
            .prepare_cached(
                "DELETE FROM releases
                  WHERE (published_at_estimated = 0 AND published_at < ?1)
                     OR (published_at_estimated != 0 AND first_seen_at < ?1)",
            )?
            .execute([&cutoff])?;
        tx.commit()?;
        if removed > 0 {
            tracing::info!(removed, %cutoff, "Pruned expired releases");
        }
        Ok(removed)
    }

    pub fn feed(&self, filter: &FeedFilter) -> Result<FeedSnapshot> {
        self.feed_page(filter, None, Self::PAGE_SIZE)
    }

    pub fn feed_page(
        &self,
        filter: &FeedFilter,
        cursor: Option<&FeedCursor>,
        limit: u16,
    ) -> Result<FeedSnapshot> {
        let show_prereleases = self.show_prereleases()?;
        // Freeze the insertion horizon even for arrivals with an old publication date.
        // Represent SQLite keys as decimal strings so JS never rounds a 64-bit key.
        let ceiling = match cursor {
            Some(cursor) => cursor.ceiling.clone(),
            None => self.0.query_row(
                "SELECT CAST(coalesce(max(release_key),0) AS TEXT) FROM releases",
                [],
                |row| row.get(0),
            )?,
        };
        let (mut predicate, mut values) = predicate(filter, show_prereleases);
        predicate.push_str(" AND release_key <= CAST(? AS INTEGER)");
        values.push(ceiling.clone());
        let (total, unread): (u32, u32) = self
            .0
            .prepare_cached(&format!(
                "SELECT COUNT(*), COALESCE(SUM(CASE WHEN read_at IS NULL THEN 1 ELSE 0 END), 0)
                 FROM releases WHERE {predicate}"
            ))?
            .query_row(params_from_iter(values.iter()), |row| {
                Ok((row.get(0)?, row.get(1)?))
            })?;
        if let Some(cursor) = cursor {
            predicate.push_str(
                " AND (undated_backfill > ? OR (undated_backfill = ? AND
                (published_at < ? OR (published_at = ? AND id > ?))))",
            );
            let backfill = u8::from(cursor.backfill).to_string();
            let date = stamp(cursor.published_at.0);
            values.extend([
                backfill.clone(),
                backfill,
                date.clone(),
                date,
                cursor.id.clone(),
            ]);
        }
        let limit = usize::from(limit.clamp(1, 100));
        values.push((limit + 1).to_string());
        let mut stmt = self.0.prepare_cached(&format!(
            "SELECT id,source_id,{external_id},{version},channel,{title},published_at,published_at_estimated,
             first_seen_at,fetched_at,read_at,substr(body_plain,1,200),undated_backfill,
             (SELECT name FROM sources WHERE id = releases.source_id),published_time_known,
             {OFFICIAL_RELEASE}
             FROM releases WHERE {predicate} ORDER BY {FEED_ORDER} LIMIT ?",
            external_id = start_of("external_id", MAX_STORED_ID_BYTES),
            version = start_of("version", MAX_VERSION_BYTES),
            title = start_of("title", MAX_TITLE_BYTES),
        ))?;
        let mut rows = stmt.query(params_from_iter(values))?;
        let mut result = FeedSnapshot {
            rows: Vec::new(),
            next: None,
            bound: FeedBound {
                filter: filter.clone(),
                ceiling: ceiling.clone(),
            },
            total,
            unread,
        };
        let mut backfill = false;
        while let Some(row) = rows.next()? {
            if result.rows.len() == limit {
                result.next = result.rows.last().map(|last| FeedCursor {
                    ceiling,
                    backfill,
                    published_at: last.published_at,
                    id: last.id.clone(),
                });
                break;
            }
            backfill = row.get(12)?;
            let version = row
                .get::<_, Option<String>>(3)?
                .map(|version| shorten(version, MAX_VERSION_BYTES));
            let title = shorten(row.get(5)?, MAX_TITLE_BYTES);
            let source_name: Option<String> = row.get(13)?;
            let display_title =
                diffwire_core::tidy_title(&title, source_name.as_deref(), version.as_deref());
            result.rows.push(ReleaseSummary {
                id: row.get(0)?,
                source_id: row.get(1)?,
                external_id: shorten(row.get(2)?, MAX_STORED_ID_BYTES),
                version,
                channel: row.get::<_, String>(4)?.parse()?,
                title,
                display_title,
                published_at: read_stamp(row, 6)?,
                published_at_estimated: row.get(7)?,
                published_time_known: row.get(14)?,
                official: row.get(15)?,
                first_seen_at: read_stamp(row, 8)?,
                fetched_at: read_stamp(row, 9)?,
                read_at: optional_stamp(row, 10)?,
                excerpt: row.get(11)?,
            });
        }
        Ok(result)
    }

    pub fn get_release(&self, id: &str) -> Result<StoredRelease> {
        let mut stmt = self.0.prepare_cached(&format!(
            "SELECT {STORED_RELEASE_COLUMNS} FROM releases WHERE id=?"
        ))?;
        let mut rows = stmt.query([id])?;
        let row = rows.next()?.ok_or(rusqlite::Error::QueryReturnedNoRows)?;
        let mut stored = stored_release(row)?;
        let release = &mut stored.release;
        release.external_id = shorten(take(&mut release.external_id), MAX_STORED_ID_BYTES);
        release.title = shorten(take(&mut release.title), MAX_TITLE_BYTES);
        release.version = release
            .version
            .take()
            .map(|version| shorten(version, MAX_VERSION_BYTES));
        Ok(stored)
    }

    pub fn is_official_release(&self, id: &str) -> Result<bool> {
        Ok(self
            .0
            .prepare_cached(&format!(
                "SELECT {OFFICIAL_RELEASE} FROM releases WHERE id=?"
            ))?
            .query_row([id], |row| row.get(0))?)
    }

    pub fn source_name(&self, source_id: &str) -> Result<Option<String>> {
        Ok(self
            .0
            .prepare_cached("SELECT name FROM sources WHERE id = ?")?
            .query_row([source_id], |row| row.get(0))
            .optional()?)
    }

    pub fn set_release_read(&mut self, id: &str, read: bool, at: Timestamp) -> Result<bool> {
        let changed = self
            .0
            .prepare_cached(
                "UPDATE releases SET read_at=?1 WHERE id=?2 AND (read_at IS NULL) <> (?1 IS NULL)",
            )?
            .execute(params![read.then(|| stamp(at)), id])?;
        Ok(changed != 0)
    }

    /// Releases in the view that arrived after it was opened. They can sort anywhere.
    pub fn count_newer(&self, bound: &FeedBound) -> Result<u32> {
        ceiling(bound)?;
        let (predicate, mut values) = predicate(&bound.filter, self.show_prereleases()?);
        values.push(bound.ceiling.clone());
        let sql = format!(
            "SELECT COUNT(*) FROM releases WHERE {predicate} AND release_key > CAST(? AS INTEGER)"
        );
        Ok(self
            .0
            .prepare_cached(&sql)?
            .query_row(params_from_iter(values), |row| row.get(0))?)
    }

    pub fn count_unread(&self, bound: &FeedBound) -> Result<u32> {
        let show_prereleases = self.show_prereleases()?;
        let Some((where_clause, values)) = bounded_unread_predicate(bound, show_prereleases)?
        else {
            return Ok(0);
        };
        let sql = format!("SELECT COUNT(*) FROM releases WHERE {where_clause}");
        Ok(self
            .0
            .prepare_cached(&sql)?
            .query_row(params_from_iter(values), |row| row.get(0))?)
    }

    pub fn mark_all_read(&mut self, bound: &FeedBound, at: Timestamp) -> Result<usize> {
        let show_prereleases = self.show_prereleases()?;
        let Some((where_clause, values)) = bounded_unread_predicate(bound, show_prereleases)?
        else {
            return Ok(0);
        };
        let sql = format!("UPDATE releases SET read_at=? WHERE {where_clause}");
        let args = std::iter::once(stamp(at)).chain(values);
        Ok(self
            .0
            .prepare_cached(&sql)?
            .execute(params_from_iter(args))?)
    }

    pub fn unread_counts(&self) -> Result<UnreadCounts> {
        let show_prereleases = self.show_prereleases()?;
        let mut stmt = self
            .0
            .prepare_cached(include_str!("../queries/unread_counts.sql"))?;
        let mut rows = stmt.query([show_prereleases])?;
        let mut counts = UnreadCounts::default();
        while let Some(row) = rows.next()? {
            let count = row.get::<_, u32>(2)?;
            match row.get::<_, String>(0)?.as_str() {
                "source" => {
                    counts.by_source.insert(row.get(1)?, count);
                }
                "category" => {
                    counts.by_category.insert(row.get(1)?, count);
                }
                _ => counts.total_unread = count,
            }
        }
        Ok(counts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(id: &str, second: i64) -> Release {
        Release {
            source_id: "a".into(),
            external_id: id.into(),
            version: None,
            channel: ReleaseChannel::Stable,
            title: id.into(),
            published_at: diffwire_core::WireTimestamp(Timestamp::from_second(second).unwrap()),
            published_at_estimated: false,
            published_time_known: true,
            fetched_at: diffwire_core::WireTimestamp(Timestamp::from_second(0).unwrap()),
            url: "https://example.org/".into(),
            body_markdown: String::new(),
            body_plain: String::new(),
            github_body_at_limit: false,
            content_hash: String::new(),
        }
    }

    fn database() -> Database {
        let mut catalog = diffwire_core::Catalog::bundled().unwrap();
        catalog.sources.truncate(1);
        catalog.sources[0].id = "a".into();
        catalog.sources[0].categories.clear();
        catalog.sources[0].starter = false;
        Database::in_memory(&catalog, Timestamp::from_second(0).unwrap()).unwrap()
    }

    /// The titles, or ids, of what is stored.
    fn stored(db: &Database, column: &str) -> HashSet<String> {
        db.0.prepare(&format!("SELECT {column} FROM releases"))
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    fn commit(db: &mut Database, rows: &[Release], second: i64) -> usize {
        let mut rows = rows.to_vec();
        for row in &mut rows {
            row.fetched_at.0 = Timestamp::from_second(second).unwrap();
        }
        let at = Timestamp::from_second(second).unwrap();
        db.commit_ingestion("a", &rows, &Ingestion::default(), at, None)
            .unwrap()
    }

    /// Counts what SQLite does, so that a slow computer cannot fail it.
    #[test]
    fn looking_up_an_item_does_not_read_everything_stored_like_it() {
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };
        const ITEMS: usize = 1_000;
        for undated in [false, true] {
            let mut db = database();
            let steps = Arc::new(AtomicUsize::new(0));
            let counter = steps.clone();
            db.0.progress_handler(
                100,
                Some(move || {
                    counter.fetch_add(1, Ordering::Relaxed);
                    false
                }),
            )
            .unwrap();
            let work: Vec<_> = (0..4)
                .map(|round| {
                    let items: Vec<_> = (0..ITEMS)
                        .map(|item| {
                            let mut release = release("page", 100);
                            release.published_at_estimated = undated;
                            release.content_hash = format!("{round}-{item}");
                            release.external_id = repeat_id(&release);
                            release
                        })
                        .collect();
                    steps.store(0, Ordering::Relaxed);
                    // Without the limits on what is kept, which would hide a slow lookup.
                    db.upsert_releases(&items, Timestamp::UNIX_EPOCH).unwrap();
                    steps.load(Ordering::Relaxed)
                })
                .collect();
            assert_eq!(stored(&db, "id").len(), 4 * ITEMS);
            assert!(work[3] < 2 * work[0], "undated {undated}: {work:?}");
        }
    }

    #[test]
    fn a_source_keeps_only_the_latest_releases_with_one_title_and_date() {
        let mut db = database();
        commit(&mut db, &[release("first", 1)], 1);
        let batch = |round: usize| -> Vec<_> {
            (0..2 * MAX_REPEATS)
                .map(|item| Release {
                    title: "Same".into(),
                    content_hash: format!("{round}-{item}"),
                    ..release(&format!("{round}-{item}"), 100)
                })
                .collect()
        };
        for round in 0..3 {
            let time = 200 + round as i64;
            assert_eq!(commit(&mut db, &batch(round), time), MAX_REPEATS);
            // Listing them again brings nothing back.
            assert_eq!(commit(&mut db, &batch(round), time), 0);
        }
        let mut expected: HashSet<String> =
            (0..MAX_REPEATS).map(|item| format!("2-{item}")).collect();
        expected.insert("first".into());
        assert_eq!(stored(&db, "external_id"), expected);
    }

    #[test]
    fn a_source_that_always_lists_other_releases_stops_growing() {
        let mut db = database();
        let batch = |round: usize, count: usize, body: &str| -> Vec<_> {
            (0..count)
                .map(|item| Release {
                    body_markdown: body.into(),
                    ..release(&format!("{round}-{item}"), 100)
                })
                .collect()
        };
        let of_round = |db: &Database, round: usize| {
            let prefix = format!("{round}-");
            let ids = stored(db, "external_id");
            ids.iter().filter(|id| id.starts_with(&prefix)).count()
        };
        commit(&mut db, &batch(0, 1, ""), 200);
        let most = MAX_SOURCE_RELEASES;
        commit(&mut db, &batch(1, most - 10, ""), 201);
        assert_eq!(commit(&mut db, &batch(2, 100, ""), 202), 100);
        assert_eq!(stored(&db, "id").len(), most);
        assert_eq!((of_round(&db, 0), of_round(&db, 2)), (0, 100));

        // By size too.
        let large = "x".repeat(MAX_SOURCE_BYTES / 40);
        for round in 3..6 {
            assert_eq!(
                commit(&mut db, &batch(round, 19, &large), 200 + round as i64),
                19
            );
        }
        assert_eq!((of_round(&db, 4), of_round(&db, 5)), (19, 19));
        assert!(of_round(&db, 3) <= 2, "{}", of_round(&db, 3));
    }

    #[test]
    fn identities_that_are_no_longer_listed_are_forgotten_when_there_are_too_many() {
        let mut db = database();
        let at = Timestamp::from_second(100).unwrap();
        commit(&mut db, &[release("first", 1)], 1);
        let names = |round: usize| -> Vec<String> {
            (0..MAX_BASELINE_IDS / 2)
                .map(|item| format!("{round}-{item}.md"))
                .collect()
        };
        for round in 0..4 {
            let receipt = Ingestion {
                blobs: names(round)
                    .into_iter()
                    .map(|name| (name, String::new()))
                    .collect(),
                unstored_ids: names(round),
                ..Default::default()
            };
            db.commit_ingestion("a", &[], &receipt, at, None).unwrap();
        }
        let ids: String =
            db.0.query_row("SELECT external_ids_json FROM sync_baseline", [], |row| {
                row.get(0)
            })
            .unwrap();
        let ids: HashSet<String> = serde_json::from_str(&ids).unwrap();
        assert!(ids.len() <= MAX_BASELINE_IDS, "{}", ids.len());
        assert!(names(3).iter().all(|name| ids.contains(name)));
    }

    #[test]
    fn oversized_labels_stored_before_the_limits_do_not_reach_the_window() {
        let mut db = database();
        let huge = "é".repeat(1 << 20);
        let row = Release {
            title: huge.clone(),
            version: Some(huge.clone()),
            ..release(&huge, 100)
        };
        let at = Timestamp::from_second(100).unwrap();
        db.upsert_releases(&[row], at).unwrap();
        let summary = db.feed(&FeedFilter::default()).unwrap().rows.remove(0);
        let note = db.get_release(&summary.id).unwrap().release;
        assert!(summary.display_title.len() <= MAX_TITLE_BYTES);
        for (title, version, id) in [
            (&summary.title, &summary.version, &summary.external_id),
            (&note.title, &note.version, &note.external_id),
        ] {
            assert!(title.len() <= MAX_TITLE_BYTES && title.ends_with('…'));
            assert!(version.as_ref().unwrap().len() <= MAX_VERSION_BYTES);
            assert!(id.len() <= MAX_STORED_ID_BYTES);
        }
        // Written directly, as an earlier version did.
        db.record_check("a", at, diffwire_core::SourceHealthStatus::ParseError, None)
            .unwrap();
        db.0.execute("UPDATE source_sync_state SET last_error=?", [&huge])
            .unwrap();
        let most = diffwire_core::MAX_MESSAGE_BYTES;
        let error = |db: &Database| db.sync_states().unwrap().remove(0).last_error.unwrap();
        assert!(error(&db).len() <= most);
        db.record_check(
            "a",
            at,
            diffwire_core::SourceHealthStatus::ParseError,
            Some(&huge),
        )
        .unwrap();
        let length: usize =
            db.0.query_row(
                "SELECT octet_length(last_error) FROM source_sync_state",
                [],
                |row| row.get::<_, i64>(0),
            )
            .unwrap() as usize;
        assert!(length <= most);
    }

    #[test]
    fn id_list_baselines_ignore_dates() {
        let baseline = Baseline {
            newest: Some(Timestamp::from_second(100).unwrap()),
            ids: ["seen".to_owned()].into(),
            ..Default::default()
        };
        assert!(baseline.covers(&release("seen", 200)));
        assert!(!baseline.covers(&release("new", 50)));
    }

    #[test]
    fn date_only_legacy_baselines_hide_older_entries() {
        let baseline = Baseline {
            newest: Some(Timestamp::from_second(100).unwrap()),
            ids: Default::default(),
            ..Default::default()
        };
        assert!(baseline.covers(&release("old", 50)));
        assert!(!baseline.covers(&release("fresh", 100)));
    }
}
