//! Where the database lives: Tauri's app-local data folder,
//! `%LOCALAPPDATA%\<identifier>`, next to WebView2's data. The uninstaller's
//! "Delete the application data" option removes exactly this folder.

use std::error::Error;
use std::path::PathBuf;

/// The default database path for the app with this Tauri identifier, in a folder that exists.
pub fn default_db_path(identifier: &str) -> Result<PathBuf, Box<dyn Error>> {
    // The same folder as Tauri's `app_local_data_dir`, but read from the
    // environment so isolated E2E runs can point LOCALAPPDATA elsewhere.
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .ok_or("LOCALAPPDATA unavailable")?;
    let folder = base.join(identifier);
    std::fs::create_dir_all(&folder).map_err(|error| {
        format!(
            "Could not create Diffwire data folder at {}: {error}",
            folder.display()
        )
    })?;
    Ok(folder.join("notes.db"))
}
