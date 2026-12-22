use super::*;
use crate::update::{self, UpdateError, UpdateInfo, UpdateStatus, Updates};

fn update_failure(error: UpdateError) -> CommandError {
    failure(error.message(), error)
}

#[tauri::command]
pub(super) fn update_state(app: AppHandle, updates: State<'_, Updates>) -> UpdateInfo {
    UpdateInfo {
        current_version: app.package_info().version.to_string(),
        status: updates.status(),
    }
}

/// A manual check; unlike background checks, failures are reported.
#[tauri::command]
pub(super) async fn check_for_updates(
    app: AppHandle,
    updates: State<'_, Updates>,
) -> Response<UpdateStatus> {
    update::check(&app).await.map_err(update_failure)?;
    Ok(updates.status())
}

/// Installs the verified update. Only the user triggers this; Diffwire never restarts on its own.
#[tauri::command]
pub(super) async fn restart_to_update(app: AppHandle, updates: State<'_, Updates>) -> Response<()> {
    // Installing ends the process without the usual exit.
    super::end_visit(&app, jiff::Timestamp::now());
    updates
        .install(&update::notifier(&app))
        .map_err(update_failure)?;
    app.restart()
}
