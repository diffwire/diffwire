//! Rule-based release note tidying, canonical section grouping, and contributor credit separation.
//! Pure functions operating on stored Markdown on the fly; originals are never modified.

mod classify;

use diffwire_core::{Release, TidyNotes};
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

fn compile(pattern: &str) -> Option<Regex> {
    Regex::new(pattern).ok()
}

type OptRegex = LazyLock<Option<Regex>>;

static ATX_HEADING: OptRegex =
    LazyLock::new(|| compile(r"^ {0,3}(#{1,6})[ \t]+(.+?)(?:[ \t]+#+[ \t]*)?$"));
static UNORDERED_LIST: OptRegex = LazyLock::new(|| compile(r"^([ \t]*)[*+\-][ \t]+(.*)$"));
static ORDERED_LIST: OptRegex = LazyLock::new(|| compile(r"^([ \t]*)\d+[.)][ \t]+(.*)$"));
static BOLD_STANDALONE: OptRegex =
    LazyLock::new(|| compile(r"^(?:\*\*|__)([^*\n_][^\n]*?)(?:\*\*|__):?$"));
static HR_LINE: OptRegex = LazyLock::new(|| {
    compile(r"^ {0,3}(?:-[ \t]*-[ \t]*-[- \t]*|\*[ \t]*\*[ \t]*\*[\* \t]*|_[ \t]*_[ \t]*_[_ \t]*)$")
});
static COUNT_STUB_LINE: OptRegex = LazyLock::new(|| {
    compile(
        r"(?i)^(?:[-*+]\s+)?(?:#{1,6}\s+)?(?:\*\*|__)?(?:improvements|fixes|bug\s+fixes|patches|features|changes)\s*\(\d+\)(?:\*\*|__)?$",
    )
});
static SETEXT_H1: OptRegex = LazyLock::new(|| compile(r"^ {0,3}=+[ \t]*$"));
static SETEXT_H2: OptRegex = LazyLock::new(|| compile(r"^ {0,3}-+[ \t]*$"));
static FULL_CHANGELOG_LINE: OptRegex = LazyLock::new(|| {
    compile(
        r"(?i)^(?:[-*+]\s+)?(?:#{1,6}\s+)?(?:\*\*|__)?\[?(?:view\s+)?full\s+changelog\]?(?:\*\*|__)?(?:\s*[:—–-].*|\s*\(https?://[^)]+\)\s*)?$",
    )
});
static FIRST_CONTRIBUTION: OptRegex = LazyLock::new(|| {
    compile(&format!(
        r"(?i)^(?:[-*+]\s+)?(?:\[@?{GH_USER}\]\([^)]+\){BOT_AFTER_LINK}|@{GH_USER})\s+made\s+their\s+first\s+contribution\b"
    ))
});
static STANDALONE_CREDIT_PREFIX: OptRegex = LazyLock::new(|| {
    compile(
        r"(?i)^(?:[-*+]\s+)?(?:\*\*|__)?(?:special\s+thanks|thanks\s+to|thank\s+you\s+to|props\s+to|shoutout\s+to|co-authored-by)(?:\*\*|__)?(?:\s*[:—–-]|\s+to\b|\s+@|\s+\[@)",
    )
});
static STANDALONE_CREDIT_LABEL: OptRegex = LazyLock::new(|| {
    compile(
        r"(?i)^(?:[-*+]\s+)?(?:\*\*|__)?(?:contributors?|credits?)(?:\*\*|__)?(?:\s*[:—–-]|\s+@|\s+\[@)",
    )
});
// Inline author credit suffixes at the end of a change line:
//   "by @alice in https://github.com/org/repo/pull/101"
//   "by [@bob](https://github.com/bob) in [#102](https://github.com/org/repo/pull/102)"
//   "by @alice and @charlie in #103"
//   "(by @alice)" / "(#103 by @alice)" / "(@alice)"
//   "[@alice-dev](https://github.com/alice-dev)" (Codex trailing author link)
/// Stored notes escape the brackets of a bot's name, and can have them after its link.
const GH_USER: &str = r"[A-Za-z0-9](?:[A-Za-z0-9-]{0,37}[A-Za-z0-9])?(?:\\?\[bot\\?\])?";
const BOT_AFTER_LINK: &str = r"(?:\\?\[bot\\?\])?";
const GH_PROFILE_URL: &str = r"https://github\.com/(?:apps/)?[A-Za-z0-9](?:[A-Za-z0-9-]{0,37}[A-Za-z0-9])?(?:%5[Bb]bot%5[Dd]|\[bot\])?/?";
const PR_REF: &str = r"(?:\[(?:PR\s*)?#\d+\]\(https://[^)\s]+\)|https://github\.com/[^\s)]+/(?:pull|issues)/\d+|(?:PR\s*)?#\d+)";

// A release can group multiple short PR references under each author.
static GROUPED_CREDITS: OptRegex = LazyLock::new(|| {
    let group = format!(r"@{GH_USER}\s+in\s+#\d+(?:[ ,]+(?:and\s+)?#\d+)*");
    compile(&format!(r"(?i)\s+by\s+{group}(?:\s+and\s+{group})*\.?$"))
});
static SHORT_REF: OptRegex = LazyLock::new(|| compile(r"#\d+"));

static TRAILING_BY_CREDIT: OptRegex = LazyLock::new(|| {
    let user = format!(r"(?:\[@?{GH_USER}\]\({GH_PROFILE_URL}\){BOT_AFTER_LINK}|@{GH_USER})");
    let users = format!(r"{user}(?:(?:\s*,\s*|\s+and\s+|\s*&\s*){user})*");
    compile(&format!(
        r"(?i)(?:[\s,;—–-]+|\s*\(\s*)by\s+{users}(?:(?:\s+in\s+(?P<pr>{PR_REF}))|(?:\s*\(\s*(?P<paren_pr>{PR_REF})\s*\)))?\s*\)?\.?$"
    ))
});
static TRAILING_PAREN_PR_BY: OptRegex = LazyLock::new(|| {
    let user = format!(r"(?:\[@?{GH_USER}\]\({GH_PROFILE_URL}\){BOT_AFTER_LINK}|@{GH_USER})");
    let users = format!(r"{user}(?:(?:\s*,\s*|\s+and\s+|\s*&\s*){user})*");
    compile(&format!(
        r"(?i)\s*\(\s*(?P<pr>{PR_REF}(?:,\s*{PR_REF})*(?:, and more)?)(?:\s+by|\s*,\s*(?:by\s+)?|;?\s+thanks(?:\s+to)?)\s+{users}\s*\)\.?$"
    ))
});
// Detailed thanks carry prose and sometimes links to earlier work. Keep the
// entire attribution together in Contributors, separate from the change's PR.
static DETAILED_THANKS: OptRegex = LazyLock::new(|| {
    compile(&format!(
        r"(?i)\((?P<pr>{PR_REF}); (?P<detail>thanks \[@?{GH_USER}\]\({GH_PROFILE_URL}\).*? for (?:an |the )?earlier (?:work|implementations?)\b.*)\)$"
    ))
});
static THANKS_BEFORE_PR: OptRegex =
    LazyLock::new(|| compile(&format!(r"(?i)\s+\(thanks @({GH_USER})!\) (\({PR_REF}\))$")));
static TRAILING_PAREN_AUTHOR: OptRegex = LazyLock::new(|| {
    let user = format!(r"(?:\[@?{GH_USER}\]\({GH_PROFILE_URL}\){BOT_AFTER_LINK}|@{GH_USER})");
    let users = format!(r"{user}(?:(?:\s*,\s*|\s+and\s+|\s*&\s*){user})*");
    compile(&format!(r"\s*\(\s*{users}\s*\)\.?$"))
});
static TRAILING_AUTHOR_LINK: OptRegex = LazyLock::new(|| {
    let author_link = format!(r"\[@{GH_USER}\]\({GH_PROFILE_URL}\){BOT_AFTER_LINK}");
    let author_links = format!(r"{author_link}(?:(?:\s*,\s*|\s+and\s+|\s*&\s*|\s+){author_link})*");
    compile(&format!(r"(?:[\s,;—–-]+){author_links}\.?$"))
});
static EXPLICIT_AUTHOR_LINK: OptRegex = LazyLock::new(|| {
    compile(&format!(
        r"\[@({GH_USER})\]\(https://github\.com/((?:apps/)?[A-Za-z0-9](?:[A-Za-z0-9-]{{0,37}}[A-Za-z0-9])?(?:%5[Bb]bot%5[Dd]|\[bot\])?)/?\)({BOT_AFTER_LINK})"
    ))
});
static LINKED_AVATAR: OptRegex = LazyLock::new(|| {
    compile(&format!(
        r"\[!\[((?:\\.|[^\]\\])*)\]\([^)]*\)\]\((https://github\.com/(?:apps/)?({GH_USER}))/?\)"
    ))
});
static BARE_IMAGE: OptRegex = LazyLock::new(|| compile(r"!\[(?:\\.|[^\]\\])*\]\([^)]*\)"));
static GITHUB_PROFILE_LINK: OptRegex = LazyLock::new(|| {
    compile(&format!(
        r"\[(?:\\?\[bot\\?\]|[^\[\]])+\]\(https://github\.com/((?:apps/)?[A-Za-z0-9](?:[A-Za-z0-9-]{{0,37}}[A-Za-z0-9])?(?:%5[Bb]bot%5[Dd]|\[bot\])?)/?\)({BOT_AFTER_LINK})"
    ))
});
static AT_HANDLE: OptRegex =
    LazyLock::new(|| compile(&format!(r"(^|[^A-Za-z0-9_`\[/])@({GH_USER})")));
static MARKDOWN_LINK: OptRegex = LazyLock::new(|| compile(r"\[([^\]]+)\]\([^)]+\)"));
static COUNT_SUFFIX: OptRegex = LazyLock::new(|| compile(r"\s*\(\d+\)\s*$"));
static ISO_UTC_TS: OptRegex =
    LazyLock::new(|| compile(r"\b\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d+)?Z\b"));

/// An open code fence: its character, length and the column its list item's content starts at.
struct Fence {
    marker: char,
    length: usize,
    column: usize,
}

/// Tracks code fences line by line, including those indented inside list items.
#[derive(Default)]
struct FenceState {
    open: Option<Fence>,
    /// The content column of each enclosing list item, outermost first.
    items: Vec<usize>,
}

/// The width of a list marker and the space after it, up to where its content starts.
fn list_marker_width(text: &str) -> Option<usize> {
    let marker = match text.trim_start_matches(|c: char| c.is_ascii_digit()) {
        rest if rest.len() < text.len() && rest.starts_with(['.', ')']) => {
            text.len() - rest.len() + 1
        }
        _ if text.starts_with(['-', '*', '+']) => 1,
        _ => return None,
    };
    let rest = &text[marker..];
    match rest.len() - rest.trim_start_matches(' ').len() {
        0 => None,
        // Five or more spaces start indented code one column after the marker.
        spaces @ 1..=4 => Some(marker + spaces),
        _ => Some(marker + 1),
    }
}

impl FenceState {
    fn in_fence(&self) -> bool {
        self.open.is_some()
    }

    /// Inspects a line for a code fence delimiter and updates state.
    /// Returns true if the line itself is a fence delimiter or lies inside a fence.
    /// A bullet whose content opens a fence is still a bullet.
    fn step(&mut self, line: &str) -> bool {
        let mut text = line.trim_start_matches(' ');
        let mut column = line.len() - text.len();
        if text.trim().is_empty() {
            return self.in_fence();
        }
        let count = |text: &str, marker| text.chars().take_while(|&c| c == marker).count();
        if let Some(fence) = &self.open {
            if column >= fence.column {
                let run = count(text, fence.marker);
                if column <= fence.column + 3
                    && run >= fence.length
                    && text[run..].trim().is_empty()
                {
                    self.open = None;
                }
                return true;
            }
            // Leaving the list item also ends its fence.
            self.open = None;
        }
        while self.items.last().is_some_and(|&item| column < item) {
            self.items.pop();
        }
        let mut bullet = false;
        while column <= self.items.last().unwrap_or(&0) + 3
            && let Some(width) = list_marker_width(text)
        {
            bullet = true;
            column += width;
            text = &text[width..];
            self.items.push(column);
        }
        let item = self.items.last().copied().unwrap_or(0);
        if column > item + 3 {
            return false;
        }
        let Some(marker) = text.chars().next().filter(|&c| c == '`' || c == '~') else {
            return false;
        };
        let length = count(text, marker);
        if length < 3 || (marker == '`' && text[length..].contains('`')) {
            return false;
        }
        self.open = Some(Fence {
            marker,
            length,
            column: item,
        });
        !bullet
    }
}

/// Tidy a release whose source has no name to strip.
#[cfg(test)]
pub fn tidy_release(release: &Release) -> TidyNotes {
    tidy_release_with_source(release, None)
}

/// Produce an on-the-fly tidied view of a stored release using its source display name
/// to normalise version-only release titles.
pub fn tidy_release_with_source(release: &Release, source_name: Option<&str>) -> TidyNotes {
    let mut notes = tidy_article(
        &release.body_markdown,
        &release.title,
        release.version.as_deref(),
        Some(&release.url),
        release.github_body_at_limit,
        source_name,
        (!release.published_at_estimated).then(|| {
            jiff::tz::Offset::UTC
                .to_datetime(release.published_at.0)
                .date()
        }),
    );
    notes.title =
        diffwire_core::tidy_title(&release.title, source_name, release.version.as_deref());
    notes
}

/// Tidy Markdown on its own.
#[cfg(test)]
pub fn tidy_markdown(markdown: &str, title: &str, version: Option<&str>) -> TidyNotes {
    tidy_article(markdown, title, version, None, false, None, None)
}

fn article_content(markdown: &str, title: &str, url: Option<&str>) -> String {
    static CONTROLS: OptRegex = LazyLock::new(|| compile(r"<span data-control>.*?</span>"));
    static POST: OptRegex = LazyLock::new(|| {
        compile(
            r"^The post \[(.+?)\]\((https://[^ ]+?)\) appeared first on \[[^]]+\]\(https://[^ )]+\)\.?$",
        )
    });
    let mut fence = FenceState::default();
    let mut lines = Vec::new();
    let mut last = None;
    for raw in markdown.lines() {
        if fence.step(raw) {
            lines.push(raw.to_owned());
            last = None;
            continue;
        }
        let mut line = raw.replace('\u{200b}', "");
        if let Some(re) = CONTROLS.as_ref() {
            line = re.replace_all(&line, "").into_owned();
        }
        if line.contains("[](") && line.contains('#') {
            // Use Markdown spans so link titles and parentheses in fragments are safe.
            let links = pulldown_cmark::Parser::new(&line)
                .into_offset_iter()
                .filter_map(|(event, span)| {
                    if let pulldown_cmark::Event::Start(pulldown_cmark::Tag::Link {
                        dest_url, ..
                    }) = event
                        && dest_url.contains('#')
                        && line[span.clone()].starts_with("[](")
                    {
                        return Some(span);
                    }
                    None
                })
                .collect::<Vec<_>>();
            for span in links.into_iter().rev() {
                line.replace_range(span, "");
            }
        }
        if !line.trim().is_empty() {
            last = Some(lines.len());
        }
        lines.push(line);
    }
    if let Some(i) = last
        && let Some(caps) = POST.as_ref().and_then(|re| re.captures(lines[i].trim()))
        && caps[1].trim() == title.trim()
        && Some(&caps[2]) == url
    {
        lines.remove(i);
    }
    lines.join("\n")
}

fn strip_publication_day(content: &str, published: Option<jiff::civil::Date>) -> &str {
    let Some(day) = published else { return content };
    let first = content.trim_start_matches('\n');
    let (line, rest) = first.split_once('\n').unwrap_or((first, ""));
    let label = parse_atx_heading(line)
        .map(|(_, text)| text)
        .unwrap_or_else(|| line.to_owned());
    if label == day.to_string() {
        rest
    } else {
        content
    }
}

fn tidy_article(
    markdown: &str,
    title: &str,
    version: Option<&str>,
    url: Option<&str>,
    github_body_at_limit: bool,
    source_name: Option<&str>,
    published: Option<jiff::civil::Date>,
) -> TidyNotes {
    let display_title = diffwire_core::tidy_title(title, None, version);
    let normalized = normalize_structure(markdown);
    if normalized.trim().is_empty() {
        return TidyNotes {
            title: display_title,
            ..TidyNotes::default()
        };
    }

    let content = article_content(&normalized, title, url);
    let content = strip_publication_day(&content, published);
    let extracted = extract_sections_and_credits(content);
    let cleaned = finalize_markdown(&extracted.body_lines, title, version);

    let (credits_markdown, contributor_count) =
        build_credits(&extracted.credit_lines, &extracted.inline_handles);

    let structured = classify::structure_lines(&cleaned, source_name);

    let cosmetic_baseline = cosmetic_only(&normalized, title, version);
    let has_changes = credits_markdown.is_some()
        || cleaned != cosmetic_baseline
        || structured.differs_from_baseline(&cosmetic_baseline);

    TidyNotes {
        title: display_title,
        partial_changes: if github_body_at_limit {
            classify::partial_changes(markdown, &structured.sections)
        } else {
            None
        },
        sections: structured.sections,
        footer_markdown: structured.footer_markdown,
        credits_markdown,
        contributor_count,
        has_changes,
    }
}

/// Apply only cosmetic normalisation (whitespace, bullet markers, heading levels,
/// and stripping a duplicate leading title/version heading) to decide whether tidying
/// made a meaningful content difference worth a "Show original" toggle.
fn cosmetic_only(normalized: &str, title: &str, version: Option<&str>) -> String {
    let mut lines: Vec<String> = normalized.lines().map(str::to_owned).collect();
    strip_redundant_leading_heading(&mut lines, title, version);
    lines = normalize_heading_levels(lines);
    normalize_spacing(lines)
}

/// Normalise line endings, Setext headings, ATX heading spacing, and unordered list markers.
fn normalize_structure(raw: &str) -> String {
    let unified = raw.replace("\r\n", "\n").replace('\r', "\n");
    let raw_lines: Vec<&str> = unified.lines().collect();
    let mut out: Vec<String> = Vec::with_capacity(raw_lines.len());
    let mut fence = FenceState::default();
    let mut i = 0;

    while i < raw_lines.len() {
        let line = raw_lines[i];
        if fence.step(line) {
            out.push(line.to_owned());
            i += 1;
            continue;
        }
        let trimmed_end = line.trim_end_matches([' ', '\t']);

        // Convert Setext headings (Heading\n=== or Heading\n---) to ATX.
        if i + 1 < raw_lines.len() && is_setext_candidate(trimmed_end) {
            let next = raw_lines[i + 1].trim_end_matches([' ', '\t']);
            if is_match(&SETEXT_H1, next) {
                out.push(format!("# {}", trimmed_end.trim()));
                i += 2;
                continue;
            }
            if is_match(&SETEXT_H2, next) {
                out.push(format!("## {}", trimmed_end.trim()));
                i += 2;
                continue;
            }
        }

        if let Some((level, text)) = parse_atx_heading(trimmed_end) {
            let hashes = "#".repeat(usize::from(level));
            out.push(format!("{hashes} {}", text.trim()));
        } else if is_match(&HR_LINE, trimmed_end) {
            out.push("---".into());
        } else if let Some(caps) = UNORDERED_LIST
            .as_ref()
            .and_then(|re| re.captures(trimmed_end))
        {
            let indent = caps.get(1).map_or("", |m| m.as_str());
            let rest = caps.get(2).map_or("", |m| m.as_str()).trim_start();
            out.push(format!("{indent}- {rest}"));
        } else {
            out.push(trimmed_end.to_owned());
        }
        i += 1;
    }

    out.join("\n")
}

fn is_setext_candidate(line: &str) -> bool {
    let t = line.trim();
    if t.is_empty() {
        return false;
    }
    !t.starts_with('#')
        && !t.starts_with('>')
        && !t.starts_with('|')
        && !is_match(&HR_LINE, line)
        && !is_match(&UNORDERED_LIST, line)
        && !is_match(&ORDERED_LIST, line)
}

fn is_match(re: &OptRegex, text: &str) -> bool {
    re.as_ref().is_some_and(|r| r.is_match(text))
}

fn parse_atx_heading(line: &str) -> Option<(u8, String)> {
    let caps = ATX_HEADING.as_ref()?.captures(line)?;
    let level = caps.get(1)?.as_str().len().min(6) as u8;
    let text = caps.get(2)?.as_str().trim().to_owned();
    Some((level, text))
}

fn parse_bold_heading(line: &str) -> Option<String> {
    let t = line.trim();
    let caps = BOLD_STANDALONE.as_ref()?.captures(t)?;
    let inner = caps.get(1)?.as_str().trim();
    // Avoid matching a line that has multiple bold spans like "**v1.0** · **5 fixes**".
    if inner.contains("**") || inner.contains("__") {
        return None;
    }
    Some(inner.to_owned())
}

fn normalize_heading_label(raw: &str) -> String {
    let plain = strip_inline_markdown(raw);
    let no_count = COUNT_SUFFIX
        .as_ref()
        .map_or_else(|| plain.clone(), |re| re.replace(&plain, "").into_owned());
    no_count
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == ' ' || c == '-' {
                c.to_ascii_lowercase()
            } else {
                ' '
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn is_clutter_section_heading(label: &str) -> bool {
    matches!(
        normalize_heading_label(label).as_str(),
        "recent releases"
            | "previous releases"
            | "earlier releases"
            | "earlier releases today"
            | "other releases"
            | "past releases"
            | "older releases"
            | "prior releases"
            | "release history"
    )
}

fn is_credit_section_heading(label: &str) -> bool {
    matches!(
        normalize_heading_label(label).as_str(),
        "new contributors"
            | "new contributor"
            | "contributors"
            | "contributor"
            | "first-time contributors"
            | "first time contributors"
            | "thanks"
            | "thank you"
            | "special thanks"
            | "acknowledgements"
            | "acknowledgments"
            | "credits"
    )
}

fn is_full_changelog_line(line: &str) -> bool {
    is_match(&FULL_CHANGELOG_LINE, line.trim())
}

fn has_https_link(line: &str) -> bool {
    line.contains("https://")
}

fn is_dead_ui_boilerplate(line: &str) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() || has_https_link(trimmed) {
        return false;
    }
    if is_match(&COUNT_STUB_LINE, trimmed) {
        return true;
    }
    let norm = normalize_heading_label(trimmed);
    matches!(
        norm.as_str(),
        "view details"
            | "show more"
            | "read more"
            | "full release on github"
            | "view full changelog"
            | "full changelog"
            | "auto-generated release notes"
    )
}

fn has_valid_handle_boundary(text: &str, end: usize) -> bool {
    !matches!(
        text.as_bytes().get(end),
        Some(b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_' | b'/' | b'-')
    )
}

fn strip_at_handles(text: &str) -> (String, bool) {
    let Some(re) = AT_HANDLE.as_ref() else {
        return (text.to_owned(), false);
    };
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    let mut found = false;
    for caps in re.captures_iter(text) {
        let Some(full) = caps.get(0) else {
            continue;
        };
        if !has_valid_handle_boundary(text, full.end()) {
            continue;
        }
        found = true;
        out.push_str(&text[last..full.start()]);
        if let Some(lead) = caps.get(1) {
            out.push_str(lead.as_str());
        }
        out.push(' ');
        last = full.end();
    }
    out.push_str(&text[last..]);
    (out, found)
}

/// The byte ranges of a line's inline code, in order.
fn inline_code_spans(line: &str) -> Vec<std::ops::Range<usize>> {
    let bytes = line.as_bytes();
    let run_end = |start: usize| {
        start
            + bytes[start..]
                .iter()
                .take_while(|&&byte| byte == b'`')
                .count()
    };
    let mut runs = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let end = run_end(i);
        if end > i {
            runs.push(i..end);
        }
        i = end + 1;
    }
    // CommonMark: a run closes at the next run of exactly the same length.
    let mut later: HashMap<usize, Vec<usize>> = HashMap::new();
    for (index, run) in runs.iter().enumerate().rev() {
        later.entry(run.len()).or_default().push(index);
    }
    let mut spans = Vec::new();
    let mut index = 0;
    while let Some(open) = runs.get(index) {
        let close = later.get_mut(&open.len()).and_then(|same| {
            while same.last().is_some_and(|&other| other <= index) {
                same.pop();
            }
            same.last().copied()
        });
        match close {
            Some(close) => {
                spans.push(open.start..runs[close].end);
                index = close + 1;
            }
            None => index += 1,
        }
    }
    spans
}

fn in_spans(spans: &[std::ops::Range<usize>], target: usize) -> bool {
    let next = spans.partition_point(|span| span.end <= target);
    spans.get(next).is_some_and(|span| span.contains(&target))
}

fn is_inside_inline_code(line: &str, target: usize) -> bool {
    in_spans(&inline_code_spans(line), target)
}

fn is_avatar_or_handle_only_line(line: &str, allow_bare_handles: bool) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return false;
    }
    let stripped = trimmed.strip_prefix("- ").unwrap_or(trimmed).trim();
    if stripped.is_empty() {
        return false;
    }
    // Check if the line contains credit tokens and nothing meaningful remains after stripping them.
    // Outside an explicit Contributors section, require an avatar/GitHub profile link so bare
    // feature bullets like "- @mentions" or "- @plugin-creator" are never misclassified.
    let mut had_credit_token = false;
    let mut rest = stripped.to_owned();

    if let Some(re) = LINKED_AVATAR.as_ref()
        && re.is_match(&rest)
    {
        had_credit_token = true;
        rest = re.replace_all(&rest, " ").into_owned();
    }
    if let Some(re) = BARE_IMAGE.as_ref()
        && re.is_match(&rest)
    {
        if rest.contains("avatars.githubusercontent.com") || rest.contains("contrib.rocks") {
            had_credit_token = true;
        }
        rest = re.replace_all(&rest, " ").into_owned();
    }
    if let Some(re) = GITHUB_PROFILE_LINK.as_ref()
        && re.is_match(&rest)
    {
        had_credit_token = true;
        rest = re.replace_all(&rest, " ").into_owned();
    }
    if allow_bare_handles || had_credit_token {
        let (after_at, found_at) = strip_at_handles(&rest);
        if found_at {
            if allow_bare_handles {
                had_credit_token = true;
            }
            rest = after_at;
        }
    }
    if !had_credit_token {
        return false;
    }
    let leftover: String = rest
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase();
    leftover.is_empty()
        || matches!(
            leftover.as_str(),
            "and" | "by" | "with" | "madewithcontribrocks"
        )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SectionMode {
    Normal,
    DropClutter { level: Option<u8> },
    Credits { level: Option<u8> },
}

struct Extracted {
    body_lines: Vec<String>,
    credit_lines: Vec<String>,
    inline_handles: Vec<String>,
}

fn extract_sections_and_credits(normalized: &str) -> Extracted {
    let lines: Vec<&str> = normalized.lines().collect();
    let mut body_lines: Vec<String> = Vec::with_capacity(lines.len());
    let mut credit_lines: Vec<String> = Vec::new();
    let mut inline_handles: Vec<String> = Vec::new();
    let mut mode = SectionMode::Normal;
    let mut fence = FenceState::default();

    for (idx, &line) in lines.iter().enumerate() {
        if fence.step(line) {
            match mode {
                SectionMode::Normal => body_lines.push(line.to_owned()),
                SectionMode::DropClutter { .. } => {}
                SectionMode::Credits { .. } => credit_lines.push(line.to_owned()),
            }
            continue;
        }

        // Handle ATX headings transitioning sections.
        if let Some((level, heading_text)) = parse_atx_heading(line) {
            match mode {
                SectionMode::DropClutter { level: Some(prev) }
                | SectionMode::Credits { level: Some(prev) }
                    if level <= prev =>
                {
                    mode = SectionMode::Normal;
                }
                SectionMode::DropClutter { level: None } | SectionMode::Credits { level: None } => {
                    mode = SectionMode::Normal;
                }
                _ => {}
            }

            if mode == SectionMode::Normal {
                if is_clutter_section_heading(&heading_text) {
                    mode = SectionMode::DropClutter { level: Some(level) };
                    continue;
                }
                if is_credit_section_heading(&heading_text) {
                    mode = SectionMode::Credits { level: Some(level) };
                    continue;
                }
            }
        } else if let Some(bold_text) = parse_bold_heading(line) {
            if is_clutter_section_heading(&bold_text) {
                mode = SectionMode::DropClutter { level: None };
                continue;
            }
            if is_credit_section_heading(&bold_text) {
                mode = SectionMode::Credits { level: None };
                continue;
            }
            if matches!(
                mode,
                SectionMode::DropClutter { level: None } | SectionMode::Credits { level: None }
            ) {
                mode = SectionMode::Normal;
            }
        } else if matches!(
            mode,
            SectionMode::DropClutter { level: None } | SectionMode::Credits { level: None }
        ) && is_match(&HR_LINE, line)
        {
            mode = SectionMode::Normal;
            continue;
        } else if mode == SectionMode::Normal {
            // Plain text line like "Recent releases" (e.g. from <summary>Recent releases</summary>)
            // followed by a list or blank line + list.
            let next_non_empty = lines[idx + 1..]
                .iter()
                .copied()
                .find(|l| !l.trim().is_empty());
            if next_non_empty
                .is_some_and(|n| is_match(&UNORDERED_LIST, n) || is_match(&ORDERED_LIST, n))
            {
                if is_clutter_section_heading(line) {
                    mode = SectionMode::DropClutter { level: None };
                    continue;
                }
                if is_credit_section_heading(line) {
                    mode = SectionMode::Credits { level: None };
                    continue;
                }
            }
        }

        // Inside Credits mode, a Full Changelog line ends the Credits block so a real
        // compare link remains in the main notes.
        if matches!(mode, SectionMode::Credits { .. }) && is_full_changelog_line(line) {
            mode = SectionMode::Normal;
        }

        match mode {
            SectionMode::DropClutter { .. } => continue,
            SectionMode::Credits { .. } => {
                if !line.trim().is_empty() && !is_match(&HR_LINE, line) {
                    credit_lines.push(line.to_owned());
                }
                continue;
            }
            SectionMode::Normal => {}
        }

        // Normal mode line checks.
        if is_full_changelog_line(line) {
            if has_https_link(line) {
                // A heading containing only the compare link would otherwise
                // be pruned as an empty section.
                body_lines.push(
                    parse_atx_heading(line).map_or_else(|| line.to_owned(), |(_, text)| text),
                );
                continue;
            }
            // Keep a "Full Changelog" section heading when followed by change bullets;
            // drop standalone dead compare lines like "**Full Changelog**: v0.1...v0.2".
            let followed_by_list = lines[idx + 1..]
                .iter()
                .copied()
                .find(|l| !l.trim().is_empty())
                .is_some_and(|n| is_match(&UNORDERED_LIST, n) || is_match(&ORDERED_LIST, n));
            if followed_by_list && !line.contains("...") {
                body_lines.push(line.to_owned());
            }
            continue;
        }
        if is_dead_ui_boilerplate(line) {
            continue;
        }
        if is_match(&FIRST_CONTRIBUTION, line.trim())
            || is_match(&STANDALONE_CREDIT_PREFIX, line.trim())
            || (is_match(&STANDALONE_CREDIT_LABEL, line.trim())
                && !extract_handles(line).is_empty())
            || is_avatar_or_handle_only_line(line, false)
        {
            credit_lines.push(line.to_owned());
            continue;
        }

        if let Some(caps) = DETAILED_THANKS.as_ref().and_then(|re| re.captures(line))
            && let (Some(suffix), Some(pr), Some(detail)) =
                (caps.get(0), caps.name("pr"), caps.name("detail"))
            && !is_inside_inline_code(line, suffix.start())
        {
            credit_lines.push(detail.as_str().to_owned());
            body_lines.push(format!("{}({})", &line[..suffix.start()], pr.as_str()));
            continue;
        }

        // Strip trailing inline author credits (e.g. "by @user in #123", "(@user)", or
        // Codex trailing "[@user](https://github.com/user)") while preserving the change item and PR link.
        let (cleaned_line, found_handles) = strip_inline_credit_suffix(line);
        if !found_handles.is_empty() {
            inline_handles.extend(found_handles);
            // If stripping left an empty bullet (a standalone credit line), drop the empty bullet.
            let remainder = cleaned_line
                .trim()
                .strip_prefix("- ")
                .unwrap_or(cleaned_line.trim())
                .trim();
            if remainder.is_empty() {
                continue;
            }
            body_lines.push(cleaned_line);
        } else {
            body_lines.push(line.to_owned());
        }
    }

    Extracted {
        body_lines,
        credit_lines,
        inline_handles,
    }
}

/// A handle as GitHub shows it, from note text or a profile address. Apps are bots.
fn normalize_handle(raw: &str) -> String {
    let handle = raw
        .trim_start_matches('@')
        .replace('\\', "")
        .replace("%5B", "[")
        .replace("%5b", "[")
        .replace("%5D", "]")
        .replace("%5d", "]");
    let app = handle.strip_prefix("apps/");
    match app.or_else(|| handle.strip_suffix("[bot]")) {
        Some(app) => format!("{}[bot]", app.trim_end_matches("[bot]")),
        None => handle,
    }
}

/// A link to an account's page. A bot's page is that of its app.
fn profile_link(handle: &str) -> String {
    let handle = normalize_handle(handle);
    let page = match handle.strip_suffix("[bot]") {
        Some(app) => format!("apps/{app}"),
        None => handle.clone(),
    };
    format!("[@{handle}](https://github.com/{page})")
}

fn format_pr_ref(pr_ref: &str) -> String {
    let trimmed = pr_ref.trim();
    if trimmed.starts_with('[') {
        return format!("({trimmed})");
    }
    if trimmed.starts_with("https://github.com/")
        && let Some((_, num)) = trimmed.rsplit_once('/')
        && !num.is_empty()
        && num.bytes().all(|b| b.is_ascii_digit())
    {
        return format!("([#{num}]({trimmed}))");
    }
    format!("({trimmed})")
}

/// Extract handles from a Codex-style trailing author link suffix only when every
/// markdown link is an explicit `[@handle](https://github.com/handle)` self-link.
fn extract_explicit_author_links(suffix: &str) -> Vec<String> {
    let Some(re) = EXPLICIT_AUTHOR_LINK.as_ref() else {
        return Vec::new();
    };
    let mut handles = Vec::new();
    let mut seen = HashSet::new();
    for caps in re.captures_iter(suffix) {
        let label_handle = normalize_handle(&caps[1]);
        let url_handle = normalize_handle(&format!("{}{}", &caps[2], &caps[3]));
        let label_base = label_handle.strip_suffix("[bot]").unwrap_or(&label_handle);
        let url_base = url_handle.strip_suffix("[bot]").unwrap_or(&url_handle);
        if !label_handle.eq_ignore_ascii_case(&url_handle)
            && !label_base.eq_ignore_ascii_case(url_base)
        {
            return Vec::new();
        }
        let handle = if url_handle.ends_with("[bot]") {
            url_handle
        } else {
            label_handle
        };
        if seen.insert(handle.to_ascii_lowercase()) {
            handles.push(handle);
        }
    }
    handles
}

/// Strip trailing inline credit suffixes outside inline code spans while always
/// keeping the change text and any PR link. Returns the cleaned line and extracted handles.
fn strip_inline_credit_suffix(line: &str) -> (String, Vec<String>) {
    let trimmed = line.trim_end();
    if trimmed.is_empty() {
        return (line.to_owned(), Vec::new());
    }
    let mut current = trimmed.to_owned();
    let mut handles = Vec::new();

    if let Some(caps) = THANKS_BEFORE_PR.as_ref().and_then(|re| re.captures(line))
        && let (Some(suffix), Some(handle), Some(pr)) = (caps.get(0), caps.get(1), caps.get(2))
        && !is_inside_inline_code(line, suffix.start())
    {
        handles.push(handle.as_str().to_owned());
        current = format!("{} {}", &line[..suffix.start()], pr.as_str());
    }

    // Changesets credit contributors between the commit link and the change.
    static THANKS: OptRegex = LazyLock::new(|| {
        compile(&format!(
            r"\) Thanks \[@({GH_USER})\]\({GH_PROFILE_URL}\)! - "
        ))
    });
    if current.contains("/commit/")
        && let Some(caps) = THANKS.as_ref().and_then(|re| re.captures(&current))
        && let Some(span) = caps.get(0)
    {
        handles.push(caps[1].to_owned());
        current.replace_range(span.range(), ") - ");
    }

    if let Some(suffix) = GROUPED_CREDITS.as_ref().and_then(|re| re.find(&current))
        && !is_inside_inline_code(&current, suffix.start())
        && let Some(refs) = SHORT_REF.as_ref()
    {
        let numbers: Vec<_> = refs
            .find_iter(suffix.as_str())
            .map(|m| m.as_str())
            .collect();
        if numbers.len() > 1 {
            handles.extend(extract_handles(suffix.as_str()));
            current = format!(
                "{} ({})",
                current[..suffix.start()].trim_end(),
                numbers.join(", ")
            );
        }
    }

    for _ in 0..4 {
        let mut matched = false;

        // 1. "(<PR link or #123> by @user)" — check before TRAILING_BY_CREDIT so the
        //    opening parenthesis and PR reference are matched together.
        // 2. "by @user [in <PR link or #123> | (<PR link or #123>)]"
        for re_opt in [&TRAILING_PAREN_PR_BY, &TRAILING_BY_CREDIT] {
            let Some(re) = re_opt.as_ref() else {
                continue;
            };
            let Some(caps) = re.captures(&current) else {
                continue;
            };
            let Some(m) = caps.get(0) else {
                continue;
            };
            if is_inside_inline_code(&current, m.start()) {
                continue;
            }
            let suffix = m.as_str();
            let suffix_handles = extract_handles(suffix);
            if suffix_handles.is_empty() {
                continue;
            }
            let pr = caps
                .name("pr")
                .or_else(|| caps.name("paren_pr"))
                .map(|p| p.as_str().to_owned());
            handles.extend(suffix_handles);
            let mut next = current[..m.start()]
                .trim_end_matches([' ', '\t', ',', ';', '—', '–'])
                .to_owned();
            let has_body = !next
                .trim()
                .strip_prefix("- ")
                .unwrap_or(next.trim())
                .trim_matches(['-', ' '])
                .is_empty();
            if has_body {
                if let Some(pr_ref) = pr {
                    next.push(' ');
                    next.push_str(&format_pr_ref(&pr_ref));
                } else if trimmed.ends_with('.')
                    && !next.ends_with(['.', '!', '?', ')', '`', ']'])
                    && !next.trim_end().ends_with('-')
                {
                    next.push('.');
                }
            }
            current = next;
            matched = true;
            break;
        }
        if matched {
            continue;
        }

        // 3. Trailing parenthesized handle(s): "(@user)" or "([@user](https://github.com/user))"
        if let Some(re) = TRAILING_PAREN_AUTHOR.as_ref()
            && let Some(m) = re.find(&current)
            && !is_inside_inline_code(&current, m.start())
        {
            let suffix_handles = extract_handles(m.as_str());
            if !suffix_handles.is_empty() {
                handles.extend(suffix_handles);
                let mut next = current[..m.start()]
                    .trim_end_matches([' ', '\t', ',', ';', '—', '–'])
                    .to_owned();
                if trimmed.ends_with('.')
                    && !next.ends_with(['.', '!', '?', ')', '`', ']'])
                    && !next.trim().is_empty()
                    && !next.trim_end().ends_with('-')
                {
                    next.push('.');
                }
                current = next;
                continue;
            }
        }

        // 4. Codex-style trailing author link(s): "[@alice-dev](https://github.com/alice-dev)"
        if let Some(re) = TRAILING_AUTHOR_LINK.as_ref()
            && let Some(m) = re.find(&current)
            && !is_inside_inline_code(&current, m.start())
        {
            let suffix_handles = extract_explicit_author_links(m.as_str());
            if !suffix_handles.is_empty() {
                handles.extend(suffix_handles);
                let mut next = current[..m.start()]
                    .trim_end_matches([' ', '\t', ',', ';', '—', '–'])
                    .to_owned();
                if trimmed.ends_with('.')
                    && !next.ends_with(['.', '!', '?', ')', '`', ']'])
                    && !next.trim().is_empty()
                    && !next.trim_end().ends_with('-')
                {
                    next.push('.');
                }
                current = next;
                continue;
            }
        }

        break;
    }

    (current, handles)
}

fn extract_handles(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let code = inline_code_spans(text);
    let mut push = |handle: &str| {
        let clean = normalize_handle(handle);
        if clean.is_empty() {
            return;
        }
        let key = clean.to_ascii_lowercase();
        if seen.insert(key) {
            out.push(clean);
        }
    };

    if let Some(re) = GITHUB_PROFILE_LINK.as_ref() {
        for caps in re.captures_iter(text) {
            if let Some(full) = caps.get(0)
                && !in_spans(&code, full.start())
            {
                push(&format!("{}{}", &caps[1], &caps[2]));
            }
        }
    }
    if let Some(re) = AT_HANDLE.as_ref() {
        for caps in re.captures_iter(text) {
            if let (Some(full), Some(m)) = (caps.get(0), caps.get(2))
                && has_valid_handle_boundary(text, full.end())
                && !in_spans(&code, m.start())
            {
                push(m.as_str());
            }
        }
    }
    out
}

fn finalize_markdown(raw_lines: &[String], title: &str, version: Option<&str>) -> String {
    let mut lines = raw_lines.to_vec();

    // 1. Strip redundant leading heading duplicating release title or version.
    strip_redundant_leading_heading(&mut lines, title, version);

    // 2. Drop pasted release-list dumps (2+ "<name> [status] <tag> <ISO-8601 UTC>" rows),
    //    both tab-separated multi-line runs and space-flattened single paragraphs.
    lines = strip_release_list_dumps(lines);

    // 3. Deduplicate consecutive identical non-empty lines outside code fences.
    lines = dedup_consecutive_lines(lines);

    // 4. Prune headings that have no content underneath them.
    lines = prune_empty_headings(lines);

    // 5. Normalise heading levels so the highest-rank heading becomes H2 (##).
    lines = normalize_heading_levels(lines);

    // 6. Normalise blank lines and trim leading/trailing dividers.
    let result = normalize_spacing(lines);

    // 7. If only a lone title/version/generic label line remains (e.g. heading-only upstream note
    //    or unhydrated count stub), treat the tidy body as empty so the reader shows a clean notice.
    if is_stub_only_body(&result, title, version) {
        return String::new();
    }
    result
}

fn is_plausible_release_tag(token: &str) -> bool {
    let bytes = token.as_bytes();
    if bytes.is_empty() || bytes.len() > 64 {
        return false;
    }
    if !bytes
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || b"._/+-".contains(b))
    {
        return false;
    }
    if matches!(bytes[0], b'.' | b'-' | b'/')
        || matches!(bytes[bytes.len() - 1], b'.' | b'-' | b'/')
    {
        return false;
    }
    let has_digit = bytes.iter().any(u8::is_ascii_digit);
    if !has_digit {
        return false;
    }
    let has_sep = bytes.iter().any(|b| b".-/".contains(b));
    let starts_with_prefix = matches!(bytes[0], b'v' | b'V' | b'r' | b'R')
        && bytes.get(1).is_some_and(u8::is_ascii_digit);
    has_sep || starts_with_prefix
}

fn is_release_status_badge(token: &str) -> bool {
    matches!(
        token.to_ascii_lowercase().as_str(),
        "latest" | "pre-release" | "prerelease" | "draft"
    )
}

fn is_valid_release_row_prefix(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.starts_with(['.', ',', ';', ':', ')', ']'])
        || trimmed.contains("](")
    {
        return false;
    }
    if trimmed.contains('\t') {
        let cells: Vec<&str> = trimmed
            .split('\t')
            .map(str::trim)
            .filter(|cell| !cell.is_empty())
            .collect();
        if !(2..=3).contains(&cells.len()) {
            return false;
        }
        let tag = cells[cells.len() - 1];
        if tag.contains(char::is_whitespace) || !is_plausible_release_tag(tag) {
            return false;
        }
        if cells.len() == 3 && !is_release_status_badge(cells[1]) {
            return false;
        }
        let name_words: Vec<&str> = cells[0].split_whitespace().collect();
        return (1..=12).contains(&name_words.len())
            && !name_words.iter().any(|w| w.ends_with(['.', '?', '!']));
    }

    let mut tokens: Vec<&str> = trimmed.split_whitespace().collect();
    if tokens.len() < 2 {
        return false;
    }
    let tag = tokens.pop().unwrap_or_default();
    if !is_plausible_release_tag(tag) {
        return false;
    }
    if tokens
        .last()
        .is_some_and(|tok| is_release_status_badge(tok))
    {
        tokens.pop();
    }
    (1..=12).contains(&tokens.len()) && !tokens.iter().any(|w| w.ends_with(['.', '?', '!']))
}

/// Returns `Some(row_count)` if `text` consists strictly of one or more
/// `<name> [Latest|Pre-release|Draft] <tag> <ISO-8601 UTC timestamp>` rows.
fn count_release_list_rows(text: &str) -> Option<usize> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    let re = ISO_UTC_TS.as_ref()?;
    let matches: Vec<_> = re.find_iter(trimmed).collect();
    if matches.is_empty() || matches.last()?.end() != trimmed.len() {
        return None;
    }
    let mut cursor = 0;
    for m in &matches {
        if !is_valid_release_row_prefix(&trimmed[cursor..m.start()]) {
            return None;
        }
        cursor = m.end();
    }
    Some(matches.len())
}

fn is_release_list_block(block: &[String]) -> bool {
    if block.is_empty() {
        return false;
    }
    // Multi-line run where every line is 1+ release-list rows (2+ rows total).
    let mut line_total = 0usize;
    let mut all_lines_match = true;
    for line in block {
        match count_release_list_rows(line) {
            Some(count) => line_total += count,
            None => {
                all_lines_match = false;
                break;
            }
        }
    }
    if all_lines_match && line_total >= 2 {
        return true;
    }
    // Single paragraph (possibly soft-wrapped) flattened to space-separated rows (2+ rows).
    let joined = block.iter().map(|l| l.trim()).collect::<Vec<_>>().join(" ");
    count_release_list_rows(&joined).is_some_and(|count| count >= 2)
}

fn strip_release_list_dumps(lines: Vec<String>) -> Vec<String> {
    let mut out = Vec::with_capacity(lines.len());
    let mut block: Vec<String> = Vec::new();
    let mut fence = FenceState::default();

    let flush = |block: &mut Vec<String>, out: &mut Vec<String>| {
        if block.is_empty() {
            return;
        }
        if !is_release_list_block(block) {
            out.append(block);
        } else {
            block.clear();
        }
    };

    for line in lines {
        if fence.step(&line) {
            flush(&mut block, &mut out);
            out.push(line);
            continue;
        }
        let trimmed = line.trim();
        let is_boundary = trimmed.is_empty()
            || parse_atx_heading(&line).is_some()
            || is_match(&HR_LINE, &line)
            || is_match(&UNORDERED_LIST, &line)
            || is_match(&ORDERED_LIST, &line)
            || trimmed.starts_with('>');
        if is_boundary {
            flush(&mut block, &mut out);
            out.push(line);
        } else {
            block.push(line);
        }
    }
    flush(&mut block, &mut out);
    out
}

fn matches_title_or_version(label: &str, title: &str, version: Option<&str>) -> bool {
    let norm_label = normalize_heading_label(label);
    if norm_label.is_empty() {
        return false;
    }
    let norm_title = normalize_heading_label(title);
    let matches_title = !norm_title.is_empty() && norm_label == norm_title;
    if let Some(known) = version.and_then(diffwire_core::canonical_version) {
        let cleaned = diffwire_core::tidy_title(label, None, version);
        if cleaned == known
            || (cleaned != label && cleaned == diffwire_core::tidy_title(title, None, version))
        {
            return true;
        }
    }
    let matches_version = version.is_some_and(|v| {
        let nv = normalize_heading_label(v);
        !nv.is_empty()
            && (norm_label == nv
                || norm_label == format!("v{nv}")
                || norm_label == format!("release {nv}")
                || norm_label == format!("release v{nv}"))
    });
    matches_title || matches_version
}

fn is_stub_only_body(body: &str, title: &str, version: Option<&str>) -> bool {
    let non_empty: Vec<&str> = body
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if non_empty.is_empty() {
        return true;
    }
    non_empty.iter().all(|line| {
        let text = parse_atx_heading(line)
            .map(|(_, heading)| heading)
            .unwrap_or_else(|| (*line).to_owned());
        is_generic_section_heading(&text) || matches_title_or_version(&text, title, version)
    })
}

fn strip_redundant_leading_heading(lines: &mut Vec<String>, title: &str, version: Option<&str>) {
    let Some(first_idx) = lines.iter().position(|l| !l.trim().is_empty()) else {
        return;
    };
    let Some((_, heading_text)) = parse_atx_heading(&lines[first_idx]) else {
        return;
    };
    if matches_title_or_version(&heading_text, title, version) {
        lines.remove(first_idx);
    }
}

fn dedup_consecutive_lines(lines: Vec<String>) -> Vec<String> {
    let mut out = Vec::with_capacity(lines.len());
    let mut fence = FenceState::default();
    let mut prev_non_empty: Option<String> = None;

    for line in lines {
        if fence.step(&line) {
            prev_non_empty = None;
            out.push(line);
            continue;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            out.push(line);
            continue;
        }
        let key = trimmed.to_ascii_lowercase();
        if prev_non_empty.as_deref() == Some(key.as_str()) {
            continue;
        }
        prev_non_empty = Some(key);
        out.push(line);
    }
    out
}

fn prune_empty_headings(mut lines: Vec<String>) -> Vec<String> {
    loop {
        let mut fence = FenceState::default();
        let mut in_fence_flags = Vec::with_capacity(lines.len());
        for line in &lines {
            in_fence_flags.push(fence.step(line));
        }
        let mut to_remove = vec![false; lines.len()];
        for i in 0..lines.len() {
            if in_fence_flags[i] {
                continue;
            }
            let Some((level, _)) = parse_atx_heading(&lines[i]) else {
                continue;
            };
            let mut has_body = false;
            for j in (i + 1)..lines.len() {
                if in_fence_flags[j] {
                    has_body = true;
                    break;
                }
                let trimmed = lines[j].trim();
                if trimmed.is_empty() || is_match(&HR_LINE, &lines[j]) {
                    continue;
                }
                if let Some((next_level, _)) = parse_atx_heading(&lines[j])
                    && next_level <= level
                {
                    break;
                }
                has_body = true;
                break;
            }
            if !has_body {
                to_remove[i] = true;
            }
        }
        if !to_remove.iter().any(|&r| r) {
            break;
        }
        // Never prune away a substantive single-heading summary (like Orca's headline-only release),
        // but DO prune generic empty section headings (like "Bug fixes" or "What's Changed").
        let keeps_any_content = lines.iter().zip(&to_remove).any(|(line, &drop_it)| {
            !drop_it && !line.trim().is_empty() && !is_match(&HR_LINE, line)
        });
        if !keeps_any_content {
            let all_generic = lines.iter().zip(&to_remove).all(|(line, &drop_it)| {
                if !drop_it {
                    return true;
                }
                parse_atx_heading(line)
                    .is_some_and(|(_, heading)| is_generic_section_heading(&heading))
            });
            if !all_generic {
                break;
            }
        }
        lines = lines
            .into_iter()
            .zip(to_remove)
            .filter_map(|(line, drop_it)| (!drop_it).then_some(line))
            .collect();
    }
    lines
}

fn normalize_heading_levels(lines: Vec<String>) -> Vec<String> {
    let mut fence = FenceState::default();
    let mut min_level: Option<u8> = None;
    for line in &lines {
        if fence.step(line) {
            continue;
        }
        if let Some((level, _)) = parse_atx_heading(line) {
            min_level = Some(min_level.map_or(level, |m| m.min(level)));
        }
    }
    let Some(min_level) = min_level else {
        return lines;
    };
    let delta = 2i16 - i16::from(min_level);
    if delta == 0 {
        return lines;
    }

    let mut fence = FenceState::default();
    lines
        .into_iter()
        .map(|line| {
            if fence.step(&line) {
                return line;
            }
            if let Some((level, text)) = parse_atx_heading(&line) {
                let shifted = (i16::from(level) + delta).clamp(2, 6) as usize;
                format!("{} {text}", "#".repeat(shifted))
            } else {
                line
            }
        })
        .collect()
}

fn normalize_spacing(lines: Vec<String>) -> String {
    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    let mut fence = FenceState::default();
    let mut prev_blank = true;
    let mut prev_hr = false;
    let mut prev_heading = false;

    for line in lines {
        let was_in_fence = fence.in_fence();
        let is_fence_or_inside = fence.step(&line);
        if is_fence_or_inside {
            if !was_in_fence && !out.is_empty() && !prev_blank {
                out.push(String::new());
            }
            out.push(line);
            prev_blank = false;
            prev_hr = false;
            prev_heading = false;
            continue;
        }

        let trimmed = line.trim();
        if trimmed.is_empty() {
            if !prev_blank && !out.is_empty() {
                out.push(String::new());
                prev_blank = true;
            }
            continue;
        }

        if is_match(&HR_LINE, &line) {
            if out.is_empty() || prev_hr || prev_heading {
                continue;
            }
            if !prev_blank {
                out.push(String::new());
            }
            out.push("---".into());
            prev_blank = false;
            prev_hr = true;
            continue;
        }

        let is_heading = parse_atx_heading(&line).is_some();
        if is_heading {
            // Drop any thematic break immediately preceding a heading.
            while out
                .last()
                .is_some_and(|l| l.trim().is_empty() || is_match(&HR_LINE, l))
            {
                out.pop();
            }
            if !out.is_empty() {
                out.push(String::new());
            }
        } else if prev_hr && !prev_blank {
            out.push(String::new());
        }
        out.push(line);
        prev_blank = false;
        prev_hr = false;
        prev_heading = is_heading;

        if is_heading {
            out.push(String::new());
            prev_blank = true;
        }
    }

    // Trim trailing blank lines and trailing horizontal rules.
    while out
        .last()
        .is_some_and(|l| l.trim().is_empty() || is_match(&HR_LINE, l))
    {
        out.pop();
    }
    // Trim leading blank lines and leading horizontal rules.
    let start = out
        .iter()
        .position(|l| !l.trim().is_empty() && !is_match(&HR_LINE, l))
        .unwrap_or(out.len());
    out[start..].join("\n")
}

fn linkify_handles(line: &str) -> String {
    // First convert linked avatar images [![alt](img)](https://github.com/user) to [@user](https://github.com/user).
    let step1 = LINKED_AVATAR.as_ref().map_or_else(
        || line.to_owned(),
        |re| {
            re.replace_all(line, |caps: &regex::Captures<'_>| {
                let url = caps.get(2).map_or("", |m| m.as_str());
                let user = caps.get(3).map_or("", |m| m.as_str());
                format!("[@{user}]({url})")
            })
            .into_owned()
        },
    );

    // Linkify bare @handles outside inline code spans and outside existing markdown links.
    let Some(re) = AT_HANDLE.as_ref() else {
        return step1;
    };
    let mut result = String::with_capacity(step1.len());
    let mut in_code = false;
    let mut bracket_depth: usize = 0;
    let mut paren_after_bracket = false;
    let bytes = step1.as_bytes();
    let mut i = 0;
    let mut seg_start = 0;

    let flush_plain = |segment: &str, out: &mut String| {
        let mut last = 0;
        for caps in re.captures_iter(segment) {
            let (Some(full), Some(lead), Some(handle)) = (caps.get(0), caps.get(1), caps.get(2))
            else {
                continue;
            };
            if !has_valid_handle_boundary(segment, full.end()) {
                continue;
            }
            out.push_str(&segment[last..full.start()]);
            out.push_str(lead.as_str());
            out.push_str(&profile_link(handle.as_str()));
            last = full.end();
        }
        out.push_str(&segment[last..]);
    };

    while i < bytes.len() {
        match bytes[i] {
            // An escaped bracket, as in a bot's name, is not a link's.
            b'\\' if !in_code => i += 1,
            b'`' => {
                if !in_code && bracket_depth == 0 && !paren_after_bracket {
                    flush_plain(&step1[seg_start..i], &mut result);
                    seg_start = i;
                }
                in_code = !in_code;
                if !in_code && bracket_depth == 0 && !paren_after_bracket {
                    result.push_str(&step1[seg_start..=i]);
                    seg_start = i + 1;
                }
            }
            b'[' if !in_code => {
                if bracket_depth == 0 && !paren_after_bracket {
                    flush_plain(&step1[seg_start..i], &mut result);
                    seg_start = i;
                }
                bracket_depth += 1;
            }
            b']' if !in_code && bracket_depth > 0 => {
                bracket_depth -= 1;
                if bracket_depth == 0 && bytes.get(i + 1) == Some(&b'(') {
                    paren_after_bracket = true;
                } else if bracket_depth == 0 {
                    result.push_str(&step1[seg_start..=i]);
                    seg_start = i + 1;
                }
            }
            b')' if !in_code && paren_after_bracket => {
                paren_after_bracket = false;
                result.push_str(&step1[seg_start..=i]);
                seg_start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    if seg_start < step1.len() {
        if in_code || bracket_depth > 0 || paren_after_bracket {
            result.push_str(&step1[seg_start..]);
        } else {
            flush_plain(&step1[seg_start..], &mut result);
        }
    }
    result
}

fn build_credits(credit_lines: &[String], inline_handles: &[String]) -> (Option<String>, u32) {
    let mut seen_handles: HashSet<String> = HashSet::new();
    let mut all_handles: Vec<String> = Vec::new();
    let mut detail_lines: Vec<String> = Vec::new();

    let mut register_handle = |handle: &str| {
        let clean = normalize_handle(handle);
        if clean.is_empty() {
            return false;
        }
        let key = clean.to_ascii_lowercase();
        if seen_handles.insert(key) {
            all_handles.push(clean);
            return true;
        }
        false
    };

    for raw in credit_lines {
        let linked = linkify_handles(raw.trim());
        // Drop decorative unlinked image-only lines (e.g. contrib.rocks banners).
        let without_images = BARE_IMAGE.as_ref().map_or_else(
            || linked.clone(),
            |re| re.replace_all(&linked, "").into_owned(),
        );
        let cleaned = without_images.trim();
        if cleaned.is_empty() {
            continue;
        }
        let line_handles = extract_handles(cleaned);
        for h in &line_handles {
            register_handle(h);
        }
        // If a credit line is just handles/avatars (no extra prose like "made their first contribution"),
        // we fold those handles into the unified handle list instead of duplicating them.
        if !line_handles.is_empty() && is_avatar_or_handle_only_line(cleaned, true) {
            continue;
        }
        let formatted = if cleaned.starts_with("- ") {
            cleaned.to_owned()
        } else {
            format!("- {cleaned}")
        };
        if !detail_lines
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(&formatted))
        {
            detail_lines.push(formatted);
        }
    }

    let handles_from_details: HashSet<String> = detail_lines
        .iter()
        .flat_map(|line| extract_handles(line))
        .map(|h| h.to_ascii_lowercase())
        .collect();

    for handle in inline_handles {
        register_handle(handle);
    }

    let extra_links: Vec<String> = all_handles
        .iter()
        .filter(|h| !handles_from_details.contains(&h.to_ascii_lowercase()))
        .map(|h| profile_link(h))
        .collect();

    let mut parts = Vec::new();
    if !detail_lines.is_empty() {
        parts.push(detail_lines.join("\n"));
    }
    if !extra_links.is_empty() {
        parts.push(extra_links.join(", "));
    }

    if parts.is_empty() {
        return (None, 0);
    }
    (Some(parts.join("\n\n")), all_handles.len() as u32)
}

fn strip_inline_markdown(text: &str) -> String {
    let mut s = BARE_IMAGE.as_ref().map_or_else(
        || text.to_owned(),
        |re| re.replace_all(text, "").into_owned(),
    );
    if let Some(re) = MARKDOWN_LINK.as_ref() {
        s = re.replace_all(&s, "$1").into_owned();
    }
    s = s
        .replace("**", "")
        .replace("__", "")
        .replace("~~", "")
        .replace('`', "");
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_generic_section_heading(label: &str) -> bool {
    // Empty canonical labels can also be dropped from heading-only stubs.
    classify::is_neutral_heading(label)
        || matches!(
            normalize_heading_label(label).as_str(),
            "summary"
                | "highlights"
                | "features"
                | "new features"
                | "improvements"
                | "enhancements"
                | "fixes"
                | "bug fixes"
                | "patches"
                | "breaking changes"
                | "installation"
                | "install"
        )
}

#[cfg(test)]
mod tests;
