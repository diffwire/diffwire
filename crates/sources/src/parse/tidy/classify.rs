//! Classify tidied release note lines into canonical sections with area tags.
//! Pure, generic, lossless: every change line is preserved in a canonical section.

use super::{
    FenceState, HR_LINE, ORDERED_LIST, OptRegex, UNORDERED_LIST, compile, is_full_changelog_line,
    is_match, normalize_heading_label, parse_atx_heading, parse_bold_heading,
    strip_inline_markdown,
};
use diffwire_core::{TidyItem, TidySection, TidySectionKind};
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

// Leading PR link like Codex's "[#68058](https://github.com/openai/codex/pull/68058) ..."
// or "([#68058](https://...)) ...".
static LEADING_PR_LINK: OptRegex = LazyLock::new(|| {
    compile(
        r"^(?:\(|\\\[)?((?:\[(?:PR\s*)?#\d+\]\(https://[^)\s]+\)[ \t]+)?\[`[a-fA-F0-9]{7,40}`\]\(https://[^)\s]+\)(?: Thanks \[@[^\]]+\]\(https://[^)\s]+\)!)?|\[(?:PR\s*)?#\d+\]\(https://[^)\s]+\))(?:\)|\\\])?(?:[ \t]*[:—–-][ \t]*|[ \t]+)(.+)$",
    )
});

// Leading bracketed area tag like "[VSCode] ...", "[Claude Code on the web\] ...", or "\[VSCode\] ...".
// Uses a non-greedy inner capture so an escaped closing "\]" does not swallow the backslash.
static LEADING_BRACKET_TAG: OptRegex =
    LazyLock::new(|| compile(r"^\\?\[([^\[\]\n\x60]{1,48}?)\\?\](.*)$"));

// Conventional commit prefix: "feat(web): ...", "fix: ...", "feat(api)!: ...", "feat!: ...".
static DEV_TYPE_PREFIX: OptRegex = LazyLock::new(|| {
    compile(
        r"(?i)^(feat|fix|perf|refactor|tests?|docs|chore|ci|build|style|revert)(!)?(?:\(([^)\n]{1,40})\))?(!)?:[ \t]+(.+)$",
    )
});

// Explicit natural Breaking / Security lead-in labels.
static EXPLICIT_BREAKING_PREFIX: OptRegex =
    LazyLock::new(|| compile(r"(?i)^breaking(?:\s+changes?)?:[ \t]+(.+)$"));
static EXPLICIT_SECURITY_PREFIX: OptRegex =
    LazyLock::new(|| compile(r"(?i)^security(?:\s+fix(?:es)?)?:[ \t]+(.+)$"));

// Plain "Label: rest" prefix (e.g. "Self-hosted runner: Added ...", "Chat Link Detection: Added ...").
static COLON_LABEL_PREFIX: OptRegex =
    LazyLock::new(|| compile(r"^([A-Za-z][A-Za-z0-9 ./&+'-]{0,36}):[ \t]+(.+)$"));

// Bold feature-name prefix: "**Feature Name**: Added ..." or "**Feature Name:** Added ...".
static BOLD_LABEL_PREFIX: OptRegex = LazyLock::new(|| {
    compile(r"^(?:\*\*|__)([^*\n]{1,160}?)(?::(?:\*\*|__)|(?:\*\*|__):)[ \t]+(.+)$")
});

// Bold-lead highlight bullet: "**Voice notes.** Record audio...", "**Thread groups (beta).** ...",
// or "**Bot file attachments**: Send files...".
static BOLD_LEAD_BULLET: OptRegex =
    LazyLock::new(|| compile(r"^(?:\*\*[^*\n]+\*\*|__[^_\n]+__)(?:[ \t]+|[:.—–-][ \t]*).+"));

// Trailing platform/version chip(s) like "[Desktop 1.12.1+]" or "\[iPhone 1.31.0+\]".
static TRAILING_CHIP: OptRegex = LazyLock::new(|| {
    compile(
        r"\s+\\?\[([A-Za-z][A-Za-z0-9]{1,14}\s+\d+\.\d+(?:\.\d+)?\+|(?:Android|Windows|iOS|Mac|Linux|Web|Developer)(?:, (?:Android|Windows|iOS|Mac|Linux|Web|Developer))*)\\?\]$",
    )
});

// Reverts and dependency bumps -> Maintenance.
static REVERT_LINE: OptRegex = LazyLock::new(|| compile(r"(?i)^revert(?:ed)?\b"));
static BUMP_LINE: OptRegex = LazyLock::new(|| compile(r"(?i)^bump(?:ed)?\b"));
static UPDATE_DEP_LINE: OptRegex = LazyLock::new(|| {
    compile(
        r"(?i)^(?:(?:update[ds]?|upgrade[ds]?|pin(?:ned)?)\s+(?:dev\s*)?dependenc(?:y|ies)|update[ds]?\s+lockfile)\b",
    )
});

// PR reference anywhere in a line (used to detect raw developer PR lists generically).
static PR_REF_ANYWHERE: OptRegex = LazyLock::new(|| {
    compile(
        r"(?:https://github\.com/[^\s)]+/(?:pull|issues)/\d+|\[(?:PR\s*)?#\d+\]\(https://|\(#\d+\))",
    )
});

// Single-line release stats banner such as "**v0.1.17-nightly...** · 123 changes from 27 contributors".
static STATS_BANNER: OptRegex =
    LazyLock::new(|| compile(r"(?i)\b([0-9][0-9,]*)\s+changes?\b.*\bcontributors?\b"));

const MAX_AREA_HEADING_CHARS: usize = 45;
const MAX_AREA_HEADING_WORDS: usize = 6;
const MAX_COLON_LABEL_WORDS: usize = 5;

#[derive(Clone, Debug, PartialEq, Eq)]
enum HeadingRole {
    Section(TidySectionKind),
    Neutral,
    Area(String),
    Headline,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DevListHeading {
    None,
    /// Unambiguous raw changelog/commit-list heading ("Changelog", "Full changelog", "Commits").
    Explicit,
    /// Broad heading ("What's changed", "All changes") that is a developer list only when
    /// its items carry PR links or conventional-commit prefixes alongside curated content.
    Conditional,
}

struct HeadingEntry {
    level: u8,
    role: HeadingRole,
    dev_list: DevListHeading,
}

struct RawBullet {
    first_line: String,
    continuations: Vec<String>,
}

enum ListContext {
    Unheaded,
    Topic,
    Group,
}

enum ParsedBlock {
    Prose {
        text: String,
        target: TidySectionKind,
        dev_list: DevListHeading,
        is_curated_prose: bool,
    },
    Bullets {
        items: Vec<RawBullet>,
        heading_kind: Option<TidySectionKind>,
        area_tags: Vec<String>,
        context: ListContext,
        dev_list: DevListHeading,
    },
}

#[derive(Default)]
struct SectionBucket {
    prose_blocks: Vec<String>,
    prose_after: Vec<(u32, String)>,
    items: Vec<TidyItem>,
}

pub(super) struct StructuredNotes {
    pub sections: Vec<TidySection>,
    pub footer_markdown: Option<String>,
    pub stripped_dev_prefix: bool,
    pub extracted_any_tag: bool,
    pub moved_leading_pr: bool,
}

impl StructuredNotes {
    /// True if canonical rendering differs meaningfully from the cosmetic-only baseline.
    pub fn differs_from_baseline(&self, cosmetic_baseline: &str) -> bool {
        if self.stripped_dev_prefix || self.extracted_any_tag || self.moved_leading_pr {
            return true;
        }
        if self
            .sections
            .iter()
            .any(|s| s.collapsed || s.emphasized || s.items.len() > 10)
        {
            return true;
        }
        // Single pure-prose Highlights note (e.g. ChatGPT) renders without a heading.
        if self.sections.len() == 1
            && self.sections[0].kind == TidySectionKind::Highlights
            && self.sections[0].items.is_empty()
            && self.footer_markdown.is_none()
        {
            return self.sections[0].prose_markdown.as_deref().unwrap_or("") != cosmetic_baseline;
        }
        let normalized_baseline = cosmetic_baseline
            .lines()
            .map(|line| {
                if let Some((_, heading)) = parse_atx_heading(line) {
                    format!("## {heading}")
                } else {
                    line.to_owned()
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        let rendered = self.render_plain_markdown();
        rendered != normalized_baseline
    }

    fn render_plain_markdown(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        for section in &self.sections {
            let mut block = Vec::new();
            block.push(format!("## {}", section.title));
            if let Some(prose) = &section.prose_markdown {
                block.push(prose.clone());
            }
            if !section.items.is_empty() {
                let mut prose = section.prose_after.iter().peekable();
                let list = section
                    .items
                    .iter()
                    .enumerate()
                    .map(|(index, item)| {
                        let mut lines = item.markdown.lines();
                        let first = lines.next().unwrap_or("");
                        let rest: Vec<String> = lines
                            .map(|l| {
                                if l.trim().is_empty() {
                                    String::new()
                                } else {
                                    format!("  {l}")
                                }
                            })
                            .collect();
                        let mut result = if rest.is_empty() {
                            format!("- {first}")
                        } else {
                            format!("- {first}\n{}", rest.join("\n"))
                        };
                        if let Some((_, md)) =
                            prose.next_if(|(offset, _)| *offset as usize == index + 1)
                        {
                            result.push_str("\n\n");
                            result.push_str(md);
                            if index + 1 < section.items.len() {
                                result.push('\n');
                            }
                        }
                        result
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                block.push(list);
            }
            parts.push(block.join("\n\n"));
        }
        if let Some(footer) = &self.footer_markdown {
            parts.push(footer.clone());
        }
        parts.join("\n\n")
    }
}

/// Group cleaned release note lines into canonical sections with area tags.
pub(super) fn structure_lines(
    cleaned_markdown: &str,
    source_name: Option<&str>,
) -> StructuredNotes {
    if cleaned_markdown.trim().is_empty() {
        return StructuredNotes {
            sections: Vec::new(),
            footer_markdown: None,
            stripped_dev_prefix: false,
            extracted_any_tag: false,
            moved_leading_pr: false,
        };
    }

    let repaired = repair_detail_lists(cleaned_markdown);
    let (blocks, footer_lines) = parse_blocks(repaired.as_deref().unwrap_or(cleaned_markdown));
    let standalone = blocks.len() == 1;
    let dev_list_flags = detect_full_changelog_blocks(&blocks);
    let first_full_changelog_idx = dev_list_flags.iter().position(|&flag| flag);
    let label_counts = count_colon_labels(&blocks);
    let has_new_features_heading = blocks.iter().any(|b| {
        matches!(
            b,
            ParsedBlock::Bullets {
                heading_kind: Some(TidySectionKind::NewFeatures),
                ..
            }
        )
    });

    let mut buckets: [SectionBucket; 10] = std::array::from_fn(|_| SectionBucket::default());
    let mut named: Vec<(String, SectionBucket)> = Vec::new();
    let mut topic_indices = HashMap::new();
    let mut stripped_dev_prefix = false;
    let mut extracted_any_tag = false;
    let mut moved_leading_pr = false;

    for (block_idx, (block, is_full_changelog)) in
        blocks.into_iter().zip(dev_list_flags).enumerate()
    {
        let before_full_changelog = first_full_changelog_idx.is_some_and(|fc| block_idx < fc);
        match block {
            ParsedBlock::Prose { text, target, .. } => {
                let dest = if is_full_changelog {
                    TidySectionKind::FullChangelog
                } else {
                    target
                };
                let bucket = &mut buckets[bucket_idx(dest)];
                let offset = bucket.items.len() as u32;
                if offset == 0 {
                    bucket.prose_blocks.push(text);
                } else if let Some((last, md)) = bucket.prose_after.last_mut()
                    && *last == offset
                {
                    md.push_str("\n\n");
                    md.push_str(&text);
                } else {
                    bucket.prose_after.push((offset, text));
                }
            }
            ParsedBlock::Bullets {
                items,
                heading_kind,
                area_tags,
                context,
                ..
            } => {
                let narrative = matches!(context, ListContext::Unheaded)
                    && !items
                        .iter()
                        .any(|item| is_dev_list_bullet_line(&item.first_line))
                    && (items.iter().any(descriptive_bullet)
                        || (standalone
                            && items.len() == 1
                            && items[0].first_line.split_whitespace().count() >= 8));
                let publisher = area_tags.last().filter(|name| {
                    matches!(context, ListContext::Topic) && meaningful_area(name, source_name)
                });
                for raw in items {
                    let mut result = classify_item(
                        &raw.first_line,
                        &raw.continuations,
                        heading_kind,
                        &area_tags,
                        &label_counts,
                        is_full_changelog,
                        before_full_changelog,
                        has_new_features_heading,
                    );
                    if result.stripped_dev_prefix {
                        stripped_dev_prefix = true;
                    }
                    if !result.item.tags.is_empty() {
                        extracted_any_tag = true;
                    }
                    if result.moved_leading_pr {
                        moved_leading_pr = true;
                    }
                    if result.kind == TidySectionKind::OtherChanges {
                        if let Some(name) = publisher {
                            result.item.tags.retain(|tag| tag != name);
                            let index = *topic_indices.entry(name.clone()).or_insert_with(|| {
                                named.push((name.clone(), SectionBucket::default()));
                                named.len() - 1
                            });
                            named[index].1.items.push(result.item);
                            continue;
                        }
                        // Weaker behavior cues should never displace a meaningful
                        // publisher topic or recategorize a narrative post.
                        if is_match(&VERSIONED_SUPPORT, &result.item.markdown) {
                            result.kind = TidySectionKind::NewFeatures;
                        } else if narrative
                            || (matches!(context, ListContext::Topic)
                                && raw.first_line.starts_with("**")
                                && !raw.continuations.is_empty())
                        {
                            result.kind = TidySectionKind::Highlights;
                        } else if let Some(kind) = classify_fallback(&result.item.markdown) {
                            result.kind = kind;
                        }
                    }
                    buckets[bucket_idx(result.kind)].items.push(result.item);
                }
            }
        }
    }

    let mut sections = Vec::new();
    let mut ordered = TidySectionKind::ORDER
        .into_iter()
        .zip(buckets)
        .map(|(kind, bucket)| (kind, kind.label().to_owned(), bucket))
        .collect::<Vec<_>>();
    let before_other = bucket_idx(TidySectionKind::OtherChanges);
    ordered.splice(
        before_other..before_other,
        named
            .into_iter()
            .map(|(title, bucket)| (TidySectionKind::Publisher, title, bucket)),
    );
    for (kind, title, bucket) in ordered {
        let prose_markdown = if bucket.prose_blocks.is_empty() {
            None
        } else {
            Some(bucket.prose_blocks.join("\n\n"))
        };
        if prose_markdown.is_none() && bucket.items.is_empty() {
            continue;
        }
        let items = bucket.items;
        let count = items.len() as u32;
        sections.push(TidySection {
            kind,
            title,
            prose_markdown,
            prose_after: bucket.prose_after,
            items,
            count,
            item_noun: kind.plural_noun().to_owned(),
            collapsed: kind.collapsed_by_default(),
            emphasized: kind.emphasized(),
        });
    }

    let footer_markdown = if footer_lines.is_empty() {
        None
    } else {
        Some(footer_lines.join("\n\n"))
    };

    StructuredNotes {
        sections,
        footer_markdown,
        stripped_dev_prefix,
        extracted_any_tag,
        moved_leading_pr,
    }
}

fn introduces_examples(line: &str) -> bool {
    let intro = strip_inline_markdown(line).to_ascii_lowercase();
    let intro = intro.trim().trim_start_matches('#').trim();
    [
        "example",
        "use case",
        "delegate work to",
        "you can",
        "try it",
        "get started",
        "getting started",
        "to set up",
        "setup",
        "follow these",
        "steps",
        "token scopes",
        "required scopes",
        "use it to",
        "use this to",
        "useful for",
        "such as",
        "for instance",
        "use it for",
        "required permissions",
        "things you",
        "here are some ways",
        "how to",
        "scopes:",
        "configuration option:",
    ]
    .iter()
    .any(|phrase| intro.contains(phrase))
        && (intro.ends_with(':')
            || line.starts_with('#')
            || parse_bold_heading(line).is_some()
            || intro.ends_with('.'))
}

fn has_narrative_children(lines: &[&str]) -> bool {
    for &line in lines {
        if parse_atx_heading(line).is_some() || parse_bold_heading(line).is_some() {
            break;
        }
        if line.trim().is_empty() || line.starts_with([' ', '\t']) || is_match(&HR_LINE, line) {
            continue;
        }
        if is_match(&ORDERED_LIST, line) {
            return true;
        }
        if let Some((_, body)) = parse_list_item(line) {
            let label = strip_inline_markdown(body).to_ascii_lowercase();
            if label.starts_with("what:") || label.starts_with("why:") {
                return true;
            }
        } else if !is_full_changelog_line(line) {
            return true;
        }
    }
    false
}

// Keep feature narratives in their enclosing canonical section. Short
// headings over independent change lists still supply area tags.
fn narrative_heading(
    role: HeadingRole,
    heading: String,
    lines: &[&str],
    stack: &[HeadingEntry],
    blocks: &mut Vec<ParsedBlock>,
) -> HeadingRole {
    if !matches!(role, HeadingRole::Headline | HeadingRole::Area(_)) {
        return role;
    }
    let lone = next_non_empty_line(lines, 1).is_none();
    // A section introducing several titled paragraphs has no direct body.
    // Keep that parent alongside its children instead of losing it as an unused tag.
    let parent = parse_atx_heading(lines[0]).is_some_and(|(level, _)| {
        let mut following = lines[1..].iter().skip_while(|line| line.trim().is_empty());
        following
            .next()
            .and_then(|line| parse_atx_heading(line))
            .is_some_and(|(child, _)| child > level)
            && following
                .find(|line| !line.trim().is_empty())
                .is_some_and(|line| {
                    parse_list_item(line).is_none()
                        && parse_atx_heading(line).is_none()
                        && parse_bold_heading(line).is_none()
                })
    });
    if !lone
        && !parent
        && !matches!(role, HeadingRole::Headline)
        && !introduces_examples(lines[0])
        && !has_narrative_children(&lines[1..])
    {
        return role;
    }
    let target = active_heading_kind(stack).unwrap_or(TidySectionKind::Highlights);
    let has_subheadings = || {
        let mut levels = lines
            .iter()
            .filter_map(|line| Some(parse_atx_heading(line)?.0));
        levels
            .next()
            .zip(levels.next())
            .is_some_and(|(own, next)| next > own)
    };
    blocks.push(ParsedBlock::Prose {
        text: if parent || (!lone && has_subheadings()) {
            format!("## {heading}")
        } else if lone {
            heading
        } else {
            format!("### {heading}")
        },
        target,
        dev_list: stack_dev_list(stack),
        is_curated_prose: true,
    });
    HeadingRole::Section(target)
}

// Some HTML exports close a feature's list item before its examples,
// then resume the indented Details/Try this paragraphs on the last example.
fn repair_detail_lists(markdown: &str) -> Option<String> {
    if !markdown.contains("**Details:**")
        || !markdown.contains("**Try this:**")
        || !markdown.lines().any(|l| is_match(&TRAILING_CHIP, l))
    {
        return None;
    }
    let mut feature = false;
    let mut fence = FenceState::default();
    let mut out = Vec::new();
    for line in markdown.lines() {
        if fence.step(line) {
            out.push(line.to_owned());
            continue;
        }
        if line.starts_with('#') {
            feature = false;
        }
        if let Some(label) = line
            .strip_prefix(r"- \*\*")
            .and_then(|v| v.split_once(r" \*\*"))
            && is_match(&TRAILING_CHIP, label.1)
        {
            out.push(format!("- **{}**{}", label.0, label.1));
            feature = true;
        } else if line.starts_with("- **") {
            feature = true;
            out.push(line.to_owned());
        } else if feature && !line.is_empty() && leading_indent(line) == 0 {
            out.push(format!("  {line}"));
        } else {
            out.push(line.to_owned());
        }
    }
    Some(out.join("\n"))
}

fn parse_blocks(cleaned_markdown: &str) -> (Vec<ParsedBlock>, Vec<String>) {
    let lines: Vec<&str> = cleaned_markdown.lines().collect();
    let mut blocks: Vec<ParsedBlock> = Vec::new();
    let mut footer_lines: Vec<String> = Vec::new();
    let mut stack: Vec<HeadingEntry> = Vec::new();

    let mut i = 0;

    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();

        if trimmed.is_empty() || is_match(&HR_LINE, line) {
            i += 1;
            continue;
        }

        // Preserve compare / Full Changelog HTTPS links in a dedicated footer.
        if is_full_changelog_line(line) && trimmed.contains("https://") {
            footer_lines.push(trimmed.to_owned());
            i += 1;
            continue;
        }

        // 1. ATX heading
        if let Some((level, heading_text)) = parse_atx_heading(line) {
            let role = classify_heading(&heading_text);
            let dev_list = dev_list_heading_kind(&heading_text);
            pop_stack_to_level(&mut stack, level);
            let role = narrative_heading(role, heading_text, &lines[i..], &stack, &mut blocks);
            stack.push(HeadingEntry {
                level,
                role,
                dev_list,
            });
            i += 1;
            continue;
        }

        // 2. Standalone bold heading (e.g. "**Bug Fixes**", "**Changelog**", "**Browser:**")
        if let Some(bold_text) = parse_bold_heading(line)
            && next_non_empty_line(&lines, i + 1).is_some()
        {
            let role = classify_heading(&bold_text);
            let dev_list = dev_list_heading_kind(&bold_text);
            if !matches!(role, HeadingRole::Headline) {
                // Successive bold area labels (e.g. Build 3, Build 2) are peers.
                let level = if let HeadingRole::Area(_) = role
                    && let Some(previous) = stack.last()
                    && matches!(previous.role, HeadingRole::Area(_))
                {
                    previous.level
                } else {
                    bold_heading_level(&stack)
                };
                pop_stack_to_level(&mut stack, level);
                let role = narrative_heading(role, bold_text, &lines[i..], &stack, &mut blocks);
                stack.push(HeadingEntry {
                    level,
                    role,
                    dev_list,
                });
                i += 1;
                continue;
            }
        }

        // 3. Plain-text section label immediately preceding a list (e.g. Grok Bot's
        //    "<p>New</p><ul>...</ul>" -> "New\n\n- ..." or "<summary>Changelog</summary>").
        if !line.starts_with([' ', '\t', '>', '|', '`', '~'])
            && parse_list_item(line).is_none()
            && !trimmed.contains("https://")
            && next_non_empty_line(&lines, i + 1)
                .is_some_and(|next| parse_list_item(next).is_some())
        {
            let role = classify_heading(trimmed);
            let dev_list = dev_list_heading_kind(trimmed);
            if matches!(role, HeadingRole::Section(_) | HeadingRole::Neutral) {
                let level = bold_heading_level(&stack);
                pop_stack_to_level(&mut stack, level);
                stack.push(HeadingEntry {
                    level,
                    role,
                    dev_list,
                });
                i += 1;
                continue;
            }
        }

        // 4. Fenced code block at top level
        let mut fence = FenceState::default();
        if fence.step(line) {
            let start = i;
            i += 1;
            while i < lines.len() && fence.in_fence() {
                fence.step(lines[i]);
                i += 1;
            }
            let block = lines[start..i].join("\n");
            let target = prose_target_section(&stack);
            blocks.push(ParsedBlock::Prose {
                text: block,
                target,
                dev_list: stack_dev_list(&stack),
                is_curated_prose: false,
            });
            continue;
        }

        // 5. Consecutive list items under the current heading context
        if parse_list_item(line).is_some() {
            let start = i;
            let ordered = is_match(&ORDERED_LIST, line);
            let narrative = ordered
                || lines[..i]
                    .iter()
                    .rev()
                    .find(|l| !l.trim().is_empty())
                    .is_some_and(|l| introduces_examples(l));
            let target = prose_target_section(&stack);

            let mut items = Vec::new();
            while i < lines.len() {
                let cur = lines[i];
                if cur.trim().is_empty() {
                    // Stay inside the bullet group across blank lines between sibling bullets.
                    let mut look = i + 1;
                    while look < lines.len() && lines[look].trim().is_empty() {
                        look += 1;
                    }
                    if look < lines.len() && parse_list_item(lines[look]).is_some() {
                        i = look;
                        continue;
                    }
                    break;
                }
                if is_match(&ORDERED_LIST, cur) != ordered {
                    break;
                }
                let Some((base_indent, first_content)) = parse_list_item(cur) else {
                    break;
                };
                let mut continuations: Vec<String> = Vec::new();
                let mut item_fence = FenceState::default();
                item_fence.step(&strip_indent(cur, base_indent));
                i += 1;

                while i < lines.len() {
                    let next = lines[i];
                    if item_fence.step(&strip_indent(next, base_indent)) {
                        continuations.push(strip_indent(next, base_indent + 2));
                        i += 1;
                        continue;
                    }
                    if next.trim().is_empty() {
                        let mut look = i + 1;
                        while look < lines.len() && lines[look].trim().is_empty() {
                            look += 1;
                        }
                        if look < lines.len()
                            && leading_indent(lines[look]) > base_indent
                            && parse_atx_heading(lines[look]).is_none()
                        {
                            continuations.push(String::new());
                            i += 1;
                            continue;
                        }
                        break;
                    }
                    if parse_atx_heading(next).is_some()
                        || is_match(&HR_LINE, next)
                        || (is_full_changelog_line(next) && next.contains("https://"))
                    {
                        break;
                    }
                    let next_indent = leading_indent(next);
                    if next_indent > base_indent {
                        continuations.push(strip_indent(next, base_indent + 2));
                        i += 1;
                        continue;
                    }
                    break;
                }

                while continuations.last().is_some_and(|l| l.trim().is_empty()) {
                    continuations.pop();
                }

                items.push(RawBullet {
                    first_line: first_content.to_owned(),
                    continuations,
                });
            }

            if narrative {
                // Preserve the original markers, numbering, indentation and fenced children.
                blocks.push(ParsedBlock::Prose {
                    text: lines[start..i].join("\n").trim_end().to_owned(),
                    target,
                    dev_list: stack_dev_list(&stack),
                    is_curated_prose: false,
                });
            } else if !items.is_empty() {
                blocks.push(ParsedBlock::Bullets {
                    items,
                    heading_kind: active_heading_kind(&stack),
                    area_tags: active_area_tags(&stack),
                    // Ancestors of a generic heading (e.g. a product above Patch
                    // Changes) provide context tags, not a topic for the list.
                    context: match stack.last().map(|entry| &entry.role) {
                        None => ListContext::Unheaded,
                        Some(HeadingRole::Area(_)) => ListContext::Topic,
                        _ => ListContext::Group,
                    },
                    dev_list: stack_dev_list(&stack),
                });
            }
            continue;
        }

        // 6. Paragraph / blockquote / table block
        let start = i;
        i += 1;
        while i < lines.len() {
            let next = lines[i];
            if next.trim().is_empty()
                || is_match(&HR_LINE, next)
                || parse_atx_heading(next).is_some()
                || parse_list_item(next).is_some()
                || (is_full_changelog_line(next) && next.contains("https://"))
            {
                break;
            }
            let mut probe = FenceState::default();
            if probe.step(next) {
                break;
            }
            i += 1;
        }
        let paragraph = lines[start..i].join("\n").trim().to_owned();
        if !paragraph.is_empty() {
            let target = prose_target_section(&stack);
            let is_curated_prose = !is_stats_banner(&paragraph);
            blocks.push(ParsedBlock::Prose {
                text: paragraph,
                target,
                dev_list: stack_dev_list(&stack),
                is_curated_prose,
            });
        }
    }

    (blocks, footer_lines)
}

fn dev_list_heading_kind(raw: &str) -> DevListHeading {
    match normalize_for_heading_match(raw).as_str() {
        "changelog"
        | "full changelog"
        | "all commits"
        | "commits"
        | "commit log"
        | "other commits"
        | "pr list"
        | "pull requests"
        | "semver-major commits"
        | "semver-minor commits"
        | "semver-patch commits" => DevListHeading::Explicit,
        "whats changed" | "what s changed" | "all changes" | "detailed changes" => {
            DevListHeading::Conditional
        }
        _ => DevListHeading::None,
    }
}

fn stack_dev_list(stack: &[HeadingEntry]) -> DevListHeading {
    let mut best = DevListHeading::None;
    for entry in stack {
        match entry.dev_list {
            DevListHeading::Explicit => return DevListHeading::Explicit,
            DevListHeading::Conditional => best = DevListHeading::Conditional,
            DevListHeading::None => {}
        }
    }
    best
}

pub(super) fn partial_changes(body: &str, sections: &[TidySection]) -> Option<u32> {
    // GitHub can clip release bodies at 125k characters. Require an unfinished
    // list line as well as a shortfall against the publisher's stats banner.
    let last = body.lines().last()?.trim();
    if !["- ", "* ", "+ "]
        .iter()
        .any(|prefix| last.starts_with(prefix))
        || !last.ends_with(char::is_alphanumeric)
    {
        return None;
    }
    let banner = STATS_BANNER
        .as_ref()?
        .captures(body.trim_start().lines().next()?)?;
    let advertised = banner
        .get(1)?
        .as_str()
        .replace(',', "")
        .parse::<u32>()
        .ok()?;
    let available = sections
        .iter()
        .find(|s| s.kind == TidySectionKind::FullChangelog)?
        .count;
    (advertised > available).then_some(available)
}

fn is_stats_banner(paragraph: &str) -> bool {
    let trimmed = paragraph.trim();
    if trimmed.contains('\n') {
        return false;
    }
    is_match(&STATS_BANNER, trimmed)
}

fn has_pr_link(line: &str) -> bool {
    is_match(&PR_REF_ANYWHERE, line.trim())
}

fn is_dev_list_bullet_line(line: &str) -> bool {
    let trimmed = line.trim();
    if has_pr_link(trimmed) || is_match(&DEV_TYPE_PREFIX, trimmed) {
        return true;
    }
    if let Some(caps) = LEADING_PR_LINK.as_ref().and_then(|re| re.captures(trimmed))
        && let Some(rest) = caps.get(2)
    {
        return is_match(&DEV_TYPE_PREFIX, rest.as_str().trim_start());
    }
    false
}

/// Detect developer-list blocks that should move into a collapsed `Full changelog (N)`
/// section when the note also contains curated content.
fn detect_full_changelog_blocks(blocks: &[ParsedBlock]) -> Vec<bool> {
    let mut is_candidate = vec![false; blocks.len()];

    for (idx, block) in blocks.iter().enumerate() {
        match block {
            ParsedBlock::Prose { dev_list, .. } => {
                is_candidate[idx] = *dev_list == DevListHeading::Explicit;
            }
            ParsedBlock::Bullets {
                items,
                heading_kind,
                dev_list,
                area_tags,
                ..
            } => {
                let pr_count = items.iter().filter(|b| has_pr_link(&b.first_line)).count();
                let dev_like = items
                    .iter()
                    .filter(|b| is_dev_list_bullet_line(&b.first_line))
                    .count();
                match dev_list {
                    DevListHeading::Explicit => {
                        is_candidate[idx] = true;
                    }
                    DevListHeading::Conditional => {
                        if pr_count > 0 || (items.len() >= 3 && dev_like * 2 >= items.len()) {
                            is_candidate[idx] = true;
                        }
                    }
                    DevListHeading::None => {
                        // Sibling area sections often use the same linked prose throughout.
                        // Infer an unlabelled appendix only after a distinct curated lead.
                        let curated_lead = idx > 0
                            && matches!(
                                &blocks[idx - 1],
                                ParsedBlock::Prose {
                                    is_curated_prose: true,
                                    dev_list: DevListHeading::None,
                                    ..
                                } | ParsedBlock::Bullets {
                                    heading_kind: Some(_),
                                    ..
                                }
                            );
                        let strong = items
                            .iter()
                            .filter(|b| {
                                let line = b.first_line.trim();
                                is_match(&DEV_TYPE_PREFIX, line)
                                    || is_match(&LEADING_PR_LINK, line)
                                    || (has_pr_link(line)
                                        && (line.contains("[#")
                                            || line.contains("(#")
                                            || line.contains(" in https://github.com/")))
                            })
                            .count();
                        if heading_kind.is_none()
                            && area_tags.is_empty()
                            && curated_lead
                            && items.len() >= 3
                            && strong * 2 >= items.len()
                        {
                            is_candidate[idx] = true;
                        }
                    }
                }
            }
        }
    }

    let has_dev_list_bullets = blocks
        .iter()
        .zip(&is_candidate)
        .any(|(b, &cand)| cand && matches!(b, ParsedBlock::Bullets { .. }));
    if !has_dev_list_bullets {
        return vec![false; blocks.len()];
    }

    let has_curated_content = blocks.iter().zip(&is_candidate).any(|(b, &cand)| match b {
        ParsedBlock::Bullets { .. } => !cand,
        ParsedBlock::Prose {
            is_curated_prose, ..
        } => !cand && *is_curated_prose,
    });

    if !has_curated_content {
        return vec![false; blocks.len()];
    }

    is_candidate
}

/// Pre-scan all bullets in the note to count repeating leading `"Label: ..."` prefixes.
fn count_colon_labels(blocks: &[ParsedBlock]) -> HashMap<String, usize> {
    let mut counts = HashMap::new();
    for block in blocks {
        let ParsedBlock::Bullets { items, .. } = block else {
            continue;
        };
        for raw in items {
            if let Some(label) = peek_colon_label(&raw.first_line) {
                *counts.entry(label.to_ascii_lowercase()).or_insert(0) += 1;
            }
        }
    }
    counts
}

fn peek_colon_label(first_line: &str) -> Option<String> {
    let mut text = first_line.trim();
    if let Some(caps) = LEADING_PR_LINK.as_ref().and_then(|re| re.captures(text))
        && let Some(rest) = caps.get(2)
    {
        text = rest.as_str().trim_start();
    }
    // Strip leading bracket tags and dev type prefixes before peeking at a colon label.
    let mut owned = text.to_owned();
    for _ in 0..3 {
        if let Some((_, after)) = strip_leading_bracket_tag(&owned) {
            owned = after;
            continue;
        }
        if let Some(caps) = DEV_TYPE_PREFIX.as_ref().and_then(|re| re.captures(&owned))
            && let Some(rest) = caps.get(5)
        {
            owned = rest.as_str().trim_start().to_owned();
            continue;
        }
        break;
    }
    let caps = COLON_LABEL_PREFIX.as_ref()?.captures(&owned)?;
    let prefix = caps.get(1)?.as_str().trim();
    if is_valid_colon_label(prefix) {
        Some(prefix.to_owned())
    } else {
        None
    }
}

fn bucket_idx(kind: TidySectionKind) -> usize {
    TidySectionKind::ORDER
        .iter()
        .position(|&k| k == kind)
        .unwrap_or(0)
}

fn pop_stack_to_level(stack: &mut Vec<HeadingEntry>, level: u8) {
    while stack.last().is_some_and(|entry| entry.level >= level) {
        stack.pop();
    }
}

fn bold_heading_level(stack: &[HeadingEntry]) -> u8 {
    stack
        .iter()
        .rev()
        .find(|e| e.level <= 2)
        .map_or(2, |e| e.level.saturating_add(1).min(6))
}

fn next_non_empty_line<'a>(lines: &[&'a str], start: usize) -> Option<&'a str> {
    lines[start..]
        .iter()
        .copied()
        .find(|l| !l.trim().is_empty())
}

fn leading_indent(line: &str) -> usize {
    line.chars()
        .take_while(|&c| c == ' ' || c == '\t')
        .map(|c| if c == '\t' { 4 } else { 1 })
        .sum()
}

fn strip_indent(line: &str, max_spaces: usize) -> String {
    let mut removed = 0;
    let mut byte_idx = 0;
    for (idx, ch) in line.char_indices() {
        if removed >= max_spaces {
            byte_idx = idx;
            break;
        }
        match ch {
            ' ' => {
                removed += 1;
                byte_idx = idx + 1;
            }
            '\t' => {
                removed += 4;
                byte_idx = idx + 1;
            }
            _ => {
                byte_idx = idx;
                break;
            }
        }
    }
    line[byte_idx..].to_owned()
}

fn parse_list_item(line: &str) -> Option<(usize, &str)> {
    if let Some(caps) = UNORDERED_LIST.as_ref().and_then(|re| re.captures(line)) {
        let indent = leading_indent(caps.get(1).map_or("", |m| m.as_str()));
        let content = caps.get(2).map_or("", |m| m.as_str()).trim();
        if !content.is_empty() {
            return Some((indent, content));
        }
    }
    if let Some(caps) = ORDERED_LIST.as_ref().and_then(|re| re.captures(line)) {
        let indent = leading_indent(caps.get(1).map_or("", |m| m.as_str()));
        let content = caps.get(2).map_or("", |m| m.as_str()).trim();
        if !content.is_empty() {
            return Some((indent, content));
        }
    }
    None
}

fn prose_target_section(stack: &[HeadingEntry]) -> TidySectionKind {
    for entry in stack.iter().rev() {
        match entry.role {
            HeadingRole::Section(kind) => return kind,
            HeadingRole::Headline => return TidySectionKind::Highlights,
            HeadingRole::Neutral | HeadingRole::Area(_) => {}
        }
    }
    TidySectionKind::Highlights
}

fn active_heading_kind(stack: &[HeadingEntry]) -> Option<TidySectionKind> {
    let mut saw_area = false;
    for entry in stack.iter().rev() {
        match entry.role {
            HeadingRole::Area(_) => saw_area = true,
            // An area subheading (e.g. "### Browser") nested under "New in this release" /
            // "Highlights" should classify its bullets by verb/prefix rather than forcing
            // them all into Highlights.
            HeadingRole::Section(TidySectionKind::Highlights) | HeadingRole::Headline
                if saw_area =>
            {
                return None;
            }
            HeadingRole::Section(kind) => return Some(kind),
            HeadingRole::Headline => return Some(TidySectionKind::Highlights),
            HeadingRole::Neutral => {}
        }
    }
    None
}

fn active_area_tags(stack: &[HeadingEntry]) -> Vec<String> {
    let mut tags = Vec::new();
    for entry in stack {
        if let HeadingRole::Area(area) = &entry.role {
            push_unique_tag(&mut tags, area);
        }
    }
    tags
}

fn push_unique_tag(tags: &mut Vec<String>, candidate: &str) {
    let clean = candidate.trim();
    if clean.is_empty() {
        return;
    }
    if !tags
        .iter()
        .any(|existing| existing.eq_ignore_ascii_case(clean))
    {
        tags.push(clean.to_owned());
    }
}

fn normalize_for_heading_match(raw: &str) -> String {
    let expanded = raw.replace('&', " and ");
    normalize_heading_label(&expanded)
}

// Build/version/date labels and product groupings supply tags, not topics.
fn meaningful_area(name: &str, source_name: Option<&str>) -> bool {
    static GROUP: OptRegex = LazyLock::new(|| {
        compile(
            r"(?i)^(?:(?:build|version|release|v)?\s*\d[\d./ -]*(?:[-+][\w.-]+)?|\w+ \d{1,2},? \d{4}|cli|desktop|mobile|web|.*\b(?:desktop|cloud|local|cli|ide|extension))$",
        )
    });
    !is_match(&GROUP, name)
        && !source_name.is_some_and(|source| {
            source
                .split('/')
                .any(|part| part.trim().eq_ignore_ascii_case(name))
        })
}

// A publisher may format paragraph-length announcements as bullets. Keep ambiguous
// short fragments in Other Changes instead of inventing a change type.
fn descriptive_bullet(raw: &RawBullet) -> bool {
    let text = strip_inline_markdown(&raw.first_line);
    text.ends_with(['.', '!', '?']) || text.split_whitespace().count() >= 20
}

pub(super) fn is_neutral_heading(raw: &str) -> bool {
    matches!(classify_heading(raw), HeadingRole::Neutral)
}

fn classify_heading(raw: &str) -> HeadingRole {
    let norm = normalize_for_heading_match(raw);
    if norm.is_empty() {
        return HeadingRole::Neutral;
    }

    match norm.as_str() {
        // Highlights
        "highlights"
        | "highlight"
        | "new in this release"
        | "headline features"
        | "key features"
        | "major features"
        | "major changes"
        | "notable changes"
        | "release highlights"
        | "summary"
        | "tldr"
        | "tl dr"
        | "featured" => return HeadingRole::Section(TidySectionKind::Highlights),

        // New Features
        "new" | "features" | "feature" | "new features" | "new feature" | "whats new"
        | "stabilized apis" | "what s new" | "added" | "additions" => {
            return HeadingRole::Section(TidySectionKind::NewFeatures);
        }

        // Improved
        "improved"
        | "improvements"
        | "improvement"
        | "performance"
        | "performance improvements"
        | "changed"
        | "enhancements"
        | "enhancement"
        | "ux improvements"
        | "ui improvements"
        | "polish"
        | "refinements"
        | "optimizations"
        | "optimisations"
        | "quality of life"
        | "updates and improvements" => return HeadingRole::Section(TidySectionKind::Improved),

        // Fixed
        "fixed"
        | "fixes"
        | "fix"
        | "bug fixes"
        | "bug fix"
        | "bugfixes"
        | "bugfix"
        | "patches"
        | "patch"
        | "bug fixes and performance"
        | "bug fixes and stability"
        | "bug fixes and reliability"
        | "fixes and performance" => return HeadingRole::Section(TidySectionKind::Fixed),

        // Removed
        "removed"
        | "removals"
        | "deprecated"
        | "deprecations"
        | "removed and deprecated"
        | "deprecated and removed" => return HeadingRole::Section(TidySectionKind::Removed),

        // Breaking Changes
        "breaking"
        | "breaking changes"
        | "breaking changes and notices"
        | "breaking change"
        | "breaking updates"
        | "incompatible changes" => return HeadingRole::Section(TidySectionKind::BreakingChanges),

        // Security
        "security"
        | "security fixes"
        | "security fix"
        | "security updates"
        | "security advisories"
        | "vulnerabilities" => return HeadingRole::Section(TidySectionKind::Security),

        // Maintenance
        "chores"
        | "chore"
        | "documentation"
        | "docs"
        | "tests"
        | "test"
        | "testing"
        | "internal"
        | "internals"
        | "maintenance"
        | "housekeeping"
        | "refactoring"
        | "refactor"
        | "ci"
        | "ci cd"
        | "build"
        | "build system"
        | "dependencies"
        | "deps"
        | "dependency updates"
        | "tooling"
        | "developer experience"
        | "infrastructure"
        | "infra" => return HeadingRole::Section(TidySectionKind::Maintenance),

        // Neutral / mixed / generic / developer-list headings
        "whats changed"
        | "what s changed"
        | "changes"
        | "changelog"
        | "full changelog"
        | "release notes"
        | "updates"
        | "additional changes"
        | "all changes"
        | "all commits"
        | "commits"
        | "commit log"
        | "detailed changes"
        | "other commits"
        | "pr list"
        | "pull requests"
        | "other"
        | "other changes"
        | "patch changes"
        | "minor changes"
        | "misc"
        | "miscellaneous"
        | "general"
        | "overview"
        | "details"
        | "notes"
        | "more"
        | "more changes"
        | "everything else"
        | "improvements and bug fixes"
        | "other improvements and bug fixes"
        | "improvements and fixes"
        | "bug fixes and improvements"
        | "fixes and improvements"
        | "features and fixes"
        | "features and bug fixes"
        | "features and improvements"
        | "new features and improvements"
        | "new features and bug fixes"
        | "fixes and enhancements"
        | "enhancements and fixes"
        | "changes and fixes"
        | "updates and fixes"
        | "fixes and changes"
        | "improvements and changes"
        | "features and changes" => return HeadingRole::Neutral,

        _ => {}
    }

    // Unrecognized heading: distinguish a release headline from an area name.
    let plain = strip_inline_markdown(raw).trim().to_owned();
    let clean_area = clean_area_heading_label(&plain);
    let word_count = clean_area.split_whitespace().count();
    let ends_sentence = plain.ends_with(['.', '!', '?']);
    if clean_area.is_empty()
        || clean_area.chars().count() > MAX_AREA_HEADING_CHARS
        || word_count > MAX_AREA_HEADING_WORDS
        || ends_sentence
    {
        HeadingRole::Headline
    } else {
        HeadingRole::Area(clean_area)
    }
}

fn clean_area_heading_label(plain: &str) -> String {
    let trimmed = plain.trim().trim_end_matches(':').trim();
    // Unwrap bracketed area headings like "[Skills]" or "\[Skills\]" -> "Skills".
    let unwrapped = trimmed
        .strip_prefix("\\[")
        .or_else(|| trimmed.strip_prefix('['))
        .and_then(|s| s.strip_suffix("\\]").or_else(|| s.strip_suffix(']')))
        .map_or(trimmed, str::trim);
    let stripped = unwrapped.trim_start_matches(|c: char| !c.is_alphanumeric());
    stripped.trim().to_owned()
}

fn strip_leading_bracket_tag(text: &str) -> Option<(String, String)> {
    let caps = LEADING_BRACKET_TAG.as_ref()?.captures(text)?;
    let inner_raw = caps.get(1)?.as_str();
    let rest_str = caps.get(2)?.as_str();
    // Reject Markdown links "[text](url)" (even if unescaped) and PR/issue refs "[#123]".
    if rest_str.starts_with(['(', '[']) {
        return None;
    }
    let inner_clean = inner_raw
        .replace("\\[", "[")
        .replace("\\]", "]")
        .trim_end_matches('\\')
        .trim()
        .to_owned();
    if inner_clean.is_empty()
        || inner_clean.starts_with('#')
        || inner_clean.contains("://")
        || inner_clean.starts_with('@')
    {
        return None;
    }
    let after = rest_str
        .trim_start()
        .strip_prefix(':')
        .or_else(|| rest_str.trim_start().strip_prefix('-'))
        .unwrap_or(rest_str)
        .trim_start();
    if after.is_empty() {
        return None;
    }
    Some((inner_clean, after.to_owned()))
}

struct ClassifiedItem {
    kind: TidySectionKind,
    item: TidyItem,
    stripped_dev_prefix: bool,
    moved_leading_pr: bool,
}

#[allow(clippy::too_many_arguments)]
fn classify_item(
    first_line: &str,
    continuations: &[String],
    heading_kind: Option<TidySectionKind>,
    heading_area_tags: &[String],
    label_counts: &HashMap<String, usize>,
    is_full_changelog: bool,
    before_full_changelog: bool,
    has_new_features_heading: bool,
) -> ClassifiedItem {
    let mut tags: Vec<String> = heading_area_tags.to_vec();
    let mut text = first_line.trim().to_owned();

    // Move leading PR links (e.g. Codex "[#68058](https://...) ...") to the end of the item
    // and ignore them when inspecting prefixes and the first word.
    let mut leading_pr: Option<String> = None;
    if let Some(caps) = LEADING_PR_LINK.as_ref().and_then(|re| re.captures(&text))
        && let (Some(pr), Some(rest)) = (caps.get(1), caps.get(2))
    {
        leading_pr = Some(pr.as_str().to_owned());
        text = rest.as_str().trim_start().to_owned();
    }

    let mut commit_kind = None;
    // Linked commit logs use bold scopes rather than conventional prefixes.
    if leading_pr
        .as_ref()
        .is_some_and(|link| link.contains("/commit/"))
    {
        if let Some((level, rest)) = text
            .strip_prefix("**(SEMVER-")
            .and_then(|v| v.split_once(")** "))
        {
            push_unique_tag(&mut tags, &format!("SEMVER-{level}"));
            text = rest.to_owned();
        }
        if let Some((scope, rest)) = text.strip_prefix("**").and_then(|v| v.split_once("**: "))
            && !scope.contains('*')
            && !rest.is_empty()
        {
            let scope = scope.replace(r"\_", "_");
            push_unique_tag(&mut tags, &scope);
            commit_kind = commit_action(&scope, rest);
            text = rest.to_owned();
        }
    }

    // Extract any trailing platform/version chips (e.g. Grok Bot "[Desktop 1.12.1+]").
    let mut trailing_tags: Vec<String> = Vec::new();
    while let Some(caps) = TRAILING_CHIP.as_ref().and_then(|re| re.captures(&text))
        && let (Some(full), Some(chip)) = (caps.get(0), caps.get(1))
    {
        trailing_tags.push(chip.as_str().trim().to_owned());
        text = text[..full.start()].trim_end().to_owned();
    }
    trailing_tags.reverse();

    let mut dev_kind: Option<TidySectionKind> = None;
    let mut explicit_kind: Option<TidySectionKind> = None;
    let mut stripped_dev_prefix = false;
    let mut verb_probe_override: Option<String> = None;

    // Extract leading area prefixes and/or developer type prefix in any order.
    for _ in 0..4 {
        // 1. Leading bracketed tag: "[VSCode] ...", "[Claude Code on the web\] ..."
        if let Some((inner_str, after)) = strip_leading_bracket_tag(&text) {
            let lower = inner_str.to_ascii_lowercase();
            if matches!(
                lower.as_str(),
                "breaking" | "breaking change" | "breaking changes"
            ) {
                explicit_kind.get_or_insert(TidySectionKind::BreakingChanges);
            } else if matches!(lower.as_str(), "security" | "security fix") {
                explicit_kind.get_or_insert(TidySectionKind::Security);
            } else {
                push_unique_tag(&mut tags, &inner_str);
            }
            text = after;
            continue;
        }

        // 2. Developer type prefix: "feat:", "fix(web):", "chore:", "feat(api)!:", "feat!:"
        if dev_kind.is_none()
            && let Some(caps) = DEV_TYPE_PREFIX.as_ref().and_then(|re| re.captures(&text))
            && let (Some(kind_word), Some(rest)) = (caps.get(1), caps.get(5))
        {
            let is_breaking = caps.get(2).is_some() || caps.get(4).is_some();
            dev_kind = Some(if is_breaking {
                TidySectionKind::BreakingChanges
            } else {
                map_dev_type(kind_word.as_str())
            });
            if let Some(scope) = caps.get(3) {
                for part in scope.as_str().split(',') {
                    push_unique_tag(&mut tags, part);
                }
            }
            stripped_dev_prefix = true;
            text = capitalize_sentence_start(rest.as_str().trim_start());
            continue;
        }

        // 3. Explicit natural Breaking / Security prefix (keep wording intact)
        if explicit_kind.is_none() {
            if is_match(&EXPLICIT_BREAKING_PREFIX, &text) {
                explicit_kind = Some(TidySectionKind::BreakingChanges);
                break;
            }
            if is_match(&EXPLICIT_SECURITY_PREFIX, &text) {
                explicit_kind = Some(TidySectionKind::Security);
                break;
            }
        }

        // 4. Plain "Label: rest" prefix:
        //    - Repeating labels (>= 2 items in this note) or known area/platform labels -> tag.
        //    - Unique feature-name labels (e.g. Antigravity IDE "Chat Link Detection: Added ...")
        //      stay visible in the text, while verb classification skips the leading label.
        if let Some(caps) = COLON_LABEL_PREFIX
            .as_ref()
            .and_then(|re| re.captures(&text))
            && let (Some(prefix), Some(rest)) = (caps.get(1), caps.get(2))
            && is_valid_colon_label(prefix.as_str())
        {
            let label = prefix.as_str().trim();
            let rest_trimmed = rest.as_str().trim_start();
            let repeats = label_counts
                .get(&label.to_ascii_lowercase())
                .copied()
                .unwrap_or(0)
                >= 2;
            if repeats || is_known_area_label(label) {
                push_unique_tag(&mut tags, label);
                text = rest_trimmed.to_owned();
                continue;
            }
            verb_probe_override = Some(rest_trimmed.to_owned());
            break;
        }

        // 5. Bold feature-name prefix ("**Feature Name**: Added ...") -> keep visible,
        //    inspect verb after colon only when the item does not already start with a known verb.
        if classify_first_word(&text).is_none()
            && classify_maintenance_phrase(&text).is_none()
            && let Some(caps) = BOLD_LABEL_PREFIX.as_ref().and_then(|re| re.captures(&text))
            && let Some(rest) = caps.get(2)
        {
            verb_probe_override = Some(rest.as_str().trim_start().to_owned());
            break;
        }

        break;
    }

    for chip in trailing_tags {
        push_unique_tag(&mut tags, &chip);
    }

    let verb_target = verb_probe_override.as_deref().unwrap_or(&text);

    let kind = if is_full_changelog {
        TidySectionKind::FullChangelog
    } else if before_full_changelog && heading_kind.is_none() && is_match(&BOLD_LEAD_BULLET, &text)
    {
        // Curated bold-lead bullets before a developer Full changelog list
        // (e.g. T3 Code "**Voice notes.** ...") belong in Highlights.
        TidySectionKind::Highlights
    } else {
        // Classification priority:
        // (a) publisher's own section heading if it maps clearly (with broad "Improvements"
        //     allowing explicit Added/New/Introduced items to promote to New Features when
        //     the note has no dedicated New Features heading or after a feature-name label)
        // (b) developer type prefix (or explicit Breaking/Security prefix)
        // (c) reverts & dependency bumps -> Maintenance; first word of the change
        // (d) Other Changes; never guess
        let can_promote_from_improved = !has_new_features_heading || verb_probe_override.is_some();
        let effective_heading = match heading_kind {
            Some(TidySectionKind::Improved)
                if can_promote_from_improved && is_explicit_new_feature_verb(verb_target) =>
            {
                Some(TidySectionKind::NewFeatures)
            }
            other => other,
        };
        effective_heading
            .or(dev_kind)
            .or(explicit_kind)
            .or(commit_kind)
            .or_else(|| classify_maintenance_phrase(verb_target))
            .or_else(|| classify_first_word(verb_target))
            .or_else(|| classify_announcement(verb_target))
            .unwrap_or(TidySectionKind::OtherChanges)
    };

    let moved_leading_pr = leading_pr.is_some();
    let final_first = if let Some(pr) = leading_pr {
        if text.contains(&pr) {
            text
        } else {
            format!("{text} ({pr})")
        }
    } else {
        text
    };

    let markdown = if continuations.is_empty() {
        final_first
    } else {
        format!("{final_first}\n{}", continuations.join("\n"))
    };

    ClassifiedItem {
        kind,
        item: TidyItem { tags, markdown },
        stripped_dev_prefix,
        moved_leading_pr,
    }
}

fn map_dev_type(word: &str) -> TidySectionKind {
    match word.to_ascii_lowercase().as_str() {
        "feat" => TidySectionKind::NewFeatures,
        "fix" => TidySectionKind::Fixed,
        "perf" => TidySectionKind::Improved,
        _ => TidySectionKind::Maintenance,
    }
}

fn capitalize_sentence_start(text: &str) -> String {
    let mut chars = text.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    if !first.is_ascii_lowercase() {
        return text.to_owned();
    }
    // Avoid mangling camelCase product/platform names like "iOS", "macOS", "iPhone".
    if chars.clone().next().is_some_and(|c| c.is_ascii_uppercase()) {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    out.push(first.to_ascii_uppercase());
    out.push_str(chars.as_str());
    out
}

fn is_valid_colon_label(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains(['*', '_', '`', '[', ']', '(', ')']) {
        return false;
    }
    let words = trimmed.split_whitespace().count();
    if words == 0 || words > MAX_COLON_LABEL_WORDS {
        return false;
    }
    // Never treat a clause starting with a known change verb (e.g. "Improved the Bash permission prompt:")
    // as a label to skip over.
    if classify_first_word(trimmed).is_some() || classify_maintenance_phrase(trimmed).is_some() {
        return false;
    }
    static RESERVED: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
        [
            "note",
            "notes",
            "tip",
            "tips",
            "warning",
            "warnings",
            "caution",
            "important",
            "example",
            "examples",
            "see",
            "see also",
            "summary",
            "details",
            "update",
            "updates",
            "notice",
            "reminder",
            "caveat",
            "workaround",
            "regression",
            "credits",
            "credit",
            "author",
            "authors",
            "thanks",
            "breaking",
            "breaking change",
            "breaking changes",
            "security",
            "security fix",
            "fixed",
            "fix",
            "added",
            "add",
            "improved",
            "improve",
            "changed",
            "change",
            "updated",
            "removed",
            "remove",
            "deprecated",
            "new",
            "feat",
            "perf",
            "refactor",
            "test",
            "tests",
            "docs",
            "chore",
            "ci",
            "build",
            "style",
            "revert",
            "full changelog",
            "error",
            "bug",
            "issue",
            "cause",
            "impact",
            "status",
            "why",
            "what",
            "how",
            "when",
            "where",
            "todo",
            "tldr",
        ]
        .into_iter()
        .collect()
    });
    !RESERVED.contains(trimmed.to_ascii_lowercase().as_str())
}

fn is_known_area_label(raw: &str) -> bool {
    static KNOWN: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
        [
            "windows",
            "macos",
            "mac",
            "linux",
            "ios",
            "android",
            "web",
            "desktop",
            "mobile",
            "cli",
            "ide",
            "tui",
            "api",
            "sdk",
            "mcp",
            "lsp",
            "ssh",
            "wsl",
            "vscode",
            "vs code",
            "cursor",
            "jetbrains",
            "xcode",
            "browser",
            "terminal",
            "editor",
            "sidebar",
            "tabs",
            "git",
            "docker",
            "chrome",
            "firefox",
            "safari",
            "electron",
            "slack",
            "telegram",
            "discord",
            "teams",
            "imessage",
            "feishu",
            "lark",
            "github",
            "gitlab",
            "linear",
            "jira",
            "notion",
            "bedrock",
            "vertex",
            "bedrock/vertex",
            "windows/linux",
            "macos/linux",
            "ios/android",
            "claude code",
            "claude code on the web",
            "self-hosted runner",
            "app server",
            "cloud agents",
            "remote ssh",
            "agent view",
            "diff viewer",
            "code review",
            "plugins",
            "skills",
            "hooks",
            "agents",
            "workspaces",
            "settings",
            "search",
            "chat",
            "voice",
            "auth",
            "billing",
            "permissions",
            "notifications",
            "composer",
            "sessions",
            "models",
            "memory",
            "tools",
            "sandbox",
            "networking",
            "proxy",
            "telemetry",
        ]
        .into_iter()
        .collect()
    });
    KNOWN.contains(raw.trim().to_ascii_lowercase().as_str())
}

// In linked commit logs these are imperative subjects, not narrative text
// or instructions to the reader.
fn commit_action(scope: &str, text: &str) -> Option<TidySectionKind> {
    if scope.split(',').all(|part| {
        matches!(
            part.trim(),
            "test"
                | "tests"
                | "doc"
                | "docs"
                | "build"
                | "deps"
                | "tools"
                | "benchmark"
                | "ci"
                | "meta"
        )
    }) {
        return Some(TidySectionKind::Maintenance);
    }
    if text
        .split(" (")
        .next()
        .is_some_and(|title| title.ends_with(" fixes"))
    {
        return Some(TidySectionKind::Fixed);
    }
    let mut words = text.split_whitespace();
    let first = words.next()?;
    // "do not keep/shrink/retain ..." trims cost; other negations stop a bug.
    if matches!(first, "do" | "don't") {
        let rest = words.nth(usize::from(first == "do"));
        return Some(match rest {
            Some("keep" | "shrink" | "retain") => TidySectionKind::Improved,
            _ => TidySectionKind::Fixed,
        });
    }
    match first {
        "implement" => Some(TidySectionKind::NewFeatures),
        "guard" | "deflake" | "rethrow" | "disconnect" | "clear" | "destroy" | "pop"
        | "finalize" | "close" | "submit" | "end" | "forward" | "stat" => {
            Some(TidySectionKind::Fixed)
        }
        "pump" | "encode" | "append" | "snapshot" | "yield" | "store" | "give" => {
            Some(TidySectionKind::Improved)
        }
        "lighten" | "scope" | "use" | "read" | "share" | "normalize" | "deduplicate"
        | "validate" | "check" | "avoid" | "cache" | "restrict" | "replace" | "limit" | "swap"
        | "write" | "adopt" | "recognize" | "disallow" | "reject" | "clarify" => {
            Some(TidySectionKind::Improved)
        }
        _ => None,
    }
}

fn classify_maintenance_phrase(text: &str) -> Option<TidySectionKind> {
    let clean = text.trim_start().trim_start_matches(['*', '_']);
    if is_match(&REVERT_LINE, clean.trim_start_matches('['))
        || is_match(&BUMP_LINE, clean)
        || is_match(&UPDATE_DEP_LINE, clean)
    {
        return Some(TidySectionKind::Maintenance);
    }
    None
}

fn is_explicit_new_feature_verb(text: &str) -> bool {
    let clean = text.trim_start().trim_start_matches(['*', '_']);
    let Some(first_token) = clean.split_whitespace().next() else {
        return false;
    };
    let word = first_token
        .trim_end_matches(|c: char| !c.is_ascii_alphabetic())
        .to_ascii_lowercase();
    matches!(word.as_str(), "added" | "new" | "introduced" | "introduces")
}

// Only explicit change phrases in the first clause, excluding later examples.
// Short product/version labels are announcements even when two models
// joined with "and" would otherwise look like a sentence.
static VERSIONED_SUPPORT: OptRegex = LazyLock::new(|| {
    compile(r"^[A-Z][\w.-]* (?:v?\d[\w.-]*)(?: (?:[A-Z\d][\w.-]*|and))* support$")
});
// "<name> is a 27B decision model from ..." introduces a model.
static MODEL_ANNOUNCEMENT: OptRegex =
    LazyLock::new(|| compile(r"^\S+ is an? (?:\d[\w.]* )?[a-z -]{0,40}\bmodel\b"));
static CVE: OptRegex = LazyLock::new(|| compile(r"\bcve-\d{4}-\d{4,}\b"));
static REPAIR: OptRegex = LazyLock::new(|| {
    compile(
        r"(?x)\b(?:
        bug\ fixes | (?:multiple|tab)\ fixes | repaired | addressed\ .*leaks |
        (?:update|patch)\ (?:also\ )?(?:fixed|restored) | now\ .{1,60}\ correctly |
        no\ longer\ (?:crash\w*|fail\w*|hang\w*|stall\w*|freeze\w*|gets?\ stuck|grow\w*|flash\w*|silently|shows?\ spurious) |
        now\ works? | works?\ again | once\ again\ \w+ |
        (?:opens?|loads?|connects?|runs?|responds?|saves?|renders?|starts?)\ again |
        (?:is|are)\ back\ in | fixing\ an? |
        ensured\ .*can['’]t\ hang | no\ longer\ (?:closes?|reopens?|removes?) |
        without\ an?\ [^.]{0,80}\berror
    )\b",
    )
});
static CAPABILITY: OptRegex = LazyLock::new(|| {
    compile(
        r"\b(?:can now|now (?:generally available|available|supported|supports?|allows?|covers|lets|includes|offers)|(?:was|were) added|has a new|can be (?:shared|edited|stopped|activated))\b",
    )
});
static BEHAVIOR: OptRegex = LazyLock::new(|| {
    compile(
        r"(?x)\b(?:
        now\ (?:
            (?:warn|honor|span|produce|remove|write|close|serve|set|map|fill|clamp|clip|pick|
               log|clear|respect|open|resolve|list|stay|appear|prevent|ask|refuse|use|handle|
               follow|report|continue|render|match|show|stream|complete|recover|require|come|
               end|resume|leave|take|wait|keep|preserve|count|refresh|start|return|restore)s? |
            has|applies|shown|\w+ed|work|run|apply|carry|migrate|live|auto-reconnect|clickable|unavailable
        ) |
        instead\ of | rather\ than | remembers | backs\ off | (?:opens?|appears?)\ immediately |
        (?:stays?|remain)\ (?:visible|available|selected|in\ place|collapsed|above) | survives? |
        no\ longer\ see | opens?\ directly |
        no\ longer\ (?:reloads?|warns?|asks?|suggests?|opens?|shows?\ a\ warning|included|started|appear) |
        (?:render|type|load|run|scroll)\ faster | (?:is|are)\ cleaner |
        (?:starts?|opens?|loads?)\ (?:faster|sooner) | (?:is|are)\ (?:faster|easier|more\ responsive|more\ reliable) |
        less\ memory | fewer\ slowdowns | performance\ improvements? | improved\ performance |
        (?:ui|visual)\ polish | (?:keeps?|preserves?)\ (?:your|the|a|consistent) |
        ^(?:redesigned|replaced|restyled|refreshed|refined|renamed|increased|enhanced|
           simplified|moved|expanded|remembered|paused|made\ .*\ (?:faster|easier|case-insensitive)) |
        improvements\ to | clearer | smoother | more\ reliable | explains?\ when
    )\b",
    )
});

fn classify_fallback(text: &str) -> Option<TidySectionKind> {
    let text = text.lines().next()?;
    let plain = strip_inline_markdown(text).to_ascii_lowercase();
    // Keep dots in filenames, commands and versions. Restrict behavior cues to
    // the opening statement, so an example later in the note cannot reclassify it.
    let clause = plain.split(". ").next()?.split(';').next()?;
    if clause.starts_with("security fixes,")
        || clause.contains(" security: stricter ")
        || is_match(&CVE, &plain)
    {
        return Some(TidySectionKind::Security);
    }
    if clause.starts_with("changelog for v")
        || clause.contains(": version bump ")
        || clause.starts_with("version bump ")
    {
        return Some(TidySectionKind::Maintenance);
    }
    if clause.contains("now works like ") || clause.contains("now work like ") {
        return Some(TidySectionKind::Improved);
    }
    if clause.starts_with("used latest ") && clause.contains(" version") {
        return Some(TidySectionKind::Maintenance);
    }
    if clause.contains(" now runs on ") || clause.contains("a redesigned ") {
        return Some(TidySectionKind::Improved);
    }
    if clause.starts_with("no startup crash") || is_match(&REPAIR, clause) {
        return Some(TidySectionKind::Fixed);
    }
    if clause.starts_with("a new ")
        || clause.starts_with("launch ")
        || clause.starts_with("use new ")
        || clause.contains(": sign in via ")
        || clause.starts_with("start a session with your own ")
        || (clause.contains(" support for ") && !clause.contains("no longer"))
        || is_match(&CAPABILITY, clause)
    {
        return Some(TidySectionKind::NewFeatures);
    }
    let subject = clause.split(':').next()?;
    if subject.ends_with(" are removed") || subject.ends_with(" is removed") {
        return Some(TidySectionKind::Removed);
    }
    if is_match(&BEHAVIOR, clause) {
        return Some(TidySectionKind::Improved);
    }
    None
}

fn classify_announcement(text: &str) -> Option<TidySectionKind> {
    let plain = strip_inline_markdown(text).to_ascii_lowercase();
    let clause = plain.split(['.', ';', ':']).next()?;
    if clause.starts_with("sign in to ") {
        return Some(TidySectionKind::NewFeatures);
    }
    if clause.starts_with("only attach ") {
        return Some(TidySectionKind::Improved);
    }
    if clause.starts_with("we announced the deprecation of ")
        || clause.starts_with("deprecation announcement")
        || [
            " are shut down",
            " are now shut down",
            " has been shut down",
            " have been shut down",
        ]
        .iter()
        .any(|suffix| {
            plain.trim_end_matches(['.', ':']).ends_with(suffix)
                || plain.contains(&format!("{suffix}. "))
        })
    {
        return Some(TidySectionKind::Removed);
    }
    if is_match(&MODEL_ANNOUNCEMENT, clause) {
        return Some(TidySectionKind::NewFeatures);
    }
    if [
        " can now ",
        " now supports ",
        " now available ",
        " now covers ",
        " now lets ",
        " now includes ",
        " now offers ",
    ]
    .iter()
    .any(|phrase| clause.contains(phrase))
    {
        return Some(TidySectionKind::NewFeatures);
    }
    if [
        " now refuses ",
        " now asks ",
        " now migrate ",
        " now shows ",
        " now uses ",
        " now handles ",
    ]
    .iter()
    .any(|phrase| clause.contains(phrase))
    {
        return Some(TidySectionKind::Improved);
    }
    None
}

fn classify_first_word(text: &str) -> Option<TidySectionKind> {
    let clean = text.trim_start().trim_start_matches(['*', '_']);
    let clean = clean
        .strip_prefix('[')
        .and_then(|s| s.split_once("]("))
        .map_or(clean, |(label, _)| {
            label.split_once(": ").map_or(label, |(_, rest)| rest)
        });
    let mut words = clean.split_whitespace();
    let first_token = words.next()?;
    let first_token = match first_token.to_ascii_lowercase().as_str() {
        "we" | "we've" | "we’ve" => words.next()?,
        _ => first_token,
    };
    let word = first_token
        .trim_end_matches(|c: char| !c.is_ascii_alphabetic())
        .to_ascii_lowercase();

    // Two-word phrase: "Speed up" / "Sped up" / "Speeds up" -> Improved.
    if matches!(word.as_str(), "speed" | "speeds" | "sped")
        && let Some(second) = words.next()
        && second
            .trim_end_matches(|c: char| !c.is_ascii_alphabetic())
            .eq_ignore_ascii_case("up")
    {
        return Some(TidySectionKind::Improved);
    }

    // A menu command can itself be the subject of a repair.
    if word == "create" && clean.contains(" now works") {
        return Some(TidySectionKind::Fixed);
    }

    match word.as_str() {
        "offer" | "create" | "publish" | "browse" | "accept" | "expose" | "stabilize"
        | "stabilized" | "launched" | "released" | "added" | "add" | "adds" | "new"
        | "introduce" | "introduced" | "introduces" | "support" | "supports" | "enable"
        | "enabled" | "enables" | "allow" | "allows" => Some(TidySectionKind::NewFeatures),
        "route" | "reconcile" | "revalidate" | "explain" | "switch" | "tell" | "reload" | "ask"
        | "save" | "list" | "require" | "pause" | "finish" | "move" | "skip" | "extend"
        | "raised" | "lowered" | "honor" | "respect" | "enforce" | "apply" | "report" | "carry"
        | "improved" | "improve" | "improves" | "faster" | "better" | "changed" | "change"
        | "changes" | "updated" | "update" | "updates" | "optimised" | "optimized" | "optimise"
        | "optimize" | "keep" | "kept" | "keeps" | "preserve" | "preserved" | "preserves"
        | "reuse" | "reused" | "reuses" | "reduce" | "reduced" | "reduces" | "overlap"
        | "overlapped" | "overlaps" | "show" | "showed" | "shown" | "shows" | "display"
        | "displayed" | "displays" | "surface" | "surfaced" | "surfaces" => {
            Some(TidySectionKind::Improved)
        }
        "stop" | "refuse" | "fixed" | "fix" | "fixes" | "resolved" | "resolve" | "resolves"
        | "prevent" | "prevented" | "prevents" | "corrected" | "correct" | "retry" | "retried"
        | "retries" | "restore" | "restored" | "restores" | "recover" | "recovered"
        | "recovers" | "handle" | "handled" | "handles" => Some(TidySectionKind::Fixed),
        "removed" | "remove" | "removes" | "deprecated" | "deprecate" | "deprecates" | "retire"
        | "retired" | "dropped" | "drop" | "drops" => Some(TidySectionKind::Removed),
        _ => None,
    }
}
