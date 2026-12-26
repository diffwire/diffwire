use super::*;
use crate::parse::adapters::{self, Files};
use diffwire_core::{Catalog, TidyItem, TidySection, TidySectionKind};
use jiff::Timestamp;

fn find_section(tidy: &TidyNotes, kind: TidySectionKind) -> Option<&TidySection> {
    tidy.sections.iter().find(|s| s.kind == kind)
}

fn all_items(tidy: &TidyNotes) -> Vec<&TidyItem> {
    tidy.sections.iter().flat_map(|s| &s.items).collect()
}

fn all_item_texts(tidy: &TidyNotes) -> Vec<&str> {
    all_items(tidy)
        .iter()
        .map(|i| i.markdown.as_str())
        .collect()
}

fn section_kinds(tidy: &TidyNotes) -> Vec<TidySectionKind> {
    tidy.sections.iter().map(|s| s.kind).collect()
}

/// Count top-level change bullet lines in a raw markdown snippet (outside code fences).
fn count_top_level_bullets(md: &str) -> usize {
    let mut fence = FenceState::default();
    let mut count = 0;
    for line in md.lines() {
        if fence.step(line) {
            continue;
        }
        let trimmed_start = line.trim_start();
        let indent = line.len() - trimmed_start.len();
        if indent == 0 && (is_match(&UNORDERED_LIST, line) || is_match(&ORDERED_LIST, line)) {
            count += 1;
        }
    }
    count
}

#[test]
fn canonical_order_emphasis_and_collapsed_defaults() {
    let raw = "\
## Maintenance
- Bump dependencies

## Security fixes
- Patched SSRF in webhook preview

## Breaking changes
- Dropped legacy v1 API

## Removed
- Removed deprecated `--old` flag

## Bug fixes
- Fixed crash on wake

## Improvements
- Faster workspace indexing

## New features
- Added command palette

## Highlights
Summary paragraph for this release.
- Headline feature highlight

## What's changed
- Miscellaneous tweak with unclear verb
";
    let tidy = tidy_markdown(raw, "v2.0.0", Some("2.0.0"));
    assert_eq!(
        section_kinds(&tidy),
        vec![
            TidySectionKind::Highlights,
            TidySectionKind::NewFeatures,
            TidySectionKind::Improved,
            TidySectionKind::Fixed,
            TidySectionKind::Removed,
            TidySectionKind::BreakingChanges,
            TidySectionKind::Security,
            TidySectionKind::OtherChanges,
            TidySectionKind::Maintenance,
        ]
    );
    assert!(tidy.has_changes);
    assert_eq!(all_items(&tidy).len(), count_top_level_bullets(raw));

    for section in &tidy.sections {
        assert_eq!(section.count, section.items.len() as u32);
        assert_eq!(
            section.emphasized,
            matches!(
                section.kind,
                TidySectionKind::BreakingChanges | TidySectionKind::Security
            )
        );
        assert_eq!(
            section.collapsed,
            section.kind == TidySectionKind::Maintenance
        );
    }

    let highlights = find_section(&tidy, TidySectionKind::Highlights).unwrap();
    assert_eq!(
        highlights.prose_markdown.as_deref(),
        Some("Summary paragraph for this release.")
    );
    assert_eq!(highlights.items.len(), 1);
    assert_eq!(highlights.items[0].markdown, "Headline feature highlight");
}

#[test]
fn already_canonical_note_has_no_changes_and_preserves_nested_items() {
    let raw = "# Release v1.2.3\r\n\r\n\r\n### Highlights ###\r\n*   First item\r\n  +  Nested item\r\n\r\n\r\n\r\nNew Features\r\n---\r\n*  Added second item\r\n\r\n---\r\n";
    let tidy = tidy_markdown(raw, "Release v1.2.3", Some("1.2.3"));
    assert_eq!(
        section_kinds(&tidy),
        vec![TidySectionKind::Highlights, TidySectionKind::NewFeatures]
    );
    let hl = find_section(&tidy, TidySectionKind::Highlights).unwrap();
    assert_eq!(hl.items[0].markdown, "First item\n- Nested item");
    let nf = find_section(&tidy, TidySectionKind::NewFeatures).unwrap();
    assert_eq!(nf.items[0].markdown, "Added second item");
    assert!(!tidy.has_changes);
}

#[test]
fn classification_precedence_headings_dev_prefixes_first_words_and_other() {
    let raw = "\
## Bug fixes & performance
- Added extra retry jitter

## Improvements and bug fixes
- feat(web): add live search filter
- fix: block competing starts on reconnect
- perf(indexer): speed up FTS rebuild
- refactor: extract parser helpers
- test: add regression fixtures
- tests: cover edge cases
- docs: document keyboard shortcuts
- chore(deps): bump serde to 1.0.230
- ci: cache rust toolchain
- build: strip debug symbols
- style: run cargo fmt
- revert: undo experimental flag
- feat(api)!: drop v1 endpoint
- [VSCode] Added inline diff preview
- [Claude Code on the web] Fixed session resume after idle
- Windows: Improved file watcher startup
- Enable dark scrollbar styling
- Support custom themes
- Allow keyboard navigation
- Introduce streaming parser
- Faster cold launch
- Better error messages
- Changed default polling interval
- Updated sqlite to 3.49
- Optimised memory usage
- Optimized layout pass
- Resolved deadlock on quit
- Prevented duplicate toast banners
- Corrected date sorting
- Deprecated legacy config key
- Dropped Node 18 support
- Press `Ctrl+K` to open the command palette
";
    let tidy = tidy_markdown(raw, "v3.0.0", Some("3.0.0"));
    assert_eq!(all_items(&tidy).len(), count_top_level_bullets(raw));

    // (a) "Bug fixes & performance" maps to Fixed even though bullet starts with "Added".
    let fixed = find_section(&tidy, TidySectionKind::Fixed).unwrap();
    assert!(
        fixed
            .items
            .iter()
            .any(|i| i.markdown == "Added extra retry jitter")
    );
    // (b) "fix: block competing starts..." -> prefix removed, first letter capitalised.
    assert!(
        fixed
            .items
            .iter()
            .any(|i| i.markdown == "Block competing starts on reconnect" && i.tags.is_empty())
    );
    // Natural wording "Fixed ..." kept as written with area tag extracted.
    assert!(fixed.items.iter().any(|i| {
        i.markdown == "Fixed session resume after idle" && i.tags == vec!["Claude Code on the web"]
    }));
    // First-word Fixed verbs.
    for expected in [
        "Resolved deadlock on quit",
        "Prevented duplicate toast banners",
        "Corrected date sorting",
    ] {
        assert!(
            fixed.items.iter().any(|i| i.markdown == expected),
            "missing in Fixed: {expected}"
        );
    }

    // New Features: feat(web) stripped + tag "web", [VSCode] tag, first-word verbs.
    let features = find_section(&tidy, TidySectionKind::NewFeatures).unwrap();
    assert!(
        features
            .items
            .iter()
            .any(|i| { i.markdown == "Add live search filter" && i.tags == vec!["web"] })
    );
    assert!(
        features
            .items
            .iter()
            .any(|i| { i.markdown == "Added inline diff preview" && i.tags == vec!["VSCode"] })
    );
    for expected in [
        "Enable dark scrollbar styling",
        "Support custom themes",
        "Allow keyboard navigation",
        "Introduce streaming parser",
    ] {
        assert!(
            features.items.iter().any(|i| i.markdown == expected),
            "missing in New Features: {expected}"
        );
    }

    // Improved: perf(indexer) + Windows: tag + first-word verbs.
    let improved = find_section(&tidy, TidySectionKind::Improved).unwrap();
    assert!(
        improved
            .items
            .iter()
            .any(|i| { i.markdown == "Speed up FTS rebuild" && i.tags == vec!["indexer"] })
    );
    assert!(
        improved.items.iter().any(|i| {
            i.markdown == "Improved file watcher startup" && i.tags == vec!["Windows"]
        })
    );
    for expected in [
        "Faster cold launch",
        "Better error messages",
        "Changed default polling interval",
        "Updated sqlite to 3.49",
        "Optimised memory usage",
        "Optimized layout pass",
    ] {
        assert!(
            improved.items.iter().any(|i| i.markdown == expected),
            "missing in Improved: {expected}"
        );
    }

    // Removed
    let removed = find_section(&tidy, TidySectionKind::Removed).unwrap();
    assert_eq!(removed.items.len(), 2);

    // Breaking Changes from feat!(api):
    let breaking = find_section(&tidy, TidySectionKind::BreakingChanges).unwrap();
    assert!(breaking.emphasized);
    assert_eq!(breaking.items.len(), 1);
    assert_eq!(breaking.items[0].tags, vec!["api"]);
    assert_eq!(breaking.items[0].markdown, "Drop v1 endpoint");

    // Maintenance: refactor, test, tests, docs, chore(deps), ci, build, style, revert = 9 items.
    let maint = find_section(&tidy, TidySectionKind::Maintenance).unwrap();
    assert!(maint.collapsed);
    assert_eq!(maint.items.len(), 9);
    assert!(
        maint
            .items
            .iter()
            .any(|i| { i.markdown == "Bump serde to 1.0.230" && i.tags == vec!["deps"] })
    );

    // Other Changes: unclear verb "Press ..." never guessed.
    let other = find_section(&tidy, TidySectionKind::OtherChanges).unwrap();
    assert_eq!(other.items.len(), 1);
    assert_eq!(
        other.items[0].markdown,
        "Press `Ctrl+K` to open the command palette"
    );
}

#[test]
fn removes_orca_recent_releases_section_and_keeps_current_notes() {
    let raw = "\
## Faster terminal startup and bot file attachments

*   Terminal sessions open 40% faster on Windows.
*   Send files from Telegram and iMessage bots directly.

### Recent releases

*   **v1.4.314** — Fixed workspace restore race.
*   **v1.4.313** — Files from your bots and account switching.
*   **v1.4.312** — Improved diff viewer scrolling.

## Bug Fixes

*   Fixed reconnect loop after sleep.
";
    let tidy = tidy_markdown(raw, "1.4.315", Some("1.4.315"));
    let hl = find_section(&tidy, TidySectionKind::Highlights).unwrap();
    assert_eq!(
        hl.prose_markdown.as_deref(),
        Some("### Faster terminal startup and bot file attachments")
    );
    assert_eq!(hl.items.len(), 2);
    assert!(
        hl.items[0]
            .markdown
            .contains("Terminal sessions open 40% faster")
    );

    let fixed = find_section(&tidy, TidySectionKind::Fixed).unwrap();
    assert_eq!(fixed.items.len(), 1);
    assert_eq!(fixed.items[0].markdown, "Fixed reconnect loop after sleep.");

    let joined = all_item_texts(&tidy).join("\n");
    assert!(!joined.contains("Recent releases"));
    assert!(!joined.contains("v1.4.314"));
    assert!(!joined.contains("v1.4.313"));
    assert!(tidy.has_changes);
}

#[test]
fn removes_bold_or_plain_recent_releases_block() {
    let raw = "\
- Added dark scrollbar styling.

**Recent releases**
- v1.4.314: Previous build
- v1.4.313: Older build
";
    let tidy = tidy_markdown(raw, "1.4.315", Some("1.4.315"));
    assert_eq!(section_kinds(&tidy), vec![TidySectionKind::NewFeatures]);
    assert_eq!(all_item_texts(&tidy), vec!["Added dark scrollbar styling."]);
}

#[test]
fn removes_dead_full_changelog_text_but_keeps_real_compare_link() {
    let dead = "\
**v0.1.17-nightly.20261217.6386** · 123 changes from 27 contributors

- Fixed sidebar layout jitter.

**Full Changelog**: v0.1.16...v0.1.17
Full changelog
";
    let tidy_dead = tidy_markdown(dead, "T3 Code Nightly", Some("0.1.17"));
    assert!(
        find_section(&tidy_dead, TidySectionKind::Fixed)
            .unwrap()
            .items
            .iter()
            .any(|i| i.markdown == "Fixed sidebar layout jitter.")
    );
    assert!(tidy_dead.footer_markdown.is_none());

    let live = "\
- Fixed sidebar layout jitter.

**Full Changelog**: https://github.com/pingdotgg/t3code/compare/v0.1.16...v0.1.17
";
    let tidy_live = tidy_markdown(live, "T3 Code v0.1.17", Some("0.1.17"));
    assert_eq!(
        tidy_live.footer_markdown.as_deref(),
        Some("**Full Changelog**: https://github.com/pingdotgg/t3code/compare/v0.1.16...v0.1.17")
    );
}

#[test]
fn separates_github_contributors_and_preserves_compare_link() {
    let raw = "\
## What's Changed
* Add streaming markdown renderer by @alice in https://github.com/org/repo/pull/101
* Fix Windows dark titlebar flicker by [@bob](https://github.com/bob) in [#102](https://github.com/org/repo/pull/102)
* Reduce memory use in indexer by @alice and @charlie in #103

## New Contributors
* @bob made their first contribution in https://github.com/org/repo/pull/102

**Full Changelog**: https://github.com/org/repo/compare/v1.0.0...v1.1.0
";
    let tidy = tidy_markdown(raw, "v1.1.0", Some("1.1.0"));

    assert_eq!(
        find_section(&tidy, TidySectionKind::NewFeatures)
            .unwrap()
            .items[0]
            .markdown,
        "Add streaming markdown renderer ([#101](https://github.com/org/repo/pull/101))"
    );
    assert_eq!(
        find_section(&tidy, TidySectionKind::Fixed).unwrap().items[0].markdown,
        "Fix Windows dark titlebar flicker ([#102](https://github.com/org/repo/pull/102))"
    );
    assert_eq!(
        find_section(&tidy, TidySectionKind::Improved)
            .unwrap()
            .items[0]
            .markdown,
        "Reduce memory use in indexer (#103)"
    );
    assert_eq!(
        tidy.footer_markdown.as_deref(),
        Some("**Full Changelog**: https://github.com/org/repo/compare/v1.0.0...v1.1.0")
    );
    assert!(tidy.has_changes);

    let credits = tidy.credits_markdown.expect("expected credits");
    assert_eq!(tidy.contributor_count, 3);
    assert!(credits.contains("[@bob](https://github.com/bob) made their first contribution"));
    assert!(credits.contains("[@alice](https://github.com/alice)"));
    assert!(credits.contains("[@charlie](https://github.com/charlie)"));
}

#[test]
fn extracts_codex_orca_and_t3code_credits_without_false_positives() {
    let codex = "\
* [#41003](https://github.com/openai/codex/pull/41003) Backport retained-image compaction budgeting to 0.150 [@alice-dev](https://github.com/alice-dev)
* Press `Ctrl+X` then `o` to fold both trays. ([#68006](https://github.com/openai/codex/pull/68006))
* Support `@openai/codex` workspace config override by @dev-one in [#68007](https://github.com/openai/codex/pull/68007)
* Improve sandbox error message (@dev-two)
* Add `@mentions` and `@plugin-creator` autocomplete in the composer
* Improve @-mentions filtering in threads
* Fix ``by @not-an-author`` and `(@fake)` parsing in commit templates
* - `@mentions`
* Contact support@openai.com for enterprise tokens
* Credits: fixed credit balance display in billing
";
    let tidy = tidy_markdown(codex, "Codex CLI 0.179.0", Some("0.179.0"));
    assert!(tidy.has_changes);
    assert_eq!(all_items(&tidy).len(), count_top_level_bullets(codex));
    let texts = all_item_texts(&tidy);
    assert!(texts.contains(&"Backport retained-image compaction budgeting to 0.150 ([#41003](https://github.com/openai/codex/pull/41003))"));
    assert!(texts.iter().all(|t| !t.contains("@alice-dev")));
    assert!(texts.contains(&"Support `@openai/codex` workspace config override ([#68007](https://github.com/openai/codex/pull/68007))"));
    assert!(texts.contains(&"Improve sandbox error message"));
    assert!(texts.contains(&"Add `@mentions` and `@plugin-creator` autocomplete in the composer"));
    assert!(texts.contains(&"Improve @-mentions filtering in threads"));
    assert!(texts.contains(&"Fix ``by @not-an-author`` and `(@fake)` parsing in commit templates"));
    assert!(texts.contains(&"Contact support@openai.com for enterprise tokens"));
    assert!(texts.contains(&"Credits: fixed credit balance display in billing"));

    let credits = tidy.credits_markdown.expect("expected credits");
    assert_eq!(tidy.contributor_count, 3);
    assert!(credits.contains("[@alice-dev](https://github.com/alice-dev)"));
    assert!(credits.contains("[@dev-one](https://github.com/dev-one)"));
    assert!(credits.contains("[@dev-two](https://github.com/dev-two)"));
    for bad in [
        "openai",
        "mentions",
        "plugin-creator",
        "not-an-author",
        "fake",
    ] {
        assert!(
            !credits.contains(bad),
            "unexpected handle {bad} in {credits}"
        );
    }
}

#[test]
fn bare_feature_handle_bullets_are_not_treated_as_credits() {
    let raw = "\
## New Features

- @mentions
- @plugin-creator
- @-mentions
- `@mentions`
";
    let tidy = tidy_markdown(raw, "v1.0.0", Some("1.0.0"));
    assert!(tidy.credits_markdown.is_none());
    assert_eq!(tidy.contributor_count, 0);
    assert!(!tidy.has_changes);
    assert_eq!(
        all_item_texts(&tidy),
        vec!["@mentions", "@plugin-creator", "@-mentions", "`@mentions`"]
    );
}

#[test]
fn converts_avatar_credit_lists_into_github_links() {
    let raw = "\
- Faster cold startup.

## Contributors

[![@alice](https://avatars.githubusercontent.com/u/1?v=4)](https://github.com/alice) [![@bob](https://avatars.githubusercontent.com/u/2?v=4)](https://github.com/bob)
";
    let tidy = tidy_markdown(raw, "v2.0.0", Some("2.0.0"));
    assert_eq!(section_kinds(&tidy), vec![TidySectionKind::Improved]);
    assert_eq!(all_item_texts(&tidy), vec!["Faster cold startup."]);
    let credits = tidy.credits_markdown.expect("expected credits");
    assert_eq!(tidy.contributor_count, 2);
    assert_eq!(
        credits,
        "[@alice](https://github.com/alice), [@bob](https://github.com/bob)"
    );
}

#[test]
fn preserves_code_fences_verbatim() {
    let raw = "\
## Usage

```markdown
# Not a shifted heading
*   keep marker by @someone in #1
### Recent releases
- v0.1.0
```
";
    let tidy = tidy_markdown(raw, "v1.0.0", Some("1.0.0"));
    let hl = find_section(&tidy, TidySectionKind::Highlights).unwrap();
    let prose = hl.prose_markdown.as_deref().unwrap();
    assert!(prose.contains("# Not a shifted heading"));
    assert!(prose.contains("*   keep marker by @someone in #1"));
    assert!(prose.contains("### Recent releases"));
    assert!(tidy.credits_markdown.is_none());
}

#[test]
fn handles_standalone_credit_bullets_and_keeps_single_heading_bodies() {
    let single_heading = "## Only a headline summary";
    let tidy_single = tidy_markdown(single_heading, "1.4.313", Some("1.4.313"));
    let hl = find_section(&tidy_single, TidySectionKind::Highlights).unwrap();
    assert_eq!(
        hl.prose_markdown.as_deref(),
        Some("Only a headline summary")
    );

    let standalone_credit = "\
- Fixed race condition in queue worker.
- by @solo-dev in #42
";
    let tidy = tidy_markdown(standalone_credit, "v1.0.1", Some("1.0.1"));
    assert_eq!(
        all_item_texts(&tidy),
        vec!["Fixed race condition in queue worker."]
    );
    assert_eq!(tidy.contributor_count, 1);
    assert_eq!(
        tidy.credits_markdown.as_deref(),
        Some("[@solo-dev](https://github.com/solo-dev)")
    );
}

#[test]
fn empty_or_count_stub_notes_tidy_to_empty() {
    assert!(
        tidy_markdown("## 0.2.2\n", "0.2.2", Some("0.2.2"))
            .sections
            .is_empty()
    );
    assert!(
        tidy_markdown(
            "## Bug fixes\n\n## Improvements\n",
            "0.2.35",
            Some("0.2.35")
        )
        .sections
        .is_empty()
    );
    assert!(
        tidy_markdown("### Bug fixes\n\nFixes(1)\n", "Bug fixes", Some("2.0.4"))
            .sections
            .is_empty()
    );
}

#[test]
fn per_source_rich_patterns_assign_sections_tags_prefixes_and_lose_zero_lines() {
    // 1. Claude Code: What's changed + [VSCode], [Claude Code on the web], Windows: + natural verbs
    let claude = "\
## What's changed

- Added `/tidy-shelf --by-colour` to sort a shelf and those below it
- [VSCode] Fixed diff gutter alignment in split editors
- [Claude Code on the web] Improved session reconnect speed
- Windows: Fixed path escaping in hook commands
- Removed deprecated `--legacy-json` flag
";
    let t_claude = tidy_markdown(claude, "v2.1.352", Some("2.1.352"));
    assert_eq!(all_items(&t_claude).len(), count_top_level_bullets(claude));
    assert_eq!(
        section_kinds(&t_claude),
        vec![
            TidySectionKind::NewFeatures,
            TidySectionKind::Improved,
            TidySectionKind::Fixed,
            TidySectionKind::Removed,
        ]
    );
    assert_eq!(
        find_section(&t_claude, TidySectionKind::Fixed)
            .unwrap()
            .items[0]
            .tags,
        vec!["VSCode"]
    );
    assert_eq!(
        find_section(&t_claude, TidySectionKind::Fixed)
            .unwrap()
            .items[1]
            .tags,
        vec!["Windows"]
    );
    assert_eq!(
        find_section(&t_claude, TidySectionKind::Improved)
            .unwrap()
            .items[0]
            .tags,
        vec!["Claude Code on the web"]
    );
    assert!(find_section(&t_claude, TidySectionKind::OtherChanges).is_none());

    // 2. Antigravity CLI: flat bullets with natural verbs
    let cli = "\
- Added Garden View (`agy garden`)
- Improved terminal resize handling
- Fixed duplicate notification on resume
";
    let t_cli = tidy_markdown(cli, "1.6.0", Some("1.6.0"));
    assert_eq!(all_items(&t_cli).len(), count_top_level_bullets(cli));
    assert_eq!(
        section_kinds(&t_cli),
        vec![
            TidySectionKind::NewFeatures,
            TidySectionKind::Improved,
            TidySectionKind::Fixed,
        ]
    );
    assert!(t_cli.has_changes);

    // 3. Codex: [Skills] area heading + leading PR links moved to end + dev prefixes + author links
    let codex = "\
## [Skills]
- [#41001](https://github.com/openai/codex/pull/41001) feat(cli): add skill templates [@alice-dev](https://github.com/alice-dev)
- [#41002](https://github.com/openai/codex/pull/41002) fix(tui): prevent sidebar flicker [@alice-dev](https://github.com/alice-dev)
- Press `Ctrl+X` then `o` to fold both trays. ([#68006](https://github.com/openai/codex/pull/68006))
";
    let t_codex = tidy_markdown(codex, "Codex CLI 0.179.0", Some("0.179.0"));
    assert_eq!(all_items(&t_codex).len(), count_top_level_bullets(codex));
    let nf = find_section(&t_codex, TidySectionKind::NewFeatures).unwrap();
    assert_eq!(nf.items[0].tags, vec!["Skills", "cli"]);
    assert_eq!(
        nf.items[0].markdown,
        "Add skill templates ([#41001](https://github.com/openai/codex/pull/41001))"
    );
    let fx = find_section(&t_codex, TidySectionKind::Fixed).unwrap();
    assert_eq!(fx.items[0].tags, vec!["Skills", "tui"]);
    assert_eq!(
        fx.items[0].markdown,
        "Prevent sidebar flicker ([#41002](https://github.com/openai/codex/pull/41002))"
    );
    let skills = find_section(&t_codex, TidySectionKind::Publisher).unwrap();
    assert_eq!(skills.title, "Skills");
    assert!(skills.items[0].tags.is_empty());
    assert_eq!(t_codex.contributor_count, 1);

    // 4. Grok Build: Features / Bug fixes headings
    let grok_build = "\
# 1.0.9 — 2026-08-24

## Features

- **New sessions in the interactive TUI** now start in auto mode by default.

## Bug Fixes

- Fixed shell quoting on Windows.
";
    let t_gb = tidy_markdown(grok_build, "1.0.9", Some("1.0.9"));
    assert_eq!(all_items(&t_gb).len(), count_top_level_bullets(grok_build));
    assert_eq!(
        section_kinds(&t_gb),
        vec![TidySectionKind::NewFeatures, TidySectionKind::Fixed]
    );

    // 5. Orca: New in this release + area headings under mixed "Improvements and bug fixes"
    let orca = "\
## New in this release

- **Bot file attachments**: Send files from Telegram and iMessage.

## Improvements and bug fixes

### Browser
- Fixed DevTools panel closing unexpectedly.
- Added zoom reset shortcut.

### Phone & mobile
- Improved reconnect reliability on cellular networks.

### Workspaces, sidebar & tabs
- Reorder pinned tabs with drag and drop.

### Recent releases
- **v1.4.312** — Older release
";
    let t_orca = tidy_markdown(orca, "1.4.313", Some("1.4.313"));
    // 5 non-clutter change lines (Recent releases bullet dropped intentionally as clutter).
    assert_eq!(all_items(&t_orca).len(), 5);
    assert_eq!(
        section_kinds(&t_orca),
        vec![
            TidySectionKind::Highlights,
            TidySectionKind::NewFeatures,
            TidySectionKind::Improved,
            TidySectionKind::Fixed,
            TidySectionKind::Publisher,
        ]
    );
    assert_eq!(
        find_section(&t_orca, TidySectionKind::NewFeatures)
            .unwrap()
            .items[0]
            .tags,
        vec!["Browser"]
    );
    assert_eq!(
        find_section(&t_orca, TidySectionKind::Fixed).unwrap().items[0].tags,
        vec!["Browser"]
    );
    assert_eq!(
        find_section(&t_orca, TidySectionKind::Improved)
            .unwrap()
            .items[0]
            .tags,
        vec!["Phone & mobile"]
    );
    assert_eq!(
        find_section(&t_orca, TidySectionKind::Publisher)
            .unwrap()
            .title,
        "Workspaces, sidebar & tabs"
    );

    // 6. T3 Code: nightly banner + headline features + What's Changed dev list -> Highlights + collapsed Full changelog
    let t3 = "\
**v0.1.17-nightly.20261217.6386** · 123 changes from 27 contributors

## Headline features
- Live worktree switcher in the sidebar

## What's Changed
* feat(web): support split diff view by @alice in https://github.com/pingdotgg/t3code/pull/901
* fix: block competing starts during resume by @bob in https://github.com/pingdotgg/t3code/pull/902
* chore: update lockfile by @alice in https://github.com/pingdotgg/t3code/pull/903

## New Contributors
* @bob made their first contribution in https://github.com/pingdotgg/t3code/pull/902
";
    let t_t3 = tidy_markdown(t3, "T3 Code Nightly", Some("0.1.17-nightly.20261217.6386"));
    // 4 real change lines (1 headline + 3 What's Changed; New Contributors separated to credits).
    assert_eq!(all_items(&t_t3).len(), 4);
    assert_eq!(
        section_kinds(&t_t3),
        vec![TidySectionKind::Highlights, TidySectionKind::FullChangelog]
    );
    let t3_hl = find_section(&t_t3, TidySectionKind::Highlights).unwrap();
    assert!(
        t3_hl
            .prose_markdown
            .as_deref()
            .unwrap()
            .contains("123 changes from 27 contributors")
    );
    assert_eq!(
        t3_hl.items[0].markdown,
        "Live worktree switcher in the sidebar"
    );
    let t3_fc = find_section(&t_t3, TidySectionKind::FullChangelog).unwrap();
    assert!(t3_fc.collapsed);
    assert_eq!(t3_fc.count, 3);
    assert_eq!(t3_fc.items[0].tags, vec!["web"]);
    assert_eq!(
        t3_fc.items[0].markdown,
        "Support split diff view ([#901](https://github.com/pingdotgg/t3code/pull/901))"
    );
    assert_eq!(
        t3_fc.items[1].markdown,
        "Block competing starts during resume ([#902](https://github.com/pingdotgg/t3code/pull/902))"
    );
    assert_eq!(t_t3.contributor_count, 2);
}

#[test]
fn tidies_all_bundled_source_fixtures_safely_and_losslessly() {
    let catalog = Catalog::bundled().unwrap();
    let cases: &[(&str, &str)] = &[
        (
            "claude-code",
            include_str!("../../../tests/fixtures/claude-code.json"),
        ),
        (
            "antigravity-cli",
            include_str!("../../../tests/fixtures/antigravity-cli.json"),
        ),
        (
            "t3code",
            include_str!("../../../tests/fixtures/t3code.json"),
        ),
        ("orca", include_str!("../../../tests/fixtures/orca.json")),
        (
            "grok-bot",
            include_str!("../../../tests/fixtures/grok-bot.html"),
        ),
        (
            "chatgpt",
            include_str!("../../../tests/fixtures/chatgpt.xml"),
        ),
        ("codex", include_str!("../../../tests/fixtures/codex.html")),
    ];
    let mut expected_titles: Vec<(&str, &str)> = vec![
        ("claude-code", "2.1.352"),
        ("antigravity-cli", "1.6.0"),
        ("t3code", "0.1.17-nightly.20261217.6386"),
        ("orca", "1.4.313"),
        (
            "grok-bot",
            "Tea timers, a paper calendar, and quieter bells",
        ),
        ("chatgpt", "Choose more than one paper size for a notebook"),
        ("codex", "0.179.0"),
    ];
    for (id, raw) in cases {
        let source = catalog.sources.iter().find(|s| s.id == *id).unwrap();
        let rows = adapters::parse(
            source,
            &source.fetch_url().unwrap(),
            raw,
            &Files::default(),
            Timestamp::UNIX_EPOCH,
        )
        .unwrap();
        let first = tidy_release_with_source(&rows[0], Some(&source.name));
        if let Some(pos) = expected_titles.iter().position(|(k, _)| k == id) {
            let (_, expected) = expected_titles.remove(pos);
            assert_eq!(first.title, expected, "tidy title for {id}");
        }
        for row in &rows {
            let tidy = tidy_release_with_source(row, Some(&source.name));
            assert!(!tidy.sections.is_empty(), "empty tidy sections for {id}");
            // Verify lossless bullet line count on every bundled fixture!
            let in_bullets = count_top_level_bullets(&row.body_markdown);
            let out_items = all_items(&tidy).len();
            assert_eq!(
                out_items, in_bullets,
                "lost/gained change items for {id}: in={in_bullets}, out={out_items}"
            );
        }
    }
    assert!(expected_titles.is_empty());

    // Grok Bot dedicated full changelog fixture: maps New / Improved / Fixed / Removed
    // and extracts single & multi version chips into area tags.
    let grok_bot = catalog.sources.iter().find(|s| s.id == "grok-bot").unwrap();
    let gb_rows = adapters::parse(
        grok_bot,
        &grok_bot.fetch_url().unwrap(),
        include_str!("../../../tests/fixtures/grok-bot.html"),
        &Files::default(),
        Timestamp::UNIX_EPOCH,
    )
    .unwrap();
    let gb_tidy = tidy_release_with_source(&gb_rows[0], Some(&grok_bot.name));
    assert_eq!(
        section_kinds(&gb_tidy),
        vec![
            TidySectionKind::NewFeatures,
            TidySectionKind::Improved,
            TidySectionKind::Fixed,
            TidySectionKind::Removed,
        ]
    );
    let gb_new = find_section(&gb_tidy, TidySectionKind::NewFeatures).unwrap();
    assert_eq!(gb_new.count, 3);
    assert_eq!(gb_new.items[0].tags, vec!["Desktop 1.12.1+"]);
    assert!(gb_new.items[1].tags.is_empty());
    assert_eq!(
        gb_new.items[2].tags,
        vec!["Desktop 1.9.0+", "iPhone 1.30.0+", "Android 1.30.0+"]
    );
    assert!(!gb_new.items[0].markdown.contains("Desktop 1.12.1+"));
    let gb_fixed = find_section(&gb_tidy, TidySectionKind::Fixed).unwrap();
    assert_eq!(gb_fixed.count, 2);
    assert_eq!(gb_fixed.items[0].tags, vec!["Desktop 1.12.1+"]);
    let gb_removed = find_section(&gb_tidy, TidySectionKind::Removed).unwrap();
    assert_eq!(gb_removed.count, 1);
    assert_eq!(gb_removed.items[0].tags, vec!["Desktop 1.12.1+"]);
    assert!(gb_tidy.has_changes);

    // Antigravity IDE with hydrated accordion details:
    // Highlights intro + 5 "Feature: Added ..." promoted to New Features + 1 Updated in Improved + 3 Fixed.
    let ide = catalog
        .sources
        .iter()
        .find(|s| s.id == "antigravity-ide")
        .unwrap();
    let mut ide_files = Files::default();
    ide_files.details.insert(
        "ide".into(),
        include_str!("../../../tests/fixtures/antigravity-ide-details.json").into(),
    );
    let ide_rows = adapters::parse(
        ide,
        &ide.fetch_url().unwrap(),
        include_str!("../../../tests/fixtures/antigravity-ide.html"),
        &ide_files,
        Timestamp::UNIX_EPOCH,
    )
    .unwrap();
    let ide_tidy = tidy_release_with_source(&ide_rows[0], Some(&ide.name));
    assert_eq!(
        section_kinds(&ide_tidy),
        vec![
            TidySectionKind::Highlights,
            TidySectionKind::NewFeatures,
            TidySectionKind::Improved,
            TidySectionKind::Fixed,
        ]
    );
    assert_eq!(
        find_section(&ide_tidy, TidySectionKind::NewFeatures)
            .unwrap()
            .count,
        5
    );
    assert_eq!(
        find_section(&ide_tidy, TidySectionKind::Improved)
            .unwrap()
            .count,
        1
    );
    assert_eq!(
        find_section(&ide_tidy, TidySectionKind::Fixed)
            .unwrap()
            .count,
        3
    );
    // Antigravity IDE unique feature-title colons stay visible in the text, not as tags.
    let ide_first_new = &find_section(&ide_tidy, TidySectionKind::NewFeatures)
        .unwrap()
        .items[0];
    assert!(ide_first_new.tags.is_empty());
    assert!(
        ide_first_new
            .markdown
            .starts_with("Export Theme Pack: Added")
    );
    assert!(
        find_section(&ide_tidy, TidySectionKind::NewFeatures)
            .unwrap()
            .items
            .iter()
            .any(|i| i.tags.is_empty() && i.markdown.starts_with("Margin Ruler: Added"))
    );
    assert!(
        find_section(&ide_tidy, TidySectionKind::Improved)
            .unwrap()
            .items[0]
            .markdown
            .starts_with("Clock Format: Updated")
    );
    assert!(ide_tidy.has_changes);
    assert_eq!(ide_tidy.title, ide_rows[0].title);

    // Claude Code fixture: What's changed + "Added ..." -> New Features, has_changes = true.
    let claude = catalog
        .sources
        .iter()
        .find(|s| s.id == "claude-code")
        .unwrap();
    let claude_rows = adapters::parse(
        claude,
        &claude.fetch_url().unwrap(),
        include_str!("../../../tests/fixtures/claude-code.json"),
        &Files::default(),
        Timestamp::UNIX_EPOCH,
    )
    .unwrap();
    let claude_tidy = tidy_release_with_source(&claude_rows[0], Some(&claude.name));
    assert_eq!(
        section_kinds(&claude_tidy),
        vec![TidySectionKind::NewFeatures]
    );
    assert!(claude_tidy.has_changes);

    // Codex fixture: flat bullet with unclear verb "Press ..." -> Other Changes, has_changes = true.
    let codex = catalog.sources.iter().find(|s| s.id == "codex").unwrap();
    let codex_rows = adapters::parse(
        codex,
        &codex.fetch_url().unwrap(),
        include_str!("../../../tests/fixtures/codex.html"),
        &Files::default(),
        Timestamp::UNIX_EPOCH,
    )
    .unwrap();
    let codex_tidy = tidy_release_with_source(&codex_rows[0], Some(&codex.name));
    assert_eq!(
        section_kinds(&codex_tidy),
        vec![TidySectionKind::OtherChanges]
    );
    assert!(codex_tidy.has_changes);
    assert_eq!(codex_tidy.title, "0.179.0");

    // ChatGPT plain prose fixture: single Highlights prose paragraph, has_changes = false.
    let chatgpt = catalog.sources.iter().find(|s| s.id == "chatgpt").unwrap();
    let chatgpt_rows = adapters::parse(
        chatgpt,
        &chatgpt.fetch_url().unwrap(),
        include_str!("../../../tests/fixtures/chatgpt.xml"),
        &Files::default(),
        Timestamp::UNIX_EPOCH,
    )
    .unwrap();
    let chatgpt_tidy = tidy_release_with_source(&chatgpt_rows[0], Some(&chatgpt.name));
    assert_eq!(
        section_kinds(&chatgpt_tidy),
        vec![TidySectionKind::Highlights]
    );
    assert!(chatgpt_tidy.sections[0].items.is_empty());
    assert!(!chatgpt_tidy.has_changes);
}

#[test]
fn full_changelog_section_separates_developer_list_when_curated_content_exists() {
    // 1. Codex: curated sections + raw "Changelog" PR list -> Full changelog (collapsed),
    //    ordered after Other Changes and before Maintenance.
    let codex = "\
## Highlights
- Faster sandbox startup

## New Features
- Added skill templates

## Maintenance
- Internal telemetry cleanup

## What's next
- Ambiguous roadmap note

## Changelog
- [#68058](https://github.com/openai/codex/pull/68058) Remove unused Landlock fallback [@alice](https://github.com/alice)
- [#68059](https://github.com/openai/codex/pull/68059) feat(tui): add compact footer [@bob](https://github.com/bob)
- [#68060](https://github.com/openai/codex/pull/68060) fix: block competing starts [@bob](https://github.com/bob)
";
    let t_codex = tidy_markdown(codex, "Codex CLI 0.180.0", Some("0.180.0"));
    assert_eq!(all_items(&t_codex).len(), count_top_level_bullets(codex));
    assert_eq!(
        section_kinds(&t_codex),
        vec![
            TidySectionKind::Highlights,
            TidySectionKind::NewFeatures,
            TidySectionKind::Publisher,
            TidySectionKind::FullChangelog,
            TidySectionKind::Maintenance,
        ]
    );
    let fc = find_section(&t_codex, TidySectionKind::FullChangelog).unwrap();
    assert!(fc.collapsed);
    assert_eq!(fc.title, "Full changelog");
    assert_eq!(fc.count, 3);
    assert_eq!(
        fc.items[0].markdown,
        "Remove unused Landlock fallback ([#68058](https://github.com/openai/codex/pull/68058))"
    );
    assert_eq!(fc.items[1].tags, vec!["tui"]);
    assert_eq!(
        fc.items[1].markdown,
        "Add compact footer ([#68059](https://github.com/openai/codex/pull/68059))"
    );
    assert_eq!(
        fc.items[2].markdown,
        "Block competing starts ([#68060](https://github.com/openai/codex/pull/68060))"
    );
    assert_eq!(t_codex.contributor_count, 2);

    // 2. Orca: curated New in this release + area section + What's Changed PR list -> Full changelog.
    let orca = "\
## New in this release
- **Bot file attachments**: Send files from Telegram.

### Browser
- Fixed DevTools panel closing unexpectedly.

## What's Changed
* feat(browser): add tab search by @alice in https://github.com/stablyai/orca/pull/201
* fix: block competing starts by @bob in https://github.com/stablyai/orca/pull/202
";
    let t_orca = tidy_markdown(orca, "1.4.316", Some("1.4.316"));
    assert_eq!(all_items(&t_orca).len(), count_top_level_bullets(orca));
    assert_eq!(
        section_kinds(&t_orca),
        vec![
            TidySectionKind::Highlights,
            TidySectionKind::Fixed,
            TidySectionKind::FullChangelog,
        ]
    );
    let orca_fc = find_section(&t_orca, TidySectionKind::FullChangelog).unwrap();
    assert!(orca_fc.collapsed);
    assert_eq!(orca_fc.count, 2);
    assert_eq!(orca_fc.items[0].tags, vec!["browser"]);

    // 3. T3 Code with ONLY stats banner + What's Changed (no curated content) keeps
    //    classifying into canonical sections without creating Full changelog.
    let t3_list_only = "\
**v0.1.17-nightly.20261217.6386** · 123 changes from 27 contributors

## What's Changed
* feat(web): support split diff view by @alice in https://github.com/pingdotgg/t3code/pull/901
* fix: block competing starts by @bob in https://github.com/pingdotgg/t3code/pull/902
* Revert \"feat(ui): experimental sidebar\" by @bob in https://github.com/pingdotgg/t3code/pull/903
";
    let t_t3 = tidy_markdown(
        t3_list_only,
        "T3 Code Nightly",
        Some("0.1.17-nightly.20261217.6386"),
    );
    assert!(find_section(&t_t3, TidySectionKind::FullChangelog).is_none());
    assert_eq!(
        section_kinds(&t_t3),
        vec![
            TidySectionKind::Highlights,
            TidySectionKind::NewFeatures,
            TidySectionKind::Fixed,
            TidySectionKind::Maintenance,
        ]
    );

    // 4. Custom source with curated intro paragraph + "## Full Changelog" heading + bullets
    //    keeps the heading (does not drop it as dead compare text) and routes to Full changelog.
    let custom = "\
We redesigned the sync engine to halve startup latency across all platforms.

## Full Changelog
- feat(sync): parallel fetch (#41)
- fix(db): retry busy lock (#42)
- Bump `aws-config` to 1.8.13 (#43)
";
    let t_custom = tidy_markdown(custom, "v2.5.0", Some("2.5.0"));
    assert_eq!(all_items(&t_custom).len(), count_top_level_bullets(custom));
    assert_eq!(
        section_kinds(&t_custom),
        vec![TidySectionKind::Highlights, TidySectionKind::FullChangelog]
    );
    let custom_fc = find_section(&t_custom, TidySectionKind::FullChangelog).unwrap();
    assert!(custom_fc.collapsed);
    assert_eq!(custom_fc.count, 3);
    assert_eq!(custom_fc.items[0].tags, vec!["sync"]);
    assert_eq!(custom_fc.items[0].markdown, "Parallel fetch (#41)");
}

#[test]
fn colon_labels_escaped_brackets_reverts_bumps_extended_verbs_and_leading_pr_links() {
    let raw = r##"## What's changed
- Self-hosted runner: Added support for arm64 container pools
- Self-hosted runner: Fixed runner token refresh race
- Audio Engine: Added spatial output device selector
- Audio Engine: Fixed crackle after waking from sleep
- Custom Feature Title: Added one-off wizard flow
- [Claude Code on the web\] Deprecated legacy workspace URL
- \[VSCode\] Improved diff gutter scrolling
- Revert "feat(ui): experimental floating composer"
- Revert stale cache fallback
- Bump `aws-config` to 1.8.13
- Update dependency `serde` to 1.0.230
- Retry failed webhook requests after 503
- Retried transient TLS handshakes
- Restore previous scroll offset after reload
- Restored keyboard focus to active pane
- Recover cleanly from corrupted local cache
- Recovered pending queue items on restart
- Handle empty responses without crashing
- Handled non-UTF8 filenames in archive export
- Keep sidebar scroll position when filtering
- Kept user sort order after refresh
- Preserve inline formatting in copied snippets
- Preserved collapsed state across reloads
- Reuse existing HTTP/2 connections
- Reused decoded icon bitmaps
- Speed up cold database open
- Reduce memory footprint during indexing
- Overlap network fetch with JSON parsing
- Show exact check time in tooltip
- Display channel badge beside nightly versions
- Surfaced actionable host-blocked errors
- [#68058](https://github.com/openai/codex/pull/68058) Remove unused Landlock fallback
- Press `Ctrl+K` to open the command palette
"##;
    let tidy = tidy_markdown(raw, "v4.0.0", Some("4.0.0"));
    assert_eq!(all_items(&tidy).len(), count_top_level_bullets(raw));

    // New Features: Self-hosted runner (tag), Audio Engine (repeated -> tag), Custom Feature Title (unique -> kept in text)
    let nf = find_section(&tidy, TidySectionKind::NewFeatures).unwrap();
    assert!(nf.items.iter().any(|i| {
        i.tags == vec!["Self-hosted runner"]
            && i.markdown == "Added support for arm64 container pools"
    }));
    assert!(nf.items.iter().any(|i| {
        i.tags == vec!["Audio Engine"] && i.markdown == "Added spatial output device selector"
    }));
    assert!(nf.items.iter().any(|i| {
        i.tags.is_empty() && i.markdown == "Custom Feature Title: Added one-off wizard flow"
    }));

    // Removed: escaped "[Claude Code on the web\]" tag + Codex leading PR link moved to end!
    let rem = find_section(&tidy, TidySectionKind::Removed).unwrap();
    assert!(rem.items.iter().any(|i| {
        i.tags == vec!["Claude Code on the web"] && i.markdown == "Deprecated legacy workspace URL"
    }));
    assert!(rem.items.iter().any(|i| {
        i.tags.is_empty()
            && i.markdown
                == "Remove unused Landlock fallback ([#68058](https://github.com/openai/codex/pull/68058))"
    }));

    // Fixed: Self-hosted runner, Audio Engine, Retry/Retried, Restore/Restored, Recover/Recovered, Handle/Handled = 10 items.
    let fx = find_section(&tidy, TidySectionKind::Fixed).unwrap();
    assert_eq!(fx.count, 10);
    assert!(fx.items.iter().any(|i| {
        i.tags == vec!["Self-hosted runner"] && i.markdown == "Fixed runner token refresh race"
    }));
    assert!(fx.items.iter().any(|i| {
        i.tags == vec!["Audio Engine"] && i.markdown == "Fixed crackle after waking from sleep"
    }));

    // Improved: \[VSCode\] + Keep/Kept + Preserve/Preserved + Reuse/Reused + Speed up + Reduce + Overlap + Show + Display + Surfaced = 13 items.
    let imp = find_section(&tidy, TidySectionKind::Improved).unwrap();
    assert_eq!(imp.count, 13);
    assert!(
        imp.items.iter().any(|i| {
            i.tags == vec!["VSCode"] && i.markdown == "Improved diff gutter scrolling"
        })
    );

    // Maintenance: 2 reverts + Bump + Update dependency = 4 items.
    let maint = find_section(&tidy, TidySectionKind::Maintenance).unwrap();
    assert!(maint.collapsed);
    assert_eq!(maint.count, 4);
    assert!(
        maint
            .items
            .iter()
            .any(|i| i.markdown == r#"Revert "feat(ui): experimental floating composer""#)
    );
    assert!(
        maint
            .items
            .iter()
            .any(|i| i.markdown == "Bump `aws-config` to 1.8.13")
    );
    assert!(
        maint
            .items
            .iter()
            .any(|i| i.markdown == "Update dependency `serde` to 1.0.230")
    );

    // Only the genuinely ambiguous "Press `Ctrl+K`..." remains in Other Changes.
    let other = find_section(&tidy, TidySectionKind::OtherChanges).unwrap();
    assert_eq!(other.count, 1);
    assert_eq!(
        other.items[0].markdown,
        "Press `Ctrl+K` to open the command palette"
    );
}

#[test]
fn show_display_surface_defer_to_stronger_heading_or_dev_prefix_signals() {
    let raw = "\
## Bug Fixes
- Show error toast when sync fails

## What's Changed
- feat: display live unread badge
- Show exact check time on hover
";
    let tidy = tidy_markdown(raw, "v1.1.0", Some("1.1.0"));
    assert_eq!(
        find_section(&tidy, TidySectionKind::Fixed).unwrap().items[0].markdown,
        "Show error toast when sync fails"
    );
    assert_eq!(
        find_section(&tidy, TidySectionKind::NewFeatures)
            .unwrap()
            .items[0]
            .markdown,
        "Display live unread badge"
    );
    assert_eq!(
        find_section(&tidy, TidySectionKind::Improved)
            .unwrap()
            .items[0]
            .markdown,
        "Show exact check time on hover"
    );
}

#[test]
fn leading_verb_before_colon_is_not_overridden_by_label_skipping() {
    let raw = "\
## What's changed
- Improved the Bash permission prompt: for an `rm -r` command, show the target directory clearly
- Updated Claude apps gateway defaults: to stay on the current workspace routing policy
- Added transcript mode: press `Esc` twice to expand full tool output
- Improved rate-limit handling: when a request hits 429, surface the retry countdown
";
    let tidy = tidy_markdown(raw, "v2.1.355", Some("2.1.355"));
    assert_eq!(all_items(&tidy).len(), count_top_level_bullets(raw));
    assert!(find_section(&tidy, TidySectionKind::OtherChanges).is_none());

    let nf = find_section(&tidy, TidySectionKind::NewFeatures).unwrap();
    assert_eq!(nf.count, 1);
    assert!(nf.items[0].tags.is_empty());
    assert!(nf.items[0].markdown.starts_with("Added transcript mode:"));

    let imp = find_section(&tidy, TidySectionKind::Improved).unwrap();
    assert_eq!(imp.count, 3);
    assert!(imp.items.iter().all(|i| i.tags.is_empty()));
    assert!(imp.items.iter().any(|i| {
        i.markdown
            .starts_with("Improved the Bash permission prompt:")
    }));
    assert!(imp.items.iter().any(|i| {
        i.markdown
            .starts_with("Updated Claude apps gateway defaults:")
    }));
    assert!(
        imp.items
            .iter()
            .any(|i| i.markdown.starts_with("Improved rate-limit handling:"))
    );
}

#[test]
fn t3code_bold_lead_curated_bullets_before_developer_list_go_to_highlights() {
    let raw = "\
**v0.1.17-nightly.20261217.6386** · 123 changes from 27 contributors

- **Voice notes.** Record audio in the composer and attach it directly to your prompt.
- **Thread groups (beta).** Group related threads together in the sidebar.

## What's Changed
* feat(web): support split diff view by @alice in https://github.com/pingdotgg/t3code/pull/901
* fix: block competing starts during resume by @bob in https://github.com/pingdotgg/t3code/pull/902
";
    let tidy = tidy_markdown(
        raw,
        "T3 Code Nightly 0.1.17-nightly.20261217.6386 (180b54c5c5e6)",
        Some("0.1.17-nightly.20261217.6386"),
    );
    assert_eq!(all_items(&tidy).len(), count_top_level_bullets(raw));
    assert!(find_section(&tidy, TidySectionKind::OtherChanges).is_none());
    assert_eq!(
        section_kinds(&tidy),
        vec![TidySectionKind::Highlights, TidySectionKind::FullChangelog]
    );

    let hl = find_section(&tidy, TidySectionKind::Highlights).unwrap();
    assert_eq!(hl.count, 2);
    assert!(hl.items[0].markdown.starts_with("**Voice notes.**"));
    assert!(
        hl.items[1]
            .markdown
            .starts_with("**Thread groups (beta).**")
    );

    let fc = find_section(&tidy, TidySectionKind::FullChangelog).unwrap();
    assert!(fc.collapsed);
    assert_eq!(fc.count, 2);
}

#[test]
fn drops_pasted_release_list_dumps_in_tab_and_flattened_forms_and_dangling_hr() {
    let flattened = "\
## What's Changed

- Added fast workspace search.
- Fixed sidebar flicker.

---

Acme Mobile Android android-v0.0.79 Pre-release android-v0.0.79 2026-12-18T14:56:23Z v1.4.314 Latest v1.4.314 2026-12-18T14:55:40Z v1.4.313 v1.4.313 2026-12-17T22:10:05Z
";
    let tidy_flat = tidy_markdown(flattened, "v1.4.314", Some("1.4.314"));
    assert!(tidy_flat.has_changes);
    let combined_flat = format!("{:?}", tidy_flat.sections);
    assert!(combined_flat.contains("Added fast workspace search."));
    assert!(combined_flat.contains("Fixed sidebar flicker."));
    assert!(!combined_flat.contains("2026-12-18T14:56:23Z"));
    assert!(!combined_flat.contains("android-v0.0.79"));
    assert!(!combined_flat.contains("---"));

    let tabbed = "\
## What's Changed

- Added fast workspace search.

---

Acme Mobile Android android-v0.0.79\tPre-release\tandroid-v0.0.79\t2026-12-18T14:56:23Z
v1.4.314\tLatest\tv1.4.314\t2026-12-18T14:55:40Z
v1.4.313\t\tv1.4.313\t2026-12-17T22:10:05Z
v1.4.312\tDraft\tv1.4.312\t2026-12-16T10:00:00Z
";
    let tidy_tab = tidy_markdown(tabbed, "v1.4.314", Some("1.4.314"));
    assert!(tidy_tab.has_changes);
    let combined_tab = format!("{:?}", tidy_tab.sections);
    assert!(combined_tab.contains("Added fast workspace search."));
    assert!(!combined_tab.contains("2026-12-18T14:56:23Z"));
    assert!(!combined_tab.contains("v1.4.312"));
    assert!(!combined_tab.contains("---"));
}

#[test]
fn keeps_ordinary_prose_with_timestamp_and_single_release_row() {
    let prose = "\
Build v1.4.314 was published at 2026-12-18T14:55:40Z with improved reliability.

v1.4.314 Latest v1.4.314 2026-12-18T14:55:40Z
";
    let tidy = tidy_markdown(prose, "v1.4.314", Some("1.4.314"));
    let combined = format!("{:?}", tidy.sections);
    assert!(
        combined.contains("Build v1.4.314 was published at 2026-12-18T14:55:40Z"),
        "{combined}"
    );
    // A single row (< 2) is not treated as a multi-row release-list dump.
    assert!(
        combined.contains("v1.4.314 Latest v1.4.314 2026-12-18T14:55:40Z"),
        "{combined}"
    );
}

#[test]
fn bracket_tags_leave_nested_markdown_intact() {
    for span in [
        "[lint `#[repr(..)]`](https://example.org/a)",
        "[slice [T] type](https://example.org/b)",
        "![image [alt]](https://example.org/c)",
        "`[code]` example",
        "[`code`] example",
    ] {
        let note = tidy_markdown(&format!("- [Windows] {span}"), "", None);
        let item = all_items(&note)[0];
        assert_eq!(item.tags, ["Windows"]);
        assert_eq!(item.markdown, span);
    }
}

#[test]
fn feature_children_keep_their_publisher_order() {
    let note = tidy_markdown(
        "## New Features\n### Self-hosted orbs\nIntro\n\n- One\n- Two\n\n| A | B |\n|---|---|\n| 1 | 2 |\n\nCaveat\n\n```sh\nrun\n```\n### Next feature\n- **What:** fast\n- **Why:** useful\n### Settings\nProse only",
        "",
        None,
    );
    let section = &note.sections[0];
    assert_eq!(section.kind, TidySectionKind::NewFeatures);
    assert_eq!(
        section.prose_markdown.as_deref(),
        Some("### Self-hosted orbs\n\nIntro")
    );
    assert_eq!(
        section.prose_after[0],
        (
            2,
            "| A | B |\n|---|---|\n| 1 | 2 |\n\nCaveat\n\n```sh\nrun\n```\n\n### Next feature"
                .into()
        )
    );
    assert_eq!(
        section.prose_after[1],
        (4, "### Settings\n\nProse only".into())
    );
}

#[test]
fn instructions_and_examples_keep_markers_and_code() {
    let raw = "- Added sync\n- Fixed crash\n\nTo set up:\n\n4. Open settings\n   - Nested\n5. Save\n\nFor example:\n\n- Fix CI failures\n- Add docs\n\n```bash\nrun\n```\n\nAvailable now.";
    let note = tidy_markdown(raw, "", None);
    assert_eq!(all_item_texts(&note), ["Added sync", "Fixed crash"]);
    assert_eq!(
        find_section(&note, TidySectionKind::Highlights)
            .unwrap()
            .prose_markdown
            .as_deref(),
        raw.split_once("\n\n").map(|(_, body)| body)
    );
}

#[test]
fn linked_sibling_sections_are_not_developer_appendices() {
    for label in [
        "[Stabilize never type](https://github.com/org/repo/pull/12)",
        "Patch notes ([#12](https://github.com/org/repo/pull/12))",
    ] {
        let raw = format!(
            "## Language\n- {label} one\n- {label} two\n- {label} three\n## Compiler\n- {label} four\n- {label} five"
        );
        let note = tidy_markdown(&raw, "", None);
        assert_eq!(all_items(&note).len(), 5);
        assert!(find_section(&note, TidySectionKind::FullChangelog).is_none());
    }
}

#[test]
fn partial_changes_requires_cutoff_and_shortfall() {
    let fixture: serde_json::Value =
        serde_json::from_str(include_str!("../../../tests/fixtures/t3code.json")).unwrap();
    let banner = fixture[0]["body"].as_str().unwrap();
    let note = format!(
        "{banner}\n\n## Headline features\n- Live worktree switcher\n\n## What's Changed\n* feat: split diff\n* chore: lockfile\n* fix: Estimated Electron C"
    );
    assert_eq!(tidy_markdown(&note, "", None).partial_changes, None);
    let clipped = note.replace(
        "split diff",
        &"x".repeat(124_999 - note.chars().count() + 10),
    );
    let tidy = tidy_article(&clipped, "", None, None, true, None, None);
    assert_eq!(tidy.partial_changes, Some(3));
    assert!(
        all_items(&tidy)
            .last()
            .unwrap()
            .markdown
            .contains("Estimated Electron C")
    );
    for complete in [
        clipped.replace("123 changes", "3 changes"),
        format!("{clipped}."),
    ] {
        assert_eq!(
            tidy_article(&complete, "", None, None, true, None, None).partial_changes,
            None
        );
    }
}

#[test]
fn invisible_heading_permalinks_are_not_tags() {
    let source = Catalog::bundled()
        .unwrap()
        .sources
        .into_iter()
        .find(|s| s.id == "deepseek")
        .unwrap();
    let rows = adapters::parse(
        &source,
        &source.fetch_url().unwrap(),
        include_str!("../../../tests/fixtures/deepseek.html"),
        &Files::default(),
        Timestamp::UNIX_EPOCH,
    )
    .unwrap();
    assert!(!rows.is_empty());
    for row in rows {
        let body = article_content(&row.body_markdown, &row.title, Some(&row.url));
        assert!(
            !body.contains('\u{200b}') && !body.contains("[]("),
            "{body}"
        );
        assert!(
            all_items(&tidy_release(&row))
                .iter()
                .flat_map(|item| &item.tags)
                .all(|tag| !tag.contains('\u{200b}'))
        );
    }
}

#[test]
fn controls_and_matching_final_syndication_only() {
    let url = url::Url::parse("https://example.org/news").unwrap();
    let (md, _) = crate::parse::content::clean(r##"<button>Video one</button><button>Video two</button><button aria-controls="panel">Setup</button>
    <p>Docs<a href="#here">&#8203;</a> <a href="/more">Read more</a><img src="/image" alt="Diagram"></p>
    <p>The post <a href="/news">News</a> appeared first on <a href="/">Blog</a>.</p>"##, diffwire_core::Adapter::HtmlScraper, &url).unwrap();
    assert!(md.contains("Video one"));
    let body = article_content(&md, "News", Some(url.as_str()));
    for keep in ["Setup", "Docs", "Read more", "Diagram"] {
        assert!(body.contains(keep), "{body}");
    }
    for drop in ["Video", "#here", "\u{200b}", "appeared first"] {
        assert!(!body.contains(drop), "{body}");
    }
    assert!(article_content(&md, "Other", Some(url.as_str())).contains("appeared first"));
    assert!(article_content(&md, "News", None).contains("appeared first"));
}

#[test]
fn only_exact_opening_publication_day_is_redundant() {
    let day = Some("2026-12-18".parse().unwrap());
    let body = "2026-12-18\n\n## Fixed\n\n- Fixed login effective 2026-12-18";
    let tidy = tidy_article(
        body,
        "Release v1.0.129",
        Some("1.0.129"),
        None,
        false,
        None,
        day,
    );
    assert_eq!(section_kinds(&tidy), [TidySectionKind::Fixed]);
    assert!(all_item_texts(&tidy)[0].contains("effective 2026-12-18"));
    for keep in ["2026-12-17", "2026-12-18 changes", "Text\n\n2026-12-18"] {
        assert_eq!(strip_publication_day(keep, day), keep);
    }
    assert_eq!(strip_publication_day(body, None), body);
    let tidy = tidy_markdown(
        "# v7.10.0 (release)\n\n- Fixed login on startup.",
        "Other",
        Some("7.10.0"),
    );
    assert!(all_items(&tidy)[0].tags.is_empty());
}

#[test]
fn changesets_use_wording_and_keep_both_links() {
    let prefix = "[#17265](https://github.com/Kilo-Org/kilocode/pull/17265) [`8e9ffa6`](https://github.com/Kilo-Org/kilocode/commit/8e9ffa693f4d162d22b4e6aefd681dbc6ef4767e)";
    let note = tidy_markdown(
        &format!(
            "## VS Code\n\n### 7.9.3\n\n#### Patch Changes\n\n* {prefix} - Preserve the order of folded pages.\n* {prefix} - Fix sign-in\n\n#### Minor Changes\n\n* {prefix} - Add support"
        ),
        "Release",
        None,
    );
    for (kind, verb) in [
        (TidySectionKind::Improved, "Preserve"),
        (TidySectionKind::Fixed, "Fix"),
        (TidySectionKind::NewFeatures, "Add"),
    ] {
        let item = &find_section(&note, kind).unwrap().items[0];
        assert!(
            item.markdown.starts_with(verb) && item.markdown.ends_with(&format!("({prefix})")),
            "{item:?}"
        );
        assert!(
            item.tags.contains(&"VS Code".into())
                && !item.tags.iter().any(|t| t.ends_with(" Changes")),
            "{item:?}"
        );
    }
}

#[test]
fn stabilized_api_lists_and_platform_announcements_are_features() {
    let rust = tidy_markdown(
        "## Stabilized APIs\n\n* [`std::alloc::Allocator`](https://doc.rust-lang.org/std/alloc/trait.Allocator.html)",
        "1.101.0",
        None,
    );
    assert_eq!(section_kinds(&rust), [TidySectionKind::NewFeatures]);
    let platform = tidy_markdown(
        "* You can now hang a picture in the hall.\n* We’ve retired the old picture rail.",
        "Platform",
        None,
    );
    assert_eq!(
        section_kinds(&platform),
        [TidySectionKind::NewFeatures, TidySectionKind::Removed]
    );
}

#[test]
fn changeset_thanks_are_credits() {
    let note = tidy_markdown(
        "* [`b843dec`](https://github.com/Kilo-Org/kilocode/commit/b843dec) Thanks [@bobdev](https://github.com/bobdev)! - Add a second teapot",
        "Release",
        None,
    );
    assert_eq!(section_kinds(&note), [TidySectionKind::NewFeatures]);
    assert!(
        note.credits_markdown
            .as_deref()
            .unwrap()
            .contains("@bobdev")
    );
    assert!(!note.sections[0].items[0].markdown.contains("Thanks"));
}

#[test]
fn publisher_topics_precede_ambiguous_changes_and_keep_canonical_verbs() {
    let note = tidy_markdown(
        "## Compatibility Notes\n- The compiler no longer accepts these declarations\n- Fixed a crash\n## Libraries\n- Newline handling differs\n## Patch Changes\n- Unclear fragment",
        "",
        None,
    );
    assert_eq!(
        note.sections
            .iter()
            .map(|s| s.title.as_str())
            .collect::<Vec<_>>(),
        ["Fixed", "Compatibility Notes", "Libraries", "Other Changes"]
    );
    assert!(note.sections[1].items[0].tags.is_empty());
    for group in [
        "Patch Changes",
        "Minor Changes",
        "What's Changed",
        "Changes",
        "Other",
        "Misc",
        "Updates",
        "7.8.36",
        "2026-12-16",
        "Build 2",
    ] {
        let note = tidy_markdown(&format!("## {group}\n- Unclear fragment"), "", None);
        assert_eq!(
            section_kinds(&note),
            [TidySectionKind::OtherChanges],
            "{group}"
        );
    }
}

#[test]
fn descriptive_release_bullets_keep_their_narrative_voice() {
    for body in [
        "- Jar labels match the wording on the shelf card",
        "- Teapot 2.0 joins the old spout with the new lid's wider rim, bringing loose leaves, paper filters, a tea strainer, and a cosy into one pot",
        "- The front, side, and garden doors are changing to brass locks. Most visitors need no new key.",
    ] {
        assert_eq!(
            section_kinds(&tidy_markdown(body, "", None)),
            [TidySectionKind::Highlights]
        );
    }
}

#[test]
fn changeset_product_labels_are_only_tags_and_narrative_parents_survive() {
    let note = tidy_markdown(
        "## VS Code\n### Patch Changes\n- Ambiguous wording.\n- Fixed sign-in",
        "",
        None,
    );
    assert_eq!(
        section_kinds(&note),
        [TidySectionKind::Fixed, TidySectionKind::OtherChanges]
    );
    assert_eq!(note.sections[1].items[0].tags, ["VS Code"]);
    let note = tidy_markdown(
        "## Enterprise & Settings\n### Multiple organization roles\nAdmins can assign roles.",
        "",
        None,
    );
    assert!(
        note.sections[0]
            .prose_markdown
            .as_deref()
            .unwrap()
            .contains("Enterprise & Settings")
    );
}

#[test]
fn classify_behavior_and_repairs_in_unheaded_changes() {
    for (line, title) in [
        (
            "The kettle no longer crashes at startup on small stoves",
            "Fixed",
        ),
        ("Choosing a cup for a guest now works when seated", "Fixed"),
        ("Up/down arrows once again navigate history", "Fixed"),
        ("Bug fixes and security hardening", "Fixed"),
        (
            "Restricted Mode blocks restricted workspace settings (CVE-2026-81376)",
            "Security",
        ),
        (
            "Model Search now opens as a page instead of a modal",
            "Improved",
        ),
        (
            "The model picker remembers the variant you last used",
            "Improved",
        ),
        ("Session list polling backs off while idle", "Improved"),
        ("The small oven uses about 27 GiB less memory", "Improved"),
        (
            "Skills from MCP servers are now generally available",
            "New Features",
        ),
        ("Changelog for v0.75.0-preview.0", "Maintenance"),
        (
            "Press Ctrl+K. Search now opens in a modal.",
            "Other Changes",
        ),
        (
            "The compiler no longer accepts these declarations",
            "Other Changes",
        ),
        ("Memory usage", "Other Changes"),
        (
            "[tea-taster](https://example.org/library/tea-taster) is a 27B tasting model from Teapot",
            "New Features",
        ),
        (
            "Garden gates open right after a storm, without a “latch is stuck” error.",
            "Fixed",
        ),
        (
            "Unsaved recipe text survives when you return to the app",
            "Improved",
        ),
        (
            "Guests no longer see kitchen warning banners they cannot act on.",
            "Improved",
        ),
        (
            "Terminal: Create New Terminal in Editor Area now works inside workspaces",
            "Fixed",
        ),
        ("Plan mode now works like the editor", "Improved"),
        ("The November 20 update fixed an issue", "Fixed"),
        ("The sidebar opens again after a reload", "Fixed"),
        ("Model Search works again", "Fixed"),
        (
            "Redesigned the pantry page: the sidebar lists your jars",
            "Improved",
        ),
    ] {
        let note = tidy_markdown(&format!("## Changes\n- {line}"), "", None);
        assert_eq!(note.sections[0].title, title, "{line}");
    }
}

#[test]
fn indented_compare_link_is_not_part_of_the_last_change() {
    let note = tidy_markdown(
        "* Source builds can use prebuilt binaries\n\n    **Full Changelog**: https://github.com/org/repo/compare/v1...v2",
        "",
        None,
    );
    assert!(note.footer_markdown.unwrap().contains("compare/v1...v2"));
    assert!(!note.sections[0].items[0].markdown.contains("Changelog"));
}

#[test]
fn earlier_releases_today_are_history_and_config_examples_stay_together() {
    let note = tidy_markdown(
        "### Earlier releases today\n\n**[v1.4.298](https://example.org/v1)**\n- Cleaner left sidebar\n### Bug fixes\n- Fixed a crash",
        "",
        None,
    );
    assert_eq!(note.sections.len(), 1);
    assert_eq!(note.sections[0].title, "Fixed");
    let note = tidy_markdown(
        "To switch modes, use the `web_search` configuration option:\n\n- `web_search = live`\n- `web_search = cached`",
        "",
        None,
    );
    assert_eq!(note.sections.len(), 1);
    assert_eq!(note.sections[0].title, "Highlights");
}

#[test]
fn grouped_pr_credits_and_compare_heading_survive_cleanup() {
    let note = tidy_markdown(
        "- Updated MLX by @carolx in #19953 and @davedev in #20086 and #20088\n- Fixed endpoints by @erindevs in #20077 #20105 and #20080\n\n## Full Changelog: https://github.com/org/repo/compare/v1...v2",
        "",
        None,
    );
    let credits = note.credits_markdown.unwrap();
    for name in ["@carolx", "@davedev", "@erindevs"] {
        assert!(credits.contains(name));
    }
    assert_eq!(
        note.sections[0].items[0].markdown,
        "Updated MLX (#19953, #20086, #20088)"
    );
    assert_eq!(
        note.sections[1].items[0].markdown,
        "Fixed endpoints (#20077, #20105, #20080)"
    );
    assert_eq!(
        note.footer_markdown.unwrap(),
        "Full Changelog: https://github.com/org/repo/compare/v1...v2"
    );
}

#[test]
fn fallback_behavior_does_not_replace_publisher_topics() {
    let note = tidy_markdown(
        "## Compatibility Notes\n- Macros that expand to a semicolon now produce a warning lint\n## Changes\n- The client now produces reviewable diffs",
        "",
        None,
    );
    assert_eq!(
        note.sections
            .iter()
            .map(|s| s.title.as_str())
            .collect::<Vec<_>>(),
        ["Improved", "Compatibility Notes"]
    );
}

#[test]
fn linked_commit_scopes_expose_actions_and_keep_both_links() {
    let note = tidy_markdown(
        r"### Commits

*   \[[`749324307d`](https://github.com/nodejs/node/commit/749324307d)\] - **(SEMVER-MINOR)** **permission**: add worker checks [#68181](https://github.com/nodejs/node/pull/68181)
*   \[[`2dc4638e85`](https://github.com/nodejs/node/commit/2dc4638e85)\] - Revert build change",
        "",
        None,
    );
    let item = &find_section(&note, TidySectionKind::NewFeatures)
        .unwrap()
        .items[0];
    assert_eq!(item.tags, ["SEMVER-MINOR", "permission"]);
    assert!(item.markdown.starts_with("add worker checks"));
    assert!(item.markdown.contains("/pull/68181"));
    assert!(item.markdown.ends_with("/commit/749324307d))"));
    assert_eq!(
        find_section(&note, TidySectionKind::Maintenance)
            .unwrap()
            .items
            .len(),
        1
    );
}

#[test]
fn platform_announcements_keep_detached_examples_and_emphasis() {
    let note = classify::structure_lines(
        r"### Suite

- \*\*SharePoint: Authoritative Sites \*\* \[Windows, Web\]

    **Details:**

Users can now:

- Record and transcribe audio.
- Add images and typed notes together.

    **Try this:**

    - Open a notebook.",
        Some("Suite"),
    );
    assert_eq!(note.sections.len(), 1);
    let section = &note.sections[0];
    assert_eq!(section.kind, TidySectionKind::Highlights);
    assert_eq!(section.items.len(), 1);
    assert_eq!(section.items[0].tags, ["Suite", "Windows, Web"]);
    assert!(
        section.items[0]
            .markdown
            .starts_with("**SharePoint: Authoritative Sites**")
    );
    assert!(section.items[0].markdown.contains("- Add images"));
}

#[test]
fn shutdown_keeps_nested_models_and_long_feature_labels_expose_verbs() {
    let note = tidy_markdown(
        "- The following models are [shut down](https://example.org/deprecations):\n\n    - `gemini-2.5-flash-preview-09-25`\n- **Gemini Helium (`gemini-helium`) generally available (GA)**: Released Gemini Helium.",
        "",
        None,
    );
    assert!(
        find_section(&note, TidySectionKind::Removed).unwrap().items[0]
            .markdown
            .contains("gemini-2.5")
    );
    assert!(find_section(&note, TidySectionKind::NewFeatures).is_some());
}

#[test]
fn semver_commit_appendices_keep_order_and_tags() {
    let note = tidy_markdown(
        "### Notable Changes\n\n- New language features enabled by default.\n\n### Semver-Major Commits\n\n- Remove a provider\n\n### Semver-Patch Commits\n\n- Update test cases",
        "",
        None,
    );
    let section = find_section(&note, TidySectionKind::FullChangelog).unwrap();
    assert_eq!(section.items.len(), 2);
    assert_eq!(section.items[0].tags, ["Semver-Major Commits"]);
    assert_eq!(section.items[1].tags, ["Semver-Patch Commits"]);
}

#[test]
fn linked_commit_subjects_classify_by_leading_verb() {
    let line = |scope: &str, text: &str| {
        format!(
            "*   \\[[`951875ec87`](https://github.com/nodejs/node/commit/951875ec87)\\] - **{scope}**: {text} [#66725](https://github.com/nodejs/node/pull/66725)"
        )
    };
    let md = [
        line("http", "do not reuse expired free sockets (A)"),
        line("src", "do not shrink async resources on every pop (B)"),
        line("tls", "destroy sockets after fatal errors (C)"),
        line("stream", "encode small strings into a pool (D)"),
        line("meta", "add someone to .mailmap (E)"),
    ]
    .join("\n");
    let note = tidy_markdown(&format!("### Commits\n\n{md}"), "", None);
    assert!(find_section(&note, TidySectionKind::OtherChanges).is_none());
    assert_eq!(
        find_section(&note, TidySectionKind::Fixed)
            .unwrap()
            .items
            .len(),
        2
    );
    assert_eq!(
        find_section(&note, TidySectionKind::Improved)
            .unwrap()
            .items
            .len(),
        2
    );
    assert_eq!(
        find_section(&note, TidySectionKind::Maintenance)
            .unwrap()
            .items
            .len(),
        1
    );
}

#[test]
fn delegation_examples_stay_with_the_api_instructions() {
    let tidy = tidy_markdown(
        "This makes it easy for any kitchen to delegate work to a helper:\n\n- **Investigate alerts.** Start a thread.\n- **Fix CI failures.** Open a PR.\n\nTo try it, create a token.",
        "Threads HTTP API",
        None,
    );
    assert_eq!(section_kinds(&tidy), vec![TidySectionKind::Highlights]);
    assert!(
        tidy.sections[0]
            .prose_markdown
            .as_ref()
            .unwrap()
            .contains("Fix CI failures")
    );
}

#[test]
fn release_notices_keep_pr_links_and_move_detailed_thanks() {
    let tidy = tidy_markdown(
        "## Breaking Changes and Notices\n- Added loading limits. ([#68008](https://github.com/o/r/pull/68008), [#68029](https://github.com/o/r/pull/68029); thanks [alex](https://github.com/alex))\n- Removed a setting. (#61501; thanks [sam](https://github.com/sam) for an earlier implementation in #60398)\n- Fixed high CPU usage (thanks @user!) (#58591)",
        "v1",
        None,
    );
    assert_eq!(section_kinds(&tidy), vec![TidySectionKind::BreakingChanges]);
    let items = all_item_texts(&tidy).join(" ");
    assert!(!items.contains("thanks"));
    for pr in ["#68008", "#68029", "#61501", "#58591"] {
        assert!(items.contains(pr));
    }
    let credits = tidy.credits_markdown.unwrap();
    for text in ["@alex", "@user", "for an earlier implementation in #60398"] {
        assert!(credits.contains(text));
    }
}

#[test]
fn short_release_labels_distinguish_support_security_and_repairs() {
    use TidySectionKind::*;
    for (text, kind) in [
        ("GPT 6.2 Astra and GPT 6.2 Sol support", NewFeatures),
        ("Gemini 4 Neon support", NewFeatures),
        ("No support", OtherChanges),
        ("Security fixes, including approval checks", Security),
        (
            "Workspace security: stricter checks outside the project",
            Security,
        ),
        ("Windows: no startup crash; word deletion works", Fixed),
        ("Lite now runs on GPT-6 Luna", Improved),
        ("Used latest v24 LTS nodejs version (#65378)", Maintenance),
    ] {
        let tidy = tidy_markdown(&format!("- {text}\n- Misc"), "Release", None);
        let section = tidy.sections.iter().find(|s| {
            s.items.iter().any(|item| {
                item.markdown
                    .contains(text.rsplit(": ").next().unwrap_or(text))
            })
        });
        assert_eq!(section.map(|s| s.kind), Some(kind), "{text}");
    }
}

#[test]
fn code_blocks_inside_bullets_stay_verbatim() {
    let code =
        "    ```json\n    {\n      \"a\": {\n    }\n    }\n    + added\n     * comment\n    ```";
    for raw in [
        format!("## Fixes\n\n*   Config:\n\n{code}\n\n*   Next change\n"),
        format!("## Fixes\n\n*   {}\n\n*   Next change\n", code.trim_start()),
        format!("## Fixes\n\n1.  Config:\n\n{code}\n\n2.  Next change\n"),
    ] {
        let tidy = tidy_markdown(&raw, "v1.0.0", Some("1.0.0"));
        let shown = format!("{:?}", tidy.sections);
        let flat = shown.replace("\\n", "\n").replace("\\\"", "\"");
        assert!(flat.contains("+ added"), "{flat}");
        assert!(flat.contains("* comment"), "{flat}");
        assert_eq!(
            flat.lines().filter(|line| line.trim() == "}").count(),
            2,
            "{flat}"
        );
        assert!(flat.contains("Next change"), "{flat}");
        if raw.contains("*   ") {
            assert_eq!(all_item_texts(&tidy).len(), 2, "{flat}");
        }
    }
}

#[test]
fn a_fence_ends_with_its_list_item() {
    let mut fence = FenceState::default();
    for (line, code) in [
        ("*   ```", false),
        ("    code", true),
        ("", true),
        ("*   next", false),
        ("    text", false),
        ("```", true),
        ("*   not a bullet", true),
        ("```", true),
        ("after", false),
    ] {
        assert_eq!(fence.step(line), code, "{line:?}");
    }
}

#[test]
fn inline_code_spans_pair_equal_runs() {
    let line = "`a` ``b ` c`` ` open ``` @x";
    let found: Vec<_> = inline_code_spans(line)
        .into_iter()
        .map(|span| &line[span])
        .collect();
    assert_eq!(found, ["`a`", "``b ` c``"]);
}

#[test]
fn a_bullet_opening_with_a_fence_does_not_swallow_the_next_ones() {
    let raw = "## Fixes\n\n- ```json\n  {}\n  ```\n- Next change\n- Third\n";
    let tidy = tidy_markdown(raw, "v1.0.0", Some("1.0.0"));
    assert_eq!(all_item_texts(&tidy)[1..], ["Next change", "Third"]);
    // A fence left open ends with its bullet.
    let raw = "## Fixes\n\n- Config:\n\n  ```\n  code\n- Next change\n- Third\n";
    let tidy = tidy_markdown(raw, "v1.0.0", Some("1.0.0"));
    assert_eq!(all_item_texts(&tidy)[1..], ["Next change", "Third"]);
}

#[test]
fn bots_are_credited_like_people() {
    let base = diffwire_core::https_url("https://github.com/o/r/releases").unwrap();
    let mintlify = "[@mintlify[bot]](https://github.com/apps/mintlify)";
    let pull = "([#7](https://github.com/o/r/pull/7))";
    for (raw, text, credits) in [
        (
            "* Add a field by @mintlify[bot] in https://github.com/o/r/pull/7",
            format!("Add a field {pull}"),
            mintlify.to_owned(),
        ),
        (
            "* Add a field by [@mintlify[bot]](https://github.com/apps/mintlify) in #7",
            "Add a field (#7)".into(),
            mintlify.into(),
        ),
        (
            "* Add a field #7 [@codex-connector](https://github.com/codex-connector)[bot]",
            "Add a field #7".into(),
            "[@codex-connector[bot]](https://github.com/apps/codex-connector)".into(),
        ),
        (
            "* Add a field [@mintlify](https://github.com/apps/mintlify)\n\n## New Contributors\n* [@mintlify](https://github.com/mintlify)[bot] made their first contribution in #7",
            "Add a field".into(),
            "- [@mintlify](https://github.com/mintlify)\\[bot\\] made their first contribution in #7".into(),
        ),
        (
            "* Add a field by @mintlify[bot] in https://github.com/o/r/pull/7\n\n## New Contributors\n* @mintlify[bot] made their first contribution in #7",
            format!("Add a field {pull}"),
            format!("- {mintlify} made their first contribution in #7"),
        ),
    ] {
        // Tidy reads stored notes, which escape the brackets.
        let (stored, _) =
            crate::parse::content::clean(raw, diffwire_core::Adapter::GithubReleases, &base).unwrap();
        let tidy = tidy_markdown(&stored, "v1.0.0", Some("1.0.0"));
        assert_eq!(all_item_texts(&tidy), [text], "{stored}");
        assert_eq!(tidy.credits_markdown, Some(credits), "{stored}");
        assert_eq!(tidy.contributor_count, 1, "{stored}");
    }
}

#[test]
fn an_avatar_without_an_address_is_still_a_credit() {
    let note = r"## Fixed

- Faster cold startup.

## Contributors

[![@alice \[bot\]]()](https://github.com/alice)";
    let tidy = tidy_markdown(note, "", None);
    assert_eq!(all_item_texts(&tidy), ["Faster cold startup."]);
    assert_eq!(
        tidy.credits_markdown.as_deref(),
        Some("[@alice](https://github.com/alice)")
    );
}
