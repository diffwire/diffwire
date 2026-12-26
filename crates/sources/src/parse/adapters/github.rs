use super::{DATE, Entry, Files, date};
use crate::{Result, malformed, parse::MAX_ENTRIES};
use jiff::Timestamp;
use pulldown_cmark::{Event, HeadingLevel, Parser, Tag};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use url::Url;

#[derive(Deserialize)]
struct ApiRelease {
    id: u64,
    tag_name: String,
    name: Option<String>,
    published_at: Option<String>,
    html_url: String,
    body: Option<String>,
    #[serde(default)]
    prerelease: bool,
}
pub(super) fn at_body_limit(raw: &str) -> bool {
    raw.len() >= 124_900 && (124_900..=125_000).contains(&raw.chars().count())
}

pub(super) fn releases(raw: &str) -> Result<Vec<Entry>> {
    let rows: Vec<ApiRelease> = serde_json::from_str(raw).map_err(malformed)?;
    Ok(rows
        .into_iter()
        .map(|release| Entry {
            id: release.id.to_string(),
            title: release
                .name
                .filter(|text| !text.is_empty())
                .unwrap_or_else(|| release.tag_name.clone()),
            version: Some(release.tag_name.clone()),
            time_known: release
                .published_at
                .as_deref()
                .is_some_and(|s| s.parse::<jiff::Timestamp>().is_ok()),
            date: release.published_at.as_deref().and_then(date),
            url: release.html_url,
            body: release.body.unwrap_or_default(),
            tag: Some(release.tag_name),
            stream_version: None,
            prerelease: release.prerelease,
        })
        .collect())
}

pub(super) fn changelog_page(base: &Url) -> Result<Url> {
    if base.host_str() != Some("raw.githubusercontent.com") {
        return Ok(base.clone());
    }
    let mut parts = base.path().trim_start_matches('/').splitn(3, '/');
    let (Some(owner), Some(repo), Some(path)) = (parts.next(), parts.next(), parts.next()) else {
        return Err(malformed("missing GitHub file path"));
    };
    let path = path.strip_prefix("refs/heads/").unwrap_or(path);
    diffwire_core::https_url(&format!("https://github.com/{owner}/{repo}/blob/{path}"))
        .map_err(malformed)
}

#[derive(Default)]
struct Slugs {
    used: HashSet<String>,
    /// The last suffix tried per stem, so repeated headings do not search from the start.
    suffixes: HashMap<String, usize>,
}
impl Slugs {
    fn next(&mut self, title: &str) -> String {
        let stem: String = title
            .to_lowercase()
            .chars()
            .filter(|ch| ch.is_alphanumeric() || matches!(ch, ' ' | '_' | '-'))
            .map(|ch| if ch == ' ' { '-' } else { ch })
            .collect();
        let mut candidate = stem.clone();
        while !self.used.insert(candidate.clone()) {
            let suffix = self.suffixes.entry(stem.clone()).or_default();
            *suffix += 1;
            candidate = format!("{stem}-{suffix}");
        }
        candidate
    }
}

/// Strip an optional Markdown heading anchor suffix such as ` {#12-18-2026}`.
fn strip_heading_anchor(raw: &str) -> (&str, Option<&str>) {
    let trimmed = raw.trim();
    if let Some(without_brace) = trimmed.strip_suffix('}')
        && let Some((head, id)) = without_brace.rsplit_once("{#")
    {
        let id = id.trim();
        if !id.is_empty() && !id.chars().any(char::is_whitespace) {
            return (head.trim(), Some(id));
        }
    }
    (trimmed, None)
}

/// Whether a character only separates the parts of a release heading.
fn is_separator(ch: char) -> bool {
    ch.is_whitespace() || "[]()-–—:/".contains(ch)
}

/// What a release heading says after its version, such as its date.
fn after_version<'t>(title: &'t str, version: &regex::Match<'_>) -> &'t str {
    title[version.end()..].trim_matches(is_separator)
}

/// Whether a heading names nothing but that release, such as `[1.2.0]`,
/// `Release 1.2.0 - December 18, 2026`, `v1.2.0 \u{1f389}` or `1.2.0 "Name"`.
fn names_only_a_release(title: &str, version: &regex::Match<'_>) -> bool {
    let before = title[..version.start()].trim_matches(is_separator);
    let after = after_version(title, version);
    (before.is_empty()
        || ["release", "version"]
            .iter()
            .any(|word| before.eq_ignore_ascii_case(word)))
        && (!after.contains(char::is_alphanumeric)
            || after.starts_with(['"', '“'])
            || date(after).is_some())
}

/// How a changelog marks its releases, read from its Markdown headings.
struct HeadingStyle {
    /// Dotted headings are calendar versions, so `2026.12.10` is not a day.
    calendar_versions: bool,
    /// Some release has an H2, so a dated H3 is a topic within one.
    ranked_by_h2: bool,
}

impl HeadingStyle {
    fn of(raw: &str, version: &Regex) -> Self {
        let mut style = Self {
            calendar_versions: false,
            ranked_by_h2: false,
        };
        for line in raw.lines() {
            let title = line.trim_start_matches('#');
            let level = line.len() - title.len();
            if !(1..=3).contains(&level) || !title.starts_with(' ') {
                continue;
            }
            let title = title.trim();
            let found = version.find(title);
            style.ranked_by_h2 |= level == 2 && (found.is_some() || date(title).is_some());
            // A day always has two digits for its month and day.
            style.calendar_versions |= found.is_some_and(|found| {
                if !names_only_a_release(title, &found) {
                    return false;
                }
                let mut parts = found.as_str().trim_start_matches(['v', 'V']).split('.');
                parts
                    .next()
                    .is_some_and(|year| year.len() == 4 && year.starts_with("20"))
                    && parts.any(|part| part.len() == 1)
            });
        }
        style
    }

    fn day(&self, title: &str) -> Option<Timestamp> {
        date(title).filter(|_| !(self.calendar_versions && title.contains('.')))
    }
}

fn day_id(day: Timestamp) -> String {
    day.strftime("%Y-%m-%d").to_string()
}

pub(super) fn changelog(raw: &str, version: &Regex) -> Result<Vec<Entry>> {
    let dated = DATE.as_ref().map_err(malformed)?;
    let mut entries = Vec::new();
    let mut previous: Option<(Entry, usize, HeadingLevel)> = None;
    let mut slugs = Slugs::default();
    let style = HeadingStyle::of(raw, version);
    let mut blockquote_depth: usize = 0;
    let mut events = Parser::new(raw).into_offset_iter();
    while let Some((event, range)) = events.next() {
        match event {
            Event::Start(Tag::BlockQuote(_)) => {
                blockquote_depth += 1;
                continue;
            }
            Event::End(pulldown_cmark::TagEnd::BlockQuote(_)) => {
                blockquote_depth = blockquote_depth.saturating_sub(1);
                continue;
            }
            Event::Start(Tag::Heading { level, .. }) if blockquote_depth == 0 => {
                let mut raw_title = String::new();
                for (part, _) in events.by_ref() {
                    match part {
                        Event::Text(text) | Event::Code(text) => raw_title.push_str(&text),
                        Event::End(pulldown_cmark::TagEnd::Heading(_)) => break,
                        _ => (),
                    }
                }
                let (clean_title, explicit_anchor) = strip_heading_anchor(&raw_title);
                let title = clean_title.to_owned();
                let slug = slugs.next(&title);
                let heading_date = style.day(&title);
                let found = version.find(&title).filter(|_| heading_date.is_none());
                let in_dated_h2 = previous.as_ref().is_some_and(|(entry, _, open)| {
                    *open == HeadingLevel::H2 && entry.version.is_none()
                });
                // Most changelogs use H2 per release. Some rank releases by size, with H1
                // or H3 for others, where only a bare version can be told from a topic.
                let starts_release = match level {
                    HeadingLevel::H2 => found.is_some() || heading_date.is_some(),
                    HeadingLevel::H1 => {
                        heading_date.is_some()
                            || found.is_some_and(|found| names_only_a_release(&title, &found))
                    }
                    // A dated release can list the versions it shipped.
                    HeadingLevel::H3 if in_dated_h2 => false,
                    HeadingLevel::H3 => {
                        (heading_date.is_some() && !style.ranked_by_h2)
                            || found.is_some_and(|found| names_only_a_release(&title, &found))
                    }
                    _ => false,
                };
                // An H3 release holds H3 topics, and some H2 releases hold H1 topics.
                let ends_release = previous.as_ref().is_some_and(|(_, _, open)| {
                    use HeadingLevel::{H1, H2, H3};
                    matches!((level, *open), (H1 | H2, H3) | (H2, H2) | (H1, H1))
                });
                if !starts_release && !ends_release {
                    continue;
                }
                if let Some((mut entry, start, open)) = previous.take() {
                    entry.body = raw[start..range.start].trim().into();
                    // An H1 directly above another release is the page's title.
                    if open != HeadingLevel::H1 || !entry.body.is_empty() {
                        entries.push(entry);
                    }
                }
                // Don't collect the rest of a hostile file. The caller refuses this many.
                if entries.len() > MAX_ENTRIES {
                    return Ok(entries);
                }
                let fragment = explicit_anchor.unwrap_or(&slug);
                if !starts_release {
                    continue;
                }
                if let Some(found) = found {
                    // A changelog can look dated until its first single-digit month, and its
                    // releases keep the ids they had until then.
                    let id = match date(&title) {
                        Some(day) => explicit_anchor
                            .map(str::to_owned)
                            .unwrap_or_else(|| day_id(day)),
                        None => found.as_str().to_owned(),
                    };
                    let parsed_date = dated
                        .find(&title)
                        .and_then(|matched| date(matched.as_str()))
                        .or_else(|| date(after_version(&title, &found)));
                    previous = Some((
                        Entry {
                            version: Some(found.as_str().to_owned()),
                            id,
                            date: parsed_date,
                            title,
                            url: format!("#{fragment}"),
                            ..Entry::default()
                        },
                        range.end,
                        level,
                    ));
                } else if let Some(parsed_date) = heading_date {
                    let id = explicit_anchor
                        .map(str::to_owned)
                        .unwrap_or_else(|| day_id(parsed_date));
                    previous = Some((
                        Entry {
                            id,
                            version: None,
                            date: Some(parsed_date),
                            title,
                            url: format!("#{fragment}"),
                            ..Entry::default()
                        },
                        range.end,
                        level,
                    ));
                }
            }
            _ => continue,
        }
    }
    if let Some((mut entry, start, _)) = previous {
        entry.body = raw[start..].trim().into();
        entries.push(entry);
    }
    Ok(entries)
}

#[derive(Clone, Serialize, Deserialize)]
pub struct File {
    pub name: String,
    pub sha: String,
    pub download_url: Option<String>,
    html_url: String,
}
pub fn listing(raw: &str) -> Result<Vec<File>> {
    let files: Vec<File> = serde_json::from_str(raw).map_err(malformed)?;
    Ok(files
        .into_iter()
        .filter(|file| file.name.ends_with(".md"))
        .collect())
}

/// Orders file names by version, so that `0.10.0.md` is newer than `0.9.0.md`, and `1.0.0.md`
/// than `1.0.0-rc.1.md`.
fn version_order(name: &str) -> impl Ord + use<> {
    let numbers = |text: &str| -> Vec<u64> {
        text.split(|ch: char| !ch.is_ascii_digit())
            .filter(|digits| !digits.is_empty())
            .map(|digits| digits.parse().unwrap_or(u64::MAX))
            .collect()
    };
    let name = name.trim_end_matches(".md");
    let digit = name.find(|ch: char| ch.is_ascii_digit()).unwrap_or(0);
    let suffix = name[digit..]
        .find(char::is_alphabetic)
        .map_or(name.len(), |letter| digit + letter);
    let (version, suffix) = name.split_at(suffix);
    (numbers(version), suffix.is_empty(), numbers(suffix))
}

/// Put the files with the highest versions first, as the listing is alphabetical. Drop all but
/// the first `limit` of them, and return the dropped names.
pub fn keep_newest(files: &mut Vec<File>, limit: usize) -> Vec<String> {
    files.sort_by_cached_key(|file| std::cmp::Reverse(version_order(&file.name)));
    files
        .drain(limit.min(files.len())..)
        .map(|file| file.name)
        .collect()
}

pub(super) fn directory(files: &Files) -> Result<Vec<Entry>> {
    let dated = DATE.as_ref().map_err(malformed)?;
    Ok(files
        .changed
        .iter()
        .map(|(file, raw)| {
            let version = file.name.trim_end_matches(".md");
            let (title, body) = raw
                .strip_prefix("# ")
                .and_then(|text| text.split_once('\n'))
                .unwrap_or((version, raw));
            Entry {
                id: file.name.clone(),
                version: Some(version.into()),
                title: title.trim().into(),
                time_known: false,
                date: dated.find(title).and_then(|matched| date(matched.as_str())),
                url: file.html_url.clone(),
                body: body.into(),
                tag: None,
                stream_version: None,
                prerelease: false,
            }
        })
        .collect())
}
