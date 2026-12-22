//! App self-update: check the release manifest, download and verify the signed
//! installer in the background, and install it only when the user restarts.

use crate::poll;
use diffwire_core::UpdateChecks;
use serde::Serialize;
use specta::Type;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tauri::{AppHandle, Manager};
use tauri_plugin_updater::{Update, Updater, UpdaterExt};
use tauri_specta::Event;
use tokio::sync::watch;

/// Update progress for the rail footer and Settings.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Type, Event)]
#[serde(tag = "phase", rename_all = "snake_case")]
pub enum UpdateStatus {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Downloading {
        version: String,
        notes: Option<String>,
        /// Unknown until the server reports a size.
        percent: Option<u8>,
    },
    /// The installer is downloaded and its signature verified.
    Ready {
        version: String,
        notes: Option<String>,
    },
    Failed {
        version: String,
        message: String,
    },
}

#[derive(Serialize, Type)]
pub struct UpdateInfo {
    /// The running version, taken from the workspace Cargo version.
    pub current_version: String,
    pub status: UpdateStatus,
}

#[derive(Debug, thiserror::Error)]
pub enum UpdateError {
    #[error("no verified update is ready to install")]
    NotReady,
    #[error("the download did not finish within {0:?}")]
    TimedOut(Duration),
    #[error(transparent)]
    Updater(#[from] tauri_plugin_updater::Error),
}

impl UpdateError {
    /// A short explanation for the user.
    pub fn message(&self) -> &'static str {
        use tauri_plugin_updater::Error::*;
        match self {
            Self::NotReady => "The update is not ready yet. Please check for updates again.",
            Self::TimedOut(_) => "The download took too long. Check your connection and try again.",
            Self::Updater(Reqwest(_) | Network(_)) => {
                "Could not reach the update server. Check your connection and try again."
            }
            Self::Updater(
                ReleaseNotFound | Serialization(_) | Semver(_) | TargetNotFound(_)
                | TargetsNotFound(_),
            ) => "Could not read the update information. Please try again later.",
            Self::Updater(
                Minisign(_)
                | Base64(_)
                | SignatureUtf8(_)
                | SignedVersionMismatch { .. }
                | MissingSignedVersion,
            ) => "The update failed signature verification and was discarded.",
            Self::Updater(_) => "Could not update Diffwire. Please try again later.",
        }
    }
}

/// Status transitions, free of I/O so they can be unit tested.
#[derive(Default)]
struct Machine {
    status: UpdateStatus,
    /// Restored when a check fails, so a failed check never hides a pending retry.
    before_check: Option<UpdateStatus>,
    downloaded: u64,
}

impl Machine {
    /// Starts a check unless an update is already downloading or ready.
    fn begin_check(&mut self) -> bool {
        if matches!(
            self.status,
            UpdateStatus::Downloading { .. } | UpdateStatus::Ready { .. }
        ) {
            return false;
        }
        self.before_check = Some(std::mem::replace(&mut self.status, UpdateStatus::Checking));
        true
    }

    fn found(&mut self, version: String, notes: Option<String>) {
        self.before_check = None;
        self.downloaded = 0;
        self.status = UpdateStatus::Downloading {
            version,
            notes,
            percent: None,
        };
    }

    fn up_to_date(&mut self) {
        self.before_check = None;
        self.status = UpdateStatus::UpToDate;
    }

    fn check_failed(&mut self) {
        self.status = self.before_check.take().unwrap_or_default();
    }

    /// Counts a downloaded chunk. Returns whether the shown percentage changed.
    fn progress(&mut self, chunk: usize, total: Option<u64>) -> bool {
        let UpdateStatus::Downloading { percent, .. } = &mut self.status else {
            return false;
        };
        self.downloaded = self.downloaded.saturating_add(chunk as u64);
        let next = total
            .filter(|&total| total > 0)
            .map(|total| (self.downloaded.saturating_mul(100) / total).min(100) as u8);
        std::mem::replace(percent, next) != next
    }

    fn verified(&mut self) {
        self.status = match std::mem::take(&mut self.status) {
            UpdateStatus::Downloading { version, notes, .. } => {
                UpdateStatus::Ready { version, notes }
            }
            other => other,
        };
    }

    fn failed(&mut self, version: String, error: &UpdateError) {
        self.status = UpdateStatus::Failed {
            version,
            message: error.message().to_owned(),
        };
    }
}

/// An installer whose signature has been verified, held until the user restarts.
struct Verified {
    update: Update,
    package: Vec<u8>,
}

#[derive(Default)]
pub struct Updates {
    machine: Mutex<Machine>,
    verified: Mutex<Option<Verified>>,
    /// One check at a time; a manual check waits for a running background check.
    flight: tokio::sync::Mutex<()>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Updates {
    pub fn status(&self) -> UpdateStatus {
        lock(&self.machine).status.clone()
    }

    /// Applies a transition and reports the new status when it changed.
    fn apply(
        &self,
        notify: &impl Fn(&UpdateStatus),
        transition: impl FnOnce(&mut Machine) -> bool,
    ) -> bool {
        let status = {
            let mut machine = lock(&self.machine);
            if !transition(&mut machine) {
                return false;
            }
            machine.status.clone()
        };
        notify(&status);
        true
    }

    /// Returns the update to download, or `None` when up to date or when an
    /// update is already downloading or ready.
    pub async fn check(
        &self,
        updater: &Updater,
        notify: &impl Fn(&UpdateStatus),
    ) -> Result<Option<Update>, UpdateError> {
        let _flight = self.flight.lock().await;
        if !self.apply(notify, Machine::begin_check) {
            return Ok(None);
        }
        let result = updater.check().await;
        self.apply(notify, |machine| {
            match &result {
                Ok(Some(update)) => machine.found(update.version.clone(), update.body.clone()),
                Ok(None) => machine.up_to_date(),
                Err(_) => machine.check_failed(),
            }
            true
        });
        Ok(result?)
    }

    /// Downloads the installer; the updater verifies its signature before it is kept.
    /// A download that outlasts `limit` fails, so it can be retried.
    pub async fn download(&self, update: Update, notify: &impl Fn(&UpdateStatus), limit: Duration) {
        let download = update.download(
            |chunk, total| {
                self.apply(notify, |machine| machine.progress(chunk, total));
            },
            || {},
        );
        let result = match tokio::time::timeout(limit, download).await {
            Ok(result) => result.map_err(UpdateError::from),
            Err(_) => Err(UpdateError::TimedOut(limit)),
        };
        match result {
            Ok(package) => {
                *lock(&self.verified) = Some(Verified { update, package });
                self.apply(notify, |machine| {
                    machine.verified();
                    true
                });
            }
            Err(error) => {
                tracing::warn!(%error, version = update.version, "Update download failed");
                self.apply(notify, |machine| {
                    machine.failed(update.version, &error);
                    true
                });
            }
        }
    }

    /// Runs the verified installer. On Windows the installer exits the app and
    /// reopens it when done; elsewhere the caller restarts.
    pub fn install(&self, notify: &impl Fn(&UpdateStatus)) -> Result<(), UpdateError> {
        let Verified { update, package } =
            lock(&self.verified).take().ok_or(UpdateError::NotReady)?;
        update.install(&package).map_err(|error| {
            let error = UpdateError::from(error);
            self.apply(notify, |machine| {
                machine.failed(update.version, &error);
                true
            });
            error
        })
    }
}

pub fn notifier(app: &AppHandle) -> impl Fn(&UpdateStatus) + '_ {
    move |status| {
        if let Err(error) = status.emit(app) {
            tracing::warn!(%error, "Update status delivery failed");
        }
    }
}

/// Bounds the manifest request, which holds the single-flight lock.
const CHECK_TIMEOUT: Duration = Duration::from_secs(30);
/// Bounds the installer download (a few MB), which blocks checks while it runs.
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(10 * 60);

/// Checks for an update and starts the background download when one is found.
pub async fn check(app: &AppHandle) -> Result<(), UpdateError> {
    let updater = app.updater_builder().timeout(CHECK_TIMEOUT).build()?;
    let found = app
        .state::<Updates>()
        .check(&updater, &notifier(app))
        .await?;
    if let Some(update) = found {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            app.state::<Updates>()
                .download(update, &notifier(&app), DOWNLOAD_TIMEOUT)
                .await;
        });
    }
    Ok(())
}

/// Checks on startup and then daily while automatic checks are on. Failures stay quiet.
pub async fn schedule(app: AppHandle, checks: watch::Receiver<UpdateChecks>) {
    let background = || async {
        if let Err(error) = check(&app).await {
            tracing::info!(%error, "Background update check failed");
        }
    };
    let automatic = checks.borrow().period().is_some();
    if automatic {
        background().await;
    }
    poll::schedule(checks, UpdateChecks::period, background).await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use tauri::test::{MockRuntime, mock_builder, mock_context, noop_assets};
    use wiremock::matchers::path;
    use wiremock::{Mock, MockServer, ResponseTemplate};

    include!("../tests/fixtures/signed_update.rs");

    fn downloading(percent: Option<u8>) -> UpdateStatus {
        UpdateStatus::Downloading {
            version: SIGNED_VERSION.into(),
            notes: Some("Faster refresh".into()),
            percent,
        }
    }

    fn ready() -> UpdateStatus {
        UpdateStatus::Ready {
            version: SIGNED_VERSION.into(),
            notes: Some("Faster refresh".into()),
        }
    }

    #[test]
    fn checks_wait_while_an_update_is_downloading_or_ready() {
        let mut machine = Machine::default();
        assert!(machine.begin_check());
        machine.found("9.9.9".into(), Some("Faster refresh".into()));
        assert!(!machine.begin_check());
        machine.verified();
        assert_eq!(machine.status, ready());
        assert!(!machine.begin_check());
    }

    #[test]
    fn progress_reports_only_whole_percent_changes() {
        let mut machine = Machine::default();
        assert!(
            !machine.progress(10, Some(100)),
            "ignored before a download"
        );
        machine.found("9.9.9".into(), Some("Faster refresh".into()));
        assert!(machine.progress(1, Some(1000)), "size now known");
        assert_eq!(machine.status, downloading(Some(0)));
        assert!(machine.progress(9, Some(1000)));
        assert_eq!(machine.status, downloading(Some(1)));
        assert!(!machine.progress(5, Some(1000)));
        assert!(machine.progress(5000, Some(1000)));
        assert_eq!(machine.status, downloading(Some(100)), "clamped");
    }

    #[test]
    fn unknown_size_reports_progress_once() {
        let mut machine = Machine::default();
        machine.found("9.9.9".into(), None);
        assert!(!machine.progress(10, None));
        assert!(!machine.progress(10, Some(0)));
    }

    #[test]
    fn failed_check_keeps_a_pending_retry() {
        let mut machine = Machine::default();
        machine.found("9.9.9".into(), None);
        machine.failed("9.9.9".into(), &UpdateError::NotReady);
        let failed = machine.status.clone();
        assert!(machine.begin_check());
        assert_eq!(machine.status, UpdateStatus::Checking);
        machine.check_failed();
        assert_eq!(machine.status, failed);
        assert!(machine.begin_check());
        machine.up_to_date();
        machine.check_failed();
        assert_eq!(machine.status, UpdateStatus::Idle, "nothing to restore");
    }

    #[test]
    fn errors_explain_the_failure() {
        use tauri_plugin_updater::Error;
        let cases = [
            (Error::Network("timeout".into()), "Could not reach"),
            (Error::ReleaseNotFound, "Could not read"),
            (Error::MissingSignedVersion, "signature verification"),
            (Error::UnsupportedOs, "Could not update"),
        ];
        for (error, expected) in cases {
            assert!(UpdateError::from(error).message().contains(expected));
        }
    }

    fn app() -> tauri::App<MockRuntime> {
        let mut context = mock_context(noop_assets());
        // Mirror the production updater settings, with the throwaway key.
        context.config_mut().plugins.0.insert(
            "updater".into(),
            serde_json::json!({ "pubkey": TEST_PUBKEY, "requireSignedVersion": true }),
        );
        mock_builder()
            .plugin(tauri_plugin_updater::Builder::new().build())
            .build(context)
            .unwrap()
    }

    async fn server(version: &str, package: &'static [u8]) -> MockServer {
        serve(version, ResponseTemplate::new(200).set_body_bytes(package)).await
    }

    async fn serve(version: &str, installer: ResponseTemplate) -> MockServer {
        let server = MockServer::start().await;
        let manifest = serde_json::json!({
            "version": version,
            "notes": "Faster refresh",
            "pub_date": "2026-12-19T00:00:00Z",
            "platforms": {
                "windows-x86_64": {
                    "signature": SIGNATURE,
                    "url": format!("{}/Diffwire_9.9.9_x64-setup.exe", server.uri()),
                }
            }
        });
        Mock::given(path("/latest.json"))
            .respond_with(ResponseTemplate::new(200).set_body_json(manifest))
            .mount(&server)
            .await;
        Mock::given(path("/Diffwire_9.9.9_x64-setup.exe"))
            .respond_with(installer)
            .mount(&server)
            .await;
        server
    }

    /// Runs a full check and download against the mock server, returning the events.
    async fn run(
        app: &tauri::App<MockRuntime>,
        server: &MockServer,
        updates: &Updates,
    ) -> (Result<(), UpdateError>, Vec<UpdateStatus>) {
        run_within(app, server, updates, DOWNLOAD_TIMEOUT).await
    }

    async fn run_within(
        app: &tauri::App<MockRuntime>,
        server: &MockServer,
        updates: &Updates,
        limit: Duration,
    ) -> (Result<(), UpdateError>, Vec<UpdateStatus>) {
        let updater = app
            .updater_builder()
            .endpoints(vec![
                format!("{}/latest.json", server.uri()).parse().unwrap(),
            ])
            .unwrap()
            .target("windows-x86_64")
            .build()
            .unwrap();
        let events = Mutex::new(Vec::new());
        let notify = |status: &UpdateStatus| events.lock().unwrap().push(status.clone());
        let result = match updates.check(&updater, &notify).await {
            Ok(Some(update)) => {
                updates.download(update, &notify, limit).await;
                Ok(())
            }
            Ok(None) => Ok(()),
            Err(error) => Err(error),
        };
        (result, events.into_inner().unwrap())
    }

    #[tokio::test]
    async fn verified_update_is_ready_to_restart() {
        let app = app();
        let server = server(SIGNED_VERSION, PAYLOAD).await;
        let updates = Updates::default();
        let (result, events) = run(&app, &server, &updates).await;
        result.unwrap();
        assert_eq!(
            events,
            [
                UpdateStatus::Checking,
                downloading(None),
                downloading(Some(100)),
                ready()
            ]
        );
        let verified = lock(&updates.verified);
        assert_eq!(verified.as_ref().unwrap().package, PAYLOAD);
    }

    #[tokio::test]
    async fn tampered_installer_is_discarded() {
        let app = app();
        let server = server(SIGNED_VERSION, b"Diffwire tampered installer").await;
        let updates = Updates::default();
        let (result, events) = run(&app, &server, &updates).await;
        result.unwrap();
        assert!(matches!(
            events.last(),
            Some(UpdateStatus::Failed { message, .. }) if message.contains("signature")
        ));
        assert!(lock(&updates.verified).is_none());
        assert!(matches!(
            updates.install(&|_: &UpdateStatus| ()),
            Err(UpdateError::NotReady)
        ));
    }

    #[tokio::test]
    async fn stalled_download_fails_and_can_be_retried() {
        let app = app();
        let stalled = ResponseTemplate::new(200)
            .set_body_bytes(PAYLOAD)
            .set_delay(Duration::from_secs(60));
        let server = serve(SIGNED_VERSION, stalled).await;
        let updates = Updates::default();
        let limit = Duration::from_millis(200);
        let (result, events) = run_within(&app, &server, &updates, limit).await;
        result.unwrap();
        assert!(matches!(
            events.last(),
            Some(UpdateStatus::Failed { message, .. }) if message.contains("took too long")
        ));
        assert!(lock(&updates.verified).is_none());
        assert!(lock(&updates.machine).begin_check(), "retry allowed");
    }

    #[tokio::test]
    async fn manifest_version_must_match_the_signed_version() {
        let app = app();
        let server = server("9.9.10", PAYLOAD).await;
        let updates = Updates::default();
        let (_, events) = run(&app, &server, &updates).await;
        assert!(matches!(
            events.last(),
            Some(UpdateStatus::Failed { version, message })
                if version == "9.9.10" && message.contains("signature")
        ));
        assert!(lock(&updates.verified).is_none());
    }

    #[tokio::test]
    async fn older_or_equal_release_is_up_to_date() {
        let app = app();
        let server = server("0.1.0", PAYLOAD).await;
        let updates = Updates::default();
        let (result, events) = run(&app, &server, &updates).await;
        result.unwrap();
        assert_eq!(events, [UpdateStatus::Checking, UpdateStatus::UpToDate]);
    }

    #[tokio::test]
    async fn missing_manifest_fails_quietly_back_to_idle() {
        let app = app();
        let server = MockServer::start().await;
        let updates = Updates::default();
        let (result, events) = run(&app, &server, &updates).await;
        assert!(result.unwrap_err().message().contains("Could not read"));
        assert_eq!(events, [UpdateStatus::Checking, UpdateStatus::Idle]);
    }
}
