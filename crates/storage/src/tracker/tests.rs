use super::{TrackerUpdate::*, *};
use diffwire_core::{
    Catalog, Evidence, EvidenceKind, Expected, ModelChange, ModelChangeKind::*, ModelNotifications,
    ModelWatch, RumourRating, Settings,
};
use jiff::{
    SignedDuration, ToSpan,
    civil::{Date, date},
};

const TODAY: Date = date(2026, 12, 27);

fn at(minute: i64) -> Timestamp {
    "2026-12-27T00:00:00Z".parse::<Timestamp>().unwrap() + SignedDuration::from_mins(minute)
}

fn settings() -> Settings {
    Settings {
        track_models: TrackModels::On,
        ..Settings::default()
    }
}

fn database() -> Database {
    let mut db = Database::in_memory(&Catalog::default(), at(0)).unwrap();
    db.save_settings(&settings()).unwrap();
    db
}

fn downloaded<T>(items: Vec<T>) -> TrackerUpdate<T> {
    Downloaded(
        items,
        HttpCache {
            etag: Some("\"1\"".into()),
            last_modified: None,
        },
    )
}

fn save(db: &mut Database, models: Vec<ModelListing>, rumours: Vec<Rumour>) {
    db.save_tracker_refresh(downloaded(models), downloaded(rumours), "1", at(1))
        .unwrap();
}

fn log(db: &Database) -> Vec<ModelChange> {
    db.model_changes(at(1)).unwrap()
}

fn rumour(name: &str) -> Rumour {
    Rumour {
        id: name.into(),
        lab: "acme".into(),
        name: name.into(),
        released_as: None,
        summary: "A model".into(),
        expected: None,
        checked: TODAY,
        evidence: vec![Evidence {
            kind: EvidenceKind::Claim,
            who: "Jo".into(),
            text: "Soon".into(),
            date: TODAY - 5.days(),
            url: "https://example.org/one".into(),
        }],
    }
}

fn release(name: &str, released: Date) -> ModelListing {
    ModelListing {
        lab: "acme".into(),
        name: name.into(),
        released,
        open_weights: false,
        preview: false,
        retired: false,
    }
}

fn watch(key: Option<&str>) -> ModelWatch {
    ModelWatch {
        lab: "acme".into(),
        key: key.map(str::to_owned),
    }
}

#[test]
fn tracker_checks_keep_saved_items_on_error_and_shorten_long_messages() {
    let mut db = database();
    save(&mut db, vec![], vec![rumour("A")]);
    let long = "x".repeat(MAX_MESSAGE_BYTES + 200);
    db.save_tracker_refresh(Skipped, Failed(long), "1", at(2))
        .unwrap();
    let check = db.tracker_check(TrackerList::Rumours).unwrap();
    assert_eq!(check.checked_at, Some(at(2)));
    assert_eq!(check.success_at, Some(at(1)));
    assert_eq!(
        check.error.as_deref().map(str::len),
        Some(MAX_MESSAGE_BYTES)
    );
    assert_eq!(
        db.tracker_items::<Rumour>(TrackerList::Rumours).unwrap(),
        [rumour("A")]
    );

    db.save_tracker_refresh(Skipped, NotModified, "1", at(3))
        .unwrap();
    let check = db.tracker_check(TrackerList::Rumours).unwrap();
    assert_eq!(check.success_at, Some(at(3)));
    assert_eq!(check.error, None);
    assert!(log(&db).is_empty());
}

#[test]
fn baselines_are_independent_and_a_failure_does_not_count() {
    let mut db = database();
    db.save_tracker_refresh(
        Failed("offline".into()),
        downloaded(vec![rumour("A")]),
        "1",
        at(0),
    )
    .unwrap();
    save(
        &mut db,
        vec![release("A", TODAY)],
        vec![rumour("A"), rumour("B")],
    );
    let changes = log(&db);
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].name, "B");
    assert_eq!(changes[0].change, NewRumour);
    assert!(!changes[0].seen);
}

#[test]
fn rating_timing_and_new_denials_are_news_but_copy_edits_and_removals_are_quiet() {
    let mut db = database();
    let mut a = rumour("A");
    let b = rumour("B");
    save(&mut db, vec![], vec![a.clone(), b.clone()]);
    a.evidence[0].kind = EvidenceKind::Sighting;
    let denial = Evidence {
        kind: EvidenceKind::Denial,
        url: "https://example.org/no".into(),
        ..a.evidence[0].clone()
    };
    a.evidence.push(denial.clone());
    a.expected = Some(Expected {
        text: "Next week".into(),
        who: "Jo".into(),
        by: Some(TODAY),
    });
    save(&mut db, vec![], vec![a.clone(), b.clone()]);
    let changes = log(&db);
    assert_eq!(changes.len(), 3);
    assert_eq!(
        changes[2].change,
        RatingChanged {
            from: RumourRating::Weak,
            to: RumourRating::Strong
        }
    );
    assert_eq!(
        changes[1].change,
        TimingChanged {
            from: None,
            to: a.expected.clone()
        }
    );
    assert_eq!(changes[0].change, NewDenial { evidence: denial });
    a.evidence.reverse();
    a.evidence[0].text = "Reworded".into();
    a.summary.push_str(" again");
    a.checked = TODAY + 1.day();
    save(&mut db, vec![], vec![b, a.clone()]);
    save(&mut db, vec![], vec![a.clone()]);
    assert_eq!(log(&db), changes);
    let old = a.expected.take();
    save(&mut db, vec![], vec![a]);
    assert_eq!(
        log(&db)[0].change,
        TimingChanged {
            from: old,
            to: None
        }
    );
}

#[test]
fn only_new_recent_releases_count_even_if_a_model_disappears_and_returns() {
    let mut db = database();
    let mut old = release("Old", TODAY);
    save(&mut db, vec![old.clone()], vec![]);
    old.retired = true;
    old.released = TODAY - 2.days();
    let mut items = vec![
        old.clone(),
        release("A-2", TODAY - 30.days()),
        release("B", TODAY - 31.days()),
        release("C", TODAY + 1.day()),
    ];
    save(&mut db, items.clone(), vec![]);
    let changes = log(&db);
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].name, "A-2");
    assert_eq!(changes[0].change, Released { rumour_ids: vec![] });
    save(&mut db, vec![], vec![]);
    items[1].name = "a 2".into();
    items[2].released = TODAY;
    items.reverse();
    save(&mut db, items, vec![]);
    assert_eq!(log(&db), changes);
}

#[test]
fn one_release_settles_both_rumours_and_carries_their_watches_and_history() {
    let mut db = database();
    let mut prefs = settings();
    prefs.model_notifications = ModelNotifications::On;
    db.save_settings(&prefs).unwrap();
    save(&mut db, vec![], vec![]);
    let mut a = rumour("Secret-1");
    let b = rumour("Final");
    save(&mut db, vec![], vec![a.clone(), b.clone()]);
    db.set_model_watch(&watch(Some("SECRET 1")), true).unwrap();
    db.set_model_watch(&watch(Some("final")), true).unwrap();
    a.released_as = Some("FINAL".into());
    a.evidence[0].kind = EvidenceKind::Official;
    save(&mut db, vec![release("Final", TODAY)], vec![a, b]);
    let changes = log(&db);
    assert_eq!(changes.len(), 3);
    assert_eq!(
        changes[0].change,
        Released {
            rumour_ids: vec!["Secret-1".into(), "Final".into()]
        }
    );
    assert!(changes.iter().all(|change| change.key == "final"));
    assert_eq!(db.model_watches().unwrap(), [watch(Some("final"))]);
    assert_eq!(db.take_model_notifications(at(1)).unwrap(), changes[..1]);
    db.mark_model_changes_seen(&changes[0].id, Some(("acme", "Final")))
        .unwrap();
    assert!(log(&db).iter().all(|change| change.seen));
    db.set_model_watch(&watch(Some("Final")), false).unwrap();
    assert!(db.model_watches().unwrap().is_empty());
}

#[test]
fn a_window_showing_the_old_name_can_mark_its_changes_and_watch_the_release() {
    let mut db = database();
    save(&mut db, vec![], vec![]);
    let mut a = rumour("Secret");
    save(&mut db, vec![], vec![a.clone()]);
    let bound = log(&db)[0].id.clone();
    a.released_as = Some("Final".into());
    save(&mut db, vec![release("Final", TODAY)], vec![a]);
    db.mark_model_changes_seen(&bound, Some(("acme", "secret")))
        .unwrap();
    let changes = log(&db);
    assert!(changes[1].seen && !changes[0].seen);
    db.set_model_watch(&watch(Some("secret")), true).unwrap();
    assert_eq!(db.model_watches().unwrap(), [watch(Some("final"))]);
    db.set_model_watch(&watch(Some("secret")), false).unwrap();
    assert!(db.model_watches().unwrap().is_empty());
}

#[test]
fn an_active_rumour_can_settle_against_a_recent_baseline_release() {
    let mut db = database();
    let mut a = rumour("Secret");
    save(&mut db, vec![release("Final", TODAY)], vec![a.clone()]);
    a.released_as = Some("Final".into());
    db.save_tracker_refresh(NotModified, downloaded(vec![a.clone()]), "1", at(2))
        .unwrap();
    let changes = log(&db);
    assert_eq!(changes.len(), 1);
    assert_eq!(
        changes[0].change,
        Released {
            rumour_ids: vec!["Secret".into()]
        }
    );
    a.summary.push_str(" again");
    save(&mut db, vec![release("Final", TODAY)], vec![a]);
    assert_eq!(log(&db), changes);
}

#[test]
fn learning_the_final_name_later_links_the_existing_change_without_announcing_it_again() {
    let mut db = database();
    let mut a = rumour("Secret");
    save(&mut db, vec![], vec![a.clone()]);
    db.set_model_watch(&watch(Some("Secret")), true).unwrap();
    save(&mut db, vec![release("Final", TODAY)], vec![a.clone()]);
    let id = log(&db)[0].id.clone();
    db.mark_model_changes_seen(&id, None).unwrap();
    a.released_as = Some("Final".into());
    db.save_tracker_refresh(NotModified, downloaded(vec![a]), "1", at(2))
        .unwrap();
    let changes = log(&db);
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].id, id);
    assert!(changes[0].seen);
    assert_eq!(
        changes[0].change,
        Released {
            rumour_ids: vec!["Secret".into()]
        }
    );
    assert_eq!(db.model_watches().unwrap(), [watch(Some("final"))]);
}

#[test]
fn mark_one_and_mark_all_stop_at_the_windows_bound_even_at_the_same_timestamp() {
    let mut db = database();
    save(&mut db, vec![], vec![]);
    let mut a = rumour("A");
    let b = rumour("B");
    let other = Rumour {
        id: "other".into(),
        lab: "other".into(),
        ..a.clone()
    };
    save(&mut db, vec![], vec![a.clone(), b.clone(), other.clone()]);
    let bound = log(&db)[0].id.clone();
    a.evidence[0].kind = EvidenceKind::Official;
    save(&mut db, vec![], vec![a, b, other]);
    let seen = |db: &Database| log(db).iter().map(|c| c.seen).collect::<Vec<_>>();
    db.mark_model_changes_seen(&bound, Some(("acme", "a")))
        .unwrap();
    assert_eq!(seen(&db), [false, false, false, true]);
    db.mark_model_changes_seen(&bound, None).unwrap();
    assert_eq!(seen(&db), [false, true, true, true]);
    assert!(db.mark_model_changes_seen("bad", None).is_err());
}

#[test]
fn a_failed_save_rolls_back_both_lists_the_log_and_the_release_identity() {
    let mut db = database();
    save(&mut db, vec![], vec![rumour("A")]);
    db.0.execute_batch(
        "CREATE TRIGGER fail BEFORE UPDATE ON tracker_lists WHEN NEW.name='rumours'
         BEGIN SELECT RAISE(ABORT,'disk full'); END;",
    )
    .unwrap();
    let update = |db: &mut Database| {
        db.save_tracker_refresh(
            downloaded(vec![release("A", TODAY)]),
            downloaded(vec![rumour("A"), rumour("B")]),
            "1",
            at(2),
        )
    };
    assert!(update(&mut db).is_err());
    assert!(log(&db).is_empty());
    assert!(
        db.tracker_items::<ModelListing>(TrackerList::Released)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        db.tracker_check(TrackerList::Released).unwrap().success_at,
        Some(at(1))
    );
    assert_eq!(
        db.tracker_items::<Rumour>(TrackerList::Rumours)
            .unwrap()
            .len(),
        1
    );
    db.0.execute_batch("DROP TRIGGER fail").unwrap();
    update(&mut db).unwrap();
    assert_eq!(log(&db).len(), 2);
}

#[test]
fn retention_limits_count_and_age_without_reusing_ids_or_repeating_a_release() {
    let mut db = database();
    save(&mut db, vec![], vec![]);
    let items = (0..201).map(|i| rumour(&format!("Model {i}"))).collect();
    save(&mut db, vec![release("Old", TODAY)], items);
    let changes = log(&db);
    assert_eq!(changes.len(), 200);
    assert_eq!(changes.last().unwrap().name, "Model 2");
    let later = at(1) + SignedDuration::from_hours(90 * 24);
    assert_eq!(db.model_changes(later).unwrap().len(), 200);
    let later = later + SignedDuration::from_secs(1);
    assert!(db.model_changes(later).unwrap().is_empty());
    db.save_tracker_refresh(downloaded(vec![]), downloaded(vec![]), "1", later)
        .unwrap();
    assert!(log(&db).is_empty());
    db.save_tracker_refresh(
        downloaded(vec![release("Old", TODAY + 90.days())]),
        downloaded(vec![rumour("New")]),
        "1",
        later,
    )
    .unwrap();
    db.mark_model_changes_seen(&changes[0].id, None).unwrap();
    let changes = db.model_changes(later).unwrap();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].name, "New");
    assert!(!changes[0].seen);
}

#[test]
fn switching_tracking_back_on_keeps_history_and_watches_but_rebaselines_each_list() {
    let mut db = database();
    save(&mut db, vec![], vec![]);
    save(&mut db, vec![], vec![rumour("A")]);
    let previous = log(&db);
    db.set_model_watch(&watch(None), true).unwrap();
    db.save_settings(&Settings::default()).unwrap();
    save(&mut db, vec![release("In flight", TODAY)], vec![]);
    assert_eq!(
        db.tracker_items::<Rumour>(TrackerList::Rumours).unwrap(),
        [rumour("A")]
    );
    db.save_settings(&settings()).unwrap();
    let check = db.tracker_check(TrackerList::Rumours).unwrap();
    assert!(check.reader.is_none() && check.checked_at.is_none());
    db.save_tracker_refresh(
        Failed("offline".into()),
        downloaded(vec![rumour("B")]),
        "1",
        at(2),
    )
    .unwrap();
    db.save_tracker_refresh(
        downloaded(vec![release("A", TODAY)]),
        NotModified,
        "1",
        at(3),
    )
    .unwrap();
    assert_eq!(log(&db), previous);
    assert_eq!(db.model_watches().unwrap(), [watch(None)]);
    save(
        &mut db,
        vec![release("A", TODAY)],
        vec![rumour("B"), rumour("C")],
    );
    assert_eq!(log(&db).len(), 2);
}

#[test]
fn notifications_are_one_group_of_new_unseen_watched_changes_even_after_reopening() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tracker.db");
    let mut db = Database::open(&path, at(0)).unwrap();
    assert_eq!(
        db.settings().unwrap().model_notifications,
        ModelNotifications::Off
    );
    db.save_settings(&settings()).unwrap();
    let lab = ModelWatch {
        lab: "other".into(),
        key: None,
    };
    db.set_model_watch(&lab, true).unwrap();
    db.set_model_watch(&watch(Some("A")), true).unwrap();
    db.set_model_watch(&watch(Some("B")), true).unwrap();
    save(&mut db, vec![], vec![]);
    save(&mut db, vec![], vec![rumour("A")]);
    let prefs = Settings {
        model_notifications: ModelNotifications::On,
        ..settings()
    };
    db.save_settings(&prefs).unwrap();
    assert!(db.take_model_notifications(at(1)).unwrap().is_empty());

    let mut a = rumour("A");
    a.released_as = Some("Final".into());
    let other = Rumour {
        lab: "other".into(),
        ..rumour("Other")
    };
    save(
        &mut db,
        vec![release("Final", TODAY)],
        vec![a, rumour("B"), rumour("C"), other],
    );
    let bound = &log(&db)[0].id;
    db.mark_model_changes_seen(bound, Some(("acme", "B")))
        .unwrap();
    db.set_model_watch(&watch(Some("C")), true).unwrap();
    drop(db);
    let mut db = Database::open(&path, at(2)).unwrap();
    assert_eq!(db.settings().unwrap(), prefs);
    assert!(db.model_watches().unwrap().contains(&watch(Some("final"))));
    let group = db.take_model_notifications(at(2)).unwrap();
    assert_eq!(
        group.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
        ["Final", "Other"]
    );
    assert!(db.take_model_notifications(at(2)).unwrap().is_empty());
    drop(db);
    let mut db = Database::open(&path, at(3)).unwrap();
    assert!(db.take_model_notifications(at(3)).unwrap().is_empty());
    assert!(!log(&db)[0].seen);
    save(&mut db, vec![], vec![]);
    save(&mut db, vec![release("Final", TODAY)], vec![]);
    assert!(db.take_model_notifications(at(3)).unwrap().is_empty());
    db.set_model_watch(&lab, false).unwrap();
    assert!(!db.model_watches().unwrap().contains(&lab));
}

#[test]
fn a_new_refresh_or_unwatching_or_disabling_notifications_clears_pending_news() {
    let mut db = database();
    db.save_settings(&Settings {
        model_notifications: ModelNotifications::On,
        ..settings()
    })
    .unwrap();
    db.set_model_watch(&watch(None), true).unwrap();
    save(&mut db, vec![], vec![]);
    save(&mut db, vec![], vec![rumour("A")]);
    save(&mut db, vec![], vec![rumour("B")]);
    let group = db.take_model_notifications(at(1)).unwrap();
    assert_eq!(group.len(), 1);
    assert_eq!(group[0].name, "B");
    save(&mut db, vec![], vec![rumour("C")]);
    db.set_model_watch(&watch(None), false).unwrap();
    assert!(db.take_model_notifications(at(1)).unwrap().is_empty());
    db.set_model_watch(&watch(None), true).unwrap();
    save(&mut db, vec![], vec![rumour("D")]);
    db.save_settings(&settings()).unwrap();
    assert!(db.take_model_notifications(at(1)).unwrap().is_empty());
}
