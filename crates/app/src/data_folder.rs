//! Where the database lives: Tauri's app-local data folder,
//! `%LOCALAPPDATA%\<identifier>`, next to WebView2's data. The uninstaller's
//! "Delete the application data" option removes exactly this folder.

use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

/// Earlier homes of the database under `%LOCALAPPDATA%`, newest first.
/// `diffwire` is also where per-user installs put the program files.
const LEGACY_DIRS: [&str; 2] = ["diffwire", "ai-release-notes"];
const DB_FILE: &str = "notes.db";
/// Moved before the database: a move cut short must not leave recent notes behind, and
/// the next start only looks for the rest while the database is still in the old folder.
const SIDECARS: [&str; 2] = ["notes.db-wal", "notes.db-shm"];

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// The default database path for the app with this Tauri identifier.
pub fn default_db_path(identifier: &str) -> Result<PathBuf> {
    // The same folder as Tauri's `app_local_data_dir`, but read from the
    // environment so isolated E2E runs can point LOCALAPPDATA elsewhere.
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .ok_or("LOCALAPPDATA unavailable")?;
    let exe = std::env::current_exe()?;
    prepare_db_path(&base, &base.join(identifier), exe.parent())
}

/// Returns the database path in `data_dir`, moving the newest legacy database
/// once. An existing database is never overwritten, and a failed move rolls back.
fn prepare_db_path(base: &Path, data_dir: &Path, install_dir: Option<&Path>) -> Result<PathBuf> {
    let db = data_dir.join(DB_FILE);
    if db.try_exists()? {
        return Ok(db);
    }
    fs::create_dir_all(data_dir).map_err(|error| {
        format!(
            "Could not create Diffwire data folder at {}: {error}",
            data_dir.display()
        )
    })?;
    for legacy in LEGACY_DIRS.map(|name| base.join(name)) {
        if legacy.join(DB_FILE).try_exists()? {
            move_database(&legacy, data_dir)?;
            remove_if_empty(&legacy, install_dir);
            break;
        }
    }
    Ok(db)
}

fn move_database(from: &Path, to: &Path) -> Result<()> {
    let mut moved = Vec::new();
    for name in SIDECARS.into_iter().chain([DB_FILE]) {
        let source = from.join(name);
        let target = to.join(name);
        if name == DB_FILE || source.try_exists()? {
            if let Err(error) = fs::rename(&source, &target) {
                for (source, target) in moved.into_iter().rev() {
                    let _ = fs::rename(target, source);
                }
                return Err(format!(
                    "Could not migrate existing database from {} to {}: {error}",
                    from.display(),
                    to.display()
                )
                .into());
            }
            moved.push((source, target));
        }
    }
    tracing::info!(from = %from.display(), to = %to.display(), "Migrated database");
    Ok(())
}

/// Removes a legacy folder the move left empty, but never the install folder.
/// `remove_dir` refuses non-empty folders, so other files always stay.
fn remove_if_empty(dir: &Path, install_dir: Option<&Path>) {
    let is_install_dir = install_dir.is_none_or(|install| {
        // Compare canonical paths: Windows ignores case. Unknown counts as a match.
        match (dir.canonicalize(), install.canonicalize()) {
            (Ok(dir), Ok(install)) => dir == install,
            _ => true,
        }
    });
    if is_install_dir {
        return;
    }
    if let Err(error) = fs::remove_dir(dir) {
        tracing::debug!(%error, dir = %dir.display(), "Kept the old data folder");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::{TempDir, tempdir};

    const IDENTIFIER: &str = "io.github.diffwire";

    struct Folders {
        base: TempDir,
        install: TempDir,
    }

    impl Folders {
        fn new() -> Self {
            Self {
                base: tempdir().unwrap(),
                install: tempdir().unwrap(),
            }
        }
        fn dir(&self, name: &str) -> PathBuf {
            self.base.path().join(name)
        }
        fn write(&self, dir: &str, files: &[(&str, &[u8])]) {
            fs::create_dir_all(self.dir(dir)).unwrap();
            for (name, contents) in files {
                fs::write(self.dir(dir).join(name), contents).unwrap();
            }
        }
        fn prepare(&self) -> Result<PathBuf> {
            prepare_db_path(
                self.base.path(),
                &self.dir(IDENTIFIER),
                Some(self.install.path()),
            )
        }
    }

    #[test]
    fn migrates_the_diffwire_folder_and_sidecars_once() {
        let folders = Folders::new();
        folders.write(
            "diffwire",
            &[
                ("notes.db", b"db"),
                ("notes.db-wal", b"wal"),
                ("notes.db-shm", b"shm"),
            ],
        );
        let path = folders.prepare().unwrap();
        let data = folders.dir(IDENTIFIER);
        assert_eq!(path, data.join("notes.db"));
        assert_eq!(fs::read(data.join("notes.db")).unwrap(), b"db");
        assert_eq!(fs::read(data.join("notes.db-wal")).unwrap(), b"wal");
        assert_eq!(fs::read(data.join("notes.db-shm")).unwrap(), b"shm");
        assert!(!folders.dir("diffwire").exists(), "empty folder removed");
        assert_eq!(folders.prepare().unwrap(), path, "second start keeps it");
    }

    #[test]
    fn finishes_a_move_that_was_cut_short() {
        let folders = Folders::new();
        folders.write(IDENTIFIER, &[("notes.db-wal", b"wal")]);
        folders.write("diffwire", &[("notes.db", b"db"), ("notes.db-shm", b"shm")]);
        let path = folders.prepare().unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"db");
        assert_eq!(fs::read(path.with_extension("db-wal")).unwrap(), b"wal");
    }

    #[test]
    fn migrates_the_pre_rename_folder() {
        let folders = Folders::new();
        folders.write("ai-release-notes", &[("notes.db", b"old")]);
        let path = folders.prepare().unwrap();
        assert_eq!(fs::read(path).unwrap(), b"old");
        assert!(!folders.dir("ai-release-notes").exists());
    }

    #[test]
    fn prefers_the_newest_legacy_folder() {
        let folders = Folders::new();
        folders.write("diffwire", &[("notes.db", b"newer")]);
        folders.write("ai-release-notes", &[("notes.db", b"older")]);
        let path = folders.prepare().unwrap();
        assert_eq!(fs::read(path).unwrap(), b"newer");
        let untouched = folders.dir("ai-release-notes").join("notes.db");
        assert_eq!(fs::read(untouched).unwrap(), b"older");
    }

    #[test]
    fn never_overwrites_an_existing_database() {
        let folders = Folders::new();
        folders.write(IDENTIFIER, &[("notes.db", b"current")]);
        folders.write(
            "diffwire",
            &[("notes.db", b"legacy"), ("notes.db-wal", b"wal")],
        );
        let path = folders.prepare().unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"current");
        assert!(!folders.dir(IDENTIFIER).join("notes.db-wal").exists());
        let legacy = folders.dir("diffwire");
        assert_eq!(fs::read(legacy.join("notes.db")).unwrap(), b"legacy");
        assert_eq!(fs::read(legacy.join("notes.db-wal")).unwrap(), b"wal");
    }

    #[test]
    fn prepares_an_empty_data_folder() {
        let folders = Folders::new();
        let path = folders.prepare().unwrap();
        assert_eq!(path, folders.dir(IDENTIFIER).join("notes.db"));
        assert!(folders.dir(IDENTIFIER).is_dir());
        assert!(!path.exists());
    }

    #[test]
    fn keeps_install_files_in_the_old_folder() {
        let folders = Folders::new();
        folders.write("diffwire", &[("notes.db", b"db"), ("diffwire.exe", b"app")]);
        folders.prepare().unwrap();
        let exe = folders.dir("diffwire").join("diffwire.exe");
        assert_eq!(fs::read(exe).unwrap(), b"app");
    }

    #[test]
    fn never_removes_the_install_folder() {
        // Empty after the move, but the app runs from it (the case differs, as with
        // `%LOCALAPPDATA%\Diffwire`) or might do (unknown install folder).
        for install in [Some("DiffWire"), None] {
            let folders = Folders::new();
            folders.write("diffwire", &[("notes.db", b"db")]);
            let install = install.map(|name| folders.dir(name));
            let data = folders.dir(IDENTIFIER);
            prepare_db_path(folders.base.path(), &data, install.as_deref()).unwrap();
            assert!(data.join("notes.db").exists());
            assert!(folders.dir("diffwire").is_dir(), "kept for {install:?}");
        }
    }

    #[test]
    fn rolls_back_when_the_move_fails() {
        let folders = Folders::new();
        folders.write(
            "diffwire",
            &[
                ("notes.db", b"db"),
                ("notes.db-wal", b"wal"),
                ("notes.db-shm", b"shm"),
            ],
        );
        // A folder where the shared memory file should go makes the second rename fail.
        folders.write(&format!("{IDENTIFIER}/notes.db-shm"), &[("blocker", b"x")]);
        let error = folders.prepare().unwrap_err().to_string();
        assert!(error.contains("Could not migrate existing database"));
        let legacy = folders.dir("diffwire");
        assert_eq!(fs::read(legacy.join("notes.db")).unwrap(), b"db");
        assert_eq!(fs::read(legacy.join("notes.db-wal")).unwrap(), b"wal");
        assert!(!folders.dir(IDENTIFIER).join("notes.db-wal").exists());
    }
}
