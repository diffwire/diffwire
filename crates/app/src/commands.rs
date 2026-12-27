mod manage;
#[cfg(any(windows, test))]
pub mod notifications;
mod update;
use diffwire_core::{
    Catalog, DiscoverResult, FeedBound, FeedCursor, FeedFilter, FeedSnapshot, ModelTracker,
    ModelWatch, Release, Settings, SourceHealthStatus, SyncState, TidyNotes, UnreadCounts,
    WireTimestamp, https_url, sync::Decision,
};
use diffwire_sources::{Event as Progress, RefreshService};
use diffwire_storage::Database;
use jiff::Timestamp;
use manage::*;
use serde::Serialize;
use specta::Type;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use tauri::{AppHandle, Manager, State};
use tauri_plugin_opener::OpenerExt;
use tauri_specta::{Event, collect_commands, collect_events};
use tokio::sync::watch;
use update::*;

pub struct AppState {
    pub db: Arc<Mutex<Database>>,
    pub refresh: RefreshService,
    /// Sending also makes the scheduler look again at when sources are due.
    pub interval: watch::Sender<diffwire_core::PollInterval>,
    pub update_checks: watch::Sender<diffwire_core::UpdateChecks>,
    pub next_poll: Arc<Mutex<Option<Timestamp>>>,
    pub activity: tokio::sync::RwLock<()>,
    /// Set once the UI knows when the previous visit was.
    pub visited: AtomicBool,
    pub models_open: AtomicBool,
}

pub fn set_next_poll(slot: &Mutex<Option<Timestamp>>, delay: Option<std::time::Duration>) {
    let next = delay.and_then(|d| {
        let span = jiff::SignedDuration::try_from(d).ok()?;
        Timestamp::now().checked_add(span).ok()
    });
    if let Ok(mut guard) = slot.lock() {
        *guard = next;
    }
}

#[derive(Serialize, Type)]
struct CommandError {
    message: String,
    field: Option<String>,
}

impl CommandError {
    fn message(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            field: None,
        }
    }
}

fn failure(message: &str, error: impl std::fmt::Display) -> CommandError {
    tracing::error!(%error, "{message}");
    CommandError::message(message)
}
type Response<T> = Result<T, CommandError>;

impl AppState {
    async fn query<T: Send + 'static>(
        &self,
        operation: impl FnOnce(&mut Database) -> diffwire_storage::Result<T> + Send + 'static,
    ) -> Response<T> {
        let db = self.db.clone();
        tauri::async_runtime::spawn_blocking(move || {
            let mut db = db
                .lock()
                .map_err(|_| CommandError::message("Please restart to reopen the cache."))?;
            operation(&mut db).map_err(|error| match error {
                diffwire_storage::Error::Domain(diffwire_core::AppError::SourceField {
                    field,
                    reason,
                    ..
                }) => CommandError {
                    field: Some(field.to_owned()),
                    message: reason,
                },
                diffwire_storage::Error::Domain(error) => CommandError::message(error.to_string()),
                other => failure("Could not access saved notes. Please try again.", other),
            })
        })
        .await
        .map_err(|error| failure("The database task stopped.", error))?
    }
}

#[derive(Clone, Serialize, Type, Event)]
#[serde(tag = "phase", rename_all = "snake_case")]
pub enum SyncEvent {
    Started {
        source_ids: Vec<String>,
    },
    /// A manual refresh left this source out because it was just checked.
    RecentlyChecked,
    Checking {
        source_id: String,
    },
    Checked {
        source_id: String,
        status: SourceHealthStatus,
        new_count: u32,
        error: Option<String>,
    },
    Failed {
        source_id: String,
        error: String,
    },
    Completed {
        error: Option<String>,
    },
}

#[derive(Clone, Serialize, Type, Event)]
struct UnreadChanged;

/// The model tracker checked its lists.
#[derive(Clone, Serialize, Type, Event)]
struct ModelsChecked;

/// A click on a model notification.
#[derive(Clone, Serialize, Type, Event)]
struct OpenModels;

#[tauri::command]
fn set_models_open(open: bool, state: State<'_, AppState>) {
    state.models_open.store(open, Ordering::Relaxed);
}

pub fn forward(app: &AppHandle, progress: Progress) {
    let event = match progress {
        Progress::Started(source_ids) => SyncEvent::Started { source_ids },
        Progress::Checking(source_id) => SyncEvent::Checking { source_id },
        Progress::Checked {
            source_id,
            status,
            new_count,
            error,
        } => SyncEvent::Checked {
            source_id,
            status,
            new_count: u32::try_from(new_count).unwrap_or(u32::MAX),
            error,
        },
        Progress::Failed { source_id, error } => SyncEvent::Failed { source_id, error },
        Progress::Completed { error } => SyncEvent::Completed { error },
        Progress::Skipped(_, Decision::RecentlyChecked) => SyncEvent::RecentlyChecked,
        Progress::Skipped(..) => return,
    };
    if matches!(
        event,
        SyncEvent::Checked {
            status: SourceHealthStatus::Ok,
            ..
        } | SyncEvent::Completed { .. }
    ) {
        notify(app);
    }
    if let Err(error) = event.emit(app) {
        tracing::warn!(%error,"Progress delivery failed");
    }
}
fn notify(app: &AppHandle) {
    if let Err(error) = UnreadChanged.emit(app) {
        tracing::warn!(%error,"Count notification failed");
    }
}

#[tauri::command]
async fn feed(
    filter: FeedFilter,
    cursor: Option<FeedCursor>,
    state: State<'_, AppState>,
) -> Response<FeedSnapshot> {
    state
        .query(move |db| db.feed_page(&filter, cursor.as_ref(), Database::PAGE_SIZE))
        .await
}

#[derive(Serialize, Type)]
struct ReleaseDetail {
    id: String,
    release: Release,
    official: bool,
    tidy: TidyNotes,
}

#[tauri::command]
async fn get_release(id: String, state: State<'_, AppState>) -> Response<ReleaseDetail> {
    let (stored, official, source_name) = state
        .query(move |db| {
            let stored = db.get_release(&id)?;
            let official = db.is_official_release(&id)?;
            let source_name = db.source_name(&stored.release.source_id)?;
            Ok((stored, official, source_name))
        })
        .await?;
    let tidy = state.refresh.tidy(&stored.release, source_name).await;
    Ok(ReleaseDetail {
        id: stored.id,
        release: stored.release,
        official,
        tidy,
    })
}

#[tauri::command]
async fn catalog(state: State<'_, AppState>) -> Response<Catalog> {
    state.query(|db| db.catalog()).await
}

#[tauri::command]
async fn unread_counts(state: State<'_, AppState>) -> Response<UnreadCounts> {
    state.query(|db| db.unread_counts()).await
}

#[tauri::command]
async fn set_release_read(
    id: String,
    read: bool,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Response<()> {
    if state
        .query(move |db| db.set_release_read(&id, read, Timestamp::now()))
        .await?
    {
        notify(&app);
    }
    Ok(())
}

/// Counts the view's releases that arrived after it was opened, wherever they sort.
#[tauri::command]
async fn count_newer(bound: FeedBound, state: State<'_, AppState>) -> Response<u32> {
    state.query(move |db| db.count_newer(&bound)).await
}

#[tauri::command]
async fn count_unread(bound: FeedBound, state: State<'_, AppState>) -> Response<u32> {
    state.query(move |db| db.count_unread(&bound)).await
}

#[tauri::command]
async fn mark_all_read(
    bound: FeedBound,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Response<()> {
    if state
        .query(move |db| db.mark_all_read(&bound, Timestamp::now()))
        .await?
        > 0
    {
        notify(&app);
    }
    Ok(())
}

#[derive(Serialize, Type)]
struct Health {
    checked: Option<WireTimestamp>,
    next_check: Option<WireTimestamp>,
    sources: Vec<SyncState>,
    targets: Vec<String>,
}

#[tauri::command]
async fn sync_states(category_id: Option<String>, state: State<'_, AppState>) -> Response<Health> {
    let next_check = state
        .next_poll
        .lock()
        .ok()
        .and_then(|guard| *guard)
        .map(WireTimestamp);
    state
        .query(move |db| {
            Ok(Health {
                targets: db
                    .refresh_targets(category_id.as_deref())?
                    .into_iter()
                    .collect(),
                checked: db.global_last_checked()?.map(WireTimestamp),
                next_check,
                sources: db.sync_states()?,
            })
        })
        .await
}

/// The user stopped looking, so everything that arrived until then counts as seen.
pub fn end_visit(app: &AppHandle, at: Timestamp) {
    if let Some(state) = app.try_state::<AppState>()
        && state.visited.load(Ordering::Acquire)
        && let Ok(mut db) = state.db.lock()
        && let Err(error) = db.set_last_visit(at)
    {
        tracing::warn!(%error, "Could not record the visit");
    }
}

/// Starts a visit, and returns when the previous one ended.
#[tauri::command]
async fn visit(state: State<'_, AppState>) -> Response<Option<WireTimestamp>> {
    let previous = state
        .query(|db| {
            let previous = db.last_visit()?;
            db.set_last_visit(Timestamp::now())?;
            Ok(previous.map(WireTimestamp))
        })
        .await?;
    state.visited.store(true, Ordering::Release);
    Ok(previous)
}

#[derive(Serialize, Type)]
struct Preferences {
    settings: Settings,
    dwell_ms: Option<u32>,
    onboarding_complete: bool,
}
impl Preferences {
    fn new(settings: Settings, onboarding_complete: bool) -> Self {
        Self {
            settings,
            dwell_ms: settings
                .mark_read_mode
                .delay()
                .map(|delay| delay.as_millis() as u32),
            onboarding_complete,
        }
    }
}
#[tauri::command]
async fn get_settings(state: State<'_, AppState>) -> Response<Preferences> {
    state
        .query(|db| Ok(Preferences::new(db.settings()?, db.onboarding_complete()?)))
        .await
}
/// Wake a scheduler only when its setting actually changed.
fn publish<T: Copy + PartialEq>(setting: &watch::Sender<T>, value: T) {
    setting.send_if_modified(|current| std::mem::replace(current, value) != value);
}

#[tauri::command]
async fn set_settings(
    settings: Settings,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Response<Preferences> {
    let interval = state.interval.clone();
    let update_checks = state.update_checks.clone();
    let next_poll = state.next_poll.clone();
    let (prereleases_changed, onboarding_complete) = state
        .query(move |db| {
            let previous = db.settings()?;
            db.save_settings(&settings)?;
            if previous.poll_interval != settings.poll_interval {
                set_next_poll(&next_poll, settings.poll_interval.period());
            }
            publish(&interval, settings.poll_interval);
            publish(&update_checks, settings.update_checks);
            Ok((
                previous.show_prereleases != settings.show_prereleases,
                db.onboarding_complete()?,
            ))
        })
        .await?;
    if prereleases_changed {
        notify(&app);
    }
    Ok(Preferences::new(settings, onboarding_complete))
}

#[tauri::command]
async fn open_link(url: String, app: AppHandle) -> Response<()> {
    let url = https_url(&url).map_err(|error| failure("Only HTTPS links can be opened.", error))?;
    app.opener()
        .open_url(url.as_str(), None::<&str>)
        .map_err(|error| failure("Could not open your browser.", error))
}

/// Runs an occasional database tidy once no refresh or catalog write is active.
pub async fn tidy_when_idle(state: &AppState) {
    let Ok(_idle) = state.activity.try_write() else {
        return;
    };
    let db = state.db.clone();
    let _ = tauri::async_runtime::spawn_blocking(move || {
        if let Ok(mut db) = db.lock()
            && let Err(error) = db.tidy()
        {
            tracing::warn!(%error, "Database tidy failed");
        }
    })
    .await;
}

/// Runs a refresh while holding the shared activity lock, so catalog writes wait for it.
async fn run_refresh(
    state: &AppState,
    refresh: impl Future<Output = Result<(), diffwire_sources::Error>>,
) -> Response<()> {
    let result = {
        let _running = state.activity.read().await;
        refresh.await.map_err(|error| {
            failure(
                "Could not finish checking. Saved notes are still available.",
                error,
            )
        })
    };
    tidy_when_idle(state).await;
    result
}

#[tauri::command]
async fn refresh_all(force: bool, state: State<'_, AppState>) -> Response<()> {
    run_refresh(&state, state.refresh.refresh_all(force, Timestamp::now())).await
}

#[tauri::command]
async fn refresh_category(id: String, force: bool, state: State<'_, AppState>) -> Response<()> {
    run_refresh(
        &state,
        state.refresh.refresh_category(&id, force, Timestamp::now()),
    )
    .await
}

#[tauri::command]
async fn refresh_source(id: String, force: bool, state: State<'_, AppState>) -> Response<()> {
    run_refresh(
        &state,
        state.refresh.refresh_source(&id, force, Timestamp::now()),
    )
    .await
}

#[tauri::command]
async fn model_tracker(state: State<'_, AppState>) -> Response<ModelTracker> {
    let db = state.db.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let db = db.lock().unwrap_or_else(PoisonError::into_inner);
        diffwire_sources::model_tracker(&db, Timestamp::now())
    })
    .await
    .map_err(|error| failure("The database task stopped.", error))?
    .map_err(|error| failure("Could not open the saved models.", error))
}

#[tauri::command]
async fn mark_all_model_changes_seen(through: String, state: State<'_, AppState>) -> Response<()> {
    state
        .query(move |db| db.mark_model_changes_seen(&through, None))
        .await
}

#[tauri::command]
async fn mark_model_changes_seen(
    lab: String,
    key: String,
    through: String,
    state: State<'_, AppState>,
) -> Response<()> {
    state
        .query(move |db| db.mark_model_changes_seen(&through, Some((&lab, &key))))
        .await
}

#[tauri::command]
async fn set_model_watch(
    watch: ModelWatch,
    watching: bool,
    state: State<'_, AppState>,
) -> Response<()> {
    state
        .query(move |db| db.set_model_watch(&watch, watching))
        .await
}

/// Update the model tracker, if it is on, and tell the window.
pub async fn check_models(
    app: &AppHandle,
    state: &AppState,
    force: bool,
) -> Result<(), diffwire_sources::Error> {
    if state.refresh.refresh_models(force).await? {
        #[cfg(windows)]
        notifications::after_refresh(app, state).await;
        if let Err(error) = ModelsChecked.emit(app) {
            tracing::warn!(%error, "Model notification failed");
        }
    }
    Ok(())
}

#[tauri::command]
async fn refresh_models(force: bool, app: AppHandle, state: State<'_, AppState>) -> Response<()> {
    check_models(&app, &state, force)
        .await
        .map_err(|error| failure("Could not update the models.", error))
}

pub fn bindings() -> tauri_specta::Builder<tauri::Wry> {
    tauri_specta::Builder::new()
        .error_handling(tauri_specta::ErrorHandlingMode::Result)
        .commands(collect_commands![
            feed,
            get_release,
            catalog,
            source_library,
            add_library_sources,
            discover_source,
            change_catalog,
            choose_catalog,
            export_catalog,
            unread_counts,
            set_release_read,
            count_newer,
            count_unread,
            mark_all_read,
            sync_states,
            visit,
            get_settings,
            set_settings,
            open_link,
            refresh_all,
            refresh_category,
            refresh_source,
            model_tracker,
            set_models_open,
            mark_all_model_changes_seen,
            mark_model_changes_seen,
            set_model_watch,
            refresh_models,
            update_state,
            check_for_updates,
            restart_to_update
        ])
        .events(collect_events![
            SyncEvent,
            UnreadChanged,
            ModelsChecked,
            OpenModels,
            crate::update::UpdateStatus
        ])
}
