#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod bindings;
mod commands;
mod data_folder;
mod navigation;
mod poll;
mod startup;
mod update;
use diffwire_sources::{Event, RefreshService};
use diffwire_storage::Database;
use jiff::Timestamp;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use tauri::{Manager, RunEvent, WindowEvent};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    diffwire_sources::run_if_worker();
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();
    tracing::info!("Diffwire");
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    match args.as_slice() {
        [] => desktop(None),
        [flag, path] if flag == "--db" => desktop(Some(path.into())),
        [command, flag, path] if command == "refresh" && flag == "--db" => refresh(path.into()),
        [command] if command == "bindings" => bindings::generate(),
        _ => Err("usage: diffwire [--db <path> | refresh --db <path> | bindings]".into()),
    }
}

fn refresh(path: PathBuf) -> Result<(), Box<dyn std::error::Error>> {
    let now = Timestamp::now();
    let db = Arc::new(Mutex::new(Database::open(path, now)?));
    let service = RefreshService::new(db.clone(), |event| match event {
        Event::Checked {
            source_id,
            status,
            count,
            error,
            ..
        } => println!(
            "{source_id}: {} ({count}) {}",
            status.as_str(),
            error.unwrap_or_default()
        ),
        Event::Skipped(id, decision) => println!("{id}: {decision:?}"),
        _ => (),
    })?;
    tokio::runtime::Runtime::new()?.block_on(service.refresh_all(true, now))?;
    if let Ok(mut db) = db.lock() {
        db.tidy()?;
    }
    Ok(())
}

fn desktop(custom_path: Option<PathBuf>) -> Result<(), Box<dyn std::error::Error>> {
    let started = open_app(custom_path);
    if let Err(error) = &started {
        startup::show_error(&format!("Diffwire could not start.\n\n{error}"));
    }
    started.map(|app| {
        let mut focused = false;
        let mut left = None;
        app.run(move |app, event| match event {
            RunEvent::WindowEvent {
                event: WindowEvent::Focused(now),
                ..
            } => {
                if focused && !now {
                    let at = Timestamp::now();
                    left = Some(at);
                    let app = app.clone();
                    tauri::async_runtime::spawn_blocking(move || commands::end_visit(&app, at));
                }
                focused = now;
            }
            // In the background, the visit ended when the window lost focus. Nothing waits
            // for that write, so repeat it.
            RunEvent::Exit => {
                let ended = if focused {
                    Some(Timestamp::now())
                } else {
                    left
                };
                if let Some(at) = ended {
                    commands::end_visit(app, at);
                }
            }
            _ => (),
        })
    })
}

/// Build the app and open its database, ready to run.
fn open_app(custom_path: Option<PathBuf>) -> Result<tauri::App, Box<dyn std::error::Error>> {
    // A release build has no console and aborts on a panic, so it would just vanish.
    #[cfg(not(debug_assertions))]
    std::panic::set_hook(Box::new(|panic| {
        startup::show_error(&format!("Diffwire stopped unexpectedly.\n\n{panic}"));
    }));
    let bindings = commands::bindings();
    let mut builder = tauri::Builder::default();
    // Must come first. An explicit database is for development beside an installed copy.
    if custom_path.is_none() && !cfg!(debug_assertions) {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _, _| {
            startup::focus_main_window(app);
        }));
    }
    let app = builder
        .plugin(navigation::guard())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .invoke_handler(bindings.invoke_handler())
        .build(tauri::generate_context!())?;
    bindings.mount_events(&app)?;
    // Only the single instance gets here, so no other copy can be migrating the database.
    let path = match custom_path {
        Some(path) => path,
        None => data_folder::default_db_path(&app.config().identifier)?,
    };
    start(&app, &path).map_err(|error| startup::explain(&path, &*error))?;
    Ok(app)
}

/// Open the database and start the background work before the window loads.
fn start(app: &tauri::App, path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let database = Database::open(path, Timestamp::now())?;
    let settings = database.settings()?;
    let (interval, receiver) = tokio::sync::watch::channel(settings.poll_interval);
    let (update_checks, checks) = tokio::sync::watch::channel(settings.update_checks);
    let next_poll = Arc::new(Mutex::new(None));
    commands::set_next_poll(&next_poll, settings.poll_interval.period());
    let db = Arc::new(Mutex::new(database));
    let handle = app.handle().clone();
    let refresh = RefreshService::new(db.clone(), move |event| commands::forward(&handle, event))?;
    app.manage(commands::AppState {
        db,
        refresh,
        interval,
        update_checks,
        next_poll: next_poll.clone(),
        activity: Default::default(),
        visited: Default::default(),
    });
    app.manage(update::Updates::default());
    tauri::async_runtime::spawn(update::schedule(app.handle().clone(), checks));
    let handle = app.handle().clone();
    tauri::async_runtime::spawn(async move {
        let clock = Mutex::new(poll::Clock::default());
        let (clock, handle) = (&clock, &handle);
        poll::schedule_with(
            receiver,
            move |interval| async move {
                let state = handle.state::<commands::AppState>();
                let due = state
                    .refresh
                    .next_due(Timestamp::now())
                    .await
                    .unwrap_or_else(|error| {
                        tracing::warn!(%error, "Could not read when sources are due");
                        None
                    });
                let mut clock = clock.lock().unwrap_or_else(PoisonError::into_inner);
                clock.delay(interval, due, Timestamp::now())
            },
            move |delay| commands::set_next_poll(&next_poll, delay),
            || async {
                let state = handle.state::<commands::AppState>();
                // Skip a busy tick. Manual requests still coalesce per source in RefreshService.
                if let Ok(exclusive) = state.activity.try_write() {
                    {
                        let _running = tokio::sync::RwLockWriteGuard::downgrade(exclusive);
                        if let Err(error) = state.refresh.refresh_all(false, Timestamp::now()).await
                        {
                            tracing::warn!(%error,"Poll failed");
                        }
                    }
                    commands::tidy_when_idle(&state).await;
                }
            },
        )
        .await;
    });
    Ok(())
}
