mod common;
use common::*;
use diffwire_core::*;
use diffwire_storage::Database;
use std::collections::BTreeSet;

fn search(text: &str) -> FeedFilter {
    FeedFilter {
        search: Some(text.into()),
        ..Default::default()
    }
}
fn ids(rows: impl IntoIterator<Item = ReleaseSummary>) -> BTreeSet<String> {
    rows.into_iter().map(|r| r.id).collect()
}

#[test]
fn nested_feed_and_counts_deduplicate_tags() {
    let mut db = populated();
    let root = FeedFilter {
        category_id: Some("root".into()),
        ..Default::default()
    };
    let snapshot = db.feed(&root).unwrap();
    let rows = snapshot.rows;
    assert_eq!(
        rows.iter().map(|r| r.published_at.0).collect::<Vec<_>>(),
        [at(30), at(20), at(10)]
    );
    let counts = db.unread_counts().unwrap();
    assert_eq!(counts.total_unread, 4);
    assert_eq!(counts.by_source["a"], 2);
    assert_eq!(counts.by_category["root"], 3);
    assert_eq!(counts.by_category["middle"], 3);
    assert_eq!(counts.by_category["leaf"], 3);
    assert_eq!(db.mark_all_read(&snapshot.bound, at(300)).unwrap(), 3);
    let counts = db.unread_counts().unwrap();
    assert_eq!(counts.total_unread, 1);
    assert_eq!(counts.by_source["a"], 0);
    assert_eq!(counts.by_category["root"], 0);
    assert_eq!(counts.by_category["other"], 1);
    assert!(db.set_release_read(&rows[0].id, false, at(200)).unwrap());
    assert_eq!(db.unread_counts().unwrap().by_category["middle"], 1);
}

#[test]
fn bulk_read_matches_visible_unread_ids_across_filter_combinations() {
    let all = FeedFilter::default();
    let mut db = populated();
    let original = db.feed(&all).unwrap().rows;
    for category in [None, Some("middle"), Some("other"), Some("missing")] {
        for source in [None, Some("a"), Some("b")] {
            for unread_only in [true, false] {
                for text in [None, Some("alpha"), Some("beta"), Some("absent"), Some(" ")] {
                    let filter = FeedFilter {
                        category_id: category.map(String::from),
                        source_id: source.map(String::from),
                        unread_only,
                        search: text.map(String::from),
                    };
                    for r in &original {
                        db.set_release_read(&r.id, false, at(200)).unwrap();
                    }
                    let already_read = &original[0].id;
                    db.set_release_read(already_read, true, at(200)).unwrap();
                    let before = db.feed(&all).unwrap().rows[0].read_at;
                    let snapshot = db.feed(&filter).unwrap();
                    let visible = ids(snapshot.rows.into_iter().filter(|r| r.read_at.is_none()));
                    assert_eq!(
                        db.count_unread(&snapshot.bound).unwrap() as usize,
                        visible.len(),
                        "{filter:?}"
                    );
                    assert_eq!(
                        db.mark_all_read(&snapshot.bound, at(300)).unwrap(),
                        visible.len(),
                        "{filter:?}"
                    );
                    let after = db.feed(&all).unwrap().rows;
                    assert_eq!(after[0].read_at, before);
                    let changed = ids(after
                        .into_iter()
                        .filter(|r| r.read_at.is_some() && r.id != *already_read));
                    assert_eq!(visible, changed, "{filter:?}");
                    assert_eq!(db.mark_all_read(&snapshot.bound, at(300)).unwrap(), 0);
                }
            }
        }
    }
}

#[test]
fn fts_tracks_upsert_and_cascade_without_resetting_reads() {
    let mut db = populated();
    let original = db.feed(&search("beta")).unwrap().rows.remove(0);
    db.set_release_read(&original.id, true, at(200)).unwrap();
    let mut edit = db.get_release(&original.id).unwrap().release;
    edit.title = "gamma".into();
    edit.body_plain = "café guide".into();
    db.upsert_releases(&[edit], at(100)).unwrap();
    assert!(db.feed(&search("beta")).unwrap().rows.is_empty());
    let results = db.feed(&search("GAMMA cafe")).unwrap().rows;
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].id, original.id);
    assert!(results[0].read_at.is_some());
    assert_eq!(db.unread_counts().unwrap().total_unread, 3);
    db.delete_source("a").unwrap();
    assert!(db.feed(&search("guide")).unwrap().rows.is_empty());
    assert_eq!(db.unread_counts().unwrap().total_unread, 2);
}

#[test]
fn search_treats_operators_as_text() {
    let db = populated();
    assert_eq!(db.feed(&search("alpha")).unwrap().rows.len(), 3);
    for text in [
        "alpha OR beta",
        "alpha NOT beta",
        "title:alpha",
        "NEAR(alpha beta)",
        "\"",
        "*",
        "NOT",
        "x' OR 1=1 --",
        "--",
        "a\"b",
    ] {
        assert!(db.feed(&search(text)).unwrap().rows.is_empty(), "{text}");
    }
}

#[test]
fn search_matches_literal_term_prefixes() {
    let mut db = Database::in_memory(&defaults(), at(0)).unwrap();
    db.upsert_releases(
        &[
            note("a", "1", 20, "Agent plugins 1.1.0"),
            note("a", "2", 10, "Display improvements"),
        ],
        at(100),
    )
    .unwrap();
    for query in [
        "pl",
        "PL",
        "agent plugins 1.1.0 p",
        "agent plugins 1.1.0 pl",
        "agent plug 1.1",
    ] {
        let rows = db.feed(&search(query)).unwrap().rows;
        assert_eq!(rows.len(), 1, "{query}");
        assert_eq!(rows[0].external_id, "1", "{query}");
    }
    assert!(
        db.feed(&search("plugins OR display"))
            .unwrap()
            .rows
            .is_empty()
    );
    assert!(db.feed(&search("title:plugins")).unwrap().rows.is_empty());
}

#[test]
fn unfollow_hides_combined_but_keeps_history() {
    let mut db = populated();
    let mut s = source("a", &["leaf"]);
    s.followed = false;
    db.save_source(&s).unwrap();
    assert_eq!(db.unread_counts().unwrap().total_unread, 2);
    assert_eq!(db.unread_counts().unwrap().by_category["root"], 1);
    assert_eq!(
        db.mark_all_read(&db.feed(&FeedFilter::default()).unwrap().bound, at(300))
            .unwrap(),
        2
    );
    let history = FeedFilter {
        source_id: Some("a".into()),
        unread_only: true,
        ..Default::default()
    };
    assert_eq!(db.feed(&history).unwrap().rows.len(), 2);
}

#[test]
fn failed_batch_rolls_back_fts_and_rows() {
    let mut db = populated();
    let mut bad = note("a", "4", 60, "unsafe");
    bad.url = "javascript:bad".into();
    assert!(
        db.upsert_releases(&[note("a", "3", 50, "first"), bad], at(100))
            .is_err()
    );
    assert!(db.feed(&search("first")).unwrap().rows.is_empty());
    assert_eq!(db.unread_counts().unwrap().total_unread, 4);
}

#[test]
fn fractional_seconds_and_stable_ties() {
    let mut db = Database::in_memory(&defaults(), at(0)).unwrap();
    let mut later = note("a", "2", 0, "later");
    later.published_at = "1970-01-01T00:00:00.000000001Z".parse().unwrap();
    db.upsert_releases(
        &[note("a", "1", 0, "one"), later, note("b", "1", 0, "two")],
        at(100),
    )
    .unwrap();
    let feed = db.feed(&FeedFilter::default()).unwrap().rows;
    assert_eq!(feed[0].title, "later");
    assert!(feed[1].id < feed[2].id);
}

#[test]
fn follow_flags_control_combined_feeds_counts_and_bulk_reads() {
    let mut db = populated();
    let all = FeedFilter::default();
    let before = db.feed(&all).unwrap();
    db.save_category(&category("sibling", Some("middle"), 5))
        .unwrap();
    db.save_source(&source("a", &["leaf", "sibling"])).unwrap();

    // Only a has a second direct tag on a followed path. b loses visibility.
    let mut leaf = category("leaf", Some("middle"), 3);
    leaf.followed = false;
    db.save_category(&leaf).unwrap();
    assert_eq!(db.feed(&all).unwrap().rows.len(), 3);
    let counts = db.unread_counts().unwrap();
    assert_eq!(counts.total_unread, 3);
    assert_eq!(counts.by_source["b"], 0);
    assert_eq!(counts.by_source["a"], 2);
    assert_eq!(counts.by_category["root"], 2);
    assert_eq!(counts.by_category["leaf"], 2);

    // Even a snapshot from before the change must respect current visibility.
    assert_eq!(db.mark_all_read(&before.bound, at(300)).unwrap(), 3);
    assert_eq!(db.unread_counts().unwrap().total_unread, 0);
    leaf.followed = true;
    db.save_category(&leaf).unwrap();
    assert_eq!(db.unread_counts().unwrap().by_source["b"], 1);
}

#[test]
fn disabling_an_ancestor_hides_the_entire_followed_subtree() {
    let mut db = populated();
    let mut root = category("root", None, 1);
    root.followed = false;
    db.save_category(&root).unwrap();
    let subtree = FeedFilter {
        category_id: Some("middle".into()),
        ..Default::default()
    };
    assert!(db.feed(&subtree).unwrap().rows.is_empty());
    let counts = db.unread_counts().unwrap();
    assert_eq!(counts.total_unread, 1);
    for id in ["root", "middle", "leaf"] {
        assert_eq!(counts.by_category[id], 0);
    }
    let all = db.feed(&FeedFilter::default()).unwrap();
    assert_eq!(all.rows.len(), 1);
    assert_eq!(db.mark_all_read(&all.bound, at(300)).unwrap(), 1);
    root.followed = true;
    db.save_category(&root).unwrap();
    assert_eq!(db.unread_counts().unwrap().total_unread, 3);
}

#[test]
fn untagged_sources_use_only_their_own_follow_flag() {
    let mut db = populated();
    let mut untagged = source("c", &[]);
    for followed in [true, false, true] {
        untagged.followed = followed;
        db.save_source(&untagged).unwrap();
        let counts = db.unread_counts().unwrap();
        assert_eq!(counts.by_source["c"], u32::from(followed));
        assert_eq!(counts.by_category["other"], 0);
        assert_eq!(counts.total_unread, 3 + u32::from(followed));
        assert_eq!(
            db.feed(&FeedFilter::default()).unwrap().rows.len(),
            counts.total_unread as usize
        );
    }
}

#[test]
fn bulk_read_uses_original_snapshot_despite_backfill_clock_skew_and_search_edits() {
    let mut db = populated();
    let filter = search("alpha");
    let snapshot = db.feed(&filter).unwrap();
    assert_eq!(snapshot.rows.len(), 3);
    let mut revised = note("a", "1", 10, "alpha updated");
    revised.fetched_at = WireTimestamp(at(150));
    db.upsert_releases(
        &[
            revised,
            note("a", "2", 20, "now alpha"),
            note("a", "3", 1, "alpha backfill"),
        ],
        at(150),
    )
    .unwrap();
    db.upsert_releases(&[note("a", "4", 2, "alpha same time")], at(100))
        .unwrap();
    db.upsert_releases(&[note("a", "5", 3, "alpha clock rollback")], at(90))
        .unwrap();
    assert_eq!(db.count_unread(&snapshot.bound).unwrap(), 4);
    assert_eq!(db.mark_all_read(&snapshot.bound, at(200)).unwrap(), 4);
    let current = db.feed(&filter).unwrap();
    let updated = current
        .rows
        .iter()
        .find(|row| row.title == "alpha updated")
        .unwrap();
    assert_eq!(updated.first_seen_at.0, at(100));
    assert_eq!(updated.fetched_at.0, at(150));
    assert_eq!(updated.read_at, Some(WireTimestamp(at(200))));
    let unseen = FeedFilter {
        unread_only: true,
        ..filter
    };
    let rows = db.feed(&unseen).unwrap().rows;
    assert_eq!(
        rows.iter()
            .map(|row| row.external_id.as_str())
            .collect::<Vec<_>>(),
        ["5", "4", "3"]
    );
    assert_eq!(rows.last().unwrap().first_seen_at.0, at(150));
}

#[test]
fn empty_snapshot_cannot_mark_later_arrivals() {
    let mut db = populated();
    let snapshot = db.feed(&search("missing")).unwrap();
    assert!(snapshot.rows.is_empty());
    assert_eq!(db.count_unread(&snapshot.bound).unwrap(), 0);
    db.upsert_releases(&[note("a", "3", 10, "missing")], at(110))
        .unwrap();
    assert_eq!(db.count_unread(&snapshot.bound).unwrap(), 0);
    assert_eq!(db.mark_all_read(&snapshot.bound, at(120)).unwrap(), 0);
    assert_eq!(db.unread_counts().unwrap().total_unread, 5);
}

#[test]
fn bulk_read_requires_still_matching_filter() {
    let mut db = populated();
    let bound = db.feed(&search("alpha")).unwrap().bound;
    db.upsert_releases(&[note("b", "1", 30, "no longer matches")], at(160))
        .unwrap();
    assert_eq!(db.count_unread(&bound).unwrap(), 2);
    assert_eq!(db.mark_all_read(&bound, at(200)).unwrap(), 2);
    assert_eq!(db.unread_counts().unwrap().total_unread, 2);
}

#[test]
fn deleting_and_recreating_a_release_cannot_reuse_its_snapshot_key() {
    let mut db = populated();
    let filter = FeedFilter {
        source_id: Some("c".into()),
        ..Default::default()
    };
    let original = db.feed(&filter).unwrap();
    db.delete_source("c").unwrap();
    db.save_source(&source("c", &["other"])).unwrap();
    db.upsert_releases(&[note("c", "1", 40, "alpha")], at(100))
        .unwrap();
    let recreated = db.feed(&filter).unwrap();
    assert_eq!(original.rows[0].id, recreated.rows[0].id);
    assert_ne!(original.bound.ceiling, recreated.bound.ceiling);
    assert_eq!(db.count_unread(&original.bound).unwrap(), 0);
    assert_eq!(db.mark_all_read(&original.bound, at(200)).unwrap(), 0);
    assert_eq!(db.unread_counts().unwrap().by_source["c"], 1);
}

#[test]
fn page_cursor_freezes_arrivals_and_bulk_read_marks_unloaded_pages() {
    let mut db = populated();
    let filter = FeedFilter::default();
    let original = db.feed(&filter).unwrap().rows;
    let first = db.feed_page(&filter, None, 2).unwrap();
    // Even with the first page already read, unloaded pages up to the ceiling still count.
    for row in &first.rows {
        db.set_release_read(&row.id, true, at(105)).unwrap();
    }
    db.upsert_releases(
        &[
            note("a", "new", 60, "new"),
            note("b", "back", 25, "backfill"),
        ],
        at(110),
    )
    .unwrap();
    let second = db.feed_page(&filter, first.next.as_ref(), 1).unwrap();
    assert_eq!(
        first.rows.iter().map(|r| &r.id).collect::<Vec<_>>(),
        original[..2].iter().map(|r| &r.id).collect::<Vec<_>>()
    );
    assert_eq!(second.rows, original[2..3]);
    assert_eq!(db.count_unread(&first.bound).unwrap(), 2);
    assert_eq!(db.mark_all_read(&first.bound, at(111)).unwrap(), 2);
    // The 2 unloaded pages are now read; the 2 releases inserted after the ceiling stay unread.
    assert_eq!(db.unread_counts().unwrap().total_unread, 2);
    let unread = db
        .feed(&FeedFilter {
            unread_only: true,
            ..Default::default()
        })
        .unwrap()
        .rows;
    assert_eq!(
        unread
            .iter()
            .map(|row| row.external_id.as_str())
            .collect::<Vec<_>>(),
        ["new", "back"]
    );
    let last = db.feed_page(&filter, second.next.as_ref(), 2).unwrap();
    assert_eq!(
        last.rows.iter().map(|r| &r.id).collect::<Vec<_>>(),
        original[3..].iter().map(|r| &r.id).collect::<Vec<_>>()
    );
    assert!(last.rows[0].read_at.is_some());
    assert!(last.next.is_none());
}

#[test]
fn cursor_crosses_ties_and_undated_backfill_and_body_loads_separately() {
    let mut db = Database::in_memory(&defaults(), at(0)).unwrap();
    let mut undated = note("c", "0", 200, "unknown");
    undated.published_at_estimated = true;
    undated.body_plain = "字".repeat(400);
    db.upsert_releases(
        &[note("a", "a", 10, "a"), note("b", "b", 10, "b"), undated],
        at(200),
    )
    .unwrap();
    let filter = FeedFilter::default();
    let first = db.feed_page(&filter, None, 1).unwrap();
    let second = db.feed_page(&filter, first.next.as_ref(), 1).unwrap();
    assert_ne!(first.rows[0].id, second.rows[0].id);
    let last = db.feed_page(&filter, second.next.as_ref(), 1).unwrap();
    assert_eq!(last.rows[0].excerpt.chars().count(), 200);
    assert_eq!(
        db.get_release(&last.rows[0].id)
            .unwrap()
            .release
            .body_plain
            .chars()
            .count(),
        400
    );
    assert!(last.next.is_none());
}

#[test]
fn anchor_migration_updates_existing_row_preserving_read_state_and_keeps_distinct_bodies() {
    let mut db = Database::in_memory(&defaults(), at(0)).unwrap();
    let mut initial = note("a", "/product/bot/changelog#v1.13.1", 1000, "Read aloud");
    initial.version = Some("1.13.1".into());
    initial.url = "https://grok.com/product/bot/changelog#v1.13.1".into();
    initial.content_hash = "same-content-hash".into();
    db.upsert_releases(&[initial], at(100)).unwrap();
    let stored = db.feed(&FeedFilter::default()).unwrap().rows.remove(0);
    assert!(db.set_release_read(&stored.id, true, at(150)).unwrap());

    // Upstream switches anchor from #v1.13.1 to #2026-12-18 with identical title, date, and content_hash.
    let mut migrated = note("a", "/product/bot/changelog#2026-12-18", 1000, "Read aloud");
    migrated.version = None;
    migrated.url = "https://grok.com/product/bot/changelog#2026-12-18".into();
    migrated.content_hash = "same-content-hash".into();
    db.upsert_releases(&[migrated.clone()], at(200)).unwrap();

    let rows = db.feed(&FeedFilter::default()).unwrap().rows;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, stored.id);
    assert_eq!(rows[0].external_id, "/product/bot/changelog#2026-12-18");
    assert_eq!(rows[0].read_at, Some(WireTimestamp(at(150))));
    assert_eq!(rows[0].version.as_deref(), Some("1.13.1"));
    assert_eq!(
        db.get_release(&rows[0].id).unwrap().release.url,
        "https://grok.com/product/bot/changelog#2026-12-18"
    );

    // Subsequent refresh with the new anchor matches external_id directly and still preserves version & read state.
    db.upsert_releases(&[migrated], at(300)).unwrap();
    let rows = db.feed(&FeedFilter::default()).unwrap().rows;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].read_at, Some(WireTimestamp(at(150))));
    assert_eq!(rows[0].version.as_deref(), Some("1.13.1"));

    // Distinct ChatGPT-style updates sharing title and date with different bodies must NOT be merged.
    let mut chat_a = note(
        "b",
        "#CL-20260602-CHAT-156",
        2000,
        "Active account session controls",
    );
    chat_a.body_markdown = "Enterprise rollout.".into();
    chat_a.body_plain = "Enterprise rollout.".into();
    chat_a.content_hash = "hash-enterprise".into();

    let mut chat_b = note(
        "b",
        "#CL-20260602-CHAT-219",
        2000,
        "Active account session controls",
    );
    chat_b.body_markdown = "Business rollout.".into();
    chat_b.body_plain = "Business rollout.".into();
    chat_b.content_hash = "hash-business".into();

    // In one batch, both being listed would keep them apart whatever their text.
    db.upsert_releases(&[chat_a], at(400)).unwrap();
    db.upsert_releases(&[chat_b], at(500)).unwrap();
    let b_rows = db
        .feed(&FeedFilter {
            source_id: Some("b".into()),
            ..Default::default()
        })
        .unwrap()
        .rows;
    assert_eq!(b_rows.len(), 2);
}

#[test]
fn prerelease_setting_controls_feed_counts_search_and_mark_all_together() {
    let mut db = Database::in_memory(&defaults(), at(0)).unwrap();
    let stable = note("a", "1", 10, "Release 1.0");
    let mut nightly = note("a", "2", 20, "Release 1.1 nightly");
    nightly.version = Some("1.1.0-nightly.1".into());
    nightly.channel = ReleaseChannel::Nightly;
    let mut beta = note("b", "1", 30, "Release 2.0 beta");
    beta.version = Some("2.0.0-beta.1".into());
    beta.channel = ReleaseChannel::Beta;
    db.upsert_releases(&[stable, nightly, beta], at(100))
        .unwrap();

    // Default: show_prereleases = Off. Only stable row is visible everywhere.
    let all = FeedFilter::default();
    let snapshot = db.feed(&all).unwrap();
    assert_eq!(snapshot.rows.len(), 1);
    assert_eq!(snapshot.total, 1);
    assert_eq!(snapshot.unread, 1);
    assert_eq!(snapshot.rows[0].channel, ReleaseChannel::Stable);
    let counts = db.unread_counts().unwrap();
    assert_eq!(counts.total_unread, 1);
    assert_eq!(counts.by_source["a"], 1);
    assert_eq!(counts.by_source["b"], 0);
    assert_eq!(db.count_unread(&snapshot.bound).unwrap(), 1);
    assert!(db.feed(&search("nightly")).unwrap().rows.is_empty());
    assert!(db.feed(&search("beta")).unwrap().rows.is_empty());
    assert_eq!(db.feed(&search("Release")).unwrap().total, 1);

    // Mark-all-read while off leaves pre-release rows untouched.
    assert_eq!(db.mark_all_read(&snapshot.bound, at(200)).unwrap(), 1);
    assert_eq!(db.unread_counts().unwrap().total_unread, 0);

    // Turning show_prereleases On reveals both pre-release rows as unread.
    let mut settings = db.settings().unwrap();
    settings.show_prereleases = ShowPrereleases::On;
    db.save_settings(&settings).unwrap();
    let snapshot = db.feed(&all).unwrap();
    assert_eq!(snapshot.rows.len(), 3);
    assert_eq!(snapshot.total, 3);
    assert_eq!(snapshot.unread, 2);
    assert_eq!(snapshot.rows[0].channel, ReleaseChannel::Beta);
    assert_eq!(snapshot.rows[1].channel, ReleaseChannel::Nightly);
    assert_eq!(db.unread_counts().unwrap().total_unread, 2);
    assert_eq!(db.unread_counts().unwrap().by_source["b"], 1);
    assert_eq!(db.count_unread(&snapshot.bound).unwrap(), 2);
    assert_eq!(db.feed(&search("nightly")).unwrap().rows.len(), 1);
    assert_eq!(db.mark_all_read(&snapshot.bound, at(300)).unwrap(), 2);
    assert_eq!(db.unread_counts().unwrap().total_unread, 0);
}

#[test]
fn retention_prunes_old_dated_and_undated_rows_and_keeps_recent_and_fts_consistent() {
    let now: jiff::Timestamp = "2026-12-19T12:00:00Z".parse().unwrap();
    let old: jiff::Timestamp = "2025-12-18T12:00:00Z".parse().unwrap();
    let boundary: jiff::Timestamp = "2025-12-19T12:00:00Z".parse().unwrap();
    let recent: jiff::Timestamp = "2026-06-01T00:00:00Z".parse().unwrap();

    let mut db = Database::in_memory(&defaults(), old).unwrap();
    let mut old_dated = note("a", "old-dated", 0, "Ancient dated feature");
    old_dated.published_at = WireTimestamp(old);
    let mut boundary_dated = note("a", "boundary", 0, "Boundary dated feature");
    boundary_dated.published_at = WireTimestamp(boundary);
    let mut recent_dated = note("a", "recent", 0, "Recent dated feature");
    recent_dated.published_at = WireTimestamp(recent);
    let mut old_undated = note("b", "old-undated", 0, "Ancient undated note");
    old_undated.published_at = WireTimestamp(recent);
    old_undated.published_at_estimated = true;
    db.upsert_releases(&[old_dated, boundary_dated, recent_dated, old_undated], old)
        .unwrap();

    let mut recent_undated = note("b", "recent-undated", 0, "Recent undated note");
    recent_undated.published_at = WireTimestamp(old);
    recent_undated.published_at_estimated = true;
    db.upsert_releases(&[recent_undated], recent).unwrap();

    let removed = db.prune_expired(now).unwrap();
    assert_eq!(removed, 2);

    let remaining: BTreeSet<String> = db
        .feed(&FeedFilter::default())
        .unwrap()
        .rows
        .into_iter()
        .map(|r| r.external_id)
        .collect();
    assert_eq!(
        remaining,
        BTreeSet::from([
            "boundary".to_string(),
            "recent".to_string(),
            "recent-undated".to_string(),
        ])
    );
    assert!(db.feed(&search("Ancient")).unwrap().rows.is_empty());
    assert_eq!(db.feed(&search("Recent")).unwrap().rows.len(), 2);
    assert_eq!(db.feed(&search("Boundary")).unwrap().rows.len(), 1);
}

#[test]
fn search_covers_versions_source_names_v_prefixes_apostrophes_and_symbols() {
    let mut cat = defaults();
    let mut grok = source("grok-bot", &["leaf"]);
    grok.name = "Grok Bot".into();
    let mut codex = source("codex", &["leaf"]);
    codex.name = "Codex".into();
    cat.sources.push(grok.clone());
    cat.sources.push(codex.clone());

    let mut db = Database::in_memory(&cat, at(0)).unwrap();

    // (a) Version number not mentioned in title/body.
    let mut grok_note = note("grok-bot", "g1", 50, "Read aloud");
    grok_note.version = Some("1.13.1".into());
    grok_note.body_plain = "Listen to answers hands-free.".into();

    // (b) Source name ("Codex") not mentioned in title/body.
    let mut codex_note = note("codex", "c1", 40, "Faster sandbox boot");
    codex_note.version = Some("0.179.0".into());
    codex_note.body_plain = "Reduced startup latency on Windows.".into();

    // (c) Text version with leading "v" prefix.
    let mut nightly_note = note(
        "a",
        "n1",
        30,
        "T3 Code Nightly v0.1.17-nightly.20261217.6386",
    );
    nightly_note.body_plain = "Bundled v0.1.17-nightly.20261217.6386 build.".into();

    // (d) Apostrophe words vs separate words and single-quoted terms.
    let mut apostrophe_hit = note("a", "ap1", 25, "It's faster now");
    apostrophe_hit.body_plain = "It’s also fixed 'crash' handling on wake.".into();
    let mut apostrophe_miss = note("a", "ap2", 24, "It shows a banner");
    apostrophe_miss.body_plain = "It shows cached notes when offline.".into();

    // (e) C++ and C# symbols vs words starting with "c".
    let mut cpp_note = note("a", "cpp1", 20, "C++20 and C# syntax support");
    cpp_note.body_plain = "Added C++ and C# grammar bundles.".into();
    let mut c_word_note = note("a", "cword", 19, "Cache cleanup");
    c_word_note.body_plain = "Compact code cache on idle.".into();

    // Prefix & literal-operator regression row.
    let plugins_note = note("a", "p1", 10, "Agent plugins 1.1.0");
    let symbols_note = note("a", "s1", 9, "Fixes & improvements");

    db.upsert_releases(
        &[
            grok_note,
            codex_note,
            nightly_note,
            apostrophe_hit,
            apostrophe_miss,
            cpp_note,
            c_word_note,
            plugins_note,
            symbols_note,
        ],
        at(100),
    )
    .unwrap();

    let ext_ids = |db: &Database, q: &str| -> Vec<String> {
        db.feed(&search(q))
            .unwrap()
            .rows
            .into_iter()
            .map(|r| r.external_id)
            .collect()
    };

    // (a) Search by version number (bare or v-prefixed).
    assert_eq!(ext_ids(&db, "1.13.1"), vec!["g1"]);
    assert_eq!(ext_ids(&db, "v1.13.1"), vec!["g1"]);

    // (b) Search by product/source name, and stay in sync after renaming the source.
    assert_eq!(ext_ids(&db, "grok bot"), vec!["g1"]);
    assert_eq!(ext_ids(&db, "codex"), vec!["c1"]);
    assert_eq!(ext_ids(&db, "grok 1.13.1"), vec!["g1"]);

    let mut renamed = grok.clone();
    renamed.name = "xAI Assistant".into();
    db.save_source(&renamed).unwrap();
    assert!(ext_ids(&db, "grok bot").is_empty());
    assert_eq!(ext_ids(&db, "xai assistant"), vec!["g1"]);

    // (c) Digit-leading version matches "v"-prefixed text versions; OR stays scoped to that term.
    assert_eq!(ext_ids(&db, "0.1.17"), vec!["n1"]);
    assert_eq!(ext_ids(&db, "0.1.17 nightly"), vec!["n1"]);
    assert!(ext_ids(&db, "0.1.17 nonexistent").is_empty());

    // (d) Apostrophes stay single words ("it's" never matches "it shows"), and single-quoted words match.
    assert_eq!(ext_ids(&db, "it's"), vec!["ap1"]);
    assert_eq!(ext_ids(&db, "it’s"), vec!["ap1"]);
    assert_eq!(ext_ids(&db, "its"), vec!["ap1"]);
    assert_eq!(ext_ids(&db, "crash"), vec!["ap1"]);

    // (e) '+' and '#' stay word characters so "c++" / "c#" do not explode onto "c..." words.
    assert_eq!(ext_ids(&db, "c++"), vec!["cpp1"]);
    assert_eq!(ext_ids(&db, "c#"), vec!["cpp1"]);

    // Regression checks: prefix terms and literal operators.
    assert_eq!(ext_ids(&db, "agent plugins 1.1.0 pl"), vec!["p1"]);
    assert_eq!(ext_ids(&db, "pl"), vec!["p1"]);
    assert!(ext_ids(&db, "OR").is_empty());
    assert!(ext_ids(&db, "*").is_empty());

    // A symbol on its own is not in the index, so it cannot be required.
    for query in ["fixes & improvements", "fixes — improvements", "🎉 fixes"] {
        assert_eq!(ext_ids(&db, query), vec!["s1"], "{query}");
    }

    // Tidy display_title on feed rows uses source name + version.
    let mut versioned = note("codex", "c2", 60, "Codex CLI 0.151.0");
    versioned.version = Some("0.151.0".into());
    db.upsert_releases(&[versioned], at(100)).unwrap();
    let codex_rows = db
        .feed(&FeedFilter {
            source_id: Some("codex".into()),
            ..Default::default()
        })
        .unwrap()
        .rows;
    assert_eq!(codex_rows[0].title, "Codex CLI 0.151.0");
    assert_eq!(codex_rows[0].display_title, "0.151.0");
    assert_eq!(codex_rows[1].title, "Faster sandbox boot");
    assert_eq!(codex_rows[1].display_title, "Faster sandbox boot");
}

#[test]
fn first_sync_keeps_five_visible_read_notes_then_only_adds_new_releases() {
    let mut db = Database::in_memory(&defaults(), at(0)).unwrap();
    let receipt = Default::default();
    let mut rows: Vec<_> = (1..=30)
        .map(|i| {
            let mut r = note("a", &i.to_string(), i, &format!("historical{i}"));
            if i > 25 {
                r.channel = ReleaseChannel::Beta;
            }
            r
        })
        .collect();
    assert_eq!(
        db.commit_ingestion("a", &rows, &receipt, at(100), None)
            .unwrap(),
        0
    );
    let feed = db.feed(&FeedFilter::default()).unwrap().rows;
    assert_eq!(feed.len(), 5);
    assert_eq!(feed[0].published_at.0, at(25));
    assert_eq!(feed[4].published_at.0, at(21));
    assert!(feed.iter().all(|r| r.read_at.is_some()));
    assert_eq!(
        db.commit_ingestion("a", &rows, &receipt, at(101), None)
            .unwrap(),
        0
    );
    assert_eq!(db.feed(&FeedFilter::default()).unwrap().rows.len(), 5);
    let mut settings = db.settings().unwrap();
    settings.show_prereleases = ShowPrereleases::On;
    db.save_settings(&settings).unwrap();
    let all = db.feed(&FeedFilter::default()).unwrap().rows;
    assert_eq!(all.len(), 10);
    assert!(all.iter().all(|r| r.read_at.is_some()));
    rows.push(note("a", "older", 0, "older"));
    rows.push(note("a", "new", 31, "latest"));
    assert_eq!(
        db.commit_ingestion("a", &rows, &receipt, at(102), None)
            .unwrap(),
        2
    );
    assert_eq!(db.unread_counts().unwrap().total_unread, 2);
    let feed = db.feed(&FeedFilter::default()).unwrap().rows;
    assert_eq!(feed.len(), 12);
    assert_eq!(feed[0].title, "latest");
    assert!(feed[0].read_at.is_none());
}

#[test]
fn changed_estimates_do_not_revive_initial_history() {
    let mut db = Database::in_memory(&defaults(), at(0)).unwrap();
    let mut rows: Vec<_> = (1..=30)
        .map(|i| {
            let mut r = note("a", &i.to_string(), 100, "undated");
            r.published_at_estimated = true;
            r
        })
        .collect();
    let receipt = Default::default();
    db.commit_ingestion("a", &rows, &receipt, at(100), None)
        .unwrap();
    for r in &mut rows {
        r.published_at = WireTimestamp(at(101));
    }
    assert_eq!(
        db.commit_ingestion("a", &rows, &receipt, at(101), None)
            .unwrap(),
        0
    );
    assert_eq!(db.feed(&FeedFilter::default()).unwrap().rows.len(), 5);
    let later = at(40000000);
    assert_eq!(db.prune_expired(later).unwrap(), 5);
    assert_eq!(
        db.commit_ingestion("a", &rows, &receipt, later, None)
            .unwrap(),
        0
    );
    assert!(db.feed(&FeedFilter::default()).unwrap().rows.is_empty());
    let mut new = rows[0].clone();
    new.external_id = "new".into();
    assert_eq!(
        db.commit_ingestion("a", &[new], &receipt, later, None)
            .unwrap(),
        1
    );
}

#[test]
fn legacy_cache_is_unchanged_until_deleted_and_readded() {
    let mut db = populated();
    let rows: Vec<_> = (1..=15)
        .map(|i| note("a", &format!("extra{i}"), i, "extra"))
        .collect();
    let receipt = Default::default();
    assert_eq!(
        db.commit_ingestion("a", &rows, &receipt, at(100), None)
            .unwrap(),
        15
    );
    db.delete_source("a").unwrap();
    db.save_source(&source("a", &["leaf"])).unwrap();
    assert_eq!(
        db.commit_ingestion("a", &rows, &receipt, at(101), None)
            .unwrap(),
        0
    );
    assert_eq!(db.feed(&search("extra")).unwrap().rows.len(), 5);
}

#[test]
fn initial_daily_note_reopens_when_it_grows() {
    let mut catalog = defaults();
    let id = "daily";
    let mut grouped = source(id, &["leaf"]);
    grouped.product_filter = Some(ProductFilter {
        group_daily: true,
        ..Default::default()
    });
    catalog.sources.push(grouped);
    let mut db = Database::in_memory(&catalog, at(0)).unwrap();
    let mut daily = note(id, "https://example.org/news#2026-12-18", 1, "Daily");
    daily.body_markdown = "- First bullet".into();
    let receipt = Default::default();
    db.commit_ingestion(id, std::slice::from_ref(&daily), &receipt, at(100), None)
        .unwrap();
    assert_eq!(db.unread_counts().unwrap().total_unread, 0);
    // A correction makes it longer, but is not news.
    daily.body_markdown.push_str(", corrected");
    daily.body_plain.push_str(" corrected");
    assert_eq!(
        db.commit_ingestion(id, std::slice::from_ref(&daily), &receipt, at(101), None)
            .unwrap(),
        0
    );
    assert_eq!(db.unread_counts().unwrap().total_unread, 0);
    daily.body_markdown.push_str("\n- Another one");
    daily.body_plain.push_str(" another one");
    assert_eq!(
        db.commit_ingestion(id, std::slice::from_ref(&daily), &receipt, at(101), None)
            .unwrap(),
        1
    );
    assert_eq!(
        db.commit_ingestion(id, std::slice::from_ref(&daily), &receipt, at(102), None)
            .unwrap(),
        0
    );
    let feed = db.feed(&FeedFilter::default()).unwrap();
    db.mark_all_read(&feed.bound, at(103)).unwrap();
    daily.external_id = "changed".into();
    daily.content_hash = "different".into();
    daily.body_markdown.push_str("\n- Something new");
    daily.body_plain.push_str(" something new");
    assert_eq!(
        db.commit_ingestion(id, &[daily], &receipt, at(104), None)
            .unwrap(),
        1
    );
    assert_eq!(db.feed(&FeedFilter::default()).unwrap().rows.len(), 1);
    assert_eq!(db.unread_counts().unwrap().total_unread, 1);
}

#[test]
fn older_note_can_change_identity_below_baseline() {
    let mut db = Database::in_memory(&defaults(), at(0)).unwrap();
    let mut rows = [
        note("a", "old", 1, "Earlier"),
        note("a", "recent", 2, "Recent"),
    ];
    let receipt = Default::default();
    db.commit_ingestion("a", &rows, &receipt, at(3), None)
        .unwrap();
    rows[0].external_id = "renamed".into();
    assert_eq!(
        db.commit_ingestion("a", &rows, &receipt, at(4), None)
            .unwrap(),
        0
    );
    let feed = db.feed(&FeedFilter::default()).unwrap();
    assert_eq!(feed.rows.len(), 2);
    assert_eq!(feed.rows[1].external_id, "renamed");
    assert!(feed.rows[1].read_at.is_some());
}

#[test]
fn corrected_archive_date_retires_a_cached_estimate() {
    let now = "2026-12-20T12:00:00Z".parse().unwrap();
    let mut db = Database::in_memory(&defaults(), now).unwrap();
    let mut row = note("a", "tokenizer", 0, "Tokenizer playground");
    row.published_at = WireTimestamp(now);
    row.published_at_estimated = true;
    db.upsert_releases(std::slice::from_ref(&row), now).unwrap();
    row.published_at_estimated = false;
    row.published_at = "2024-12-30T00:00:00Z".parse().unwrap();
    db.commit_ingestion("a", &[row], &Default::default(), now, None)
        .unwrap();
    assert!(db.feed(&search("Tokenizer")).unwrap().rows.is_empty());
}

#[test]
fn first_sync_ids_hide_old_archive_but_not_out_of_order_arrivals() {
    let mut db = Database::in_memory(&defaults(), at(0)).unwrap();
    let mut rows = vec![
        note("a", "desktop", 14, "Desktop"),
        note("a", "old", 1, "Old"),
    ];
    db.commit_ingestion("a", &rows, &Default::default(), at(100), None)
        .unwrap();
    // Dated before the newest first-sync entry, yet never seen before.
    rows.push(note("a", "ios", 10, "iOS"));
    assert_eq!(
        db.commit_ingestion("a", &rows, &Default::default(), at(101), None)
            .unwrap(),
        1
    );
    let unread: Vec<_> = db
        .feed(&FeedFilter {
            unread_only: true,
            ..Default::default()
        })
        .unwrap()
        .rows
        .into_iter()
        .map(|r| r.title)
        .collect();
    assert_eq!(unread, ["iOS"]);
    // Entries already in the first-sync list stay hidden when they reappear.
    let mut db = Database::in_memory(&defaults(), at(0)).unwrap();
    let mut rows: Vec<_> = (1..=12)
        .map(|i| note("a", &i.to_string(), i, &format!("n{i}")))
        .collect();
    db.commit_ingestion("a", &rows, &Default::default(), at(100), None)
        .unwrap();
    rows.push(note("a", "13", 13, "n13"));
    db.commit_ingestion("a", &rows, &Default::default(), at(101), None)
        .unwrap();
    let feed = db.feed(&FeedFilter::default()).unwrap().rows;
    assert!(feed.iter().all(|r| r.title != "n1" && r.title != "n2"));
}

#[test]
fn a_new_parser_does_not_deliver_old_releases_as_news() {
    let mut db = Database::in_memory(&defaults(), at(0)).unwrap();
    let receipt = Default::default();
    // The old parser collapsed every entry into one shared id.
    db.commit_ingestion(
        "a",
        &[note("a", "page", 20, "One")],
        &receipt,
        at(100),
        None,
    )
    .unwrap();
    let mut rows: Vec<_> = (1..=20)
        .rev()
        .map(|i| note("a", &format!("page#{i}"), i, &format!("Note {i}")))
        .collect();
    rows.insert(0, note("a", "page#21", 21, "News"));
    let reparsed = diffwire_storage::Ingestion {
        reparsed: true,
        ..Default::default()
    };
    let commit =
        |db: &mut Database, receipt| db.commit_ingestion("a", &rows, receipt, at(101), None);
    assert_eq!(commit(&mut db, &reparsed).unwrap(), 1);
    assert_eq!(commit(&mut db, &receipt).unwrap(), 0);
}

#[test]
fn a_new_parser_finds_undated_news_by_its_place_in_the_list() {
    let mut db = Database::in_memory(&defaults(), at(0)).unwrap();
    let undated = |id: &str| {
        let mut row = note("a", id, 50, id);
        row.published_at_estimated = true;
        row
    };
    db.commit_ingestion("a", &[undated("1.8")], &Default::default(), at(100), None)
        .unwrap();
    let rows = ["2.0", "1.8", "1.7", "1.6"].map(undated);
    let reparsed = diffwire_storage::Ingestion {
        reparsed: true,
        ..Default::default()
    };
    assert_eq!(
        db.commit_ingestion("a", &rows, &reparsed, at(101), None)
            .unwrap(),
        1
    );
}

#[test]
fn a_release_keeps_its_identity_when_it_starts_or_stops_sharing_an_id() {
    let shared = |mut row: Release| {
        row.external_id = diffwire_storage::shared_id(&row);
        row
    };
    let (old, new) = (note("a", "page", 1, "Old"), note("a", "page", 9, "New"));
    let recent: Vec<_> = (10..=14)
        .map(|i| note("a", &format!("recent{i}"), i, "Recent"))
        .collect();
    let with = |extra: &[Release]| [recent.as_slice(), extra].concat();
    let receipt = Default::default();
    // The old entry is too far back to be stored on a first sync.
    let mut db = Database::in_memory(&defaults(), at(0)).unwrap();
    let mut commit = |rows: &[Release]| db.commit_ingestion("a", rows, &receipt, at(100), None);
    assert_eq!(commit(&with(std::slice::from_ref(&old))).unwrap(), 0);
    assert_eq!(
        commit(&with(&[shared(new), shared(old.clone())])).unwrap(),
        1
    );
    let mut db = Database::in_memory(&defaults(), at(0)).unwrap();
    let mut commit = |rows: &[Release]| db.commit_ingestion("a", rows, &receipt, at(100), None);
    let other = note("a", "page", 2, "Other");
    assert_eq!(
        commit(&with(&[shared(other), shared(old.clone())])).unwrap(),
        0
    );
    assert_eq!(commit(&with(&[old])).unwrap(), 0);
}

#[test]
fn a_new_parser_keeps_news_dated_before_the_previous_note() {
    let mut db = Database::in_memory(&defaults(), at(0)).unwrap();
    let previous = note("a", "17", 20, "December 17");
    db.commit_ingestion(
        "a",
        std::slice::from_ref(&previous),
        &Default::default(),
        at(100),
        None,
    )
    .unwrap();
    let rows = [
        note("a", "18", 15, "December 18"),
        previous,
        note("a", "16", 10, "December 16"),
    ];
    let reparsed = diffwire_storage::Ingestion {
        reparsed: true,
        ..Default::default()
    };
    assert_eq!(
        db.commit_ingestion("a", &rows, &reparsed, at(101), None)
            .unwrap(),
        1
    );
}

#[test]
fn a_renamed_release_leaves_its_old_id_free() {
    let mut db = Database::in_memory(&defaults(), at(0)).unwrap();
    let mut commit =
        |row: Release| db.commit_ingestion("a", &[row], &Default::default(), at(100), None);
    commit(note("a", "first", 5, "First")).unwrap();
    commit(note("a", "x", 10, "One")).unwrap();
    // The publisher moves the note to another anchor, then uses the first again.
    commit(note("a", "y", 10, "One")).unwrap();
    assert_eq!(commit(note("a", "x", 20, "Two")).unwrap(), 1);
    assert_eq!(commit(note("a", "x", 20, "Two, edited")).unwrap(), 0);
    let ids: std::collections::HashSet<_> = db
        .feed(&Default::default())
        .unwrap()
        .rows
        .into_iter()
        .map(|row| row.id)
        .collect();
    assert_eq!(ids.len(), 3);
}

#[test]
fn a_daily_note_that_may_be_cut_short_never_shrinks() {
    let mut catalog = defaults();
    let mut grouped = source("daily", &["leaf"]);
    grouped.adapter = diffwire_core::Adapter::HtmlScraper;
    grouped.selectors = Some(diffwire_core::HtmlSelectors {
        entry: "article".into(),
        title: "h2".into(),
        body: "p".into(),
        date: None,
        link: None,
        version: None,
        split_heading: None,
    });
    grouped.product_filter = Some(ProductFilter {
        group_daily: true,
        ..Default::default()
    });
    catalog.sources.push(grouped);
    let mut db = Database::in_memory(&catalog, at(0)).unwrap();
    let mut commit = |body: &str, partial: bool| {
        let mut row = note("daily", "2026-12-18", 1, "December 18, 2026");
        row.body_markdown = body
            .split(' ')
            .map(|post| format!("### [{post}](https://example.org/{post})\n\n"))
            .collect();
        row.body_plain = body.into();
        let receipt = diffwire_storage::Ingestion {
            partial_days: partial
                .then(|| row.external_id.clone())
                .into_iter()
                .collect(),
            ..Default::default()
        };
        let new = db
            .commit_ingestion("daily", &[row], &receipt, at(100), None)
            .unwrap();
        let rows = db.feed(&Default::default()).unwrap().rows;
        (new, rows[0].excerpt.clone(), rows[0].read_at.is_none())
    };
    assert_eq!(commit("one two", true), (0, "one two".into(), false));
    assert_eq!(commit("two", true), (0, "one two".into(), false));
    // The page lists the whole day, so the post was withdrawn.
    assert_eq!(commit("two", false), (0, "two".into(), false));
    assert_eq!(commit("two three", true), (1, "two three".into(), true));
}

#[test]
fn an_expired_undated_note_does_not_return_as_news() {
    let mut db = Database::in_memory(&defaults(), at(0)).unwrap();
    let start: jiff::Timestamp = "2025-01-01T00:00:00Z".parse().unwrap();
    let later: jiff::Timestamp = "2026-06-01T00:00:00Z".parse().unwrap();
    let undated = |id: &str, now| Release {
        published_at: WireTimestamp(now),
        published_at_estimated: true,
        ..note("a", id, 0, id)
    };
    let receipt = Default::default();
    db.commit_ingestion("a", &[undated("one", start)], &receipt, start, None)
        .unwrap();
    let both = |now| [undated("two", now), undated("one", now)];
    let commit = |db: &mut Database, now| {
        db.commit_ingestion("a", &both(now), &receipt, now, None)
            .unwrap()
    };
    assert_eq!(commit(&mut db, start), 1);
    assert_eq!(db.prune_expired(later).unwrap(), 2);
    assert_eq!(commit(&mut db, later), 0);
    assert!(db.feed(&Default::default()).unwrap().rows.is_empty());
}

#[test]
fn late_arrivals_are_counted_wherever_they_sort() {
    let mut db = Database::in_memory(&defaults(), at(0)).unwrap();
    db.upsert_releases(
        &[
            note("a", "first", 50, "First"),
            note("a", "read", 40, "Read"),
        ],
        at(100),
    )
    .unwrap();
    let unread = FeedFilter {
        unread_only: true,
        ..Default::default()
    };
    let bound = db.feed(&unread).unwrap().bound;
    assert_eq!(db.count_newer(&bound).unwrap(), 0);
    // An edit is not an arrival.
    db.upsert_releases(&[note("a", "first", 50, "Edited")], at(101))
        .unwrap();
    assert_eq!(db.count_newer(&bound).unwrap(), 0);
    let mut hidden = note("a", "beta", 2, "Beta");
    hidden.channel = diffwire_core::ReleaseChannel::Beta;
    db.upsert_releases(&[note("a", "late", 1, "Late"), hidden], at(102))
        .unwrap();
    assert_eq!(db.count_newer(&bound).unwrap(), 1);
    let elsewhere = diffwire_core::FeedBound {
        filter: FeedFilter {
            source_id: Some("other".into()),
            ..Default::default()
        },
        ..bound
    };
    assert_eq!(db.count_newer(&elsewhere).unwrap(), 0);
}

/// `cargo test -p diffwire-storage --test feed hostile_refresh_timings -- --ignored --nocapture`
#[test]
#[ignore = "prints timings"]
fn hostile_refresh_timings() {
    let count = |name: &str, default: usize| {
        std::env::var(name).map_or(default, |value| value.parse().unwrap())
    };
    let (items, rounds) = (count("ITEMS", 3_000), count("ROUNDS", 5));
    for (shape, same_title) in [("same title and date", true), ("other titles", false)] {
        let mut db = Database::in_memory(&defaults(), at(0)).unwrap();
        db.commit_ingestion(
            "a",
            &[note("a", "1", 1, "First")],
            &Default::default(),
            at(1),
            None,
        )
        .unwrap();
        for round in 0..rounds {
            let time = at(100 + round as i64);
            let rows: Vec<_> = (0..items)
                .map(|item| {
                    let title = if same_title {
                        "Same".into()
                    } else {
                        format!("{round}-{item}")
                    };
                    let mut row = note("a", "https://publisher.example/notes", 50, &title);
                    row.fetched_at.0 = time;
                    row.body_plain = format!("Text {round}-{item} ").repeat(20);
                    row.body_markdown = row.body_plain.clone();
                    row.content_hash = format!("{round}-{item}");
                    row.external_id = diffwire_storage::repeat_id(&row);
                    row
                })
                .collect();
            let start = std::time::Instant::now();
            db.commit_ingestion("a", &rows, &Default::default(), time, None)
                .unwrap();
            println!("{shape}, refresh {round}: {:?}", start.elapsed());
        }
    }
}
