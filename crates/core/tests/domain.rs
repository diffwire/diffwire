use diffwire_core::{
    sync::{Decision::*, RefreshGate, Schedule},
    *,
};
use jiff::Timestamp;
use std::{collections::HashMap, time::Duration};

#[test]
fn bundled_round_trips() {
    let c = Catalog::bundled().unwrap();
    assert_eq!(c.categories.len(), 7);
    assert_eq!(
        c.categories
            .iter()
            .map(|cat| (cat.id.as_str(), cat.label.as_str(), cat.parent.as_deref()))
            .collect::<Vec<_>>(),
        vec![
            ("ai", "AI", None),
            ("ai-coding-tools", "Coding tools", Some("ai")),
            ("ai-assistants", "Assistants", Some("ai")),
            ("ai-models", "Models", Some("ai")),
            ("ai-local", "Local AI", Some("ai")),
            ("developer-tools", "Developer tools", None),
            ("browsers", "Browsers", None),
        ]
    );
    let starters: Vec<&str> = c
        .sources
        .iter()
        .filter(|s| s.starter)
        .map(|s| s.id.as_str())
        .collect();
    assert_eq!(
        starters,
        vec![
            "claude-code",
            "codex",
            "grok-build",
            "github-copilot-cli",
            "zed",
            "opencode",
            "chatgpt",
            "claude",
            "anthropic-api",
            "openai-api",
            "qwen",
            "ollama",
            "lm-studio",
        ]
    );
    assert!(
        c.sources
            .iter()
            .all(|s| s.official && s.categories.len() == 1)
    );
    for f in [CatalogFormat::Toml, CatalogFormat::Json] {
        assert_eq!(Catalog::decode(&c.encode(f).unwrap(), f).unwrap(), c);
    }
}

#[test]
fn https_only() {
    for bad in [
        "http://example.org",
        "file:///tmp",
        "javascript:alert(1)",
        "https://",
        "https:example.org",
        "https:///example.org",
        "https://user:pass@example.org",
        "https://example.org\n",
        "https://bad host",
        "//example.org",
    ] {
        assert!(https_url(bad).is_err(), "{bad}")
    }
    assert!(https_url("HTTPS://example.org:443/path?q=1").is_ok());
}

#[test]
fn unsafe_fields_and_repo_injection() {
    let mut s = Catalog::bundled().unwrap().sources.remove(0);
    s.official = false;
    s.official_web_url = "http://example.org".into();
    assert!(s.validate().is_err());
    s.official_web_url = "https://example.org".into();
    s.url = None;
    s.adapter = Adapter::GithubReleases;
    for bad in ["a/b/c", "a/..", "a/b?q", "a/b#x", "a/", "/b"] {
        s.repo = Some(bad.into());
        assert!(s.validate().is_err())
    }
    s.repo = Some("a/b".into());
    assert_eq!(
        s.fetch_url().unwrap().as_str(),
        "https://api.github.com/repos/a/b/releases?per_page=50"
    )
}

#[test]
fn invalid_graphs_and_duplicates() {
    let mut c = Catalog::bundled().unwrap();
    c.categories[0].parent = Some(c.categories[1].id.clone());
    assert!(c.validate().is_err());
    c.categories[0].parent = None;
    c.sources.push(c.sources[0].clone());
    assert!(c.validate().is_err());
    c.sources.pop();
    c.sources[0].categories.push("missing".into());
    assert!(c.validate().is_err());
}

#[test]
fn settings_options() {
    let s = Settings::default();
    assert_eq!(s.poll_interval.minutes(), Some(15));
    assert_eq!(s.mark_read_mode.delay(), Some(Duration::from_millis(1500)));
    assert_eq!(MarkReadMode::Immediate.delay(), Some(Duration::ZERO));
    assert_eq!(MarkReadMode::Manual.delay(), None);
    use PollInterval::*;
    assert_eq!(
        [Off, Five, Fifteen, Thirty, Sixty].map(PollInterval::minutes),
        [None, Some(5), Some(15), Some(30), Some(60)]
    );
    assert_eq!(Fifteen.period(), Some(Duration::from_secs(900)));
    assert_eq!(Off.period(), None);
}

#[test]
fn update_checks_default_to_daily() {
    let s = Settings::default();
    assert_eq!(s.update_checks, UpdateChecks::Automatic);
    assert_eq!(
        UpdateChecks::Automatic.period(),
        Some(Duration::from_secs(86_400))
    );
    assert_eq!(UpdateChecks::Manual.period(), None);
    assert!(
        s.entries()
            .any(|entry| entry == ("update_checks", "automatic"))
    );
}

#[test]
fn tidy_setting_defaults_on_and_ignores_legacy_show_credits() {
    let mut s = Settings::default();
    assert_eq!(s.tidy_notes, Toggle::On);
    assert!(s.entries().any(|entry| entry == ("tidy_notes", "on")));
    assert!(!s.entries().any(|(key, _)| key == "show_credits"));
    s.apply_entry("tidy_notes", "off").unwrap();
    s.apply_entry("show_credits", "off").unwrap();
    assert_eq!(s.tidy_notes, Toggle::Off);
    let decoded: Settings =
        serde_json::from_str(r#"{"tidy_notes":"on","show_credits":"off"}"#).unwrap();
    assert_eq!(decoded.tidy_notes, Toggle::On);
}

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_second(seconds).unwrap()
}

/// The state after checks at these times. The last one worked if both are the same.
fn state(source: &Source, checked: i64, succeeded: i64) -> SyncState {
    SyncState {
        source_id: source.id.clone(),
        last_checked_at: Some(WireTimestamp(at(checked))),
        last_success_at: Some(WireTimestamp(at(succeeded))),
        last_status: SourceHealthStatus::Ok,
        last_error: None,
    }
}

/// A schedule for sources that share no request limit.
fn unlimited(poll: PollInterval, now: i64) -> Schedule {
    Schedule::new(poll, &[], &HashMap::new(), at(now))
}

/// Followed sources that each read a GitHub repository of their own.
fn github_sources(count: usize) -> Vec<Source> {
    let library = Catalog::bundled().unwrap().sources;
    let template = library.iter().find(|s| s.repo.is_some()).unwrap();
    (0..count)
        .map(|n| Source {
            id: format!("source-{n}"),
            repo: Some(format!("owner/repo-{n}")),
            ..template.clone()
        })
        .collect()
}

fn feed_source() -> Source {
    let mut source = github_sources(1).remove(0);
    source.repo = None;
    source.adapter = Adapter::RssAtom;
    source.url = Some("https://example.org/feed".into());
    source
}

#[test]
fn github_sources_together_use_half_the_allowance() {
    use PollInterval::*;
    // Sources, their own interval, polling, and the minutes until the next automatic check.
    for (count, custom, poll, minutes) in [
        (12, None, Fifteen, 24),
        (12, None, Five, 24),
        (12, None, Off, 24),
        (12, None, Sixty, 60),
        (12, Some(2), Sixty, 24),
        (12, Some(90), Fifteen, 90),
        (4, None, Five, 8),
        (4, None, Fifteen, 15),
    ] {
        let mut sources = github_sources(count);
        sources[0].refresh_minutes = custom.and_then(std::num::NonZeroU16::new);
        // Neither of these uses more of the limit.
        let sibling = Source {
            id: "sibling".into(),
            ..sources[0].clone()
        };
        let mut unfollowed = github_sources(count + 1).remove(count);
        unfollowed.followed = false;
        sources.extend([sibling, unfollowed]);
        let states = HashMap::from([(sources[0].id.clone(), state(&sources[0], 0, 0))]);
        for (now, expected) in [(minutes * 60 - 1, Fresh), (minutes * 60, Start)] {
            let schedule = Schedule::new(poll, &sources, &states, at(now));
            let last = states.get(&sources[0].id);
            assert_eq!(
                RefreshGate::default().try_start(&sources[0], &schedule, last, false),
                expected,
                "{count} {custom:?} {poll:?}"
            );
        }
    }
}

#[test]
fn only_the_address_decides_whether_a_source_is_paced() {
    let mut feed = feed_source();
    let mut sources = github_sources(12);
    for (url, expected) in [
        ("https://github.com/a/b/releases.atom", Start),
        (
            "https://raw.githubusercontent.com/a/b/main/CHANGELOG.md",
            Start,
        ),
        ("https://api.github.com/repos/a/b/contents/notes", Fresh),
    ] {
        feed.id = "feed".into();
        feed.url = Some(url.into());
        sources.push(feed.clone());
        let last = state(&feed, 0, 0);
        let states = HashMap::from([(feed.id.clone(), last.clone())]);
        let schedule = Schedule::new(PollInterval::Five, &sources, &states, at(300));
        let decision = RefreshGate::default().try_start(&feed, &schedule, Some(&last), false);
        assert_eq!(decision, expected, "{url}");
        sources.pop();
    }
}

#[test]
fn sources_of_one_github_address_wait_for_its_latest_request() {
    let mut sources = github_sources(12);
    sources[1].repo = sources[0].repo.clone();
    let minutes = |n: i64| n * 60;
    let (first, second) = (state(&sources[0], 0, 0), state(&sources[1], 600, 600));
    let states = HashMap::from([
        (sources[0].id.clone(), first.clone()),
        (sources[1].id.clone(), second),
    ]);
    // 11 addresses need 22 minutes, counted from the check of the other source.
    for (now, expected) in [(minutes(32) - 1, Fresh), (minutes(32), Start)] {
        let schedule = Schedule::new(PollInterval::Fifteen, &sources, &states, at(now));
        let mut gate = RefreshGate::default();
        assert_eq!(
            gate.try_start(&sources[0], &schedule, Some(&first), false),
            expected
        );
        // A source that was never checked does not wait.
        assert_eq!(gate.try_start(&sources[1], &schedule, None, false), Start);
    }
}

#[test]
fn a_manual_refresh_skips_only_a_recent_successful_github_check() {
    let (github, feed) = (github_sources(1).remove(0), feed_source());
    let mut warned = state(&github, 100, 100);
    warned.last_error = Some("Article warning".into());
    for (source, state, now, expected) in [
        (&github, None, 100, Start),
        (
            &github,
            Some(state(&github, 100, 100)),
            101,
            RecentlyChecked,
        ),
        (
            &github,
            Some(state(&github, 100, 100)),
            399,
            RecentlyChecked,
        ),
        (&github, Some(state(&github, 100, 100)), 400, Start),
        // A failed check, or one that left something out, can be repeated.
        (&github, Some(state(&github, 100, 50)), 114, Debounced),
        (&github, Some(state(&github, 100, 50)), 115, Start),
        (&github, Some(warned), 115, Start),
        (&feed, Some(state(&feed, 100, 100)), 115, Start),
    ] {
        let schedule = unlimited(PollInterval::Fifteen, now);
        let decision = RefreshGate::default().try_start(source, &schedule, state.as_ref(), true);
        assert_eq!(decision, expected, "{state:?} at {now}");
    }
}

#[test]
fn stale_boundaries() {
    let mut source = feed_source();
    let last = state(&source, 0, 0);
    for (poll, custom, seconds) in [
        (PollInterval::Off, None, 900),
        (PollInterval::Five, None, 300),
        (PollInterval::Sixty, Some(2), 120),
    ] {
        source.refresh_minutes = custom.and_then(std::num::NonZeroU16::new);
        let mut gate = RefreshGate::default();
        assert_eq!(
            gate.try_start(&source, &unlimited(poll, seconds - 1), Some(&last), false),
            Fresh
        );
        assert_eq!(
            gate.try_start(&source, &unlimited(poll, seconds), Some(&last), false),
            Start
        );
    }
}

#[test]
fn manual_debounce_and_single_flight() {
    let s = &feed_source();
    let other = &github_sources(2)[1];
    let last = state(s, 0, 0);
    let mut gate = RefreshGate::default();
    let p = |now| unlimited(PollInterval::default(), now);
    assert_eq!(gate.try_start(s, &p(0), None, false), Start);
    assert_eq!(gate.try_start(s, &p(0), None, true), InFlight);
    assert_eq!(gate.try_start(other, &p(0), None, true), Start);
    gate.finish(&s.id);
    for t in [0, 14] {
        assert_eq!(gate.try_start(s, &p(t), Some(&last), true), Debounced)
    }
    assert_eq!(gate.try_start(s, &p(15), Some(&last), true), Start);
    gate.finish(&s.id);
    let unfollowed = Source {
        followed: false,
        ..s.clone()
    };
    assert_eq!(gate.try_start(&unfollowed, &p(0), None, false), Unfollowed);
}

#[test]
fn a_future_check_cannot_block_manual_or_background_refresh() {
    let sources = github_sources(12);
    let last = state(&sources[0], 0, 0);
    let states = HashMap::from([(sources[0].id.clone(), last.clone())]);
    let schedule = Schedule::new(PollInterval::default(), &sources, &states, at(-1));
    for force in [false, true] {
        let mut gate = RefreshGate::default();
        assert_eq!(
            gate.try_start(&sources[0], &schedule, Some(&last), force),
            Start
        );
    }
}

#[test]
fn release_channel_detection_from_version_title_and_github_flag() {
    use ReleaseChannel::*;
    for (version, title, prerelease, expected) in [
        // Version suffixes and build metadata.
        (Some("1.2.0"), "v1.2.0", false, Stable),
        (Some("1.2.0-beta.2"), "1.2.0-beta.2", false, Beta),
        (
            Some("0.1.17-nightly.20261217.6386"),
            "T3 Code Nightly 0.1.17-nightly.20261217.6386 (180b54c5c5e6)",
            false,
            Nightly,
        ),
        (Some("2.0.0-canary.42"), "2.0.0", false, Canary),
        (Some("2.0.0-rc.1"), "2.0.0", false, Rc),
        (Some("2.0.0rc2"), "2.0.0", false, Rc),
        (Some("1.0.0-alpha.1"), "1.0.0", false, Alpha),
        (Some("1.0.0-preview.3"), "1.0.0", false, Preview),
        (Some("1.0.0-dev.5"), "1.0.0", false, Dev),
        (Some("1.0.0-pre.1"), "1.0.0", false, Prerelease),
        (Some("1.0.0+dev.123"), "1.0.0", false, Stable),
        // Version-like tokens in the title still detect the build channel.
        (
            None,
            "T3 Code Nightly 0.1.17-nightly.20261217.6386 (180b54c5c5e6)",
            false,
            Nightly,
        ),
        (None, "App v2.0.0-rc.1", false, Rc),
        (None, "Codex 0.2.0-preview.1", false, Preview),
        (None, "Tool v1.5.0-beta.2", false, Beta),
        // Product feature announcements without a pre-release version stay stable.
        (None, "ChatGPT Sites public beta", false, Stable),
        (
            None,
            "Skills beta for ChatGPT Enterprise and Edu",
            false,
            Stable,
        ),
        (
            None,
            "Updated Salesforce workflows in ChatGPT (beta)",
            false,
            Stable,
        ),
        (
            None,
            "Beta label removed from the Apps Directory and app creation flow",
            false,
            Stable,
        ),
        (None, "GitLab support in Codex cloud (Beta)", false, Stable),
        (None, "Sign in with ChatGPT (beta)", false, Stable),
        (
            Some("3.35"),
            "Editing in Markdown Preview, replies to any block, and a new macOS icon",
            false,
            Stable,
        ),
        (None, "Public Preview 2", false, Stable),
        (None, "App Release Candidate 1", false, Stable),
        (None, "App Dev Build 2026-12-19", false, Stable),
        (None, "v1.5 Beta 2", false, Stable),
        (None, "v0.9 Alpha 1", false, Stable),
        (None, "Pre-release notes for upcoming launch", false, Stable),
        // GitHub prerelease flag.
        (Some("1.4.0"), "v1.4.0", true, Prerelease),
        (Some("1.4.0-beta.1"), "v1.4.0-beta.1", true, Beta),
    ] {
        assert_eq!(
            ReleaseChannel::detect(version, title, prerelease),
            expected,
            "version={version:?} title={title:?} prerelease={prerelease}"
        );
    }
}

#[test]
fn show_prereleases_defaults_off_and_retention_cutoff_uses_twelve_months() {
    let s = Settings::default();
    assert_eq!(s.show_prereleases, ShowPrereleases::Off);
    assert!(
        s.entries()
            .any(|entry| entry == ("show_prereleases", "off"))
    );
    assert_eq!(RETENTION_MONTHS, 12);
    let now: Timestamp = "2026-12-19T12:00:00Z".parse().unwrap();
    let expected: Timestamp = "2025-12-19T12:00:00Z".parse().unwrap();
    assert_eq!(retention_cutoff(now).unwrap(), expected);
}

#[test]
fn categories_cannot_be_nested_without_end() {
    let chain = |length: usize| -> Vec<Category> {
        (0..length)
            .map(|n| Category {
                id: n.to_string(),
                label: "Nested".into(),
                parent: n.checked_sub(1).map(|parent| parent.to_string()),
                sort_order: 0,
                followed: true,
            })
            .collect()
    };
    validate_categories(&chain(16)).unwrap();
    let error = validate_categories(&chain(17)).unwrap_err().to_string();
    assert!(error.contains("nested at most 16 deep"), "{error}");
}
