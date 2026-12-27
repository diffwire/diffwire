use diffwire_core::{ModelChange, ModelChangeKind};
#[cfg(windows)]
use {
    super::{AppState, OpenModels},
    jiff::Timestamp,
    std::sync::atomic::Ordering,
    tauri::{AppHandle, Manager},
    tauri_plugin_notification::NotificationExt,
    tauri_specta::Event,
};

#[cfg(windows)]
pub fn listen(app: &AppHandle) {
    let handle = app.clone();
    let listening = app.notification().on_action(move |_| {
        crate::startup::focus_main_window(&handle);
        if let Err(error) = OpenModels.emit(&handle) {
            tracing::warn!(%error, "Could not open Models");
        }
    });
    if let Err(error) = listening {
        tracing::warn!(%error, "Clicks on notifications are ignored");
    }
}

#[cfg(windows)]
pub async fn after_refresh(app: &AppHandle, state: &AppState) {
    // Claim even when the user is looking at Models. The log stays unseen.
    let Ok(group) = state
        .query(|db| db.take_model_notifications(Timestamp::now()))
        .await
    else {
        return;
    };
    if group.is_empty() {
        return;
    }
    let focused = app
        .get_webview_window("main")
        .is_some_and(|window| window.is_focused().unwrap_or(false));
    if let Some(body) = message(&group, focused, state.models_open.load(Ordering::Relaxed))
        && let Err(error) = app.notification().builder().body(body).show()
    {
        tracing::warn!(%error, "Could not show model updates");
    }
}

fn message(group: &[ModelChange], focused: bool, models_open: bool) -> Option<String> {
    if group.is_empty() || (focused && models_open) {
        return None;
    }
    let [item] = group else {
        return Some(format!("{} updates to models you watch", group.len()));
    };
    let detail = match &item.change {
        ModelChangeKind::NewRumour => "new rumour".to_owned(),
        ModelChangeKind::RatingChanged { to, .. } => format!("now {to:?}"),
        ModelChangeKind::TimingChanged { .. } => "timing changed".to_owned(),
        ModelChangeKind::NewDenial { .. } => "new denial".to_owned(),
        ModelChangeKind::Released { .. } => "released".to_owned(),
    };
    let name = item.name.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut short: String = name.chars().take(80).collect();
    if short.len() < name.len() {
        short.push('…');
    }
    Some(format!("{short}: {detail}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use diffwire_core::{RumourRating, WireTimestamp};

    fn change(change: ModelChangeKind) -> ModelChange {
        ModelChange {
            id: "1".into(),
            at: WireTimestamp(jiff::Timestamp::UNIX_EPOCH),
            lab: "test".into(),
            key: "test 2".into(),
            name: "Test 2".into(),
            seen: false,
            change,
        }
    }

    #[test]
    fn one_message_per_check() {
        let rating = change(ModelChangeKind::RatingChanged {
            from: RumourRating::Strong,
            to: RumourRating::Confirmed,
        });
        let release = change(ModelChangeKind::Released { rumour_ids: vec![] });
        assert_eq!(
            message(std::slice::from_ref(&rating), false, true).as_deref(),
            Some("Test 2: now Confirmed")
        );
        assert_eq!(
            message(std::slice::from_ref(&release), true, false).as_deref(),
            Some("Test 2: released")
        );
        assert_eq!(
            message(&[rating, release], false, false).as_deref(),
            Some("2 updates to models you watch")
        );
    }

    #[test]
    fn quiet_when_empty_or_looking_at_models() {
        assert_eq!(message(&[], false, false), None);
        assert_eq!(
            message(&[change(ModelChangeKind::NewRumour)], true, true),
            None
        );
    }
}
