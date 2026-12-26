use super::*;
use crate::parse::MAX_NOTE_BYTES;
use diffwire_core::Catalog;

fn test_now() -> Timestamp {
    "2026-12-20T12:00:00Z".parse().unwrap()
}

fn fixture(id: &str, raw: &str) {
    let source = Catalog::bundled()
        .unwrap()
        .sources
        .into_iter()
        .find(|s| s.id == id)
        .unwrap();
    snapshot_source(&source, id, raw, test_now())
}
fn snapshot_source(source: &Source, id: &str, raw: &str, now: Timestamp) {
    let mut files = Files::default();
    if id == "antigravity-ide" {
        files.details.insert(
            "ide".into(),
            include_str!("../../../tests/fixtures/antigravity-ide-details.json").into(),
        );
    }
    let rows = parse(source, &source.fetch_url().unwrap(), raw, &files, now).unwrap();
    let mut output = String::new();
    for r in rows {
        assert!(diffwire_core::https_url(&r.url).is_ok());
        assert!(!r.body_plain.is_empty());
        output.push_str(&format!(
            "{} | {} | {} | {}\n{}\n",
            r.external_id,
            r.version.unwrap_or_default(),
            r.published_at,
            r.title,
            r.body_markdown
                .lines()
                .take(2)
                .collect::<Vec<_>>()
                .join("\n")
        ));
    }
    insta::assert_snapshot!(id, output);
}

macro_rules! snapshot {
    ($name:ident,$id:literal,$ext:literal) => {
        #[test]
        fn $name() {
            fixture(
                $id,
                include_str!(concat!("../../../tests/fixtures/", $id, $ext)),
            )
        }
    };
}
snapshot!(claude, "claude-code", ".json");
snapshot!(ide, "antigravity-ide", ".html");
snapshot!(cli, "antigravity-cli", ".json");
snapshot!(t3, "t3code", ".json");
snapshot!(orca, "orca", ".json");
snapshot!(build, "grok-build", ".html");
snapshot!(bot, "grok-bot", ".html");
snapshot!(chat, "chatgpt", ".xml");
snapshot!(codex, "codex", ".html");

#[test]
fn headings_ignore_fences_and_filter_by_product() {
    let mut source = Catalog::bundled().unwrap().sources.remove(0);
    source.adapter = Adapter::GithubChangelog;
    source.repo = None;
    source.url = Some("https://raw.githubusercontent.com/test/demo/main/CHANGELOG.md".into());
    source.product_filter = Some(diffwire_core::ProductFilter {
        heading_regex: Some("^One".into()),
        ..Default::default()
    });
    let rows = parse(
        &source,
        &source.fetch_url().unwrap(),
        "## One 1.2.3 - 2026-09-02\n```\n## One 0.0.0\n```\n## Two 1.2.1\nother",
        &Files::default(),
        test_now(),
    )
    .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].published_at.to_string(), "2026-09-02T00:00:00Z");
    assert!(rows[0].body_plain.contains("0.0.0"));
}

#[test]
fn shared_atom_uses_categories_even_when_descriptions_cross_reference() {
    let raw = r#"<feed xmlns="http://www.w3.org/2005/Atom"><title>News</title><id>urn:news</id><updated>2026-10-11T12:00:00Z</updated>
 <entry><id>urn:a</id><title>A</title><category term="chatgpt"/><summary>Codex API</summary></entry>
 <entry><id>urn:b</id><title>B</title><category term="codex"/><summary>ChatGPT</summary></entry></feed>"#;
    let mut source = Catalog::bundled()
        .unwrap()
        .sources
        .into_iter()
        .find(|s| s.adapter == Adapter::RssAtom)
        .unwrap();
    for (tag, id) in [("chatgpt", "urn:a"), ("codex", "urn:b")] {
        source.product_filter = Some(diffwire_core::ProductFilter {
            feed_category: Some(tag.into()),
            ..Default::default()
        });
        let rows = parse(
            &source,
            &source.fetch_url().unwrap(),
            raw,
            &Files::default(),
            Timestamp::UNIX_EPOCH,
        )
        .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].external_id, id);
    }
}

#[test]
fn raw_changelog_links_use_github_heading_slugs() {
    let mut source = Catalog::bundled().unwrap().sources.remove(0);
    source.adapter = Adapter::GithubChangelog;
    source.repo = None;
    source.url = Some(
        "https://raw.githubusercontent.com/owner/project/refs/heads/main/docs/CHANGELOG.md".into(),
    );
    let rows = parse(
        &source,
        &source.fetch_url().unwrap(),
        "# Release [V1.2.3]!\n## Release **V1.2.3**!\ntext\n## 1.0.0\nbody",
        &Files::default(),
        Timestamp::UNIX_EPOCH,
    )
    .unwrap();
    assert_eq!(
        rows[0].url,
        "https://github.com/owner/project/blob/main/docs/CHANGELOG.md#release-v123-1"
    );
    assert!(rows[1].url.ends_with("#100"));
    for (name, raw) in [
        (
            "claude-changelog",
            include_str!("../../../tests/fixtures/claude-code.md"),
        ),
        (
            "cli-changelog",
            include_str!("../../../tests/fixtures/antigravity-cli.md"),
        ),
    ] {
        snapshot_source(&source, name, raw, Timestamp::UNIX_EPOCH)
    }
}

#[test]
fn version_keeps_unlinked_html_identity_stable_on_title_edit() {
    let mut source = Catalog::bundled().unwrap().sources.remove(0);
    source.adapter = Adapter::HtmlScraper;
    source.selectors = Some(diffwire_core::HtmlSelectors {
        entry: "article".into(),
        title: "h2".into(),
        body: "p".into(),
        version: Some("b".into()),
        link: None,
        date: None,
        split_heading: None,
    });
    let base = diffwire_core::https_url("https://example.org/news").unwrap();
    let id = |title: &str| {
        parse(
            &source,
            &base,
            &format!("<article><h2>{title}</h2><b>1.2.3</b><p>Text</p></article>"),
            &Files::default(),
            Timestamp::UNIX_EPOCH,
        )
        .unwrap()
        .remove(0)
        .external_id
    };
    assert_eq!(id("Old"), id("Updated"));
}

#[test]
fn canonical_version_strips_only_leading_v_before_digit() {
    assert_eq!(canonical_version("v2.1.352").as_deref(), Some("2.1.352"));
    assert_eq!(canonical_version("V1.2.3").as_deref(), Some("1.2.3"));
    assert_eq!(
        canonical_version("v0.1.17-nightly.20261217.6386").as_deref(),
        Some("0.1.17-nightly.20261217.6386")
    );
    assert_eq!(canonical_version("1.6.0").as_deref(), Some("1.6.0"));
    assert_eq!(canonical_version("vnext").as_deref(), Some("vnext"));
    assert_eq!(
        canonical_version("android-v0.0.74").as_deref(),
        Some("android-v0.0.74")
    );
    assert_eq!(canonical_version("v").as_deref(), Some("v"));
    assert_eq!(canonical_version("   "), None);

    // GithubChangelog also canonicalizes uppercase V versions.
    let mut source = Catalog::bundled().unwrap().sources.remove(0);
    source.adapter = Adapter::GithubChangelog;
    source.repo = None;
    source.url = Some("https://raw.githubusercontent.com/test/demo/main/CHANGELOG.md".into());
    let rows = parse(
        &source,
        &source.fetch_url().unwrap(),
        "## Release V1.2.3 - 2026-09-02\nNotes",
        &Files::default(),
        Timestamp::UNIX_EPOCH,
    )
    .unwrap();
    assert_eq!(rows[0].version.as_deref(), Some("1.2.3"));

    // RssAtom canonicalizes extracted v-prefixed versions.
    let mut rss = Catalog::bundled()
        .unwrap()
        .sources
        .into_iter()
        .find(|s| s.adapter == Adapter::RssAtom)
        .unwrap();
    rss.product_filter = None;
    let raw = r#"<feed xmlns="http://www.w3.org/2005/Atom"><title>News</title><id>urn:news</id><updated>2026-10-11T12:00:00Z</updated>
     <entry><id>urn:v</id><title>Release v3.4.5</title><summary>Body</summary></entry></feed>"#;
    let rows = parse(
        &rss,
        &rss.fetch_url().unwrap(),
        raw,
        &Files::default(),
        Timestamp::UNIX_EPOCH,
    )
    .unwrap();
    assert_eq!(rows[0].version.as_deref(), Some("3.4.5"));
}

#[test]
fn html_scraper_dual_links_collapse_preferring_versioned() {
    let mut source = Catalog::bundled()
        .unwrap()
        .sources
        .into_iter()
        .find(|s| s.id == "grok-bot")
        .unwrap();
    source.url = Some("https://grok.com/product/changelog".into());
    source.selectors = Some(diffwire_core::HtmlSelectors {
        entry: r#"li > a[href*="/changelog#"]"#.into(),
        title: "time + span > span:nth-child(2)".into(),
        body: "time + span > span:nth-child(3)".into(),
        version: Some("time + span > span:first-child".into()),
        date: Some("time".into()),
        link: None,
        split_heading: None,
    });
    let date_item = r#"<li><a href="/product/bot/changelog#2026-12-16"><time datetime="2026-12-16">Dec 16, 2026</time><span><span>Grok Bot</span><span>PR cards</span><span>Usage cards added.</span></span></a></li>"#;
    let version_item = r#"<li><a href="/product/bot/changelog#v1.12.1"><time datetime="2026-12-16">Dec 16, 2026</time><span><span>Grok Bot 1.12.1</span><span>PR cards</span><span>Usage cards added.</span></span></a></li>"#;
    for raw in [
        format!("<ul>{date_item}{version_item}</ul>"),
        format!("<ul>{version_item}{date_item}</ul>"),
    ] {
        let rows = parse(
            &source,
            &source.fetch_url().unwrap(),
            &raw,
            &Files::default(),
            test_now(),
        )
        .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].external_id, "/product/bot/changelog#v1.12.1");
        assert_eq!(rows[0].version.as_deref(), Some("1.12.1"));
    }
}

#[test]
fn grok_bot_date_anchors_use_legacy_anchors_json_when_present() {
    let source = Catalog::bundled()
        .unwrap()
        .sources
        .into_iter()
        .find(|s| s.id == "grok-bot")
        .unwrap();
    let raw = r##"<div>
      <article id="2026-12-18"><a href="#2026-12-18"><time dateTime="2026-12-18">Dec 18</time></a><div><h3 id="2026-12-18-title">Read aloud</h3><div><p>New</p><ul><li><span>Read aloud added.<span title="Requires Grok Bot Desktop 1.13.1 or later">Desktop 1.13.1+</span></span></li></ul></div></div></article>
      <article id="2026-12-15"><a href="#2026-12-15"><time dateTime="2026-12-15">Dec 15</time></a><div><h3 id="2026-12-15-title">Apple Watch</h3><div><p>New</p><ul><li><span>Watch app added.<span title="Requires Grok Bot iPhone 1.31.0 or later">iPhone 1.31.0+</span></span></li></ul></div></div></article>
    </div>
    <script>self.__next_f.push([1,"{\"anchor\":\"2026-12-18\",\"legacyAnchors\":[\"v1.13.1\",\"desktop-v1.13.1\"]},{\"anchor\":\"2026-12-15\",\"legacyAnchors\":[\"ios-v1.31.0\"]}"])</script>"##;
    let rows = parse(
        &source,
        &source.fetch_url().unwrap(),
        raw,
        &Files::default(),
        Timestamp::UNIX_EPOCH,
    )
    .unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].external_id, "2026-12-18");
    assert_eq!(
        rows[0].url,
        "https://grok.com/product/bot/changelog#2026-12-18"
    );
    assert_eq!(rows[0].version.as_deref(), Some("1.13.1"));
    assert_eq!(rows[1].external_id, "2026-12-15");
    assert_eq!(rows[1].version, None);
}

#[test]
fn batch_dedup_keeps_distinct_chatgpt_and_claude_code_releases() {
    let chatgpt = Catalog::bundled()
        .unwrap()
        .sources
        .into_iter()
        .find(|s| s.id == "chatgpt")
        .unwrap();
    let rss = r#"<?xml version="1.0" encoding="UTF-8"?><rss version="2.0"><channel><title>OpenAI</title>
      <item>
        <title><![CDATA[Active account session controls]]></title>
        <description><![CDATA[<p>Enterprise and Edu rollout.</p>]]></description>
        <link>https://openai.com/products/release-notes#CL-20260602-CHAT-156</link>
        <guid isPermaLink="false">https://openai.com/products/release-notes#CL-20260602-CHAT-156</guid>
        <category><![CDATA[chatgpt]]></category>
        <pubDate>Tue, 02 Jun 2026 00:00:00 GMT</pubDate>
      </item>
      <item>
        <title><![CDATA[Active account session controls]]></title>
        <description><![CDATA[<p>Business workspace rollout.</p>]]></description>
        <link>https://openai.com/products/release-notes#CL-20260602-CHAT-219</link>
        <guid isPermaLink="false">https://openai.com/products/release-notes#CL-20260602-CHAT-219</guid>
        <category><![CDATA[chatgpt]]></category>
        <pubDate>Tue, 02 Jun 2026 00:00:00 GMT</pubDate>
      </item>
    </channel></rss>"#;
    let rows = parse(
        &chatgpt,
        &chatgpt.fetch_url().unwrap(),
        rss,
        &Files::default(),
        test_now(),
    )
    .unwrap();
    assert_eq!(rows.len(), 2);

    let claude = Catalog::bundled()
        .unwrap()
        .sources
        .into_iter()
        .find(|s| s.id == "claude-code")
        .unwrap();
    let json = r###"[
      {"id": 485550228, "tag_name": "v2.1.351", "name": "v2.1.351", "published_at": "2026-12-16T23:15:14Z", "html_url": "https://github.com/anthropics/claude-code/releases/tag/v2.1.351", "body": "## What's changed\n\n- Bug fixes and reliability improvements"},
      {"id": 485282831, "tag_name": "v2.1.350", "name": "v2.1.350", "published_at": "2026-12-16T19:45:09Z", "html_url": "https://github.com/anthropics/claude-code/releases/tag/v2.1.350", "body": "## What's changed\n\n- Bug fixes and reliability improvements"}
    ]"###;
    let rows = parse(
        &claude,
        &claude.fetch_url().unwrap(),
        json,
        &Files::default(),
        test_now(),
    )
    .unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].version.as_deref(), Some("2.1.351"));
    assert_eq!(rows[1].version.as_deref(), Some("2.1.350"));
}

#[test]
fn bundled_orca_and_t3code_exclude_android_tags_without_dropping_desktop_mentions() {
    let catalog = Catalog::bundled().unwrap();
    let orca = catalog.sources.iter().find(|s| s.id == "orca").unwrap();
    let orca_json = r#"[
      {"id": 488003171, "tag_name": "v1.4.314", "name": "v1.4.314", "published_at": "2026-12-18T14:55:40Z", "html_url": "https://github.com/stablyai/orca/releases/tag/v1.4.314", "body": "Desktop fix mentioning android-sdk pairing."},
      {"id": 42, "tag_name": "mobile-ios-symbols-v0.0.81", "html_url": "https://example.org/symbols", "prerelease": true},
      {"id": 488051545, "tag_name": "android-v0.0.79", "name": "Orca Mobile Android android-v0.0.79", "published_at": "2026-12-18T14:56:23Z", "html_url": "https://github.com/stablyai/orca/releases/tag/android-v0.0.79", "body": "Android APK release."}
    ]"#;
    let rows = parse(
        orca,
        &orca.fetch_url().unwrap(),
        orca_json,
        &Files::default(),
        Timestamp::UNIX_EPOCH,
    )
    .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].version.as_deref(), Some("1.4.314"));

    let t3code = catalog.sources.iter().find(|s| s.id == "t3code").unwrap();
    let t3_json = r#"[
      {"id": 479436348, "tag_name": "v0.1.16", "name": "T3 Code v0.1.16", "published_at": "2026-12-12T12:02:00Z", "html_url": "https://github.com/pingdotgg/t3code/releases/tag/v0.1.16", "body": "Desktop release mentioning Android client support."},
      {"id": 483276809, "tag_name": "android-beta-866", "name": "Android beta 2.6.2 (866)", "published_at": "2026-12-15T13:31:00Z", "html_url": "https://github.com/pingdotgg/t3code/releases/tag/android-beta-866", "body": "Android APK release."}
    ]"#;
    let rows = parse(
        t3code,
        &t3code.fetch_url().unwrap(),
        t3_json,
        &Files::default(),
        Timestamp::UNIX_EPOCH,
    )
    .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].version.as_deref(), Some("0.1.16"));
}

#[test]
fn keywords_match_the_tag_for_tagged_sources_and_title_and_body_otherwise() {
    let entry = |tag: Option<&str>| Entry {
        title: "Desktop 1.2.3".into(),
        tag: tag.map(String::from),
        ..Entry::default()
    };
    let filter = diffwire_core::ProductFilter::default();
    let mut source = Catalog::bundled().unwrap().sources.remove(0);
    source.adapter = Adapter::GithubReleases;
    assert_eq!(
        keyword_text(&source, &filter, &entry(Some("Android-v1")), "Body").as_deref(),
        Some("android-v1")
    );
    assert_eq!(keyword_text(&source, &filter, &entry(None), "Body"), None);
    source.adapter = Adapter::GithubChangelog;
    assert_eq!(
        keyword_text(&source, &filter, &entry(Some("ignored")), "Body").as_deref(),
        Some("desktop 1.2.3 body")
    );
    let tagged = diffwire_core::ProductFilter {
        feed_category: Some("desktop".into()),
        ..Default::default()
    };
    assert_eq!(keyword_text(&source, &tagged, &entry(None), "Body"), None);
}

#[test]
fn github_releases_detect_channels_from_tag_title_and_prerelease_flag() {
    let source = Catalog::bundled()
        .unwrap()
        .sources
        .into_iter()
        .find(|s| s.id == "t3code")
        .unwrap();
    let json = r#"[
      {"id": 1, "tag_name": "v0.1.17-nightly.20261217.6386", "name": "T3 Code Nightly", "published_at": "2026-12-17T19:22:05Z", "html_url": "https://github.com/pingdotgg/t3code/releases/tag/v0.1.17-nightly.20261217.6386", "body": "Nightly", "prerelease": true},
      {"id": 2, "tag_name": "v1.2.0-beta.2", "name": "v1.2.0-beta.2", "published_at": "2026-12-16T10:00:00Z", "html_url": "https://github.com/pingdotgg/t3code/releases/tag/v1.2.0-beta.2", "body": "Beta", "prerelease": false},
      {"id": 3, "tag_name": "v1.3.0", "name": "1.3.0", "published_at": "2026-12-15T10:00:00Z", "html_url": "https://github.com/pingdotgg/t3code/releases/tag/v1.3.0", "body": "Flagged prerelease", "prerelease": true},
      {"id": 4, "tag_name": "v1.1.0", "name": "1.1.0", "published_at": "2026-12-14T10:00:00Z", "html_url": "https://github.com/pingdotgg/t3code/releases/tag/v1.1.0", "body": "Stable", "prerelease": false}
    ]"#;
    let rows = parse(
        &source,
        &source.fetch_url().unwrap(),
        json,
        &Files::default(),
        Timestamp::UNIX_EPOCH,
    )
    .unwrap();
    let channels: Vec<_> = rows
        .iter()
        .map(|r| (r.external_id.as_str(), r.channel))
        .collect();
    assert_eq!(
        channels,
        vec![
            ("1", ReleaseChannel::Nightly),
            ("2", ReleaseChannel::Beta),
            ("3", ReleaseChannel::Prerelease),
            ("4", ReleaseChannel::Stable),
        ]
    );
}

#[test]
fn antigravity_ide_hydrates_lazy_accordion_details() {
    let source = Catalog::bundled()
        .unwrap()
        .sources
        .into_iter()
        .find(|s| s.id == "antigravity-ide")
        .unwrap();
    let raw = include_str!("../../../tests/fixtures/antigravity-ide.html");
    assert_eq!(
        lazy_detail_products(raw, &[source.selectors.as_ref().unwrap().entry.clone()]).unwrap(),
        vec!["ide"]
    );
    let mut files = Files::default();
    files.details.insert(
        "ide".into(),
        include_str!("../../../tests/fixtures/antigravity-ide-details.json").into(),
    );
    let rows = parse(
        &source,
        &source.fetch_url().unwrap(),
        raw,
        &files,
        Timestamp::UNIX_EPOCH,
    )
    .unwrap();
    assert_eq!(rows.len(), 1);
    let body = &rows[0].body_markdown;
    assert!(body.contains("#### Improvements"), "{body}");
    assert!(body.contains("#### Fixes"), "{body}");
    assert!(body.contains("Antigravity: Export Theme Pack"), "{body}");
    assert!(body.contains("Colour Preview Contrast"), "{body}");
    assert!(!body.contains("Improvements(6)"), "{body}");
    insta::assert_snapshot!("antigravity-ide-full", body);

    assert!(is_product_slug("ide"));
    assert!(is_product_slug("antigravity-ide-2"));
    assert!(!is_product_slug(""));
    assert!(!is_product_slug("IDE"));
    assert!(!is_product_slug("../secret"));
    assert!(!is_product_slug("a".repeat(33).as_str()));
}

#[test]
fn date_parses_short_month_dotted_and_labeled_formats() {
    let ts = |raw: &str| date(raw).map(|value| value.to_string());
    assert_eq!(
        ts("2026-12-19T12:00:00Z").as_deref(),
        Some("2026-12-19T12:00:00Z")
    );
    assert_eq!(ts("2026-12-19").as_deref(), Some("2026-12-19T00:00:00Z"));
    assert_eq!(
        ts("December 18, 2026").as_deref(),
        Some("2026-12-18T00:00:00Z")
    );
    assert_eq!(ts("Dec 19, 2026").as_deref(), Some("2026-12-19T00:00:00Z"));
    assert_eq!(ts("Dec 8, 2026").as_deref(), Some("2026-12-08T00:00:00Z"));
    assert_eq!(ts("2026.12.15").as_deref(), Some("2026-12-15T00:00:00Z"));
    assert_eq!(
        ts("Date: 2026-12-14").as_deref(),
        Some("2026-12-14T00:00:00Z")
    );
    assert_eq!(
        ts("Date: 2026-12-14\u{200b}").as_deref(),
        Some("2026-12-14T00:00:00Z")
    );
    assert_eq!(
        ts("Release Date: Dec 19, 2026").as_deref(),
        Some("2026-12-19T00:00:00Z")
    );
    assert_eq!(ts("December"), None);
    assert_eq!(ts(""), None);
}

#[test]
fn heading_split_parses_deepseek_copilot_and_xai_fixtures() {
    let now = test_now();
    let bundled = Catalog::bundled().unwrap();
    let find = |id: &str| bundled.sources.iter().find(|s| s.id == id).unwrap().clone();

    let deepseek = find("deepseek");
    let rows = parse(
        &deepseek,
        &deepseek.fetch_url().unwrap(),
        include_str!("../../../tests/fixtures/deepseek.html"),
        &Files::default(),
        now,
    )
    .unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].title, "December 14, 2026");
    assert_eq!(rows[0].published_at.to_string(), "2026-12-14T00:00:00Z");
    assert!(!rows[0].published_at_estimated);
    assert_eq!(
        rows[0].url,
        "https://api-docs.deepseek.com/updates/#date-2026-12-14"
    );
    assert!(rows[0].body_plain.contains("DeepSeek-V4.1-Flash-1214"));
    assert_eq!(rows[1].title, "November 13, 2026");
    assert_eq!(rows[1].published_at.to_string(), "2026-11-13T00:00:00Z");

    let copilot = find("microsoft-copilot");
    assert_eq!(copilot.name, "Microsoft 365 Copilot");
    let rows = parse(
        &copilot,
        &copilot.fetch_url().unwrap(),
        include_str!("../../../tests/fixtures/microsoft-copilot.html"),
        &Files::default(),
        now,
    )
    .unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].title, "December 15, 2026");
    assert_eq!(rows[0].published_at.to_string(), "2026-12-15T00:00:00Z");
    assert!(!rows[0].published_at_estimated);
    assert!(rows[0].url.ends_with("#december-15-2026"));
    assert!(rows[0].body_plain.contains("Microsoft 365 admin center"));
    assert!(!rows[0].body_plain.contains("rain gauge"));
    assert!(rows[1].body_plain.contains("rain gauge"));

    let xai = find("xai-api");
    let rows = parse(
        &xai,
        &xai.fetch_url().unwrap(),
        include_str!("../../../tests/fixtures/xai-api.html"),
        &Files::default(),
        now,
    )
    .unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].title, "Ramp limits");
    assert!(!rows[0].published_at_estimated);
    assert_eq!(rows[0].published_at.to_string(), "2026-12-14T00:00:00Z");
    assert_eq!(
        rows[0].url,
        "https://docs.grok.com/developers/release-notes#ramp-limits"
    );
    assert!(rows[0].body_plain.contains("A sudden gust"));
    assert_eq!(rows[1].title, "grok-build-0.1 end of life");
    assert!(!rows[1].published_at_estimated);
    assert_eq!(rows[1].published_at.to_string(), "2026-11-19T00:00:00Z");
    assert_eq!(rows[2].title, "grok-imagine-image-quality retired");
    assert!(!rows[2].published_at_estimated);
    assert_eq!(rows[2].published_at.to_string(), "2026-11-02T00:00:00Z");
}

#[test]
fn future_dates_become_estimated_and_month_day_infers_most_recent_past_year() {
    let now: Timestamp = "2026-12-20T12:00:00Z".parse().unwrap();
    let jan_now: Timestamp = "2027-01-05T12:00:00Z".parse().unwrap();

    // Yearless "Month Day" inference
    assert_eq!(
        date_with_now("December 14", now)
            .map(|t| t.to_string())
            .as_deref(),
        Some("2026-12-14T00:00:00Z")
    );
    assert_eq!(
        date_with_now("December 31", now)
            .map(|t| t.to_string())
            .as_deref(),
        Some("2025-12-31T00:00:00Z")
    );
    assert_eq!(
        date_with_now("December 14", jan_now)
            .map(|t| t.to_string())
            .as_deref(),
        Some("2026-12-14T00:00:00Z")
    );
    assert_eq!(
        date_with_now("Mar 15", now)
            .map(|t| t.to_string())
            .as_deref(),
        Some("2026-03-15T00:00:00Z")
    );

    // Future published dates > 1 day after fetch time become estimated.
    let mut rss = Catalog::bundled()
        .unwrap()
        .sources
        .into_iter()
        .find(|s| s.adapter == Adapter::RssAtom)
        .unwrap();
    rss.product_filter = None;
    let xml = r#"<feed xmlns="http://www.w3.org/2005/Atom"><title>Test</title><id>urn:t</id><updated>2026-12-20T12:00:00Z</updated>
      <entry><id>urn:future</id><title>Far future</title><published>2027-01-06T17:00:00Z</published><summary>Future</summary></entry>
      <entry><id>urn:soon</id><title>Within a day</title><published>2026-12-21T10:00:00Z</published><summary>Soon</summary></entry>
    </feed>"#;
    let rows = parse(&rss, &rss.fetch_url().unwrap(), xml, &Files::default(), now).unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows[0].published_at_estimated);
    assert_eq!(rows[0].published_at.0, now);
    assert!(!rows[1].published_at_estimated);
    assert_eq!(rows[1].published_at.to_string(), "2026-12-21T10:00:00Z");
}

#[test]
fn date_versions_are_cleared_and_vscode_chrome_filters_drop_noise() {
    let now = test_now();
    let bundled = Catalog::bundled().unwrap();
    let find = |id: &str| bundled.sources.iter().find(|s| s.id == id).unwrap().clone();

    // Gemini app: dotted date title "2026.12.15" sets published_at and leaves version as None.
    let gemini = find("gemini-app");
    let gemini_html = r#"<div class="_releaseNoteCard_x"><h2>2026.12.15</h2><div class="_features_x"><p>New Gemini feature.</p></div></div>"#;
    let rows = parse(
        &gemini,
        &gemini.fetch_url().unwrap(),
        gemini_html,
        &Files::default(),
        now,
    )
    .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].version, None);
    assert_eq!(rows[0].published_at.to_string(), "2026-12-15T00:00:00Z");
    assert!(!rows[0].published_at_estimated);

    // Non-date version like Junie "26.12.1" stays populated.
    let junie = find("junie");
    let junie_html = r#"<div class="flex flex-col gap-8"><h3>Release 26.12.1 (4289.3)</h3><p>Dec 8, 2026</p><ul><li>Fix</li></ul></div>"#;
    let rows = parse(
        &junie,
        &junie.fetch_url().unwrap(),
        junie_html,
        &Files::default(),
        now,
    )
    .unwrap();
    assert_eq!(rows[0].version.as_deref(), Some("26.12.1"));

    // VS Code excludes "(Insiders)" entries.
    let vscode = find("vscode");
    let vscode_xml = r#"<feed xmlns="http://www.w3.org/2005/Atom"><title>VS Code</title><id>urn:vs</id><updated>2026-12-20T00:00:00Z</updated>
      <entry><id>urn:ins</id><title>Visual Studio Code 1.152 (Insiders)</title><updated>2027-01-06T17:00:00Z</updated><summary>Insiders</summary></entry>
      <entry><id>urn:st</id><title>Visual Studio Code 1.151</title><updated>2026-12-15T17:00:00Z</updated><summary>Stable</summary></entry>
    </feed>"#;
    let rows = parse(
        &vscode,
        &vscode.fetch_url().unwrap(),
        vscode_xml,
        &Files::default(),
        now,
    )
    .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].title, "Visual Studio Code 1.151");

    // Chrome keeps only "Stable Channel Update for Desktop".
    let chrome = find("chrome");
    let chrome_xml = r#"<feed xmlns="http://www.w3.org/2005/Atom"><title>Chrome</title><id>urn:cr</id><updated>2026-12-20T00:00:00Z</updated>
      <entry><id>urn:os</id><title>Stable Channel Update for ChromeOS</title><updated>2026-12-18T17:00:00Z</updated><summary>ChromeOS</summary></entry>
      <entry><id>urn:desk</id><title>Stable Channel Update for Desktop</title><updated>2026-12-17T17:00:00Z</updated><summary>Desktop 158.0.1</summary></entry>
    </feed>"#;
    let rows = parse(
        &chrome,
        &chrome.fetch_url().unwrap(),
        chrome_xml,
        &Files::default(),
        now,
    )
    .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].title, "Stable Channel Update for Desktop");
}

#[test]
fn markdown_changelog_accepts_any_https_url_and_date_headings() {
    let source = Source {
        id: "google-gemini-api".into(),
        name: "Google Gemini API".into(),
        vendor: "Google".into(),
        official: true,
        starter: false,
        official_web_url: "https://aistudio.google.com/docs/changelog".into(),
        followed: true,
        categories: vec![],
        adapter: Adapter::GithubChangelog,
        url: Some("https://aistudio.google.com/docs/changelog.md".into()),
        repo: None,
        product_filter: None,
        refresh_minutes: None,
        selectors: None,
    };
    let rows = parse(
        &source,
        &source.fetch_url().unwrap(),
        include_str!("../../../tests/fixtures/google-gemini-api.md"),
        &Files::default(),
        test_now(),
    )
    .unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].title, "December 18, 2026");
    assert_eq!(rows[0].external_id, "12-18-2026");
    assert_eq!(rows[0].published_at.to_string(), "2026-12-18T00:00:00Z");
    assert!(!rows[0].published_at_estimated);
    assert_eq!(
        rows[0].url,
        "https://aistudio.google.com/docs/changelog#12-18-2026"
    );
    let dotted = parse(
        &source,
        &source.fetch_url().unwrap(),
        "## 2026.12.15 {#day}\nNew feature",
        &Files::default(),
        test_now(),
    )
    .unwrap();
    assert_eq!(dotted[0].external_id, "day");
    assert_eq!(dotted[0].published_at.to_string(), "2026-12-15T00:00:00Z");
    assert!(rows[0].body_plain.contains("Gemini Helium"));
    assert!(!rows[0].body_plain.contains("Invented index line"));
    assert!(
        rows[0]
            .body_markdown
            .contains("https://aistudio.google.com/docs/models/gemini-helium")
    );
}

/// Live smoke verifier for every entry in `sources.toml`.
/// Run manually with:
/// `cargo test -p diffwire-sources verify_live_library_entries -- --ignored --nocapture`
#[tokio::test]
#[ignore = "hits live vendor endpoints over HTTPS"]
async fn verify_live_library_entries() {
    let client = crate::client::Client::new().unwrap();
    let catalog = Catalog::bundled().unwrap();
    let now = Timestamp::now();
    let cutoff = diffwire_core::retention_cutoff(now).unwrap();
    let mut failures = Vec::new();
    let mut cached_pages: HashMap<String, crate::client::Page> = HashMap::new();

    for source in &catalog.sources {
        let url = source.fetch_url().unwrap();
        let page = if let Some(hit) = cached_pages.get(url.as_str()) {
            hit.clone()
        } else {
            match client.get(&url, None, now).await {
                Ok(Some(page)) => {
                    cached_pages.insert(url.as_str().to_owned(), page.clone());
                    page
                }
                Ok(None) => {
                    failures.push(format!("{}: unexpected 304", source.id));
                    continue;
                }
                Err(err) => {
                    failures.push(format!(
                        "{}: fetch failed ({:?}): {}",
                        source.id, err.status, err.message
                    ));
                    continue;
                }
            }
        };
        let mut files = Files::default();
        if source.adapter == Adapter::GithubDirChangelogs {
            match listing(&page.body) {
                Ok(list) => {
                    for file in list.into_iter().take(2) {
                        if let Some(dl) = &file.download_url
                            && let Ok(dl_url) = diffwire_core::https_url(dl)
                            && let Ok(Some(blob)) = client.get(&dl_url, None, now).await
                        {
                            files.changed.push((file, blob.body));
                        }
                    }
                }
                Err(err) => {
                    failures.push(format!("{}: listing failed: {}", source.id, err.message));
                    continue;
                }
            }
        }
        match parse(source, &page.url, &page.body, &files, now) {
            Ok(rows) => {
                let first = &rows[0];
                let recent = first.published_at_estimated || first.published_at.0 >= cutoff;
                let dated = !first.published_at_estimated;
                let non_empty_body = !first.body_plain.trim().is_empty();
                println!(
                    "OK   {:22} count={:3} dated={:5} recent={:5} body={} ver={:?} date={} title={:?}",
                    source.id,
                    rows.len(),
                    dated,
                    recent,
                    first.body_plain.len(),
                    first.version,
                    first.published_at,
                    first.title.chars().take(50).collect::<String>(),
                );
                if !recent || !non_empty_body {
                    failures.push(format!(
                        "{}: recent={recent} non_empty_body={non_empty_body} date={}",
                        source.id, first.published_at
                    ));
                }
                if !dated {
                    failures.push(format!(
                        "{}: expected dated entry, got estimated date (title={:?})",
                        source.id, first.title
                    ));
                }
            }
            Err(err) => {
                println!("FAIL {:22} ({:?}): {}", source.id, err.status, err.message);
                failures.push(format!(
                    "{}: parse failed ({:?}): {}",
                    source.id, err.status, err.message
                ));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "Live library verification failures:\n{}",
        failures.join("\n")
    );
}

fn bundled(id: &str) -> Source {
    Catalog::bundled()
        .unwrap()
        .sources
        .into_iter()
        .find(|s| s.id == id)
        .unwrap()
}

fn extract_vscode_article(raw: &str) -> Option<String> {
    articles::extract(
        raw,
        article_expansion(&bundled("vscode")).expect("bundled VS Code expands articles"),
    )
}

fn parsed_fixture(id: &str, raw: &str) -> Vec<Release> {
    let source = bundled(id);
    parse(
        &source,
        &source.fetch_url().unwrap(),
        raw,
        &Files::default(),
        test_now(),
    )
    .unwrap()
}

#[test]
fn atom_updated_only_midnights_have_no_clock() {
    let source = Catalog::bundled().unwrap().sources.remove(0);
    let raw = r#"<feed xmlns="http://www.w3.org/2005/Atom"><title>Feed</title><id>a</id>
 <entry><id>1</id><title>A</title><updated>2026-12-17T00:00:00Z</updated></entry>
 <entry><id>2</id><title>B</title><updated>2026-12-18T00:00:00Z</updated></entry></feed>"#;
    let entries = web::feed(&source, raw, &Default::default()).unwrap();
    assert_eq!(entries.len(), 2);
    assert!(entries.iter().all(|e| e.date.is_some() && !e.time_known));
}

#[test]
fn platform_daily_bullets_share_identity_and_have_no_clock() {
    let mut source = Catalog::bundled()
        .unwrap()
        .sources
        .into_iter()
        .find(|s| s.id == "anthropic-api")
        .unwrap();
    source.id = "other".into();
    source.url = Some("https://example.org/edited".into());
    assert_eq!(
        web::feed(
            &source,
            include_str!("../../../tests/fixtures/platform-daily.xml"),
            &Default::default()
        )
        .unwrap()
        .len(),
        2
    );
    source.product_filter = None;
    assert!(
        web::feed(
            &source,
            include_str!("../../../tests/fixtures/platform-daily.xml"),
            &Default::default()
        )
        .unwrap()
        .len()
            > 2
    );
    let rows = parsed_fixture(
        "anthropic-api",
        include_str!("../../../tests/fixtures/platform-daily.xml"),
    );
    assert_eq!(rows.len(), 2);
    let day = &rows[0];
    assert!(day.external_id.ends_with("#2026-12-18"));
    assert!(!day.published_time_known && !day.published_at_estimated);
    assert!(
        day.body_plain.contains("picture frame")
            && day.body_plain.contains("brass lock")
            && day.body_plain.contains("Borrowed sculptures")
    );
    assert!(
        crate::parse::tidy::tidy_release(day)
            .sections
            .iter()
            .any(|s| s.kind == diffwire_core::TidySectionKind::NewFeatures)
    );
}

#[test]
fn bold_build_labels_are_siblings() {
    let raw = include_str!("../../../tests/fixtures/builds.html");
    let rows = parsed_fixture("lm-studio", raw);
    assert!(!rows[0].published_time_known);
    let timed = parsed_fixture(
        "lm-studio",
        &raw.replace("Dec 19, 2026", "2026-12-19T00:00:00Z"),
    );
    assert!(timed[0].published_time_known);
    let tidy = crate::parse::tidy::tidy_release(&rows[0]);
    let items: Vec<_> = tidy.sections.iter().flat_map(|s| &s.items).collect();
    assert_eq!(
        items
            .iter()
            .filter(|i| i.tags.iter().any(|tag| tag == "Build 3"))
            .count(),
        1,
        "{items:?}"
    );
    assert_eq!(
        items
            .iter()
            .find(|i| i.markdown.contains("Paper Boat"))
            .unwrap()
            .tags,
        ["Build 2"]
    );
    assert_eq!(items.iter().filter(|i| i.tags == ["Build 2"]).count(), 4);
}

#[test]
fn build_streams_exclude_other_products() {
    let rows = parsed_fixture(
        "grok-build",
        include_str!("../../../tests/fixtures/grok-build.html"),
    );
    assert_eq!(rows.len(), 6);
    assert!(
        rows.iter()
            .any(|r| r.body_markdown.contains("names. *(Enterprise)*"))
    );
    for label in [
        "Desktop 3.35",
        "Terminal 2.0.13",
        "Web 2026-11-30",
        "Origin 2026-11-09",
        "iOS 1.19.0",
        "Android 0.4.0",
    ] {
        assert!(
            rows.iter().any(|r| r.version.as_deref() == Some(label)),
            "{label}"
        );
    }
}

#[test]
fn download_accordion_and_structured_output_widgets_are_excluded() {
    let rows = parsed_fixture(
        "windsurf",
        include_str!("../../../tests/fixtures/download.html"),
    );
    assert!(rows[0].body_plain.contains("notebook"));
    assert!(!rows[0].body_plain.contains("Download"));
    let paragraphs = include_str!("../../../tests/fixtures/download.html").replace("<span><strong>Fixed</strong></span>", r#"<span data-as="p"><strong>New Paper Tray</strong></span><span data-as="p">The Paper Tray now slides</span>"#);
    let rows = parsed_fixture("windsurf", &paragraphs);
    assert!(
        rows[0]
            .body_markdown
            .contains("**New Paper Tray**\n\nThe Paper Tray")
    );
    let rows = parsed_fixture(
        "xai-api",
        include_str!("../../../tests/fixtures/structured.html"),
    );
    assert!(rows[0].body_plain.contains("structured outputs"));
    assert!(!rows[0].body_plain.contains("kite_form"));
    assert!(!rows[0].body_plain.contains("Paper Boats"));
}

#[test]
fn archive_month_applies_to_each_grid_and_ignores_tokenizer_demo() {
    let rows = parsed_fixture(
        "xai-api",
        r#"<main><span><h2>December 2024</h2></span>
        <div class="grid"><div class="text-fg-muted">Dec 31</div><h3 id="one">Replit</h3><p>Integration</p></div>
        <div class="grid"><div class="text-fg-muted">Dec 30</div><h3 id="two">Demo page</h3>
        <p>A short invented paragraph.</p><figure role="img" class="not-prose"><div>Clear Tokenizer 80669 37809</div></figure></div></main>"#,
    );
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].published_at.0.to_string(), "2024-12-31T00:00:00Z");
    assert_eq!(rows[1].published_at.0.to_string(), "2024-12-30T00:00:00Z");
    assert_eq!(rows[1].body_plain.trim(), "A short invented paragraph.");
}

#[test]
fn article_footer_keeps_contributors_and_internal_rules() {
    let body = extract_vscode_article(r#"<div class="release-notes"><div class="body"><p>Follow us on LinkedIn</p><p>Editor</p><hr><ul><li>Contributors</li></ul><hr>
        <p>We really appreciate people trying the invented teapot</p><blockquote>Previous updates</blockquote></div></div>"#).unwrap();
    assert!(body.contains("Contributors"));
    assert!(!body.contains("Previous updates"));
    assert!(!body.contains("LinkedIn"));
}

#[test]
fn versioned_articles_expand_only_stable_same_origin_links() {
    let source = Catalog::bundled()
        .unwrap()
        .sources
        .into_iter()
        .find(|s| s.id == "vscode")
        .unwrap();
    let base = source.fetch_url().unwrap();
    let raw = include_str!("../../../tests/fixtures/editor.xml");
    let links = articles::links(&source, raw, &base).unwrap();
    assert_eq!(links.len(), 1);
    let mut files = Files::default();
    for bad in [
        "",
        "<main>Wrong container</main>",
        r#"<main class="docs-main-content"><p> </p></main>"#,
    ] {
        assert!(extract_vscode_article(bad).is_none());
    }
    let entry = raw
        .rsplit_once("<entry>")
        .unwrap()
        .1
        .split_once("</entry>")
        .unwrap()
        .0;
    let many = (0..35)
        .map(|i| {
            format!(
                "<entry>{}</entry>",
                entry.replace("1_151", &format!("1_{i}"))
            )
        })
        .collect::<String>();
    assert_eq!(
        articles::links(
            &source,
            &raw.replace("</feed>", &format!("{many}</feed>")),
            &base
        )
        .unwrap()
        .len(),
        32
    );
    let url = links[0].0.as_str();
    assert!(url.ends_with("/updates/v1_151"));
    assert!(
        articles::links(
            &source,
            &raw.replace(url, "https://example.org/updates/v1_151"),
            &base
        )
        .unwrap()
        .is_empty()
    );
    files.articles.insert(
        url.to_owned(),
        extract_vscode_article(include_str!("../../../tests/fixtures/editor.html"))
            .unwrap()
            .into(),
    );
    let rows = parse(&source, &base, raw, &files, test_now()).unwrap();
    assert_eq!(rows.len(), 1);
    let body = &rows[0].body_markdown;
    assert!(body.contains("[Video showing the highlights of VS Code 1.151.](https://code.visualstudio.com/assets/updates/1_151/release-highlights.mp4)"));
    assert!(!body.contains("Watch release highlights"));
    assert!(body.contains("## Agent sessions") && body.contains("Kite sheds"));
    assert!(!body.contains("Read the full article") && !body.contains("Downloads for"));
    // Feed URLs that normalise differently still find their downloaded article.
    let mixed = raw.replace(
        "code.visualstudio.com/updates",
        "CODE.VisualStudio.com:443/updates",
    );
    let rows = parse(&source, &base, &mixed, &files, test_now()).unwrap();
    assert!(rows[0].body_markdown.contains("Kite sheds"));
}

#[test]
fn article_expansion_needs_source_config() {
    let mut source = bundled("vscode");
    let base = source.fetch_url().unwrap();
    let raw = include_str!("../../../tests/fixtures/editor.xml");
    assert!(article_expansion(&source).is_some());
    assert_eq!(articles::links(&source, raw, &base).unwrap().len(), 1);
    source.product_filter.as_mut().unwrap().article_expansion = None;
    assert!(article_expansion(&source).is_none());
    assert!(articles::links(&source, raw, &base).unwrap().is_empty());
    // Another publisher can opt in with its own link pattern.
    let mut other = bundled("vscode");
    other
        .product_filter
        .as_mut()
        .unwrap()
        .article_expansion
        .as_mut()
        .unwrap()
        .link_regex = "^/news/".into();
    assert!(articles::links(&other, raw, &base).unwrap().is_empty());
}

#[test]
fn security_bulletin_needs_source_config() {
    let raw = include_str!("../../../tests/fixtures/stable-desktop.xml");
    let mut source = bundled("chrome");
    let base = source.fetch_url().unwrap();
    let run = |source: &Source| parse(source, &base, raw, &Files::default(), test_now()).unwrap();
    assert!(
        !run(&source)[0]
            .body_plain
            .contains("Security Fixes and Rewards")
    );
    source.product_filter.as_mut().unwrap().security_bulletin = None;
    assert!(
        run(&source)[0]
            .body_plain
            .contains("Security Fixes and Rewards")
    );
}

#[test]
fn desktop_security_fixes_keep_links_without_blog_footer() {
    let rows = parsed_fixture(
        "chrome",
        include_str!("../../../tests/fixtures/stable-desktop.xml"),
    );
    let row = &rows[0];
    assert!(row.published_time_known);
    assert!(
        row.body_markdown.contains("159.0.8154.112")
            && row
                .body_markdown
                .contains("https://issues.chromium.org/issues/589815779")
    );
    assert!(
        !row.body_plain.contains("N/A") && !row.body_plain.contains("switching release channels")
    );
    let tidy = crate::parse::tidy::tidy_release(row);
    assert!(
        tidy.sections
            .iter()
            .any(|s| s.kind == diffwire_core::TidySectionKind::Security && s.items.len() == 2),
        "{tidy:?}"
    );
}

#[test]
fn linked_change_verbs_preserve_the_publisher_link() {
    let notes = crate::parse::tidy::tidy_markdown(
        "- [Stabilize never type](https://github.com/rust-lang/rust/pull/155499)\n- [library: fix regression](https://example.org/fix)",
        "Release",
        None,
    );
    assert!(
        notes
            .sections
            .iter()
            .any(|s| s.kind == diffwire_core::TidySectionKind::NewFeatures
                && s.items[0].markdown.contains("155499"))
    );
    assert!(
        notes
            .sections
            .iter()
            .any(|s| s.kind == diffwire_core::TidySectionKind::Fixed),
        "{notes:?}"
    );
}

#[test]
fn product_categories_share_date_only_feed_without_cross_listing() {
    let raw = include_str!("../../../tests/fixtures/product-categories.xml");
    for (id, title) in [
        ("chatgpt", "A pencil case for small notebooks"),
        ("openai-api", "Old stamp machine retired"),
    ] {
        let rows = parsed_fixture(id, raw);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].title, title);
        assert!(!rows[0].published_time_known);
    }
}

#[test]
fn shared_github_tags_split_products_and_capture_versions() {
    let catalog = Catalog::bundled().unwrap();
    let raw = r#"[
        {"id":1,"tag_name":"v4.1.29","html_url":"https://example.org/a"},
        {"id":2,"tag_name":"desktop-v0.0.52","html_url":"https://example.org/b"},
        {"id":3,"tag_name":"cli-v3.0.77","html_url":"https://example.org/c"},
        {"id":4,"tag_name":"sdk/sdk/v0.2.3","html_url":"https://example.org/d"}
    ]"#;
    for (id, version) in [
        ("cline", "4.1.29"),
        ("cline-desktop", "0.0.52"),
        ("cline-cli", "3.0.77"),
    ] {
        let source = catalog.sources.iter().find(|s| s.id == id).unwrap();
        let rows = parse(
            source,
            &source.fetch_url().unwrap(),
            raw,
            &Files::default(),
            test_now(),
        )
        .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].version.as_deref(), Some(version));
    }
}

#[test]
fn github_cutoff_survives_markdown_conversion() {
    let mut raw: serde_json::Value =
        serde_json::from_str(include_str!("../../../tests/fixtures/t3code.json")).unwrap();
    let banner = raw[0]["body"].as_str().unwrap();
    let note = format!(
        "{banner}\n\n## Headline features\n- New editor\n\n## What's Changed\n* feat: split diff\n* chore: lockfile\n* fix: Estimated Electron C"
    );
    let body = note.replace(
        "split diff",
        &format!("split diff{}", " ".repeat(124_999 - note.chars().count())),
    );
    raw[0]["body"] = body.into();
    let rows = parsed_fixture("t3code", &raw.to_string());
    assert!(rows[0].github_body_at_limit);
    assert!(rows[0].body_markdown.len() < 124_900);
    assert_eq!(
        crate::parse::tidy::tidy_release(&rows[0]).partial_changes,
        Some(3)
    );
}

#[test]
fn nested_blogger_security_list_keeps_rewards_and_reports() {
    let rows = parsed_fixture(
        "chrome",
        r#"<feed xmlns="http://www.w3.org/2005/Atom"><title>Releases</title><id>urn:cr</id><updated>2026-12-15T19:38:19Z</updated>
<entry><id>urn:desktop</id><title>Stable Channel Update for Desktop</title><updated>2026-12-15T19:38:19Z</updated><content type="html"><![CDATA[
<span><h1><span>Security Fixes and Rewards</span></h1>
<p><span><span>[$10,000][</span><a href="https://issues.chromium.org/issues/589368929"><span>589368929</span></a><span>] </span><span>Critical</span><span> CVE-2026-153134: Use after free in Tint. </span><span>Reported by Jordan (Jo) Doe from depthfirst on 2026-11-22</span><span><br/></span><span>[$10,000][</span><a href="https://issues.chromium.org/issues/590811404">590811404</a>] Critical CVE-2026-153207: Use after free in Tint.</span></p></span>]]></content></entry></feed>"#,
    );
    let tidy = crate::parse::tidy::tidy_release(&rows[0]);
    let fixes = &tidy
        .sections
        .iter()
        .find(|s| s.kind == diffwire_core::TidySectionKind::Security)
        .unwrap()
        .items;
    assert_eq!(fixes.len(), 2);
    for part in [
        "Critical CVE-2026-153134",
        "Use after free in Tint",
        "Jordan (Jo) Doe",
        "$10,000",
        "[589368929](https://issues.chromium.org/issues/589368929)",
    ] {
        assert!(fixes[0].markdown.contains(part), "{fixes:?}");
    }
}

#[test]
fn release_day_headlines_precede_later_feed_timestamps() {
    let rows = parsed_fixture(
        "devin",
        r#"<rss version="2.0"><channel><title>Recent Updates</title>
      <item><title>December 3, 2026</title><link>https://docs.devin.ai/release-notes/overview#december-3-2026</link>
      <pubDate>Sun, 06 Dec 2026 04:09:36 GMT</pubDate><description>Collapsed sidebar rows</description></item>
      </channel></rss>"#,
    );
    assert_eq!(rows[0].published_at.0.to_string(), "2026-12-03T00:00:00Z");
    assert!(!rows[0].published_time_known);
}

#[test]
fn older_article_intro_list_stays_with_the_welcome() {
    let body = extract_vscode_article(r#"<div class="release-notes"><div class="body"><p>Welcome to the 1.138 release</p><ul><li>Agent sessions</li></ul><h2>Agents</h2></div></div>"#).unwrap();
    assert!(body.contains("<h2>Release highlights</h2><ul>"));
}

#[test]
fn show_older_uses_complete_dated_entries_without_repeating_visible_rows() {
    let rows = parsed_fixture(
        "grok-bot",
        r##"<article id="2026-12-18"><a href="#2026-12-18"><time datetime="2026-12-18">Dec 18</time></a><div><h3>Read aloud</h3><p>New</p><ul><li>Read aloud added.</li></ul></div></article>
    <button data-track="changelog.bot.show-older">Older</button>
    <script>self.__next_f.push([1,"1:{\"entries\":[{\"anchor\":\"2026-12-18\",\"date\":\"2026-12-18\",\"title\":\"Read aloud\",\"items\":[]},{\"anchor\":\"2026-11-30\",\"date\":\"2026-11-30\",\"title\":\"Events\",\"items\":[{\"kind\":\"new\",\"text\":\"Routines can start when an event comes in.\"},{\"kind\":\"fixed\",\"text\":\"Trigger instantly.\",\"minVersions\":{\"desktop\":\"1.4.0\"}}],\"legacyAnchors\":[\"v1.4.0\"]}]}"])</script>"##,
    );
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1].external_id, "2026-11-30");
    assert!(rows[1].body_markdown.contains("Trigger instantly."));
    assert!(rows[1].body_markdown.contains("Desktop 1.4.0+"));
}

#[test]
fn feed_preserves_inline_video_as_a_reader_link() {
    let source = Catalog::bundled().unwrap().sources.remove(0);
    let rss = r#"<rss version="2.0"><channel><title>News</title><item>
        <title>On your watch</title><description><![CDATA[<p>Read your threads.</p>
        <video muted playsinline src="https://example.org/watch.mp4"></video>]]></description>
        </item></channel></rss>"#;
    let entries = web::feed(&source, rss, &Default::default()).unwrap();
    assert!(
        entries[0]
            .body
            .contains(r#"<a href="https://example.org/watch.mp4">Watch video</a>"#)
    );
}

#[test]
fn repeated_summary_limit_marks_cut_text_but_not_complete_sentences() {
    let source = Catalog::bundled().unwrap().sources.remove(0);
    let mut rss = String::from(r#"<rss version="2.0"><channel><title>Research</title>"#);
    for (i, end) in ["higher-qu", "context win", "enter", "complete."]
        .iter()
        .enumerate()
    {
        let summary = format!("{} {end}", "a".repeat(399 - end.len()));
        rss.push_str(&format!("<item><title>Post {i}</title><link>https://example.org/blog?id={i}</link><description>{summary}</description></item>"));
    }
    rss.push_str("</channel></rss>");
    let entries = web::feed(&source, &rss, &Default::default()).unwrap();
    assert!(entries[0].body.contains("higher-qu…"));
    assert!(entries[0].body.contains("Read more"));
    assert!(entries[3].body.ends_with("complete."));
}

fn changelog_entries(raw: &str) -> Vec<(String, String)> {
    let mut source = Catalog::bundled().unwrap().sources.remove(0);
    source.adapter = Adapter::GithubChangelog;
    source.product_filter = None;
    source.repo = None;
    source.url = Some("https://raw.githubusercontent.com/test/demo/main/CHANGELOG.md".into());
    let base = source.fetch_url().unwrap();
    parse(&source, &base, raw, &Files::default(), test_now())
        .unwrap()
        .into_iter()
        .map(|row| (row.title, row.body_plain))
        .collect()
}

fn owned(rows: &[(&str, &str)]) -> Vec<(String, String)> {
    rows.iter()
        .map(|(title, body)| (title.to_string(), body.to_string()))
        .collect()
}

#[test]
fn changelog_releases_may_be_ranked_by_heading_size() {
    let rows = changelog_entries(
        "# Changelog\n\n## [1.2.1](https://github.com/a/b) (2026-12-18)\n\n### Bug Fixes\n\npatch\n\n\
         # [1.2.0](https://github.com/a/b) (2026-12-10)\n\n### Features\n\nminor\n\n\
         ### 1.1.9 (2026-12-01)\n\n### Bug Fixes\n\nsmall\n\n## 1.1.8\n\nold\n",
    );
    assert_eq!(
        rows,
        owned(&[
            ("1.2.1 (2026-12-18)", "Bug Fixes patch"),
            ("1.2.0 (2026-12-10)", "Features minor"),
            ("1.1.9 (2026-12-01)", "Bug Fixes small"),
            ("1.1.8", "old"),
        ])
    );
}

#[test]
fn headings_that_only_mention_a_version_stay_in_their_release() {
    let rows = changelog_entries(
        "# Demo 9.9.9 changelog\n\n## 2.0.0\n\n### Upgrading from 1.9.0\n\nsteps\n\n### Fixes\n\nmore\n",
    );
    assert_eq!(
        rows,
        owned(&[("2.0.0", "Upgrading from 1.9.0 steps Fixes more")])
    );
}

#[test]
fn calendar_versions_are_not_dates() {
    assert!(date("2026.3.1").is_none());
    assert_eq!(
        date("2026.03.01").unwrap().to_string(),
        "2026-03-01T00:00:00Z"
    );
    let source = Catalog::bundled()
        .unwrap()
        .sources
        .into_iter()
        .find(|s| s.id == "t3code")
        .unwrap();
    let json = r#"[{"id": 1, "tag_name": "2026.12.01", "name": "December", "published_at": "2026-12-01T10:00:00Z", "html_url": "https://github.com/a/b/releases/tag/2026.12.01", "body": "Text"}]"#;
    let base = source.fetch_url().unwrap();
    let rows = parse(&source, &base, json, &Files::default(), test_now()).unwrap();
    assert_eq!(rows[0].version.as_deref(), Some("2026.12.01"));
}

fn feed_rows(items: &str) -> Vec<Release> {
    let mut source = Catalog::bundled()
        .unwrap()
        .sources
        .into_iter()
        .find(|s| s.adapter == Adapter::RssAtom)
        .unwrap();
    source.product_filter = None;
    source.url = Some("https://example.org/news/feed.xml".into());
    source.official_web_url = "https://example.org/changelog".into();
    let raw = format!(
        r#"<rss version="2.0"><channel><title>News</title><link>https://example.org/</link><description>d</description>{items}</channel></rss>"#
    );
    let base = source.fetch_url().unwrap();
    parse(&source, &base, &raw, &Files::default(), test_now()).unwrap()
}

#[test]
fn feed_items_sharing_a_link_stay_separate_and_keep_their_ids() {
    let item = |title: &str, day: u8| {
        format!(
            "<item><title>{title}</title><link>https://example.org/changelog</link><description>{title} text</description><pubDate>{day:02} Dec 2026 10:00:00 GMT</pubDate></item>"
        )
    };
    let (new, old) = (item("Two", 18), item("One", 10));
    let ids = |raw: &str| -> Vec<_> {
        feed_rows(raw)
            .into_iter()
            .map(|row| row.external_id)
            .collect()
    };
    let first = ids(&format!("{new}{old}"));
    assert_eq!(first.len(), 2);
    assert_ne!(first[0], first[1]);
    let later = ids(&format!("{}{new}{old}", item("Three", 19)));
    assert_eq!(later[1..], first);
}

#[test]
fn feed_items_without_a_safe_link_open_the_publishers_page() {
    let item = |link: &str| {
        format!(
            "<item><guid isPermaLink=\"false\">a</guid><title>One</title>{link}<description>text</description></item>"
        )
    };
    for (link, expected) in [
        ("", "https://example.org/changelog"),
        (
            "<link>http://example.org/one</link>",
            "https://example.org/changelog",
        ),
        (
            "<link>https://example.org/one</link>",
            "https://example.org/one",
        ),
    ] {
        assert_eq!(feed_rows(&item(link))[0].url, expected, "{link}");
    }
}

#[test]
fn deeply_nested_pages_do_not_overflow_the_stack() {
    let source = Catalog::bundled()
        .unwrap()
        .sources
        .into_iter()
        .find(|s| s.id == "antigravity-ide")
        .unwrap();
    let raw = include_str!("../../../tests/fixtures/antigravity-ide.html");
    let base = source.fetch_url().unwrap();
    let count = |raw: &str| {
        parse(&source, &base, raw, &Files::default(), test_now()).map(|rows| rows.len())
    };
    let normal = count(raw).unwrap();
    for levels in [400, 3_000] {
        let nested = raw.replace(
            "</p></div>",
            &format!(
                "{}deep{}</p></div>",
                "<div>".repeat(levels),
                "</div>".repeat(levels)
            ),
        );
        assert_ne!(nested, raw);
        assert_eq!(count(&nested).unwrap(), normal);
    }
    assert!(count(&format!("{}{raw}", "<div>".repeat(20_000))).is_err());
}

#[test]
fn an_h1_topic_does_not_cut_an_h2_release_short() {
    let rows = changelog_entries(
        "## [3.4.16] - 2026-12-03\n\n### Fixed\n\n- One\n\n# Changed\n\n- Two\n\n## [3.4.15]\n\n- Old\n",
    );
    assert_eq!(
        rows,
        owned(&[
            ("[3.4.16] - 2026-12-03", "Fixed One Changed Two"),
            ("[3.4.15]", "Old"),
        ])
    );
}

#[test]
fn h1_releases_may_carry_a_word_an_emoji_or_a_name() {
    let titles: Vec<_> = changelog_entries(
        "# Release 2.0.0\n\na\n\n# v1.9.0 \u{1f389}\n\nb\n\n# 1.8.0 \"Name\"\n\nc\n",
    )
    .into_iter()
    .map(|(title, _)| title)
    .collect();
    assert_eq!(
        titles,
        ["Release 2.0.0", "v1.9.0 \u{1f389}", "1.8.0 \"Name\""]
    );
}

#[test]
fn dated_h3_headings_are_releases_only_without_h2_releases() {
    let dated = "### 2026.12.10\n\na\n\n### 2026.11.09\n\nb\n";
    assert_eq!(
        changelog_entries(&format!("# Changelog\n\n{dated}")).len(),
        2
    );
    assert_eq!(changelog_entries(&format!("## 1.0.0\n\n{dated}")).len(), 1);
}

fn changelog_rows(raw: &str) -> Vec<Release> {
    let mut source = Catalog::bundled().unwrap().sources.remove(0);
    source.adapter = Adapter::GithubChangelog;
    source.product_filter = None;
    source.repo = None;
    source.url = Some("https://raw.githubusercontent.com/test/demo/main/CHANGELOG.md".into());
    let base = source.fetch_url().unwrap();
    parse(&source, &base, raw, &Files::default(), test_now()).unwrap()
}

#[test]
fn calendar_version_changelogs_are_read_one_way() {
    let raw = "## 2026.12.10\n\na\n\n## 2026.3.1\n\nb\n";
    let versions: Vec<_> = changelog_rows(raw)
        .into_iter()
        .map(|row| row.version.unwrap())
        .collect();
    assert_eq!(versions, ["2026.12.10", "2026.3.1"]);
}

#[test]
fn changelog_versions_keep_a_written_out_date() {
    let raw = "## 1.2.0 - December 18, 2026\n\na\n\n## [1.1.0] (Dec 10, 2026)\n\nb\n\n## 1.0.0 - 2026-12-01\n\nc\n";
    let dates: Vec<_> = changelog_rows(raw)
        .into_iter()
        .map(|row| (row.published_at.to_string(), row.published_at_estimated))
        .collect();
    assert_eq!(
        dates,
        ["2026-12-18", "2026-12-10", "2026-12-01"].map(|day| (format!("{day}T00:00:00Z"), false))
    );
}

/// Refresh one source with each page in turn and list the stored notes as
/// `(text, unread)`, oldest first. The first page is read on arrival.
fn after_refreshes(pages: &[Vec<Release>]) -> Vec<(String, bool)> {
    let mut source = Catalog::bundled().unwrap().sources.remove(0);
    source.id = pages[0][0].source_id.clone();
    source.categories.clear();
    let defaults = Catalog {
        sources: vec![source],
        ..Catalog::bundled().unwrap()
    };
    let mut db = diffwire_storage::Database::in_memory(&defaults, test_now()).unwrap();
    for page in pages {
        db.commit_ingestion(
            &page[0].source_id,
            page,
            &Default::default(),
            test_now(),
            None,
        )
        .unwrap();
    }
    let mut notes: Vec<_> = db
        .feed(&Default::default())
        .unwrap()
        .rows
        .into_iter()
        .map(|row| (row.excerpt, row.read_at.is_none()))
        .collect();
    notes.sort();
    notes
}

fn unread(texts: &[(&str, bool)]) -> Vec<(String, bool)> {
    texts
        .iter()
        .map(|(text, unread)| ((*text).to_owned(), *unread))
        .collect()
}

#[test]
fn entries_sharing_a_title_and_day_keep_their_own_notes() {
    let page = |texts: &[&str]| {
        changelog_rows(
            &texts
                .iter()
                .map(|text| format!("## 2026-12-18\n\n{text}\n\n"))
                .collect::<String>(),
        )
    };
    assert_eq!(
        after_refreshes(&[
            page(&["a first"]),
            page(&["b second", "a first"]),
            page(&["c third", "b second", "a first"]),
            page(&["c third", "b second"]),
            page(&["c third"]),
        ]),
        unread(&[("a first", false), ("b second", true), ("c third", true)])
    );
    assert_eq!(
        after_refreshes(&[
            page(&["b second", "a first"]),
            page(&["c third", "b second", "a first"]),
        ]),
        unread(&[("a first", false), ("b second", false), ("c third", true)])
    );
}

#[test]
fn undated_items_sharing_a_link_and_title_keep_their_own_notes() {
    let page = |texts: &[&str]| {
        feed_rows(
            &texts
                .iter()
                .map(|text| format!("<item><title>Update</title><link>https://example.org/changelog</link><description>{text}</description></item>"))
                .collect::<String>(),
        )
    };
    assert_eq!(
        after_refreshes(&[
            page(&["b two", "a one"]),
            page(&["c three", "b two", "a one"]),
            page(&["c three", "b two"]),
            page(&["d four"]),
        ]),
        unread(&[
            ("a one", false),
            ("b two", false),
            ("c three", true),
            ("d four", true)
        ])
    );
}

#[test]
fn a_lone_item_does_not_take_over_a_link_that_others_shared() {
    let page = |items: &[(&str, &str)]| {
        feed_rows(
            &items
                .iter()
                .map(|(title, link)| format!("<item><title>{title}</title><link>https://example.org/{link}</link><description>{title} text</description><pubDate>18 Dec 2026 10:00:00 GMT</pubDate></item>"))
                .collect::<String>(),
        )
    };
    let (a, b, c) = (("A", "log"), ("B", "log"), ("C", "log"));
    assert_eq!(
        after_refreshes(&[page(&[("Z", "z")]), page(&[a]), page(&[b, a]), page(&[c])]),
        unread(&[
            ("A text", true),
            ("B text", true),
            ("C text", true),
            ("Z text", false)
        ])
    );
    assert_eq!(
        after_refreshes(&[page(&[a]), page(&[b, a]), page(&[c])]),
        unread(&[("A text", false), ("B text", true), ("C text", true)])
    );
}

#[test]
fn a_dated_release_keeps_the_versions_it_lists() {
    let rows =
        changelog_rows("## 2026-12-18\n\n### 1.4.0\n\n- x\n\n## 2026-12-10\n\n### 1.3.0\n\n- y\n");
    let read: Vec<_> = rows
        .iter()
        .map(|row| (row.external_id.as_str(), row.body_plain.as_str()))
        .collect();
    assert_eq!(read, [("2026-12-18", "1.4.0 x"), ("2026-12-10", "1.3.0 y")]);
}

#[test]
fn a_new_heading_does_not_rename_older_releases() {
    let ids = |raw: &str| -> Vec<_> {
        changelog_rows(raw)
            .into_iter()
            .map(|row| row.external_id)
            .collect()
    };
    let old = "## 2026.12.12\n\na\n\n## 2026.12.10\n\nb\n";
    let topic = format!("## 2026.12.18\n\n### Support for Unity 2026.3.1\n\nx\n\n{old}");
    assert_eq!(ids(&topic), ["2026-12-18", "2026-12-12", "2026-12-10"]);
    assert!(!changelog_rows(&topic)[1].published_at_estimated);
    let january = format!("## 2027.1.3\n\nx\n\n{old}");
    assert_eq!(ids(&january), ["2027.1.3", "2026-12-12", "2026-12-10"]);
}

#[test]
fn a_page_date_may_have_single_digits() {
    let source: Source = serde_json::from_value(serde_json::json!({
        "id": "demo", "name": "Demo", "vendor": "Demo", "official": true, "followed": true,
        "categories": [], "adapter": "html_scraper", "url": "https://example.org/news",
        "official_web_url": "https://example.org/news",
        "selectors": {"entry": "article", "title": "h2", "body": "p", "date": "time"},
    }))
    .unwrap();
    let base = source.fetch_url().unwrap();
    let raw = "<article><h2>One</h2><time>2026.3.1</time><p>text</p></article>";
    let rows = parse(&source, &base, raw, &Files::default(), test_now()).unwrap();
    assert_eq!(rows[0].published_at.to_string(), "2026-03-01T00:00:00Z");
}

/// Output size of a hostile response, and how often its links' text survived.
fn converted(source: &Source, raw: &str, files: &Files) -> (usize, usize) {
    let base = Url::parse("https://example.org/feed").unwrap();
    let rows = parse(source, &base, raw, files, test_now()).unwrap();
    let size = |row: &Release| row.url.len() + row.body_markdown.len() + row.body_plain.len();
    let words = rows
        .iter()
        .map(|row| row.body_plain.matches("word").count());
    (rows.iter().map(size).sum(), words.sum())
}

fn unfiltered(adapter: Adapter) -> Source {
    let mut source = Catalog::bundled().unwrap().sources.remove(0);
    source.adapter = adapter;
    source.product_filter = None;
    source.repo = None;
    source.official_web_url = "https://example.org/".into();
    source
}

fn feed_of_links(path: &str, notes: usize, links: usize) -> String {
    let body = ammonia::clean_text(&"<a href=x>word</a> ".repeat(links));
    let items: String = (0..notes)
        .map(|n| {
            format!(
                "<item><title>Note {n}</title><link>https://example.org/{path}/{n}</link>\
                 <description>{body}</description></item>"
            )
        })
        .collect();
    format!("<rss version=\"2.0\"><channel><title>t</title>{items}</channel></rss>")
}

#[test]
fn a_note_cannot_repeat_a_long_address_without_limit() {
    // Each address is short enough to keep, but in one note they would take 5 MB.
    let feed = feed_of_links(&"a".repeat(8_000), 3, 600);
    let source = unfiltered(Adapter::RssAtom);
    let (size, words) = converted(&source, &feed, &Files::default());
    assert!(size < 4 * MAX_NOTE_BYTES, "{size}");
    assert_eq!(words, 1_800);
    // Notes that are each short enough can still be too much together.
    let feed = feed_of_links(&"a".repeat(8_000), 30, 200);
    let base = Url::parse("https://example.org/feed").unwrap();
    let failure = parse(&source, &base, &feed, &Files::default(), test_now()).unwrap_err();
    assert!(failure.message.contains("too long"), "{failure:?}");
}

#[test]
fn a_response_cannot_list_endless_entries() {
    let base = Url::parse("https://example.org/feed").unwrap();
    let source = unfiltered(Adapter::GithubChangelog);
    let parsed = |count: usize| {
        let raw: String = (0..count).map(|n| format!("## 1.0.{n}\n")).collect();
        parse(&source, &base, &raw, &Files::default(), test_now())
    };
    assert_eq!(parsed(MAX_ENTRIES).unwrap().len(), MAX_ENTRIES);
    let failure = parsed(MAX_ENTRIES + 1).unwrap_err();
    assert!(failure.message.contains("entries"), "{failure:?}");
}

#[test]
fn no_adapter_repeats_an_overlong_address() {
    const NOTES: usize = 4;
    const LINKS: usize = 100;
    let path = "a".repeat(100_000);
    let html = "<a href=x>word</a> ".repeat(LINKS);
    let markdown = "[word](x) ".repeat(LINKS);
    let address = |n: usize| format!("https://example.org/{path}/{n}");
    let none = Files::default();

    let feed = feed_of_links(&path, NOTES, LINKS);
    let releases: Vec<_> = (0..NOTES)
        .map(|n| {
            serde_json::json!({
                "id": n, "tag_name": format!("v1.0.{n}"), "published_at": null, "name": null,
                "html_url": address(n), "body": markdown,
            })
        })
        .collect();
    let releases = serde_json::to_string(&releases).unwrap();
    let listing: Vec<_> = (0..NOTES)
        .map(|n| {
            serde_json::json!({
                "name": format!("1.0.{n}.md"), "sha": "s", "download_url": null,
                "html_url": address(n),
            })
        })
        .collect();
    let directory = listing_files(&serde_json::to_string(&listing).unwrap(), &markdown);
    let mut page = unfiltered(Adapter::HtmlScraper);
    page.selectors = Some(diffwire_core::HtmlSelectors {
        entry: "article".into(),
        title: "h2".into(),
        body: "div".into(),
        link: Some("h2 a".into()),
        date: None,
        version: None,
        split_heading: None,
    });
    let article = |n: usize, body: &str| {
        format!("<article><h2><a href=/{path}/{n}>Note {n}</a></h2><div>{body}</div></article>")
    };
    let articles: String = (0..NOTES).map(|n| article(n, &html)).collect();
    let lazy = "<details data-details-lazy=true data-product=p data-version=v data-item-title=t>\
                </details>";
    let lazy_articles: String = (0..NOTES).map(|n| article(n, lazy)).collect();
    let mut details = Files::default();
    let payload = serde_json::json!({ "releases": { "v": { "t": [html] } } });
    details
        .details
        .insert("p".into(), payload.to_string().into());

    for (name, source, raw, files) in [
        ("feed", unfiltered(Adapter::RssAtom), &feed, &none),
        (
            "releases",
            unfiltered(Adapter::GithubReleases),
            &releases,
            &none,
        ),
        (
            "directory",
            unfiltered(Adapter::GithubDirChangelogs),
            &String::new(),
            &directory,
        ),
        ("page", page.clone(), &articles, &none),
        ("lazy details", page, &lazy_articles, &details),
    ] {
        let (size, words) = converted(&source, raw, files);
        assert!(size < 100_000, "{name}: {size}");
        assert_eq!(words, NOTES * LINKS, "{name}");
    }
    // A redirect can make a changelog's own address too long, and every note links to that.
    let changelog = unfiltered(Adapter::GithubChangelog);
    let raw = format!("## 1.0.0\n{markdown}");
    let base = Url::parse(&address(0)).unwrap();
    assert!(parse(&changelog, &base, &raw, &none, test_now()).is_err());
}

#[test]
fn directory_files_are_ordered_by_version() {
    let names = [
        "1.0.0-rc.1.md",
        "1.0.0-rc.10.md",
        "1.0.0-rc.2.md",
        "1.0.0.md",
        "README.md",
        "v0.10.0.md",
        "v0.9.0.md",
    ];
    let listing: Vec<_> = names
        .iter()
        .map(
            |name| serde_json::json!({"name": name, "sha": "a", "html_url": "https://example.org"}),
        )
        .collect();
    let mut files = super::listing(&serde_json::to_string(&listing).unwrap()).unwrap();
    let dropped = keep_newest(&mut files, 5);
    let kept: Vec<_> = files.iter().map(|file| file.name.as_str()).collect();
    assert_eq!(
        kept,
        [
            "1.0.0.md",
            "1.0.0-rc.10.md",
            "1.0.0-rc.2.md",
            "1.0.0-rc.1.md",
            "v0.10.0.md"
        ]
    );
    assert_eq!(dropped, ["v0.9.0.md", "README.md"]);
    assert!(keep_newest(&mut files, 50).is_empty());
}

fn listing_files(listing: &str, body: &str) -> Files {
    let changed = super::listing(listing).unwrap();
    Files {
        changed: changed.into_iter().map(|f| (f, body.into())).collect(),
        ..Default::default()
    }
}

#[test]
fn entries_cannot_repeat_a_long_page_address_without_limit() {
    let mut source = Catalog::bundled().unwrap().sources.remove(0);
    source.adapter = Adapter::RssAtom;
    source.product_filter = None;
    let home = Url::parse("https://example.org/feed").unwrap();
    let feed = |count: usize| {
        let items: String = (0..count)
            .map(|n| format!("<item><title>{n}</title></item>"))
            .collect();
        format!("<rss version=\"2.0\"><channel><title>t</title>{items}</channel></rss>")
    };
    let parsed =
        |source: &Source, count| parse(source, &home, &feed(count), &Files::default(), test_now());
    source.official_web_url = format!("https://example.org/{}", "a".repeat(8_000));
    assert_eq!(parsed(&source, 10).unwrap().len(), 10);
    assert!(parsed(&source, 5_000).is_err());
    // A page address that is too long to repeat gives way to the feed's own.
    source.official_web_url = format!("https://example.org/{}", "a".repeat(9_000));
    let rows = parsed(&source, 5_000).unwrap();
    assert!(rows.iter().all(|row| row.url == home.as_str()));
}

#[test]
fn a_security_list_cannot_repeat_its_items_without_limit() {
    let mut source = unfiltered(Adapter::RssAtom);
    source.product_filter = Some(diffwire_core::ProductFilter {
        security_bulletin: Some(diffwire_core::SecurityBulletin {
            heading: "Security".into(),
            skip_prefixes: Vec::new(),
            stop_prefixes: Vec::new(),
        }),
        ..Default::default()
    });
    // Every list item is a block of its own that repeats those inside it.
    let nested = format!("{}{}", "<ul><li>a".repeat(1_000), "word ".repeat(10_000));
    let body = ammonia::clean_text(&format!("<h2>Security</h2>{nested}"));
    let raw = format!(
        "<rss version=\"2.0\"><channel><title>t</title>\
         <item><title>Security</title><description>{body}</description></item></channel></rss>"
    );
    let entries = web::feed(&source, &raw, &Default::default()).unwrap();
    assert!(entries[0].body.len() < 100_000, "{}", entries[0].body.len());
}

/// A page of one entry that holds `body`.
fn page_of(body: &str, split: bool) -> (Source, String) {
    let mut source = unfiltered(Adapter::HtmlScraper);
    source.selectors = Some(diffwire_core::HtmlSelectors {
        entry: "article".into(),
        title: "h2".into(),
        body: "div".into(),
        link: None,
        date: Some("h2 time".into()),
        version: None,
        split_heading: split.then(|| "h2".into()),
    });
    let raw = if split {
        format!("<article>{body}</article>")
    } else {
        format!("<article><h2>Title</h2><div>{body}</div></article>")
    };
    (source, raw)
}

#[test]
fn an_accordion_is_dropped_only_if_it_holds_a_download() {
    let title = |id: &str| format!(r#"<b data-component-part="accordion-title" id="{id}">T</b>"#);
    let body = format!(
        "<section>{}<details>{}first</details><details><p>{}</p>second<details>inner</details>\
         </details></section><section><details>{}third</details></section><button>go</button>",
        title("download-a"),
        title("download-b"),
        title("download-c"),
        title("notes"),
    );
    let (source, raw) = page_of(&body, false);
    let base = Url::parse("https://example.org/").unwrap();
    let rows = parse(&source, &base, &raw, &Files::default(), test_now()).unwrap();
    assert_eq!(rows[0].body_plain, "T Tthird");
}

#[test]
fn headings_without_a_date_share_the_first_one_of_their_page() {
    let (source, raw) = page_of(
        "<h2>A</h2>a<h2>B <time>2026-12-18</time></h2>b<h2>C</h2>c",
        true,
    );
    let base = Url::parse("https://example.org/").unwrap();
    let rows = parse(&source, &base, &raw, &Files::default(), test_now()).unwrap();
    assert_eq!(rows.len(), 3);
    assert!(rows.iter().all(|row| !row.published_at_estimated));
}

#[test]
fn a_publisher_cannot_make_labels_or_errors_huge() {
    let huge = |start: &str| format!("{start}{}", "x".repeat(1 << 20));
    let catalog = Catalog::bundled().unwrap();
    let mut github = catalog.sources[0].clone();
    github.adapter = Adapter::GithubReleases;
    github.repo = Some("a/b".into());
    (github.url, github.product_filter) = (None, None);
    let mut feed = github.clone();
    feed.adapter = Adapter::RssAtom;
    (feed.repo, feed.url) = (None, Some("https://example.org/feed".into()));

    let release = serde_json::json!([{
        "id": 1, "tag_name": huge("v1.0.0-"), "name": huge("Title "), "body": "Text",
        "html_url": "https://github.com/a/b", "published_at": "2026-12-19T00:00:00Z",
    }]);
    // Two ids that differ only at the end stay apart.
    let items: String = ["1", "2"]
        .iter()
        .map(|end| {
            format!(
                "<item><title>{} {end}</title><description>Text {end}</description>\
                 <link>https://example.org/{}{end}</link></item>",
                huge("Version 1.0.0-"),
                huge("")
            )
        })
        .collect();
    let rss = format!("<rss version=\"2.0\"><channel><title>t</title>{items}</channel></rss>");
    for (source, raw, count) in [(&github, release.to_string(), 1), (&feed, rss, 2)] {
        let base = source.fetch_url().unwrap();
        let rows = parse(source, &base, &raw, &Files::default(), test_now()).unwrap();
        let ids: std::collections::HashSet<_> = rows.iter().map(|row| &row.external_id).collect();
        assert_eq!(ids.len(), count);
        for row in &rows {
            assert!(row.external_id.len() <= MAX_ID_BYTES);
            assert!(row.title.len() <= MAX_TITLE_BYTES && row.title.ends_with('…'));
            let version = row.version.as_ref().unwrap();
            assert!(version.starts_with("1.0.0-") && version.len() <= MAX_VERSION_BYTES);
        }
    }

    // The parser quotes the value that it did not expect.
    let failure = github::releases(&format!("[{:?}]", huge("")))
        .err()
        .unwrap();
    assert!(!failure.message.is_empty());
    assert!(failure.message.len() <= diffwire_core::MAX_MESSAGE_BYTES);
}
