//! What the user sees when the app cannot open, or is opened twice.

use std::error::Error;
use std::path::Path;
use tauri::Manager;

/// Say where the notes are, so nobody deletes them to get the app open.
pub fn explain(path: &Path, error: &dyn Error) -> String {
    format!("{error}\n\nYour notes are still in {}.", path.display())
}

/// Block on a native message box. The webview may not exist yet.
pub fn show_error(message: &str) {
    tracing::error!(message, "Startup failed");
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title("Diffwire")
        .set_description(message)
        .show();
}

pub fn focus_main_window(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        for result in [window.unminimize(), window.show(), window.set_focus()] {
            if let Err(error) = result {
                tracing::warn!(%error, "Could not bring the window forward");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_startup_failure_says_why_and_where_the_notes_are() {
        let message = explain(
            Path::new("C:/data/notes.db"),
            &*Box::<dyn Error>::from("Locked"),
        );
        assert_eq!(
            message,
            "Locked\n\nYour notes are still in C:/data/notes.db."
        );
    }
}
