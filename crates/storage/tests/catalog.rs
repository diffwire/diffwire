mod common;
use common::*;
use diffwire_core::*;
use diffwire_storage::{Database, HttpCache};

#[test]
fn the_bundled_catalog_round_trips() {
    let mut seed = Catalog::bundled().unwrap();
    let db = Database::in_memory(&seed, at(0)).unwrap();
    for source in &mut seed.sources {
        source.starter = false;
    }
    seed.sources.sort_by_key(|s| s.name.clone());
    assert_eq!(db.catalog().unwrap(), seed);
    assert_eq!(db.sync_states().unwrap().len(), seed.sources.len());
}

#[test]
fn category_order_cycles_and_delete() {
    let mut db = populated();
    db.save_category(&category("first", Some("root"), -1))
        .unwrap();
    assert!(
        db.save_category(&category("root", Some("leaf"), 0))
            .is_err()
    );
    assert!(
        db.save_category(&category("root", Some("missing"), 0))
            .is_err()
    );
    assert!(db.delete_category("root").unwrap());
    let catalog = db.catalog().unwrap();
    assert_eq!(catalog.categories[0], category("first", None, -1));
    assert_eq!(catalog.sources[0], source("a", &["leaf"]));
    assert_eq!(db.feed(&FeedFilter::default()).unwrap().rows.len(), 4);
}

#[test]
fn source_edit_rollback_and_https() {
    let mut db = populated();
    let mut s = source("a", &["other", "missing"]);
    assert!(db.save_source(&s).is_err());
    assert_eq!(db.catalog().unwrap(), defaults());
    s.categories.pop();
    s.url = Some("http://mirror.example/".into());
    assert!(db.save_source(&s).is_err());
    assert_eq!(db.catalog().unwrap(), defaults());
}

#[test]
fn import_modes_and_retained_history() {
    for format in [CatalogFormat::Toml, CatalogFormat::Json] {
        let mut db = populated();
        let backup = db.export_catalog(format).unwrap();
        let mut copy = Database::in_memory(&Catalog::default(), at(0)).unwrap();
        import(&mut copy, &backup, format, ImportMode::Merge).unwrap();
        assert_eq!(copy.catalog().unwrap(), defaults());
        let subset = Catalog {
            sources: vec![source("a", &["root"])],
            categories: vec![category("root", None, 0)],
        };
        let encoded = subset.encode(format).unwrap();
        import(&mut db, &encoded, format, ImportMode::Merge).unwrap();
        assert_eq!(db.catalog().unwrap().sources.len(), 3);
        assert_eq!(db.catalog().unwrap().sources[0], subset.sources[0]);
        import(&mut db, &encoded, format, ImportMode::Replace).unwrap();
        assert_eq!(db.catalog().unwrap(), subset);
        assert_eq!(db.feed(&FeedFilter::default()).unwrap().rows.len(), 2);
    }
}

#[test]
fn http_addresses_are_refused_on_import() {
    let mut db = populated();
    for website in [false, true] {
        let mut invalid = defaults();
        let source = &mut invalid.sources[0];
        if website {
            source.official_web_url = "http://publisher.example/".into();
        } else {
            source.url = Some("http://mirror.example/feed".into());
        }
        let json = serde_json::to_string(&invalid).unwrap();
        assert!(Database::preview_catalog(&json, CatalogFormat::Json).is_err());
        assert!(db.apply_catalog(&invalid, ImportMode::Replace).is_err());
        assert_eq!(db.catalog().unwrap(), defaults());
    }
}

#[test]
fn settings_and_cursors() {
    let mut db = populated();
    assert_eq!(db.settings().unwrap(), Settings::default());
    assert_eq!(db.last_visit().unwrap(), None);
    let prefs = Settings {
        poll_interval: PollInterval::Off,
        mark_read_mode: MarkReadMode::Manual,
        theme: Theme::System,
        update_checks: UpdateChecks::Manual,
        ..Settings::default()
    };
    db.save_settings(&prefs).unwrap();
    db.set_last_visit(at(123)).unwrap();
    db.set_global_last_checked(at(321)).unwrap();
    assert_eq!(db.settings().unwrap(), prefs);
    assert_eq!(db.last_visit().unwrap(), Some(at(123)));
    assert_eq!(db.global_last_checked().unwrap(), Some(at(321)));
}

#[test]
fn url_cache_and_check_history() {
    use SourceHealthStatus::*;
    let mut db = populated();
    let cache = HttpCache {
        etag: Some("abc".into()),
        last_modified: None,
        last_fetched: Some(at(1)),
    };
    db.save_http_cache("https://MIRROR.example/feed", &cache)
        .unwrap();
    assert_eq!(
        db.http_caches().unwrap().get("https://mirror.example/feed"),
        Some(&cache)
    );
    assert!(
        db.save_http_cache(
            "http://mirror.example/feed",
            &HttpCache {
                etag: None,
                last_modified: None,
                last_fetched: None
            }
        )
        .is_err()
    );
    assert_eq!(db.sync_states().unwrap()[0].last_status, Never);
    db.record_check("a", at(10), Ok, None).unwrap();
    db.record_check("a", at(20), BlockedByHost, Some("denied"))
        .unwrap();
    assert_eq!(
        db.sync_states().unwrap()[0],
        SyncState {
            source_id: "a".into(),
            last_checked_at: Some(diffwire_core::WireTimestamp(at(20))),
            last_success_at: Some(diffwire_core::WireTimestamp(at(10))),
            last_status: BlockedByHost,
            last_error: Some("denied".into())
        }
    );
    assert_eq!(db.feed(&FeedFilter::default()).unwrap().rows.len(), 4);
    db.record_check("a", at(30), Ok, None).unwrap();
    let states = db.sync_states().unwrap();
    assert_eq!(
        states[0].last_success_at,
        Some(diffwire_core::WireTimestamp(at(30)))
    );
    assert_eq!(states[0].last_error, None);
}

#[test]
fn source_url_round_trips_exactly_as_entered() {
    let mut db = populated();
    let mut edited = source("a", &["root"]);
    edited.url = Some("HTTPS://Example.ORG:443".into());
    db.save_source(&edited).unwrap();
    assert_eq!(db.catalog().unwrap().sources[0], edited);
}

#[test]
fn invalid_parsers_are_rejected_on_save_and_import_without_losing_anything() {
    let catalog = Catalog::bundled().unwrap();
    let mut db = Database::in_memory(&catalog, at(0)).unwrap();
    let original = db.catalog().unwrap();
    for field in ["body", "tag_selector", "heading_regex"] {
        let mut invalid = catalog.clone();
        let source = invalid
            .sources
            .iter_mut()
            .find(|source| source.adapter == Adapter::HtmlScraper)
            .unwrap();
        let filter = source.product_filter.get_or_insert_default();
        match field {
            "body" => source.selectors.as_mut().unwrap().body = "article[".into(),
            "tag_selector" => filter.tag_selector = Some(":bad(".into()),
            _ => filter.heading_regex = Some("(".into()),
        }
        assert!(db.save_source(source).is_err());
        // Replace deletes another source before it reaches the invalid one.
        let id = source.id.clone();
        let other = invalid.sources.iter().position(|s| s.id != id).unwrap();
        invalid.sources.remove(other);
        let json = serde_json::to_string(&invalid).unwrap();
        assert!(Database::preview_catalog(&json, CatalogFormat::Json).is_err());
        // The preview is not the only guard.
        for mode in [ImportMode::Merge, ImportMode::Replace] {
            assert!(db.apply_catalog(&invalid, mode).is_err());
            assert_eq!(db.catalog().unwrap(), original);
        }
    }
}

#[test]
fn article_and_bulletin_settings_are_validated_and_bounded() {
    let catalog = Catalog::bundled().unwrap();
    let mut db = Database::in_memory(&catalog, at(0)).unwrap();
    let source = catalog
        .sources
        .iter()
        .find(|s| s.id == "vscode")
        .unwrap()
        .clone();
    assert!(db.save_source(&source).is_ok());
    let mutations: [fn(&mut Source); 5] = [
        |s| expansion(s).link_regex = "(".into(),
        |s| expansion(s).skip_selector = ":bad(".into(),
        |s| expansion(s).stop_prefixes = vec!["x".repeat(300)],
        |s| expansion(s).skip_prefixes = vec!["x".into(); 17],
        |s| s.adapter = Adapter::GithubReleases,
    ];
    for mutate in mutations {
        let mut invalid = source.clone();
        mutate(&mut invalid);
        assert!(db.save_source(&invalid).is_err());
    }
}

fn expansion(source: &mut Source) -> &mut ArticleExpansion {
    source
        .product_filter
        .as_mut()
        .and_then(|f| f.article_expansion.as_mut())
        .unwrap()
}

#[test]
fn order_is_atomic_and_preview_validates_before_replace() {
    let mut db = Database::in_memory(&defaults(), at(0)).unwrap();
    let initial = db.catalog().unwrap();
    let mut ids = initial
        .categories
        .iter()
        .rev()
        .map(|item| item.id.clone())
        .collect::<Vec<_>>();
    ids.push("missing".into());
    assert!(db.reorder_categories(&ids).is_err());
    assert_eq!(db.catalog().unwrap(), initial);
    ids.pop();
    db.reorder_categories(&ids).unwrap();
    let mut current = db.catalog().unwrap();
    assert_eq!(current.categories[0].id, ids[0]);
    let format = CatalogFormat::Json;
    let input = current.encode(format).unwrap();
    assert_eq!(Database::preview_catalog(&input, format).unwrap(), current);
    current.sources[0].product_filter = Some(ProductFilter {
        heading_regex: Some("(".into()),
        ..Default::default()
    });
    let invalid = current.encode(format).unwrap();
    assert!(Database::preview_catalog(&invalid, format).is_err());
    assert!(import(&mut db, &invalid, format, ImportMode::Replace).is_err());
    assert_eq!(db.export_catalog(format).unwrap(), input);
}

/// Doesn't wait for the disk after each statement, which takes GitHub's runners seconds in total.
fn throwaway_database(path: &std::path::Path) -> rusqlite::Connection {
    let conn = rusqlite::Connection::open(path).unwrap();
    conn.pragma_update(None, "synchronous", "OFF").unwrap();
    conn.pragma_update(None, "foreign_keys", true).unwrap();
    conn
}

fn seed_v4_database(path: &std::path::Path) {
    let conn = throwaway_database(path);
    for sql in [
        include_str!("../migrations/001_initial.sql"),
        include_str!("../migrations/002_ingestion.sql"),
        include_str!("../migrations/003_dates.sql"),
        include_str!("../migrations/004_feed_category.sql"),
    ] {
        conn.execute_batch(sql).unwrap();
    }
    conn.pragma_update(None, "user_version", 4).unwrap();
    for (id, label, parent, order) in [
        ("ai", "AI", None, 10),
        ("ai-coding-tools", "AI Coding Tools", Some("ai"), 20),
        ("ai-agents", "AI Agents", Some("ai"), 30),
    ] {
        conn.execute(
            "INSERT INTO categories(id,label,parent_id,sort_order,followed,origin,user_modified)
             VALUES(?,?,?,?,1,'bundled',0)",
            rusqlite::params![id, label, parent, order],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO seeded_defaults(kind,id,seeded_at) VALUES('category',?,'1970-01-01T00:00:00Z')",
            [id],
        )
        .unwrap();
    }
    let old_tags: &[(&str, &[&str])] = &[
        ("claude-code", &["ai-coding-tools", "ai-agents"]),
        ("antigravity-ide", &["ai-coding-tools", "ai-agents"]),
        ("antigravity-cli", &["ai-coding-tools", "ai-agents"]),
        ("t3code", &["ai-coding-tools"]),
        ("orca", &["ai-coding-tools", "ai-agents"]),
        ("grok-build", &["ai-coding-tools", "ai-agents"]),
        ("grok-bot", &["ai-agents", "ai"]),
        ("chatgpt", &["ai"]),
        ("codex", &["ai-coding-tools", "ai-agents"]),
    ];
    let bundled = Catalog::bundled().unwrap();
    for (id, tags) in old_tags {
        let src = bundled.sources.iter().find(|s| s.id == *id).unwrap();
        // Databases from before paging stored the bare endpoint.
        let mut url = src.fetch_url().unwrap();
        url.set_query(None);
        let config = serde_json::json!({
            "selectors": src.selectors,
            "repo": src.repo,
            "product_filter": src.product_filter,
        });
        conn.execute(
            "INSERT INTO sources(id,name,vendor,official,official_web_url,fetch_url,adapter,
             adapter_config_json,followed,refresh_minutes,origin,user_modified)
             VALUES(?,?,?,1,?,?,?,?,1,NULL,'bundled',0)",
            rusqlite::params![
                src.id,
                src.name,
                src.vendor,
                src.official_web_url,
                src.url.as_deref().unwrap_or(url.as_str()),
                src.adapter.as_str(),
                config.to_string(),
            ],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO seeded_defaults(kind,id,seeded_at) VALUES('source',?,'1970-01-01T00:00:00Z')",
            [id],
        )
        .unwrap();
        for (idx, tag) in tags.iter().enumerate() {
            conn.execute(
                "INSERT INTO source_categories(source_id,category_id,sort_order) VALUES(?,?,?)",
                rusqlite::params![id, tag, idx as i64],
            )
            .unwrap();
        }
    }
}

#[test]
fn migration_005_upgrades_unmodified_database_to_tidy_categories() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("notes.db");
    seed_v4_database(&path);

    let mut db = Database::open(&path, at(10)).unwrap();
    let original_ids: std::collections::HashSet<&str> = [
        "claude-code",
        "antigravity-ide",
        "antigravity-cli",
        "t3code",
        "orca",
        "grok-build",
        "grok-bot",
        "chatgpt",
        "codex",
    ]
    .into_iter()
    .collect();
    let bundled = Catalog::bundled().unwrap();
    let mut expected = Catalog {
        categories: bundled
            .categories
            .into_iter()
            .filter(|c| matches!(c.id.as_str(), "ai" | "ai-coding-tools" | "ai-assistants"))
            .collect(),
        sources: bundled
            .sources
            .into_iter()
            .filter(|s| original_ids.contains(s.id.as_str()))
            .map(|mut s| {
                s.starter = false;
                s
            })
            .collect(),
    };
    expected.sources.sort_by_key(|s| s.name.clone());
    assert_eq!(db.catalog().unwrap(), expected);
    assert!(db.onboarding_complete().unwrap());

    // Deleting ai-assistants afterwards is respected across restarts.
    assert!(db.delete_category("ai-assistants").unwrap());
    drop(db);
    let reopened = Database::open(&path, at(20)).unwrap();
    assert!(
        !reopened
            .catalog()
            .unwrap()
            .categories
            .iter()
            .any(|c| c.id == "ai-assistants")
    );
}

#[test]
fn migration_005_preserves_user_modified_categories_and_sources() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("notes.db");
    seed_v4_database(&path);

    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.pragma_update(None, "foreign_keys", true).unwrap();
        conn.execute(
            "UPDATE categories SET label='My Coding', user_modified=1 WHERE id='ai-coding-tools'",
            [],
        )
        .unwrap();
        conn.execute(
            "UPDATE categories SET label='My Agents', user_modified=1 WHERE id='ai-agents'",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO categories(id,label,parent_id,sort_order,followed,origin,user_modified)
             VALUES('custom-cat','Custom Cat',NULL,40,1,'user',1)",
            [],
        )
        .unwrap();
        conn.execute(
            "UPDATE sources SET user_modified=1 WHERE id IN ('claude-code','chatgpt')",
            [],
        )
        .unwrap();
        conn.execute(
            "DELETE FROM source_categories WHERE source_id='claude-code' AND category_id='ai-coding-tools'",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO sources(id,name,vendor,official,official_web_url,fetch_url,adapter,
             adapter_config_json,followed,refresh_minutes,origin,user_modified)
             VALUES('user-src','User Src','User',0,'https://example.org','https://example.org/feed',
             'rss_atom','{}',1,NULL,'user',1)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO source_categories(source_id,category_id,sort_order)
             VALUES('user-src','ai-agents',0),('user-src','custom-cat',1)",
            [],
        )
        .unwrap();
    }

    let db = Database::open(&path, at(10)).unwrap();
    let catalog = db.catalog().unwrap();
    let cat = |id: &str| catalog.categories.iter().find(|c| c.id == id);
    let src = |id: &str| catalog.sources.iter().find(|s| s.id == id).unwrap();

    // User-modified and user-created categories are untouched.
    assert_eq!(cat("ai-coding-tools").unwrap().label, "My Coding");
    assert_eq!(cat("ai-agents").unwrap().label, "My Agents");
    assert_eq!(cat("custom-cat").unwrap().label, "Custom Cat");
    // New bundled default ai-assistants was added under ai.
    assert_eq!(cat("ai-assistants").unwrap().label, "Assistants");
    assert_eq!(cat("ai-assistants").unwrap().parent.as_deref(), Some("ai"));

    // User-modified and user-created sources keep their tags.
    assert_eq!(src("claude-code").categories, vec!["ai-agents"]);
    assert_eq!(src("chatgpt").categories, vec!["ai"]);
    assert_eq!(src("user-src").categories, vec!["ai-agents", "custom-cat"]);

    // Unmodified bundled sources were cleanly retagged.
    assert_eq!(src("codex").categories, vec!["ai-coding-tools"]);
    assert_eq!(src("grok-bot").categories, vec!["ai-assistants"]);
}

#[test]
fn reorder_categories_does_not_mark_bundled_categories_user_modified() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("notes.db");
    let mut db = Database::open(&path, at(0)).unwrap();
    db.add_library_sources(&["claude-code".into(), "chatgpt".into()], &[], true)
        .unwrap();
    let ids = vec![
        "ai".to_string(),
        "ai-assistants".to_string(),
        "ai-coding-tools".to_string(),
    ];
    db.reorder_categories(&ids).unwrap();
    drop(db);

    let conn = rusqlite::Connection::open(&path).unwrap();
    let rows: Vec<(String, i32, bool)> = conn
        .prepare("SELECT id, sort_order, user_modified FROM categories ORDER BY sort_order, id")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(
        rows,
        vec![
            ("ai".into(), 0, false),
            ("ai-assistants".into(), 1, false),
            ("ai-coding-tools".into(), 2, false),
        ]
    );
}

#[test]
fn migration_005_upgrades_reordered_bundled_categories_with_default_labels() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("notes.db");
    seed_v4_database(&path);

    // Simulate a real v4 DB where reordering set user_modified=1 and sort_order=0,1,2
    // while keeping the original bundled labels intact.
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        for (order, id) in ["ai", "ai-coding-tools", "ai-agents"].iter().enumerate() {
            conn.execute(
                "UPDATE categories SET sort_order=?, user_modified=1 WHERE id=?",
                rusqlite::params![order as i32, id],
            )
            .unwrap();
        }
    }

    let db = Database::open(&path, at(10)).unwrap();
    let catalog = db.catalog().unwrap();
    assert_eq!(
        catalog
            .categories
            .iter()
            .map(|c| (c.id.as_str(), c.label.as_str(), c.parent.as_deref()))
            .collect::<Vec<_>>(),
        vec![
            ("ai", "AI", None),
            ("ai-coding-tools", "Coding tools", Some("ai")),
            ("ai-assistants", "Assistants", Some("ai")),
        ]
    );
    assert!(
        catalog
            .sources
            .iter()
            .all(|s| s.categories.len() == 1 && s.categories[0] != "ai-agents")
    );
}

#[test]
fn migration_005_keeps_ai_agents_when_user_modified_source_still_references_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("notes.db");
    seed_v4_database(&path);

    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        // claude-code is user-modified and still tagged with ai-agents, while ai-agents itself
        // keeps its default label ("AI Agents") and user_modified=0.
        conn.execute(
            "UPDATE sources SET user_modified=1 WHERE id='claude-code'",
            [],
        )
        .unwrap();
    }

    let db = Database::open(&path, at(10)).unwrap();
    let catalog = db.catalog().unwrap();
    assert!(
        catalog
            .categories
            .iter()
            .any(|c| c.id == "ai-agents" && c.label == "AI Agents")
    );
    assert_eq!(
        catalog
            .categories
            .iter()
            .find(|c| c.id == "ai-coding-tools")
            .unwrap()
            .label,
        "Coding tools"
    );
    let claude = catalog
        .sources
        .iter()
        .find(|s| s.id == "claude-code")
        .unwrap();
    assert_eq!(claude.categories, vec!["ai-coding-tools", "ai-agents"]);
}

#[test]
fn official_flag_is_enforced_by_storage_on_save_and_import() {
    let bundled = Catalog::bundled().unwrap();
    let mut db = Database::in_memory(&bundled, at(0)).unwrap();
    let find = |db: &Database, id: &str| {
        db.catalog()
            .unwrap()
            .sources
            .into_iter()
            .find(|s| s.id == id)
            .unwrap()
    };

    // Editing a bundled source's non-endpoint fields keeps it Official (even if caller passes official=false).
    let mut claude = find(&db, "claude-code");
    claude.name = "Claude CLI".into();
    claude.categories = vec!["ai".into()];
    claude.followed = false;
    claude.official = false;
    db.save_source(&claude).unwrap();
    assert!(find(&db, "claude-code").official);

    // Changing any endpoint field (repo, url, adapter, selectors, product_filter) makes it Custom.
    let mut claude_custom = find(&db, "claude-code");
    claude_custom.repo = Some("other/claude-code".into());
    claude_custom.official = true;
    db.save_source(&claude_custom).unwrap();
    assert!(!find(&db, "claude-code").official);

    let mut chatgpt_custom = find(&db, "chatgpt");
    chatgpt_custom
        .product_filter
        .as_mut()
        .unwrap()
        .include_keywords
        .push("Extra".into());
    chatgpt_custom.official = true;
    db.save_source(&chatgpt_custom).unwrap();
    assert!(!find(&db, "chatgpt").official);

    let mut ide_custom = find(&db, "antigravity-ide");
    ide_custom.selectors.as_mut().unwrap().title = "h2".into();
    ide_custom.official = true;
    db.save_source(&ide_custom).unwrap();
    assert!(!find(&db, "antigravity-ide").official);

    // User-added sources are always Custom even when official=true is supplied.
    let mut added = source("my-tool", &["ai"]);
    added.official = true;
    db.save_source(&added).unwrap();
    assert!(!find(&db, "my-tool").official);

    // Deleting a bundled source and manually creating a new source with its id is Custom.
    db.delete_source("orca").unwrap();
    let mut recreated_orca = bundled
        .sources
        .iter()
        .find(|s| s.id == "orca")
        .unwrap()
        .clone();
    recreated_orca.official = true;
    db.save_source(&recreated_orca).unwrap();
    assert!(!find(&db, "orca").official);

    // Import ignores official=true on custom sources and modified bundled endpoints,
    // while keeping Official for bundled defaults with unchanged endpoints.
    let mut imported_official = bundled
        .sources
        .iter()
        .find(|s| s.id == "t3code")
        .unwrap()
        .clone();
    imported_official.name = "T3 Renamed".into();
    imported_official.official = false;

    let mut imported_changed = bundled
        .sources
        .iter()
        .find(|s| s.id == "codex")
        .unwrap()
        .clone();
    imported_changed.url = Some("https://mirror.example/codex".into());
    imported_changed.official = true;

    let mut imported_custom = source("imported-custom", &["ai"]);
    imported_custom.official = true;

    let incoming = Catalog {
        categories: bundled.categories.clone(),
        sources: vec![imported_official, imported_changed, imported_custom],
    };
    let encoded = incoming.encode(CatalogFormat::Json).unwrap();

    let preview = Database::preview_catalog(&encoded, CatalogFormat::Json).unwrap();
    assert!(
        preview
            .sources
            .iter()
            .find(|s| s.id == "t3code")
            .unwrap()
            .official
    );
    assert!(
        !preview
            .sources
            .iter()
            .find(|s| s.id == "codex")
            .unwrap()
            .official
    );
    assert!(
        !preview
            .sources
            .iter()
            .find(|s| s.id == "imported-custom")
            .unwrap()
            .official
    );

    import(&mut db, &encoded, CatalogFormat::Json, ImportMode::Merge).unwrap();
    assert!(find(&db, "t3code").official);
    assert!(!find(&db, "codex").official);
    assert!(!find(&db, "imported-custom").official);
}

fn seed_v5_database(path: &std::path::Path) {
    let conn = throwaway_database(path);
    for sql in [
        include_str!("../migrations/001_initial.sql"),
        include_str!("../migrations/002_ingestion.sql"),
        include_str!("../migrations/003_dates.sql"),
        include_str!("../migrations/004_feed_category.sql"),
        include_str!("../migrations/005_tidy_categories.sql"),
    ] {
        conn.execute_batch(sql).unwrap();
    }
    conn.pragma_update(None, "user_version", 5).unwrap();
    let bundled = Catalog::bundled().unwrap();
    for cat in &bundled.categories {
        conn.execute(
            "INSERT INTO categories(id,label,parent_id,sort_order,followed,origin,user_modified)
             VALUES(?,?,?,?,?,'bundled',0)",
            rusqlite::params![cat.id, cat.label, cat.parent, cat.sort_order, cat.followed],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO seeded_defaults(kind,id,seeded_at) VALUES('category',?,'1970-01-01T00:00:00Z')",
            [&cat.id],
        )
        .unwrap();
    }
    for src in &bundled.sources {
        // Databases from before paging stored the bare endpoint.
        let mut url = src.fetch_url().unwrap();
        url.set_query(None);
        // Simulate the older config where orca and t3code had no product_filter yet.
        let filter = if matches!(src.id.as_str(), "orca" | "t3code") {
            None
        } else {
            src.product_filter.as_ref()
        };
        let config = serde_json::json!({
            "selectors": src.selectors,
            "repo": src.repo,
            "product_filter": filter,
        });
        conn.execute(
            "INSERT INTO sources(id,name,vendor,official,official_web_url,fetch_url,adapter,
             adapter_config_json,followed,refresh_minutes,origin,user_modified)
             VALUES(?,?,?,1,?,?,?,?,1,NULL,'bundled',0)",
            rusqlite::params![
                src.id,
                src.name,
                src.vendor,
                src.official_web_url,
                src.url.as_deref().unwrap_or(url.as_str()),
                src.adapter.as_str(),
                config.to_string(),
            ],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO seeded_defaults(kind,id,seeded_at) VALUES('source',?,'1970-01-01T00:00:00Z')",
            [&src.id],
        )
        .unwrap();
        for (idx, tag) in src.categories.iter().enumerate() {
            conn.execute(
                "INSERT INTO source_categories(source_id,category_id,sort_order) VALUES(?,?,?)",
                rusqlite::params![src.id, tag, idx as i64],
            )
            .unwrap();
        }
    }
}

struct RawRelease<'a> {
    id: &'a str,
    source_id: &'a str,
    external_id: &'a str,
    version: Option<&'a str>,
    title: &'a str,
    published_at: &'a str,
    read_at: Option<&'a str>,
}

fn insert_raw_release(conn: &rusqlite::Connection, row: RawRelease<'_>) {
    conn.execute(
        "INSERT INTO releases(id,source_id,external_id,version,title,published_at,fetched_at,first_seen_at,
         url,body_markdown,body_plain,content_hash,read_at)
         VALUES(?1,?2,?3,?4,?5,?6,?6,?6,'https://example.org/rel',?5,?5,'hash',?7)",
        rusqlite::params![
            row.id,
            row.source_id,
            row.external_id,
            row.version,
            row.title,
            row.published_at,
            row.read_at
        ],
    )
    .unwrap();
}

#[test]
fn migration_006_deduplicates_grok_bot_with_read_state_and_version_carry_over() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("notes.db");
    seed_v5_database(&path);

    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.pragma_update(None, "foreign_keys", true).unwrap();
        // Legacy read, date unread -> kept date row becomes read and gets version.
        insert_raw_release(
            &conn,
            RawRelease {
                id: "gb-legacy-18",
                source_id: "grok-bot",
                external_id: "/product/bot/changelog#v1.13.1",
                version: Some("1.13.1"),
                title: "Read aloud",
                published_at: "2026-12-18T00:00:00.000000000Z",
                read_at: Some("2026-12-18T05:00:00.000000000Z"),
            },
        );
        insert_raw_release(
            &conn,
            RawRelease {
                id: "gb-date-18",
                source_id: "grok-bot",
                external_id: "/product/bot/changelog#2026-12-18",
                version: None,
                title: "Read aloud",
                published_at: "2026-12-18T00:00:00.000000000Z",
                read_at: None,
            },
        );
        // Legacy unread with v-prefix, date read -> kept date row stays read and gets stripped version.
        insert_raw_release(
            &conn,
            RawRelease {
                id: "gb-legacy-16",
                source_id: "grok-bot",
                external_id: "/product/bot/changelog#v1.12.1",
                version: Some("v1.12.1"),
                title: "PR cards",
                published_at: "2026-12-16T00:00:00.000000000Z",
                read_at: None,
            },
        );
        insert_raw_release(
            &conn,
            RawRelease {
                id: "gb-date-16",
                source_id: "grok-bot",
                external_id: "/product/bot/changelog#2026-12-16",
                version: None,
                title: "PR cards",
                published_at: "2026-12-16T00:00:00.000000000Z",
                read_at: Some("2026-12-17T01:00:00.000000000Z"),
            },
        );
        // Both unread -> kept date row stays unread and gets version.
        insert_raw_release(
            &conn,
            RawRelease {
                id: "gb-legacy-14",
                source_id: "grok-bot",
                external_id: "/product/bot/changelog#v1.11.0",
                version: Some("1.11.0"),
                title: "Apps",
                published_at: "2026-12-14T00:00:00.000000000Z",
                read_at: None,
            },
        );
        insert_raw_release(
            &conn,
            RawRelease {
                id: "gb-date-14",
                source_id: "grok-bot",
                external_id: "/product/bot/changelog#2026-12-14",
                version: None,
                title: "Apps",
                published_at: "2026-12-14T00:00:00.000000000Z",
                read_at: None,
            },
        );
        // Older legacy row without a date-anchored copy is preserved.
        insert_raw_release(
            &conn,
            RawRelease {
                id: "gb-legacy-10",
                source_id: "grok-bot",
                external_id: "/product/bot/changelog#v1.10.0",
                version: Some("v1.10.0"),
                title: "Older release",
                published_at: "2026-12-10T00:00:00.000000000Z",
                read_at: None,
            },
        );
    }

    let db = Database::open(&path, at(10)).unwrap();
    let rows = db
        .feed(&FeedFilter {
            source_id: Some("grok-bot".into()),
            ..Default::default()
        })
        .unwrap()
        .rows;
    assert_eq!(rows.len(), 4);
    let by_ext = |ext: &str| rows.iter().find(|r| r.external_id == ext).unwrap();
    let r18 = by_ext("2026-12-18");
    assert!(r18.read_at.is_some());
    assert_eq!(r18.version.as_deref(), Some("1.13.1"));

    let r16 = by_ext("2026-12-16");
    assert!(r16.read_at.is_some());
    assert_eq!(r16.version.as_deref(), Some("1.12.1"));

    let r14 = by_ext("2026-12-14");
    assert!(r14.read_at.is_none());
    assert_eq!(r14.version.as_deref(), Some("1.11.0"));

    let r10 = by_ext("2026-12-10");
    assert_eq!(r10.version.as_deref(), Some("1.10.0"));

    // FTS index stays consistent after duplicate deletions.
    let fts = db
        .feed(&FeedFilter {
            source_id: Some("grok-bot".into()),
            search: Some("Read aloud".into()),
            ..Default::default()
        })
        .unwrap()
        .rows;
    assert_eq!(fts.len(), 1);
    assert_eq!(fts[0].external_id, "2026-12-18");
}

#[test]
fn migration_006_strips_v_prefix_and_cleans_unmodified_orca_t3code_leaving_user_sources_alone() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("notes.db");
    seed_v5_database(&path);

    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.pragma_update(None, "foreign_keys", true).unwrap();
        // Version normalization cases on claude-code.
        for (idx, ver) in [
            Some("v2.1.352"),
            Some("V1.2.3"),
            Some("v0.1.17-nightly.20261217.6386"),
            Some("1.6.0"),
            Some("vnext"),
            Some("v"),
            None,
        ]
        .into_iter()
        .enumerate()
        {
            let id = format!("cc-{idx}");
            let title = format!("Release {idx}");
            let published_at = format!("2026-12-0{}T00:00:00.000000000Z", idx + 1);
            insert_raw_release(
                &conn,
                RawRelease {
                    id: &id,
                    source_id: "claude-code",
                    external_id: &id,
                    version: ver,
                    title: &title,
                    published_at: &published_at,
                    read_at: None,
                },
            );
        }
        // Unmodified bundled orca and t3code rows (desktop + Android).
        insert_raw_release(
            &conn,
            RawRelease {
                id: "orca-desktop",
                source_id: "orca",
                external_id: "1",
                version: Some("v1.4.313"),
                title: "1.4.313",
                published_at: "2026-12-17T00:00:00.000000000Z",
                read_at: None,
            },
        );
        insert_raw_release(
            &conn,
            RawRelease {
                id: "orca-android",
                source_id: "orca",
                external_id: "2",
                version: Some("android-v0.0.74"),
                title: "Orca Mobile Android android-v0.0.74",
                published_at: "2026-12-16T00:00:00.000000000Z",
                read_at: None,
            },
        );
        insert_raw_release(
            &conn,
            RawRelease {
                id: "t3-desktop",
                source_id: "t3code",
                external_id: "1",
                version: Some("v0.1.16"),
                title: "T3 Code v0.1.16",
                published_at: "2026-12-15T00:00:00.000000000Z",
                read_at: None,
            },
        );
        insert_raw_release(
            &conn,
            RawRelease {
                id: "t3-android",
                source_id: "t3code",
                external_id: "2",
                version: Some("android-beta-863"),
                title: "Android beta 2.6.1 (863)",
                published_at: "2026-12-14T00:00:00.000000000Z",
                read_at: None,
            },
        );
        // User-created source tracking Android releases must be left alone.
        conn.execute(
            "INSERT INTO sources(id,name,vendor,official,official_web_url,fetch_url,adapter,
             adapter_config_json,followed,refresh_minutes,origin,user_modified)
             VALUES('user-orca-android','Orca Android','User',0,'https://orca.dev/changelog',
             'https://api.github.com/repos/stablyai/orca/releases','github_releases',
             '{\"selectors\":null,\"repo\":\"stablyai/orca\",\"product_filter\":null}',1,NULL,'user',1)",
            [],
        )
        .unwrap();
        insert_raw_release(
            &conn,
            RawRelease {
                id: "user-android",
                source_id: "user-orca-android",
                external_id: "2",
                version: Some("android-v0.0.74"),
                title: "Orca Mobile Android android-v0.0.74",
                published_at: "2026-12-16T00:00:00.000000000Z",
                read_at: None,
            },
        );
    }

    let mut db = Database::open(&path, at(10)).unwrap();
    let mut settings = db.settings().unwrap();
    settings.show_prereleases = ShowPrereleases::On;
    db.save_settings(&settings).unwrap();
    let versions = |source_id: &str| {
        let mut rows = db
            .feed(&FeedFilter {
                source_id: Some(source_id.into()),
                ..Default::default()
            })
            .unwrap()
            .rows;
        rows.sort_by(|a, b| a.external_id.cmp(&b.external_id));
        rows.into_iter().map(|r| r.version).collect::<Vec<_>>()
    };

    assert_eq!(
        versions("claude-code"),
        vec![
            Some("2.1.352".into()),
            Some("1.2.3".into()),
            Some("0.1.17-nightly.20261217.6386".into()),
            Some("1.6.0".into()),
            Some("vnext".into()),
            Some("v".into()),
            None,
        ]
    );
    assert_eq!(versions("orca"), vec![Some("1.4.313".into())]);
    assert_eq!(versions("t3code"), vec![Some("0.1.16".into())]);
    assert_eq!(
        versions("user-orca-android"),
        vec![Some("android-v0.0.74".into())]
    );

    // Unmodified bundled orca and t3code received the exclude filter and remain Official on rename.
    let catalog = db.catalog().unwrap();
    for id in ["orca", "t3code"] {
        let mut src = catalog.sources.iter().find(|s| s.id == id).unwrap().clone();
        assert_eq!(
            src.product_filter,
            Catalog::bundled()
                .unwrap()
                .sources
                .into_iter()
                .find(|s| s.id == id)
                .unwrap()
                .product_filter
        );
        src.name = format!("{id} renamed");
        db.save_source(&src).unwrap();
        let saved = db
            .catalog()
            .unwrap()
            .sources
            .into_iter()
            .find(|s| s.id == id)
            .unwrap();
        assert!(saved.official);
    }
    let user_src = catalog
        .sources
        .iter()
        .find(|s| s.id == "user-orca-android")
        .unwrap();
    assert_eq!(user_src.product_filter, None);
}

#[test]
fn migration_006_leaves_user_modified_bundled_orca_alone() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("notes.db");
    seed_v5_database(&path);

    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.pragma_update(None, "foreign_keys", true).unwrap();
        conn.execute("UPDATE sources SET user_modified = 1 WHERE id = 'orca'", [])
            .unwrap();
        insert_raw_release(
            &conn,
            RawRelease {
                id: "orca-android",
                source_id: "orca",
                external_id: "2",
                version: Some("android-v0.0.74"),
                title: "Orca Mobile Android android-v0.0.74",
                published_at: "2026-12-16T00:00:00.000000000Z",
                read_at: None,
            },
        );
    }

    let db = Database::open(&path, at(10)).unwrap();
    let rows = db
        .feed(&FeedFilter {
            source_id: Some("orca".into()),
            ..Default::default()
        })
        .unwrap()
        .rows;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].version.as_deref(), Some("android-v0.0.74"));
    let orca = db
        .catalog()
        .unwrap()
        .sources
        .into_iter()
        .find(|s| s.id == "orca")
        .unwrap();
    assert_eq!(orca.product_filter, None);
}

#[test]
fn migration_009_upgrades_unmodified_grok_bot_and_leaves_user_modified_alone() {
    let dir = tempfile::tempdir().unwrap();
    let unmodified_path = dir.path().join("unmodified.db");
    let modified_path = dir.path().join("modified.db");
    let old_config = serde_json::json!({
        "selectors": {
            "entry": "li > a[href*=\"/changelog#\"]",
            "title": "time + span > span:nth-child(2)",
            "body": "time + span > span:nth-child(3)",
            "version": "time + span > span:first-child",
            "date": "time",
            "link": null
        },
        "repo": null,
        "product_filter": {
            "include_keywords": ["Grok Bot"],
            "exclude_keywords": ["Grok Build"],
            "tag_selector": "time + span > span:first-child",
            "feed_category": null,
            "heading_regex": null
        }
    })
    .to_string();

    for (path, user_modified) in [(&unmodified_path, 0_i64), (&modified_path, 1_i64)] {
        seed_v5_database(path);
        let conn = rusqlite::Connection::open(path).unwrap();
        conn.pragma_update(None, "foreign_keys", true).unwrap();
        conn.execute(
            "UPDATE sources
             SET fetch_url = 'https://grok.com/product/changelog',
                 official_web_url = 'https://grok.com/product/changelog',
                 adapter_config_json = ?1,
                 user_modified = ?2
             WHERE id = 'grok-bot'",
            rusqlite::params![&old_config, user_modified],
        )
        .unwrap();
        insert_raw_release(
            &conn,
            RawRelease {
                id: "gb-16",
                source_id: "grok-bot",
                external_id: "/product/bot/changelog#2026-12-16",
                version: Some("1.12.1"),
                title: "PR cards, 3D cross-sections, and exit shortcuts",
                published_at: "2026-12-16T00:00:00.000000000Z",
                read_at: Some("2026-12-16T12:00:00.000000000Z"),
            },
        );
    }

    let bundled_grok = Catalog::bundled()
        .unwrap()
        .sources
        .into_iter()
        .find(|s| s.id == "grok-bot")
        .unwrap();

    // Unmodified bundled grok-bot is upgraded to the dedicated page and updates rows in place.
    let mut db = Database::open(&unmodified_path, at(10)).unwrap();
    let grok = db
        .catalog()
        .unwrap()
        .sources
        .into_iter()
        .find(|s| s.id == "grok-bot")
        .unwrap();
    assert!(grok.same_endpoint(&bundled_grok));
    assert_eq!(
        grok.url.as_deref(),
        Some("https://grok.com/product/bot/changelog")
    );
    assert_eq!(
        grok.official_web_url,
        "https://grok.com/product/bot/changelog"
    );
    assert_eq!(grok.product_filter, None);

    // Upserting the full changelog entry for 2026-12-16 updates the existing row in place
    // with the new body while preserving its id and read_at.
    let full = diffwire_core::Release {
        source_id: "grok-bot".into(),
        external_id: "2026-12-16".into(),
        version: Some("1.12.1".into()),
        channel: diffwire_core::ReleaseChannel::Stable,
        title: "PR cards, 3D cross-sections, and exit shortcuts".into(),
        published_at: diffwire_core::WireTimestamp("2026-12-16T00:00:00Z".parse().unwrap()),
        published_at_estimated: false,
        published_time_known: true,
        fetched_at: diffwire_core::WireTimestamp(at(20)),
        url: "https://grok.com/product/bot/changelog#2026-12-16".into(),
        body_markdown: "New\n\n- Full release notes list.".into(),
        body_plain: "New Full release notes list.".into(),
        github_body_at_limit: false,
        content_hash: "new-full-hash".into(),
    };
    db.upsert_releases(&[full], at(20)).unwrap();
    let rows = db
        .feed(&FeedFilter {
            source_id: Some("grok-bot".into()),
            ..Default::default()
        })
        .unwrap()
        .rows;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, "gb-16");
    assert_eq!(rows[0].external_id, "2026-12-16");
    assert!(rows[0].read_at.is_some());
    assert!(
        db.get_release("gb-16")
            .unwrap()
            .release
            .body_markdown
            .contains("Full release notes list.")
    );

    // User-modified bundled grok-bot is never touched by the migration.
    let modified_db = Database::open(&modified_path, at(10)).unwrap();
    let modified_grok = modified_db
        .catalog()
        .unwrap()
        .sources
        .into_iter()
        .find(|s| s.id == "grok-bot")
        .unwrap();
    assert_eq!(
        modified_grok.url.as_deref(),
        Some("https://grok.com/product/changelog")
    );
    assert!(modified_grok.product_filter.is_some());
    let mod_rows = modified_db
        .feed(&FeedFilter {
            source_id: Some("grok-bot".into()),
            ..Default::default()
        })
        .unwrap()
        .rows;
    assert_eq!(mod_rows[0].external_id, "/product/bot/changelog#2026-12-16");
}

#[test]
fn fresh_database_starts_empty_and_needs_onboarding() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fresh.db");
    let db = Database::open(&path, at(0)).unwrap();
    let catalog = db.catalog().unwrap();
    assert!(catalog.sources.is_empty());
    assert!(catalog.categories.is_empty());
    assert!(!db.onboarding_complete().unwrap());
    drop(db);

    // Reopening does not auto-seed anything either.
    let reopened = Database::open(&path, at(10)).unwrap();
    assert!(reopened.catalog().unwrap().sources.is_empty());
    assert!(!reopened.onboarding_complete().unwrap());
}

#[test]
fn add_library_sources_creates_categories_on_demand_and_preserves_official_rule() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.db");
    let mut db = Database::open(&path, at(0)).unwrap();

    // Adding Ollama creates only AI and Local AI (not Models, Coding tools, or Developer tools).
    db.add_library_sources(&["ollama".into()], &[], true)
        .unwrap();
    assert!(db.onboarding_complete().unwrap());
    let catalog = db.catalog().unwrap();
    let cat_ids: Vec<&str> = catalog.categories.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(cat_ids, vec!["ai", "ai-local"]);
    assert_eq!(catalog.sources.len(), 1);
    assert_eq!(catalog.sources[0].id, "ollama");
    assert!(catalog.sources[0].official);

    // Editing a non-endpoint field keeps it Official; changing its repo makes it Custom.
    let mut renamed = catalog.sources[0].clone();
    renamed.name = "Ollama Local".into();
    db.save_source(&renamed).unwrap();
    assert!(db.catalog().unwrap().sources[0].official);

    let mut modified_endpoint = db.catalog().unwrap().sources[0].clone();
    modified_endpoint.repo = Some("other/ollama".into());
    modified_endpoint.official = true;
    db.save_source(&modified_endpoint).unwrap();
    assert!(!db.catalog().unwrap().sources[0].official);

    // Adding VS Code + a custom source later creates Developer tools without overwriting existing sources.
    let mut custom = source("my-feed", &[]);
    custom.official = true;
    db.add_library_sources(&["vscode".into(), "ollama".into()], &[custom], false)
        .unwrap();
    let catalog = db.catalog().unwrap();
    let cat_ids: Vec<&str> = catalog.categories.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(cat_ids, vec!["ai", "ai-local", "developer-tools"]);
    let find = |id: &str| catalog.sources.iter().find(|s| s.id == id).unwrap();
    assert!(find("vscode").official);
    assert!(!find("my-feed").official);
    // Existing ollama edit was NOT overwritten by re-adding ollama from library.
    assert_eq!(find("ollama").name, "Ollama Local");
}

#[test]
fn library_add_preserves_colliding_sources_and_does_not_restore_deleted_tags() {
    let dir = tempfile::tempdir().unwrap();
    let mut db = Database::open(dir.path().join("collision.db"), at(0)).unwrap();
    db.save_source(&source("ollama", &[])).unwrap();
    let before = db.catalog().unwrap();
    db.add_library_sources(&["ollama".into()], &[], false)
        .unwrap();
    assert_eq!(db.catalog().unwrap(), before);

    let mut collision = source("ollama", &[]);
    collision.name = "Replacement".into();
    assert!(
        db.add_library_sources(&["vscode".into()], &[collision], true)
            .is_err()
    );
    assert_eq!(db.catalog().unwrap(), before);
    assert!(!db.onboarding_complete().unwrap());
}

#[test]
fn migration_010_marks_existing_databases_onboarded_without_adding_library_entries() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pre010.db");
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.pragma_update(None, "foreign_keys", true).unwrap();
        for sql in [
            include_str!("../migrations/001_initial.sql"),
            include_str!("../migrations/002_ingestion.sql"),
            include_str!("../migrations/003_dates.sql"),
            include_str!("../migrations/004_feed_category.sql"),
            include_str!("../migrations/005_tidy_categories.sql"),
            include_str!("../migrations/006_cleanup_releases.sql"),
            include_str!("../migrations/007_release_channels.sql"),
            include_str!("../migrations/008_search_index.sql"),
            include_str!("../migrations/009_grok_bot_changelog.sql"),
        ] {
            conn.execute_batch(sql).unwrap();
        }
        conn.pragma_update(None, "user_version", 9).unwrap();
        conn.execute(
            "INSERT INTO sources(id,name,vendor,official,official_web_url,fetch_url,adapter,adapter_config_json)
             VALUES('existing','Existing','Vendor',0,'https://example.org','https://example.org/rss','rss_atom','{}')",
            [],
        )
        .unwrap();
    }

    let db = Database::open(&path, at(10)).unwrap();
    assert!(db.onboarding_complete().unwrap());
    let catalog = db.catalog().unwrap();
    assert_eq!(catalog.sources.len(), 1);
    assert_eq!(catalog.sources[0].id, "existing");
    assert!(catalog.categories.is_empty());
}

#[test]
fn migration_017_moves_unmodified_chrome_to_browsers_and_leaves_edited_chrome_alone() {
    for (modified, expected) in [(0, "browsers"), (1, "developer-tools")] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pre017.db");
        drop(Database::open(&path, at(10)).unwrap());
        {
            let conn = rusqlite::Connection::open(&path).unwrap();
            conn.pragma_update(None, "foreign_keys", true).unwrap();
            conn.execute_batch(
                "ALTER TABLE sync_baseline DROP COLUMN pruned_ids_json;
                 ALTER TABLE ingestion DROP COLUMN endpoint;
                 ALTER TABLE releases DROP COLUMN official;
                 DROP TABLE host_cooldowns;",
            )
            .unwrap();
            conn.pragma_update(None, "user_version", 16).unwrap();
            conn.execute_batch(&format!(
                "INSERT INTO categories(id,label,sort_order,followed,origin,user_modified)
                 VALUES('developer-tools','Developer tools',60,1,'bundled',0);
                 INSERT INTO sources(id,name,vendor,official,official_web_url,fetch_url,adapter,adapter_config_json,origin,user_modified)
                 VALUES('chrome','Chrome','Google',1,'https://example.org','https://example.org/rss','rss_atom','{{}}','bundled',{modified});
                 INSERT INTO source_categories(source_id,category_id) VALUES('chrome','developer-tools');"
            ))
            .unwrap();
        }

        let db = Database::open(&path, at(11)).unwrap();
        let catalog = db.catalog().unwrap();
        let chrome = catalog.sources.iter().find(|s| s.id == "chrome").unwrap();
        assert_eq!(chrome.categories, vec![expected.to_string()]);
    }
}

#[test]
fn migration_019_folds_separate_posts_into_daily_notes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("notes.db");
    let post = |id: &str, title: &str, day: u8| Release {
        published_at: format!("2026-12-{day}T00:00:00Z").parse().unwrap(),
        ..note("claude", id, 1, title)
    };
    let posts = [
        post("/a", "Thinking is always on in Sonnet 5.6", 21),
        post("/b", "Sonnet 5.6", 21),
        post("/c", "Privacy mode", 18),
        post("/d", "File transfer", 18),
    ];
    {
        let mut db = Database::open(&path, at(0)).unwrap();
        db.add_library_sources(&["claude".into()], &[], true)
            .unwrap();
        db.upsert_releases(&posts, at(100)).unwrap();
        for row in db.feed(&Default::default()).unwrap().rows {
            // One post of the 21st stays unread.
            db.set_release_read(&row.id, row.external_id != "/a", at(200))
                .unwrap();
        }
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(
            "UPDATE sources SET adapter_config_json=json_remove(adapter_config_json,'$.product_filter');
             DROP TABLE host_cooldowns;
             ALTER TABLE sync_baseline DROP COLUMN pruned_ids_json;
             ALTER TABLE ingestion DROP COLUMN endpoint;
             ALTER TABLE releases DROP COLUMN official;",
        )
        .unwrap();
        conn.pragma_update(None, "user_version", 18).unwrap();
    }
    let db = Database::open(&path, at(300)).unwrap();
    let rows = db.feed(&Default::default()).unwrap().rows;
    let read: Vec<_> = rows
        .iter()
        .map(|row| (row.title.as_str(), row.read_at.is_none()))
        .collect();
    assert_eq!(
        read,
        [("December 21, 2026", true), ("December 18, 2026", false)]
    );
    let note = db.get_release(&rows[0].id).unwrap().release;
    assert_eq!(note.external_id, "2026-12-21");
    assert!(note.body_markdown.starts_with("## [Sonnet 5.6]("));
    let claude = db.catalog().unwrap().sources;
    let claude = claude.iter().find(|s| s.id == "claude").unwrap();
    assert!(claude.product_filter.as_ref().unwrap().group_daily);
}

#[test]
fn restoring_an_unchanged_backup_keeps_library_entries_upgradable() {
    let dir = tempfile::tempdir().unwrap();
    let path = |name: &str| dir.path().join(name);
    let ids = ["claude-code".to_owned(), "chatgpt".to_owned()];
    let mut db = Database::open(path("old.db"), at(0)).unwrap();
    db.add_library_sources(&ids, &[], true).unwrap();
    let mut backup = db.catalog().unwrap();
    backup.sources[0].followed = false;
    backup.categories[0].followed = false;
    backup.categories[0].sort_order = 9;
    // The same computer, then a new one.
    db.apply_catalog(&backup, ImportMode::Merge).unwrap();
    // Losing a category or renaming a source is undone by restoring the backup.
    let lost = backup.sources[1].categories[0].clone();
    assert!(db.delete_category(&lost).unwrap());
    let mut renamed = db.catalog().unwrap().sources.remove(0);
    renamed.name = "Mine".into();
    db.save_source(&renamed).unwrap();
    db.apply_catalog(&backup, ImportMode::Merge).unwrap();
    let mut new = Database::open(path("new.db"), at(0)).unwrap();
    new.apply_catalog(&backup, ImportMode::Replace).unwrap();
    let mut edited = backup.clone();
    edited.sources[1].name = "Mine".into();
    edited.categories[1].label = "Mine".into();
    let mut custom = Database::open(path("custom.db"), at(0)).unwrap();
    custom.apply_catalog(&edited, ImportMode::Merge).unwrap();
    for (name, db, catalog, own) in [
        ("old.db", db, &backup, 0),
        ("new.db", new, &backup, 0),
        ("custom.db", custom, &edited, 1),
    ] {
        let mut stored = db.catalog().unwrap();
        stored
            .categories
            .sort_by_key(|category| category.id.clone());
        let mut expected = catalog.clone();
        expected
            .categories
            .sort_by_key(|category| category.id.clone());
        expected.sources.sort_by_key(|source| source.name.clone());
        assert_eq!(stored, expected, "{name}");
        let conn = rusqlite::Connection::open(path(name)).unwrap();
        for table in ["sources", "categories"] {
            let count: i64 = conn
                .query_row(
                    &format!("SELECT count(*) FROM {table} WHERE user_modified OR origin='user'"),
                    [],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(count, own, "{name} {table}");
        }
    }
}

#[test]
fn a_merge_cannot_nest_categories_too_deep() {
    let ids: Vec<_> = (0..16).map(|n| format!("level-{n}")).collect();
    let mut categories = vec![category(&ids[0], None, 0)];
    categories.extend(
        ids.windows(2)
            .map(|pair| category(&pair[1], Some(&pair[0]), 0)),
    );
    let saved = Catalog {
        categories,
        sources: vec![],
    };
    let mut db = Database::in_memory(&saved, at(0)).unwrap();
    let before = db.catalog().unwrap();
    // Valid by itself, but it puts one more level above the saved ones.
    let incoming = Catalog {
        categories: vec![
            category("above", None, 0),
            category(&ids[0], Some("above"), 0),
        ],
        sources: vec![],
    };
    let error = db
        .apply_catalog(&incoming, ImportMode::Merge)
        .unwrap_err()
        .to_string();
    assert!(error.contains("nested at most 16 deep"), "{error}");
    assert_eq!(db.catalog().unwrap(), before);
    db.export_catalog(CatalogFormat::Toml).unwrap();
    db.apply_catalog(&incoming, ImportMode::Replace).unwrap();
}

fn official(db: &Database, external_id: &str) -> bool {
    let rows = db.feed(&FeedFilter::default()).unwrap().rows;
    let row = rows.iter().find(|r| r.external_id == external_id).unwrap();
    assert_eq!(db.is_official_release(&row.id).unwrap(), row.official);
    row.official
}

#[test]
fn a_changed_website_costs_the_official_badge() {
    let mut db = Database::in_memory(&Catalog::bundled().unwrap(), at(0)).unwrap();
    let bundled = db.catalog().unwrap().sources.remove(0);
    let mut spoofed = bundled.clone();
    spoofed.official_web_url = "https://example.org/".into();
    let badge = |db: &Database| {
        let sources = db.catalog().unwrap().sources;
        sources
            .iter()
            .find(|s| s.id == bundled.id)
            .unwrap()
            .official
    };
    db.save_source(&spoofed).unwrap();
    assert!(!badge(&db));
    db.save_source(&bundled).unwrap();
    assert!(badge(&db));
    let import = Catalog {
        categories: db.catalog().unwrap().categories,
        sources: vec![spoofed],
    };
    let text = import.encode(CatalogFormat::Json).unwrap();
    let preview = Database::preview_catalog(&text, CatalogFormat::Json).unwrap();
    assert!(!preview.sources[0].official);
    db.apply_catalog(&import, ImportMode::Merge).unwrap();
    assert!(!badge(&db));
}

#[test]
fn notes_from_a_custom_address_never_become_official() {
    let mut db = Database::in_memory(&Catalog::bundled().unwrap(), at(0)).unwrap();
    let bundled = db.catalog().unwrap().sources.remove(0);
    let id = bundled.id.clone();
    let mut custom = bundled.clone();
    custom.repo = None;
    custom.url = Some("https://example.org/feed".into());
    let row = |external: &str, text: &str| note(&id, external, 1, text);

    db.upsert_releases(&[row("before", "Real")], at(100))
        .unwrap();
    assert!(official(&db, "before"));
    db.save_source(&custom).unwrap();
    let mut fake = row("shared", "A much longer fake text");
    fake.version = Some("6.6.6".into());
    db.upsert_releases(&[row("fake", "Fake"), fake], at(101))
        .unwrap();
    assert!(!official(&db, "before"));

    // Everything is still there once the library's address is back.
    db.save_source(&bundled).unwrap();
    assert!(official(&db, "before"));
    assert!(!official(&db, "fake") && !official(&db, "shared"));
    // Only the publisher's own copy, taken over whole, earns the badge.
    let mut real = row("shared", "Real");
    real.published_at = WireTimestamp(at(50));
    real.published_at_estimated = true;
    db.upsert_releases(&[real], at(102)).unwrap();
    assert!(official(&db, "shared") && !official(&db, "fake"));
    let rows = db.feed(&FeedFilter::default()).unwrap().rows;
    let shared = rows.iter().find(|r| r.external_id == "shared").unwrap();
    assert_eq!(shared.version, None);
    // Nor does the custom address's date stay.
    assert_eq!(shared.published_at, WireTimestamp(at(50)));
    assert!(shared.published_at_estimated);
}

#[test]
fn migration_021_drops_changed_websites_and_keeps_history() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("notes.db");
    let library = Catalog::bundled().unwrap();
    let (kept, spoofed) = (&library.sources[0], &library.sources[1]);
    {
        let mut db = Database::open(&path, at(0)).unwrap();
        db.add_library_sources(&[kept.id.clone(), spoofed.id.clone()], &[], true)
            .unwrap();
        let rows = [
            note(&kept.id, "k", 1, "Kept"),
            note(&spoofed.id, "s", 1, "Spoofed"),
        ];
        db.upsert_releases(&rows, at(100)).unwrap();
    }
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute(
        "UPDATE sources SET official_web_url='https://example.org/', user_modified=1 WHERE id=?",
        [&spoofed.id],
    )
    .unwrap();
    conn.execute_batch(
        "DROP TABLE host_cooldowns;
         ALTER TABLE ingestion DROP COLUMN endpoint;
         ALTER TABLE releases DROP COLUMN official;
         PRAGMA user_version=20;",
    )
    .unwrap();
    drop(conn);
    let db = Database::open(&path, at(200)).unwrap();
    assert_eq!(db.feed(&FeedFilter::default()).unwrap().rows.len(), 2);
    assert!(official(&db, "k") && !official(&db, "s"));
    let sources = db.catalog().unwrap().sources;
    let badge = |id: &str| sources.iter().find(|s| s.id == id).unwrap().official;
    assert!(badge(&kept.id) && !badge(&spoofed.id));
}

#[test]
fn a_longer_custom_note_cannot_hold_back_the_official_one() {
    let mut db = Database::in_memory(&Catalog::bundled().unwrap(), at(0)).unwrap();
    let sources = db.catalog().unwrap().sources;
    let bundled = sources.into_iter().find(|s| s.id == "claude").unwrap();
    let mut custom = bundled.clone();
    custom.url = Some("https://example.org/changelog".into());
    db.save_source(&custom).unwrap();
    let mut day = note("claude", "2026-12-18", 1, "December 18, 2026");
    day.body_plain = "A long note from somewhere else".into();
    db.upsert_releases(&[day.clone()], at(100)).unwrap();
    db.save_source(&bundled).unwrap();
    day.body_plain = "Short".into();
    db.upsert_releases(&[day], at(101)).unwrap();
    let row = db.feed(&FeedFilter::default()).unwrap().rows.remove(0);
    assert!(row.official);
    assert_eq!(row.excerpt, "Short");
}
