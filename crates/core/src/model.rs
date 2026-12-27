use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, num::NonZeroU16, time::Duration};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(deny_unknown_fields)]
pub struct Category {
    pub id: String,
    pub label: String,
    pub parent: Option<String>,
    pub sort_order: i32,
    pub followed: bool,
}

/// Jiff serializes timestamps as RFC 3339 strings on the IPC boundary.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(transparent)]
pub struct WireTimestamp(#[specta(type = String)] pub Timestamp);

impl std::str::FromStr for WireTimestamp {
    type Err = jiff::Error;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        value.parse().map(Self)
    }
}

impl std::fmt::Display for WireTimestamp {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(formatter)
    }
}

// Use identical spellings in the catalog, IPC and SQLite.
macro_rules! text_enum {
    ($(#[$attr:meta])* $name:ident { $($(#[$flag:meta])* $variant:ident => $text:literal,)+ }) => {
        $(#[$attr])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
        pub enum $name {
            $($(#[$flag])* #[serde(rename=$text)] $variant,)+
        }

        impl $name {
            pub fn as_str(self) -> &'static str {
                match self { $(Self::$variant => $text,)+ }
            }
        }

        impl std::str::FromStr for $name {
            type Err = crate::AppError;

            fn from_str(value: &str) -> Result<Self, Self::Err> {
                match value {
                    $($text => Ok(Self::$variant),)+
                    _ => Err(crate::AppError::InvalidValue { field: stringify!($name), value: value.into() }),
                }
            }
        }
    };
}

pub(crate) use text_enum;

text_enum! {
    Adapter {
        GithubChangelog => "github_changelog",
        GithubReleases => "github_releases",
        GithubDirChangelogs => "github_dir_changelogs",
        RssAtom => "rss_atom",
        HtmlScraper => "html_scraper",
    }
}

/// Keeps one product's entries when a source page covers several products.
///
/// Keywords match case-insensitively as substrings. A source with a tag
/// (`tag_selector`, `feed_category`, or the `github_releases` adapter, whose tag
/// is the release tag name) matches keywords against that tag only, and drops
/// entries without one. Other sources match keywords against the title and body.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(default, deny_unknown_fields)]
pub struct ProductFilter {
    /// Combine the items published on one day into one note. `rss_atom` joins the bullets
    /// of a split date heading; `html_scraper` organises separate posts.
    #[serde(skip_serializing_if = "is_false")]
    pub group_daily: bool,
    /// Keep an entry only if it contains at least one of these (when any are set).
    pub include_keywords: Vec<String>,
    /// Drop an entry that contains any of these.
    pub exclude_keywords: Vec<String>,
    /// `html_scraper` only: CSS selector for each entry's product tag.
    pub tag_selector: Option<String>,
    /// `rss_atom` only: keep entries with this feed category; it becomes the tag.
    pub feed_category: Option<String>,
    /// Keep an entry only if its title matches this regular expression.
    pub heading_regex: Option<String>,
    /// Match GitHub tags, optionally extracting a named version capture.
    pub tag_regex: Option<String>,
    /// `rss_atom` only: replace teaser entries with the full articles they link to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub article_expansion: Option<ArticleExpansion>,
    /// `rss_atom` only: rebuild a security section packed into one paragraph.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub security_bulletin: Option<SecurityBulletin>,
}

/// How to turn a feed of teasers into full articles from the same site.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(deny_unknown_fields)]
pub struct ArticleExpansion {
    /// Regular expression for the path of an expandable same-origin link.
    pub link_regex: String,
    /// An entry is a teaser only if its body contains this text.
    pub teaser_text: String,
    /// CSS selector for the article's content container.
    pub container_selector: String,
    /// CSS selector for container children to drop (titles, download boxes, navigation).
    pub skip_selector: String,
    /// Drop paragraphs starting with any of these.
    #[serde(default)]
    pub skip_prefixes: Vec<String>,
    /// End the article at the first paragraph starting with any of these.
    #[serde(default)]
    pub stop_prefixes: Vec<String>,
    /// A paragraph starting with this, followed by a bare list, gets a highlights heading.
    #[serde(default)]
    pub intro_prefix: Option<String>,
}

/// A security section whose entries share one paragraph separated by line breaks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(deny_unknown_fields)]
pub struct SecurityBulletin {
    /// Heading text that starts the section.
    pub heading: String,
    /// End the section at the first block starting with any of these.
    #[serde(default)]
    pub stop_prefixes: Vec<String>,
    /// Drop blocks starting with any of these.
    #[serde(default)]
    pub skip_prefixes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(deny_unknown_fields)]
pub struct HtmlSelectors {
    pub entry: String,
    pub title: String,
    #[serde(default)]
    pub body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Heading-split mode: when set, `entry` selects the container and this
    /// selector matches headings inside it; each entry's body consists of the
    /// siblings following the heading until the next heading of the same level.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub split_heading: Option<String>,
}

fn is_false(value: &bool) -> bool {
    !*value
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub selectors: Option<HtmlSelectors>,
    pub id: String,
    pub name: String,
    pub vendor: String,
    #[serde(default)]
    pub official: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub starter: bool,
    pub official_web_url: String,
    pub followed: bool,
    pub categories: Vec<String>,
    pub adapter: Adapter,
    pub url: Option<String>,
    pub repo: Option<String>,
    pub product_filter: Option<ProductFilter>,
    pub refresh_minutes: Option<NonZeroU16>,
}

/// Releases older than this window are pruned automatically.
const RETENTION_MONTHS: i64 = 12;
/// Visible releases a source keeps, all read, when it first syncs.
pub const FIRST_SYNC_RELEASES: usize = 5;

/// Cutoff timestamp before which releases expire under the retention policy.
pub fn retention_cutoff(at: Timestamp) -> Result<Timestamp, jiff::Error> {
    let span = jiff::Span::new().months(RETENTION_MONTHS);
    let utc = jiff::tz::Offset::UTC;
    let cutoff = utc.to_datetime(at).checked_sub(span)?;
    utc.to_timestamp(cutoff)
}

text_enum! {
    #[derive(Default)]
    ReleaseChannel {
        #[default] Stable => "stable",
        Nightly => "nightly",
        Canary => "canary",
        Alpha => "alpha",
        Beta => "beta",
        Rc => "rc",
        Preview => "preview",
        Dev => "dev",
        Prerelease => "prerelease",
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct Release {
    pub source_id: String,
    pub external_id: String,
    pub version: Option<String>,
    pub channel: ReleaseChannel,
    pub title: String,
    pub published_at: WireTimestamp,
    pub published_at_estimated: bool,
    pub published_time_known: bool,
    pub fetched_at: WireTimestamp,
    pub url: String,
    pub body_markdown: String,
    pub body_plain: String,
    /// Internal ingestion metadata used when constructing tidy notes.
    #[serde(skip)]
    #[specta(skip)]
    pub github_body_at_limit: bool,
    pub content_hash: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredRelease {
    pub id: String,
    pub release: Release,
}

text_enum! {
    TidySectionKind {
        Highlights => "highlights",
        NewFeatures => "new_features",
        Improved => "improved",
        Fixed => "fixed",
        Removed => "removed",
        BreakingChanges => "breaking_changes",
        Security => "security",
        Publisher => "publisher",
        OtherChanges => "other_changes",
        FullChangelog => "full_changelog",
        Maintenance => "maintenance",
    }
}

impl TidySectionKind {
    /// Canonical buckets. Publisher sections are inserted just before Other Changes.
    pub const ORDER: [Self; 10] = [
        Self::Highlights,
        Self::NewFeatures,
        Self::Improved,
        Self::Fixed,
        Self::Removed,
        Self::BreakingChanges,
        Self::Security,
        Self::OtherChanges,
        Self::FullChangelog,
        Self::Maintenance,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Highlights => "Highlights",
            Self::NewFeatures => "New Features",
            Self::Improved => "Improved",
            Self::Fixed => "Fixed",
            Self::Removed => "Removed",
            Self::BreakingChanges => "Breaking Changes",
            Self::Security => "Security",
            Self::Publisher => "Publisher",
            Self::OtherChanges => "Other Changes",
            Self::FullChangelog => "Full changelog",
            Self::Maintenance => "Maintenance",
        }
    }

    pub fn plural_noun(self) -> &'static str {
        match self {
            Self::Highlights => "highlights",
            Self::NewFeatures => "features",
            Self::Improved => "improvements",
            Self::Fixed => "fixes",
            Self::Removed => "removals",
            Self::BreakingChanges => "breaking changes",
            Self::Security => "security fixes",
            Self::Publisher | Self::OtherChanges => "changes",
            Self::FullChangelog => "changes",
            Self::Maintenance => "maintenance items",
        }
    }

    pub fn collapsed_by_default(self) -> bool {
        matches!(self, Self::FullChangelog | Self::Maintenance)
    }

    pub fn emphasized(self) -> bool {
        matches!(self, Self::BreakingChanges | Self::Security)
    }
}

/// A single classified change item inside a canonical tidy section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct TidyItem {
    /// Area, platform, or commit-scope tags displayed at the start of the line.
    pub tags: Vec<String>,
    /// Markdown text for this item (preserving links, code, emphasis, and nested sub-items).
    pub markdown: String,
}

/// One canonical section of a tidied release note, in fixed display order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct TidySection {
    pub kind: TidySectionKind,
    /// Human-readable section heading ("Highlights", "New Features", "Improved", "Fixed", etc.).
    pub title: String,
    /// Optional non-bullet Markdown blocks (summary/intro paragraphs, code blocks, tables).
    pub prose_markdown: Option<String>,
    /// Subsequent Markdown runs paired with the number of preceding change items.
    pub prose_after: Vec<(u32, String)>,
    /// Classified change items in this section.
    pub items: Vec<TidyItem>,
    /// Total count of change items (`items.len() as u32`).
    pub count: u32,
    /// Plural noun for "Show all N <item_noun>" controls (e.g. "fixes").
    pub item_noun: String,
    /// True when the section is collapsed by default (Full changelog, Maintenance).
    pub collapsed: bool,
    /// True when the section is visually emphasised (Breaking Changes, Security).
    pub emphasized: bool,
}

impl TidySection {
    /// A whole note in one section without a heading, for one that could not be organised.
    pub fn untidied(markdown: String) -> Self {
        let kind = TidySectionKind::OtherChanges;
        Self {
            kind,
            title: kind.label().into(),
            prose_markdown: Some(markdown),
            prose_after: Vec::new(),
            items: Vec::new(),
            count: 0,
            item_noun: kind.plural_noun().into(),
            collapsed: false,
            emphasized: false,
        }
    }
}

/// On-the-fly tidied view of a release note; stored originals are never modified.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct TidyNotes {
    /// Tidied display title (canonical version for version-only titles, else unchanged).
    pub title: String,
    /// Canonical sections in fixed display order, containing only non-empty sections.
    pub sections: Vec<TidySection>,
    /// Available changes when the publisher body appears truncated.
    pub partial_changes: Option<u32>,
    /// Optional trailing compare link (e.g. GitHub Full Changelog link).
    pub footer_markdown: Option<String>,
    /// Separated contributor/credit Markdown with GitHub links, if any.
    pub credits_markdown: Option<String>,
    /// Distinct contributor handles detected across extracted credits.
    pub contributor_count: u32,
    /// True when tidying changed content or structure meaningfully (clutter/credit
    /// separation, regrouping into canonical sections, prefix stripping, or area tagging).
    pub has_changes: bool,
}

#[derive(Default, Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(default, deny_unknown_fields)]
pub struct FeedFilter {
    pub category_id: Option<String>,
    pub source_id: Option<String>,
    pub unread_only: bool,
    pub search: Option<String>,
}

/// Bound a bulk read to the view's filter and insertion horizon.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct FeedBound {
    pub filter: FeedFilter,
    /// Maximum release_key present when the view was opened (decimal string for 64-bit precision).
    pub ceiling: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
pub struct ReleaseSummary {
    pub id: String,
    pub source_id: String,
    pub external_id: String,
    pub version: Option<String>,
    pub channel: ReleaseChannel,
    pub title: String,
    pub display_title: String,
    pub published_at: WireTimestamp,
    pub published_at_estimated: bool,
    pub published_time_known: bool,
    /// The source is Official, and so was the address this text came from.
    pub official: bool,
    pub first_seen_at: WireTimestamp,
    pub fetched_at: WireTimestamp,
    pub read_at: Option<WireTimestamp>,
    pub excerpt: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct FeedCursor {
    pub ceiling: String,
    pub backfill: bool,
    pub published_at: WireTimestamp,
    pub id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
pub struct FeedSnapshot {
    pub rows: Vec<ReleaseSummary>,
    pub next: Option<FeedCursor>,
    pub bound: FeedBound,
    pub total: u32,
    pub unread: u32,
}

#[derive(Default, Debug, PartialEq, Eq, Serialize, specta::Type)]
pub struct UnreadCounts {
    pub total_unread: u32,
    pub by_source: BTreeMap<String, u32>,
    pub by_category: BTreeMap<String, u32>,
}

text_enum! {
    #[derive(Default)]
    PollInterval {
        Off => "off",
        Five => "5",
        #[default] Fifteen => "15",
        Thirty => "30",
        Sixty => "60",
    }
}

impl PollInterval {
    pub fn minutes(self) -> Option<u16> {
        Some(match self {
            Self::Off => return None,
            Self::Five => 5,
            Self::Fifteen => 15,
            Self::Thirty => 30,
            Self::Sixty => 60,
        })
    }

    pub fn period(self) -> Option<Duration> {
        self.minutes()
            .map(|minutes| Duration::from_secs(u64::from(minutes) * 60))
    }

    /// Whether polling at this interval alone would check the source too rarely.
    pub fn is_longer_than(self, source: &Source) -> bool {
        self.minutes()
            .zip(source.refresh_minutes)
            .is_some_and(|(poll, own)| poll > u16::from(own))
    }
}

text_enum! {
    #[derive(Default)]
    UpdateChecks {
        #[default] Automatic => "automatic",
        Manual => "manual",
    }
}

impl UpdateChecks {
    const DAILY: Duration = Duration::from_secs(24 * 60 * 60);

    /// How often to check for app updates while running; `None` means manual checks only.
    pub fn period(self) -> Option<Duration> {
        match self {
            Self::Automatic => Some(Self::DAILY),
            Self::Manual => None,
        }
    }
}

text_enum! {
    #[derive(Default)]
    MarkReadMode {
        #[default] Dwell => "dwell_1500ms",
        Immediate => "immediate",
        Manual => "manual",
    }
}
impl MarkReadMode {
    const DEFAULT_DWELL: Duration = Duration::from_millis(1500);

    pub fn delay(self) -> Option<Duration> {
        match self {
            Self::Dwell => Some(Self::DEFAULT_DWELL),
            Self::Immediate => Some(Duration::ZERO),
            Self::Manual => None,
        }
    }
}

text_enum! {
    #[derive(Default)]
    Theme {
        #[default] Dark => "dark",
        Light => "light",
        System => "system",
    }
}

// One list defines the wire names and the plain key/value representation.
macro_rules! settings {
    ($($field:ident: $kind:ty => $key:literal),+ $(,)?) => {
        #[derive(Default, Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
        #[serde(default)]
        pub struct Settings {
            $(#[serde(rename = $key)] pub $field: $kind,)+
        }

        impl Settings {
            pub fn entries(&self) -> impl Iterator<Item = (&'static str, &'static str)> {
                [$(($key, self.$field.as_str()),)+].into_iter()
            }

            /// Ignore unrelated metadata such as visit and sync cursors.
            pub fn apply_entry(&mut self, key: &str, value: &str) -> Result<(), crate::AppError> {
                match key {
                    $($key => self.$field = value.parse()?,)+
                    _ => (),
                }
                Ok(())
            }
        }
    };
}

text_enum! {
    #[derive(Default)]
    SingleKeys {
        #[default] Enabled => "enabled",
        Disabled => "disabled",
    }
}

text_enum! {
    #[derive(Default)]
    ShowPrereleases {
        #[default] Off => "off",
        On => "on",
    }
}

text_enum! {
    #[derive(Default)]
    TrackModels {
        #[default] Off => "off",
        On => "on",
    }
}

text_enum! {
    #[derive(Default)]
    ModelNotifications {
        #[default] Off => "off",
        On => "on",
    }
}

text_enum! {
    #[derive(Default)]
    Toggle {
        #[default] On => "on",
        Off => "off",
    }
}

settings! {
    single_keys: SingleKeys => "single_keys",
    poll_interval: PollInterval => "poll_interval_minutes",
    mark_read_mode: MarkReadMode => "mark_read_mode",
    theme: Theme => "theme",
    show_prereleases: ShowPrereleases => "show_prereleases",
    update_checks: UpdateChecks => "update_checks",
    tidy_notes: Toggle => "tidy_notes",
    track_models: TrackModels => "track_models",
    model_notifications: ModelNotifications => "model_notifications",
}

text_enum! {
    SourceHealthStatus {
        Never => "never",
        Ok => "ok",
        Offline => "offline",
        RateLimited => "rate_limited",
        BlockedByHost => "blocked_by_host",
        ParseError => "parse_error",
        NetworkError => "network_error",
        StorageError => "storage_error",
        ParserYieldedEmpty => "parser_yielded_empty",
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
pub struct SyncState {
    pub source_id: String,
    pub last_checked_at: Option<WireTimestamp>,
    pub last_success_at: Option<WireTimestamp>,
    pub last_status: SourceHealthStatus,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
pub struct PreviewEntry {
    pub title: String,
    pub version: Option<String>,
    pub published_at: WireTimestamp,
    pub published_at_estimated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DiscoverResult {
    Found {
        source: Box<Source>,
        /// Set when the URL matched a bundled library entry (Official).
        library_id: Option<String>,
        entries: Vec<PreviewEntry>,
    },
    AlreadyFollowing {
        source_id: String,
        name: String,
    },
    NoFeed {
        url: String,
        message: String,
    },
}
