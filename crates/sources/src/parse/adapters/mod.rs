pub(super) mod articles;
mod daily;
mod github;
mod web;

use super::{MAX_ENTRIES, content};
use crate::{Failure, Result, Status, digest, malformed, worker::MAX_REPLY_BYTES};
use diffwire_core::{
    Adapter, ArticleExpansion, MAX_ID_BYTES, MAX_TITLE_BYTES, MAX_VERSION_BYTES, ProductFilter,
    Release, ReleaseChannel, Source, canonical_version, shorten,
};
use diffwire_storage::{repeat_id, shared_id};
use jiff::Timestamp;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::sync::LazyLock;
use url::Url;

type Pattern = LazyLock<std::result::Result<Regex, regex::Error>>;
/// A semantic version with an optional `v` prefix and pre-release or build suffix.
const SEMVER: &str = r"[vV]?\d+\.\d+\.\d+(?:[-+][\w.-]+)?";
static VERSION: Pattern = LazyLock::new(|| Regex::new(&format!(r"\b{SEMVER}")));
static EXACT_VERSION: Pattern = LazyLock::new(|| Regex::new(&format!("^{SEMVER}$")));
static DATE: Pattern = LazyLock::new(|| Regex::new(r"\d{4}-\d{2}-\d{2}"));

pub use daily::{Seen, Window};
pub use github::{File, keep_newest, listing};
pub use web::{is_product_slug, lazy_detail_products, lists_lazy_details};

fn starts_with_any(text: &str, prefixes: &[String]) -> bool {
    prefixes.iter().any(|prefix| text.starts_with(prefix))
}

/// How a source reads the full articles that its feed links to, if it does.
pub fn article_expansion(source: &Source) -> Option<&ArticleExpansion> {
    source
        .product_filter
        .as_ref()?
        .article_expansion
        .as_ref()
        .filter(|_| source.adapter == Adapter::RssAtom)
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Files {
    pub warning: Option<String>,
    pub articles: BTreeMap<String, std::sync::Arc<str>>,
    pub blobs: BTreeMap<String, String>,
    /// New or changed directory files, newest first: undated ones get their dates in this order.
    pub changed: Vec<(File, std::sync::Arc<str>)>,
    /// Names of new or changed directory files left out because there were too many.
    pub skipped: Vec<String>,
    /// Lazy HTML changelog detail JSON payloads keyed by `data-product` slug.
    pub details: BTreeMap<String, std::sync::Arc<str>>,
}

#[derive(Default)]
struct Entry {
    id: String,
    title: String,
    version: Option<String>,
    stream_version: Option<String>,
    date: Option<Timestamp>,
    time_known: bool,
    url: String,
    body: String,
    tag: Option<String>,
    prerelease: bool,
}

/// An id that is too long still has to tell its release apart, so its start is not enough.
fn short_id(id: String) -> String {
    if id.len() > MAX_ID_BYTES {
        digest(id)
    } else {
        id
    }
}

impl Entry {
    /// Real labels are far shorter than their limits, but a publisher can write megabytes.
    fn shorten_labels(&mut self) {
        self.id = short_id(std::mem::take(&mut self.id));
        self.title = shorten(std::mem::take(&mut self.title), MAX_TITLE_BYTES);
        for label in [&mut self.version, &mut self.stream_version, &mut self.tag] {
            *label = label.take().map(|text| shorten(text, MAX_VERSION_BYTES));
        }
    }
}

fn strip_date_label(raw: &str) -> (bool, String) {
    let cleaned: String = raw
        .chars()
        .filter(|c| !matches!(c, '\u{200b}' | '\u{feff}'))
        .collect();
    let trimmed = cleaned.trim();
    if let Some((label, rest)) = trimmed.split_once(':')
        && !label.is_empty()
        && label.bytes().all(|b| b.is_ascii_alphabetic() || b == b' ')
    {
        return (true, rest.trim().to_owned());
    }
    (false, trimmed.to_owned())
}

fn date(raw: &str) -> Option<Timestamp> {
    let (_, candidate) = strip_date_label(raw);
    if candidate.is_empty() {
        return None;
    }
    candidate
        .parse()
        .ok()
        .or_else(|| format!("{candidate}T00:00:00Z").parse().ok())
        .or_else(|| {
            for fmt in ["%B %d, %Y", "%b %d, %Y"] {
                if let Ok(day) = jiff::civil::Date::strptime(fmt, &candidate)
                    && let Ok(ts) = format!("{day}T00:00:00Z").parse()
                {
                    return Some(ts);
                }
            }
            // Require the full YYYY.MM.DD width, so neither semver ("1.12.1") nor a
            // calendar version ("2026.3.1") is misparsed as a day.
            if candidate.len() == 10
                && candidate.split('.').map(str::len).eq([4, 2, 2])
                && let Ok(day) = jiff::civil::Date::strptime("%Y.%m.%d", &candidate)
                && let Ok(ts) = format!("{day}T00:00:00Z").parse()
            {
                return Some(ts);
            }
            None
        })
}

/// Parses absolute dates like `date()`, and falls back to yearless `"Month Day"`
/// strings (`December 14`, `Mar 15`) by inferring the most recent year that does
/// not place the date in the future relative to `now` (UTC).
fn date_with_now(raw: &str, now: Timestamp) -> Option<Timestamp> {
    if let Some(exact) = date(raw) {
        return Some(exact);
    }
    let (_, candidate) = strip_date_label(raw);
    if candidate.is_empty() {
        return None;
    }
    let today = jiff::tz::Offset::UTC.to_datetime(now).date();
    let current_year = today.year();
    for fmt in ["%B %d %Y", "%b %d %Y"] {
        for offset in 0..=4 {
            let year = current_year - offset;
            if let Ok(day) = jiff::civil::Date::strptime(fmt, format!("{candidate} {year}"))
                && day <= today
                && let Ok(ts) = format!("{day}T00:00:00Z").parse()
            {
                return Some(ts);
            }
        }
    }
    None
}

/// When a scraped title has a leading `"Label:"` prefix (e.g. `"Date: 2026-12-14"`)
/// and the remainder parses as an absolute date, format it like other date-titled
/// entries (`"December 14, 2026"`).
fn clean_scraped_title(raw: String) -> String {
    let (had_label, rest) = strip_date_label(&raw);
    if had_label && let Some(ts) = date(&rest) {
        let day = jiff::tz::Offset::UTC.to_datetime(ts).date();
        return day.strftime("%B %-d, %Y").to_string();
    }
    raw
}

/// The lowercase text a product filter's keywords match: the entry's tag for
/// tagged sources (`None` when the entry has no tag), otherwise title and body.
/// GitHub releases are tagged by their tag name, so a desktop release that
/// mentions `android-` in its notes survives an `android-` exclusion.
fn keyword_text(
    source: &Source,
    filter: &ProductFilter,
    entry: &Entry,
    plain: &str,
) -> Option<String> {
    let tagged = filter.tag_selector.is_some()
        || filter.feed_category.is_some()
        || source.adapter == Adapter::GithubReleases;
    if tagged {
        entry.tag.as_deref().map(str::to_lowercase)
    } else {
        Some(format!("{} {plain}", entry.title).to_lowercase())
    }
}

fn matches(source: &Source, entry: &Entry, plain: &str, heading: Option<&Regex>) -> bool {
    let Some(filter) = &source.product_filter else {
        return true;
    };
    if heading.is_some_and(|pattern| !pattern.is_match(&entry.title)) {
        return false;
    }
    let Some(haystack) = keyword_text(source, filter, entry, plain) else {
        return false;
    };
    let contains = |keyword: &String| haystack.contains(&keyword.to_lowercase());
    (filter.include_keywords.is_empty() || filter.include_keywords.iter().any(contains))
        && !filter.exclude_keywords.iter().any(contains)
}

fn content_hash(title: &str, date: Option<Timestamp>, body: &str) -> Result<String> {
    let content = serde_json::to_vec(&(title, date, body)).map_err(malformed)?;
    Ok(digest(content))
}

/// Collapse duplicate entries within one parsed batch that share the same title,
/// publisher date and sanitised body, keeping the copy that carries a version.
fn dedup_batch(releases: Vec<Release>) -> Vec<Release> {
    let mut seen: HashMap<(String, Timestamp, String), usize> = HashMap::new();
    let mut deduped = Vec::with_capacity(releases.len());
    for release in releases {
        if release.published_at_estimated {
            deduped.push(release);
            continue;
        }
        let key = (
            release.title.clone(),
            release.published_at.0,
            release.body_markdown.clone(),
        );
        if let Some(&idx) = seen.get(&key) {
            if deduped[idx].version.is_none() && release.version.is_some() {
                deduped[idx] = release;
            }
        } else {
            seen.insert(key, deduped.len());
            deduped.push(release);
        }
    }
    deduped
}

/// Entries that link to one page or repeat a heading can share an identity, which
/// would make them overwrite each other. Tell those apart by title and date, then by content.
fn separate_shared_ids(releases: &mut [Release]) {
    for distinct_id in [shared_id, repeat_id] {
        let mut counts: HashMap<String, usize> = HashMap::new();
        for release in releases.iter() {
            *counts.entry(release.external_id.clone()).or_default() += 1;
        }
        for release in releases.iter_mut() {
            if counts
                .get(&release.external_id)
                .is_some_and(|&count| count > 1)
            {
                release.external_id = distinct_id(release);
            }
        }
    }
}

/// One adapter boundary. Everything it needs was downloaded before.
pub fn parse(
    source: &Source,
    base: &Url,
    raw: &str,
    files: &Files,
    now: Timestamp,
) -> Result<Vec<Release>> {
    parse_since(source, base, raw, files, now, None).map(|(releases, _)| releases)
}

/// Parse a source, keeping posts in daily notes that it listed before and has no more room for.
pub fn parse_since(
    source: &Source,
    base: &Url,
    raw: &str,
    files: &Files,
    now: Timestamp,
    seen: Seen<'_>,
) -> Result<(Vec<Release>, Window)> {
    let short = |url: &Url| url.as_str().len() <= content::MAX_URL_BYTES;
    if !short(base) {
        return Err(malformed("source address is too long"));
    }
    let mut window = daily::window(source, base, raw, seen)?;
    let version = VERSION.as_ref().map_err(malformed)?;
    let tag_pattern = source
        .product_filter
        .as_ref()
        .and_then(|filter| filter.tag_regex.as_ref())
        .map(|pattern| Regex::new(pattern))
        .transpose()
        .map_err(malformed)?;
    let heading = source
        .product_filter
        .as_ref()
        .and_then(|filter| filter.heading_regex.as_ref())
        .map(|pattern| Regex::new(pattern))
        .transpose()
        .map_err(malformed)?;
    let mut cached_articles = false;
    let entries = match source.adapter {
        Adapter::GithubChangelog => github::changelog(raw, version)?,
        Adapter::GithubDirChangelogs => github::directory(files)?,
        Adapter::GithubReleases => github::releases(raw)?,
        Adapter::HtmlScraper => web::html(source, raw, files, version, now)?,
        Adapter::RssAtom => {
            let mut entries = web::feed(source, raw, &window.dropped)?;
            let count = entries.len();
            articles::hydrate(&mut entries, files);
            cached_articles = entries.len() < count;
            entries
        }
    };
    if entries.len() > MAX_ENTRIES {
        return Err(malformed(format!("lists more than {MAX_ENTRIES} entries")));
    }
    let human_page = if source.adapter == Adapter::GithubChangelog {
        if base.host_str() == Some("raw.githubusercontent.com") {
            github::changelog_page(base)?
        } else if base.as_str().strip_suffix(".md")
            == Some(source.official_web_url.trim_end_matches('/'))
            && let Ok(official) = diffwire_core::https_url(&source.official_web_url)
        {
            official
        } else {
            base.clone()
        }
    } else if source.adapter == Adapter::RssAtom {
        // An item without a usable link should open the publisher's page, not the feed.
        diffwire_core::https_url(&source.official_web_url)
            .ok()
            .filter(short)
            .unwrap_or_else(|| base.clone())
    } else {
        base.clone()
    };
    // Feeds resolve relative links against themselves.
    let link_base = if source.adapter == Adapter::RssAtom {
        base
    } else {
        &human_page
    };
    let future_cutoff = now
        .saturating_add(jiff::SignedDuration::from_hours(24))
        .unwrap_or(now);
    let page_end = daily::page_end(
        entries
            .iter()
            .filter_map(|entry| entry.date)
            .filter(|&date| date <= future_cutoff),
    );
    // Many entries can repeat one long address, so those count too.
    let mut room = MAX_REPLY_BYTES;
    let mut releases = Vec::new();
    for (index, mut entry) in entries.into_iter().enumerate() {
        entry.shorten_labels();
        if let Some(pattern) = &tag_pattern {
            let Some(captures) = entry.tag.as_deref().and_then(|tag| pattern.captures(tag)) else {
                continue;
            };
            if let Some(version) = captures.name("version") {
                entry.version = Some(version.as_str().to_owned());
            }
        }
        let url = (!entry.url.is_empty())
            .then(|| content::link(link_base, &entry.url))
            .flatten()
            .unwrap_or_else(|| human_page.clone());
        let (body_markdown, body_plain) = content::clean(&entry.body, source.adapter, &url)?;
        if !matches(source, &entry, &body_plain, heading.as_ref()) {
            continue;
        }
        room = room
            .checked_sub(url.as_str().len() + body_markdown.len() + body_plain.len())
            .ok_or_else(|| malformed("the notes are too long to read at once"))?;
        let valid_date = entry.date.filter(|&ts| ts <= future_cutoff);
        let content_hash = content_hash(&entry.title, valid_date, &body_markdown)?;
        let published_at = valid_date.unwrap_or_else(|| {
            now.saturating_sub(jiff::SignedDuration::from_secs(index as i64))
                .unwrap_or(now)
        });
        let raw_version = match source.adapter {
            Adapter::HtmlScraper | Adapter::RssAtom => version
                .find(entry.version.as_deref().unwrap_or(&entry.title))
                .map(|found| found.as_str().to_owned()),
            _ => entry.version,
        };
        let version = raw_version
            .as_deref()
            // Tags and changelog headings are known to be versions, even like `2026.12.01`.
            .filter(|raw| {
                matches!(
                    source.adapter,
                    Adapter::GithubReleases | Adapter::GithubChangelog
                ) || date(raw).is_none()
            })
            .and_then(canonical_version);
        // A title can hold a version that is longer than a version may be.
        let version = entry
            .stream_version
            .or(version)
            .map(|version| shorten(version, MAX_VERSION_BYTES));
        let channel = ReleaseChannel::detect(version.as_deref(), &entry.title, entry.prerelease);
        releases.push(Release {
            source_id: source.id.clone(),
            external_id: entry.id,
            title: entry.title,
            version,
            channel,
            published_at: diffwire_core::WireTimestamp(published_at),
            published_at_estimated: valid_date.is_none(),
            published_time_known: valid_date.is_some() && entry.time_known,
            fetched_at: diffwire_core::WireTimestamp(now),
            url: url.into(),
            body_markdown,
            body_plain,
            github_body_at_limit: source.adapter == Adapter::GithubReleases
                && github::at_body_limit(&entry.body),
            content_hash,
        });
    }
    let mut releases = dedup_batch(releases);
    if source.adapter == Adapter::HtmlScraper
        && source
            .product_filter
            .as_ref()
            .is_some_and(|filter| filter.group_daily)
    {
        (releases, window) = daily::page(releases, &page_end, seen)?;
        releases = diffwire_core::daily_notes(releases, human_page.as_str());
        for note in &mut releases {
            let date = (!note.published_at_estimated).then_some(note.published_at.0);
            note.content_hash = content_hash(&note.title, date, &note.body_markdown)?;
        }
    }
    separate_shared_ids(&mut releases);
    // These name releases, by the ids that those have now.
    window.partial = window.partial.into_iter().map(short_id).collect();
    if releases.is_empty()
        && !cached_articles
        && !(source.adapter == Adapter::GithubDirChangelogs
            && !files.blobs.is_empty()
            // A later batch may hold only files that the source filters out.
            && (files.changed.is_empty() || seen.is_some_and(|blobs| !blobs.is_empty())))
    {
        return Err(Failure::new(
            Status::ParserYieldedEmpty,
            "no matching releases",
        ));
    }
    Ok((releases, window))
}

#[cfg(test)]
mod tests;
