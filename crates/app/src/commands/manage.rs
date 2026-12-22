use super::*;
use diffwire_core::{CatalogFormat, Category, ImportMode, Source};
use std::{collections::HashMap, io::Read, path::Path, time::Duration};
use tauri_plugin_dialog::DialogExt;

const CATALOG_WAIT_TIMEOUT: Duration = Duration::from_secs(60);
/// Far more than any catalog needs. The whole file is held in memory while it is read.
const MAX_CATALOG_BYTES: u64 = 4 * 1024 * 1024;

async fn lock_catalog_write(
    activity: &tokio::sync::RwLock<()>,
    timeout: Duration,
) -> Response<tokio::sync::RwLockWriteGuard<'_, ()>> {
    tokio::time::timeout(timeout, activity.write())
        .await
        .map_err(|_| {
            CommandError::message(
                "Timed out waiting for the running check to finish. Please try saving again.",
            )
        })
}

#[derive(serde::Deserialize, Type)]
#[serde(tag = "kind")]
pub(super) enum CatalogChange {
    Category { category: Category },
    Source { source: Box<Source> },
    Order { ids: Vec<String> },
    RemoveCategory { id: String },
    RemoveSource { id: String },
    Import { catalog: Catalog, mode: ImportMode },
}

#[tauri::command]
pub(super) async fn source_library() -> Response<Catalog> {
    Catalog::bundled().map_err(|error| failure("Could not load the source library.", error))
}

#[tauri::command]
pub(super) async fn add_library_sources(
    source_ids: Vec<String>,
    custom_sources: Vec<Source>,
    complete_onboarding: bool,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Response<Catalog> {
    let _exclusive = lock_catalog_write(&state.activity, CATALOG_WAIT_TIMEOUT).await?;
    let catalog = state
        .query(move |db| {
            db.add_library_sources(&source_ids, &custom_sources, complete_onboarding)?;
            db.catalog()
        })
        .await?;
    state.interval.send_modify(|_| ());
    notify(&app);
    Ok(catalog)
}

#[tauri::command]
pub(super) async fn discover_source(
    url: String,
    state: State<'_, AppState>,
) -> Response<DiscoverResult> {
    let current = state.query(|db| db.catalog()).await?;
    state
        .refresh
        .discover_source(&url, &current.sources, Timestamp::now())
        .await
        .map_err(CommandError::message)
}

#[tauri::command]
pub(super) async fn change_catalog(
    change: CatalogChange,
    state: State<'_, AppState>,
) -> Response<Catalog> {
    let _exclusive = lock_catalog_write(&state.activity, CATALOG_WAIT_TIMEOUT).await?;
    let catalog = state
        .query(move |db| {
            match change {
                CatalogChange::Category { category } => db.save_category(&category)?,
                CatalogChange::Source { source } => db.save_source(&source)?,
                CatalogChange::Order { ids } => db.reorder_categories(&ids)?,
                CatalogChange::RemoveCategory { id } => {
                    db.delete_category(&id)?;
                }
                CatalogChange::RemoveSource { id } => {
                    db.delete_source(&id)?;
                }
                CatalogChange::Import { catalog, mode } => db.apply_catalog(&catalog, mode)?,
            }
            db.catalog()
        })
        .await?;
    state.interval.send_modify(|_| ());
    Ok(catalog)
}

fn format(path: &Path) -> Response<CatalogFormat> {
    match path
        .extension()
        .and_then(|value| value.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("toml") => Ok(CatalogFormat::Toml),
        Some("json") => Ok(CatalogFormat::Json),
        _ => Err(CommandError::message("Use a .toml or .json file.")),
    }
}

fn read_catalog(path: &Path) -> Response<String> {
    let mut input = Vec::new();
    std::fs::File::open(path)
        .and_then(|file| file.take(MAX_CATALOG_BYTES + 1).read_to_end(&mut input))
        .map_err(|error| failure("Cannot read this catalog.", error))?;
    // Checked before decoding, as the cut can fall inside a character.
    if input.len() as u64 > MAX_CATALOG_BYTES {
        return Err(CommandError::message(
            "This file is too large to be a catalog (over 4 MB).",
        ));
    }
    String::from_utf8(input).map_err(|error| failure("Cannot read this catalog.", error))
}

#[derive(Default, Serialize, Type)]
pub(super) struct Summary {
    added: u32,
    changed: u32,
    removed: u32,
}

impl Summary {
    fn compare<T: PartialEq>(&mut self, current: &[T], incoming: &[T], id: impl Fn(&T) -> &str) {
        let mut records = current
            .iter()
            .map(|item| (id(item), item))
            .collect::<HashMap<_, _>>();
        for item in incoming {
            match records.remove(id(item)) {
                None => self.added += 1,
                Some(old) if old != item => self.changed += 1,
                _ => (),
            }
        }
        self.removed += records.len() as u32;
    }
    fn between(current: &Catalog, incoming: &Catalog) -> Self {
        let mut summary = Self::default();
        summary.compare(&current.categories, &incoming.categories, |item| &item.id);
        summary.compare(&current.sources, &incoming.sources, |item| &item.id);
        summary
    }
}

#[derive(Serialize, Type)]
pub(super) struct Preview {
    catalog: Catalog,
    summary: Summary,
}

#[tauri::command]
pub(super) async fn choose_catalog(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Response<Option<Preview>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .add_filter("Catalog", &["json", "toml"])
        .pick_file(move |file| {
            let _ = tx.send(file);
        });
    let Some(file) = rx
        .await
        .map_err(|error| failure("Could not open the file picker.", error))?
    else {
        return Ok(None);
    };
    let path = file
        .into_path()
        .map_err(|error| failure("Choose a local file.", error))?;
    let format = format(&path)?;
    let catalog = tauri::async_runtime::spawn_blocking(move || {
        let input = read_catalog(&path)?;
        Database::preview_catalog(&input, format)
            .map_err(|error| CommandError::message(error.to_string()))
    })
    .await
    .map_err(|error| failure("Could not preview this catalog.", error))??;
    let current = state.query(|db| db.catalog()).await?;
    Ok(Some(Preview {
        summary: Summary::between(&current, &catalog),
        catalog,
    }))
}

#[tauri::command]
pub(super) async fn export_catalog(
    kind: CatalogFormat,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Response<bool> {
    let extension = match kind {
        CatalogFormat::Toml => "toml",
        CatalogFormat::Json => "json",
    };
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .add_filter("Catalog", &[extension])
        .set_file_name(format!("sources.{extension}"))
        .save_file(move |file| {
            let _ = tx.send(file);
        });
    let Some(file) = rx
        .await
        .map_err(|error| failure("Could not open the save dialog.", error))?
    else {
        return Ok(false);
    };
    let path = file
        .into_path()
        .map_err(|error| failure("Choose a local file.", error))?;
    let selected = format(&path)?;
    let data = state.query(move |db| db.export_catalog(selected)).await?;
    tokio::fs::write(path, data)
        .await
        .map_err(|error| failure("Could not save this catalog.", error))?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preview_counts_both_record_kinds_by_stable_id() {
        let current = Catalog::bundled().unwrap();
        let mut incoming = current.clone();
        incoming.categories[0].label.push('!');
        incoming.sources[0].id.push('!');
        incoming.sources[1].followed = !incoming.sources[1].followed;
        let result = Summary::between(&current, &incoming);
        assert_eq!((result.added, result.changed, result.removed), (1, 2, 1));
    }

    #[test]
    fn an_oversized_catalog_file_is_not_read_whole() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("sources.toml");
        let limit = MAX_CATALOG_BYTES as usize;
        std::fs::write(&path, "#".repeat(limit)).unwrap();
        assert_eq!(read_catalog(&path).ok().unwrap().len(), limit);
        std::fs::write(&path, "#".repeat(limit + 1)).unwrap();
        let error = read_catalog(&path).err().unwrap();
        assert!(error.message.contains("too large"));
        // The limit falls inside the last character.
        std::fs::write(&path, "#".repeat(limit) + "é").unwrap();
        let error = read_catalog(&path).err().unwrap();
        assert!(error.message.contains("too large"), "{}", error.message);
        std::fs::write(&path, b"\xff").unwrap();
        let error = read_catalog(&path).err().unwrap();
        assert!(error.message.contains("Cannot read"), "{}", error.message);
    }

    #[tokio::test(start_paused = true)]
    async fn catalog_write_waits_for_running_check() {
        let activity = Arc::new(tokio::sync::RwLock::new(()));
        let running = activity.clone().read_owned().await;
        let releaser = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(5)).await;
            drop(running);
        });
        let guard = lock_catalog_write(&activity, Duration::from_secs(60)).await;
        assert!(guard.is_ok());
        releaser.await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn catalog_write_times_out_when_check_never_finishes() {
        let activity = tokio::sync::RwLock::new(());
        let _running = activity.read().await;
        let error = match lock_catalog_write(&activity, Duration::from_secs(60)).await {
            Ok(_) => panic!("expected timeout while check lock is held"),
            Err(error) => error,
        };
        assert!(error.message.contains("Timed out"));
        assert_eq!(error.field, None);
    }
}
