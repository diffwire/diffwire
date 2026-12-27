//! Keeps the model tracker's two lists up to date.

use super::{Error, RefreshService, Result, save_cooldowns};
use crate::{
    Failure,
    client::{MAX_MODELS_BYTES, MAX_RESPONSE_BYTES},
    lock,
    parse::{Job, ReadReleasedModels, ReadRumours},
    worker::Lane,
};
use diffwire_core::{
    Lab, ListCheck, MODELS_URL, ModelTracker, PollInterval, RUMOURS_URL, TrackModels,
    WireTimestamp, https_url,
};
use diffwire_storage::{Database, TrackerList};
use jiff::{SignedDuration, Timestamp, tz::Offset};
use serde::{Serialize, de::DeserializeOwned};
use std::sync::Arc;
use tokio::task::spawn_blocking;
use url::Url;

const READER: &str = env!("CARGO_PKG_VERSION");
/// How soon a list may be checked again, even by hand.
const SHORTEST: SignedDuration = SignedDuration::from_secs(15);

/// Where the lists are. Tests use a local server.
struct Addresses {
    released: Url,
    rumours: Url,
}

impl Addresses {
    fn bundled() -> Result<Self> {
        Ok(Self {
            released: https_url(MODELS_URL)?,
            rumours: https_url(RUMOURS_URL)?,
        })
    }
}

/// How old a list may get before it is checked again.
fn freshness(force: bool, poll: PollInterval) -> SignedDuration {
    if force {
        return SHORTEST;
    }
    let minutes = poll.minutes().or(PollInterval::default().minutes());
    SignedDuration::from_mins(minutes.unwrap_or_default().into())
}

/// What the tracker shows, from the lists saved last.
pub fn model_tracker(db: &Database, at: Timestamp) -> Result<ModelTracker> {
    let today = Offset::UTC.to_datetime(at).date();
    let mut tracker = ModelTracker::new(
        Lab::bundled()?,
        db.tracker_items(TrackerList::Rumours)?,
        db.tracker_items(TrackerList::Released)?,
        today,
    );
    let check = |list| {
        db.tracker_check(list).map(|check| ListCheck {
            updated: check.success_at.map(WireTimestamp),
            error: check.error,
        })
    };
    tracker.rumour_check = check(TrackerList::Rumours)?;
    tracker.released_check = check(TrackerList::Released)?;
    Ok(tracker)
}

impl RefreshService {
    /// Update the lists that are due. Does nothing while the tracker is off. Returns whether
    /// anything was checked.
    pub async fn refresh_models(&self, force: bool) -> Result<bool> {
        self.refresh_lists(&Addresses::bundled()?, force, Timestamp::now)
            .await
    }

    async fn refresh_lists(
        &self,
        addresses: &Addresses,
        force: bool,
        now: impl Fn() -> Timestamp + Copy + Send + 'static,
    ) -> Result<bool> {
        // A second request waits, and then checks freshness against when the first finished.
        let _running = self.models.lock().await;
        let labs = Lab::bundled()?;
        let (released, rumours) = tokio::join!(
            self.update_list(
                TrackerList::Released,
                &addresses.released,
                |raw| ReadReleasedModels { raw, labs },
                force,
                now,
            ),
            self.update_list(
                TrackerList::Rumours,
                &addresses.rumours,
                |raw| ReadRumours { raw },
                force,
                now,
            ),
        );
        Ok(released? | rumours?)
    }

    async fn update_list<J, T>(
        &self,
        list: TrackerList,
        url: &Url,
        job: impl FnOnce(Arc<str>) -> J,
        force: bool,
        now: impl Fn() -> Timestamp + Copy + Send + 'static,
    ) -> Result<bool>
    where
        J: Job<Reply = Vec<T>>,
        T: Serialize + DeserializeOwned + Send + 'static,
    {
        let at = now();
        let db = self.db.clone();
        let (settings, check) = spawn_blocking(move || {
            let db = lock(&db);
            Ok::<_, Error>((db.settings()?, db.tracker_check(list)?))
        })
        .await??;
        let fresh = freshness(force, settings.poll_interval);
        let is_fresh = |checked: Timestamp| {
            let age = at.duration_since(checked);
            // A later time means the clock was set back.
            !age.is_negative() && age < fresh
        };
        if settings.track_models == TrackModels::Off || check.checked_at.is_some_and(is_fresh) {
            return Ok(false);
        }
        let known = check.reader.as_deref() == Some(READER);
        let cache = check.cache.filter(|_| known);
        let result = async {
            let limit = match list {
                TrackerList::Released => MAX_MODELS_BYTES,
                TrackerList::Rumours => MAX_RESPONSE_BYTES,
            };
            let page = self
                .client
                .get_up_to(limit, url, cache.as_ref(), at)
                .await?;
            let Some(page) = page else {
                return Ok(None);
            };
            let items = self.parser.batch(Lane::Refresh).run(job(page.body)).await?;
            Ok::<_, Failure>(Some((items, page.cache)))
        }
        .await;
        let (db, cooldowns) = (self.db.clone(), self.client.cooldowns.clone());
        spawn_blocking(move || {
            let mut db = lock(&db);
            let done = now();
            let saved = match result {
                Ok(Some((items, cache))) => {
                    db.save_tracker_items(list, &items, &cache, READER, done)
                }
                Ok(None) => db.save_tracker_check(list, done, None),
                Err(failure) => db.save_tracker_check(list, done, Some(&failure.message)),
            };
            if let Err(error) = save_cooldowns(&mut db, &cooldowns, done) {
                tracing::warn!(%error, "Could not save the request limits");
            }
            saved
        })
        .await??;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use diffwire_core::Catalog;
    use std::sync::Mutex;
    use wiremock::{
        Mock, MockServer, ResponseTemplate as Response,
        matchers::{header, method, path},
    };

    const RUMOURS: &str = r#"{"rumours":[{"id":"n2","lab":"google","name":"Neon 2","summary":"S",
        "expected":null,"checked":"2026-12-26","evidence":[{"kind":"official","who":"W","text":"T",
        "date":"2026-12-26","url":"https://example.org/"}]}]}"#;

    fn models(name: &str) -> String {
        format!(
            r#"{{"providers":{{"google":{{"models":{{"m":{{"id":"m","name":"{name}","release_date":"2026-12-20"}}}}}}}}}}"#
        )
    }
    fn minute(minutes: i64) -> Timestamp {
        "2026-12-27T00:00:00Z".parse::<Timestamp>().unwrap() + SignedDuration::from_mins(minutes)
    }
    fn service(track: TrackModels) -> RefreshService {
        let catalog = Catalog {
            categories: Vec::new(),
            sources: Vec::new(),
        };
        let mut db = Database::in_memory(&catalog, minute(0)).unwrap();
        let mut settings = db.settings().unwrap();
        settings.track_models = track;
        db.save_settings(&settings).unwrap();
        let mut service = RefreshService::new(Arc::new(Mutex::new(db)), |_| {}).unwrap();
        service.client.loopback = true;
        service
    }
    fn addresses(server: &MockServer) -> Addresses {
        let base = https_url(&server.uri().replace("http:", "https:")).unwrap();
        Addresses {
            released: base.join("/models").unwrap(),
            rumours: base.join("/rumours").unwrap(),
        }
    }
    async fn serve(server: &MockServer, at: &str, response: Response) {
        Mock::given(method("GET"))
            .and(path(at))
            .respond_with(response)
            .mount(server)
            .await;
    }
    fn good(minutes: i64) -> ListCheck {
        ListCheck {
            updated: Some(WireTimestamp(minute(minutes))),
            error: None,
        }
    }
    fn shown(service: &RefreshService, at: Timestamp) -> ModelTracker {
        model_tracker(&lock(&service.db), at).unwrap()
    }

    #[tokio::test]
    async fn nothing_is_fetched_until_the_tracker_is_on() {
        let server = MockServer::start().await;
        let service = service(TrackModels::Off);
        let lists = addresses(&server);
        assert!(
            !service
                .refresh_lists(&lists, true, || minute(0))
                .await
                .unwrap()
        );
        assert!(server.received_requests().await.unwrap().is_empty());
        assert_eq!(
            shown(&service, minute(0)).rumour_check,
            ListCheck::default()
        );
    }

    #[tokio::test]
    async fn lists_are_checked_when_due_and_survive_a_failure() {
        let server = MockServer::start().await;
        let (service, lists) = (service(TrackModels::On), addresses(&server));
        let etag = |body: String| {
            Response::new(200)
                .insert_header("etag", "\"1\"")
                .set_body_string(body)
        };
        // The real list is close to the usual limit.
        let large = models("Neon") + &" ".repeat(MAX_RESPONSE_BYTES);
        serve(&server, "/models", etag(large)).await;
        serve(&server, "/rumours", etag(RUMOURS.into())).await;
        assert!(
            service
                .refresh_lists(&lists, false, || minute(0))
                .await
                .unwrap()
        );
        assert!(
            !service
                .refresh_lists(&lists, false, || minute(14))
                .await
                .unwrap()
        );
        let tracker = shown(&service, minute(14));
        assert_eq!(tracker.rumour_check, good(0));
        assert_eq!(tracker.released_check, good(0));
        assert_eq!(tracker.released[0].name, "Neon");
        assert_eq!(tracker.rumours[0].rumour.name, "Neon 2");

        // Unchanged rumours, while the other list is down.
        server.reset().await;
        Mock::given(path("/rumours"))
            .and(header("if-none-match", "\"1\""))
            .respond_with(Response::new(304))
            .expect(1)
            .mount(&server)
            .await;
        serve(&server, "/models", Response::new(404)).await;
        assert!(
            service
                .refresh_lists(&lists, false, || minute(15))
                .await
                .unwrap()
        );
        let tracker = shown(&service, minute(15));
        assert_eq!((tracker.released.len(), tracker.rumours.len()), (1, 1));
        assert_eq!(tracker.rumour_check, good(15));
        assert_eq!(tracker.released_check.updated, good(0).updated);
        assert!(tracker.released_check.error.is_some());

        // The rumoured model comes out.
        server.reset().await;
        serve(&server, "/models", etag(models("Neon 2"))).await;
        serve(&server, "/rumours", Response::new(304)).await;
        assert!(
            service
                .refresh_lists(&lists, true, || minute(16))
                .await
                .unwrap()
        );
        let tracker = shown(&service, minute(16));
        assert!(tracker.rumours.is_empty());
        assert_eq!(tracker.released_check, good(16));
    }

    #[tokio::test]
    async fn waiting_refresh_sees_completion_time_and_persists_cooldowns() {
        let server = MockServer::start().await;
        let (service, lists) = (service(TrackModels::On), addresses(&server));
        let delay = std::time::Duration::from_millis(40);
        Mock::given(path("/models"))
            .respond_with(
                Response::new(200)
                    .set_body_string(models("Neon"))
                    .set_delay(delay),
            )
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(path("/rumours"))
            .respond_with(
                Response::new(429)
                    .insert_header("retry-after", "120")
                    .set_delay(delay),
            )
            .expect(1)
            .mount(&server)
            .await;

        let base = minute(0);
        let started = std::time::Instant::now();
        // Speed up the clock so the 40 ms request exceeds the 15 s manual debounce.
        let fast_clock = move || {
            let scaled = started.elapsed().as_millis() as i64;
            base + SignedDuration::from_secs(scaled)
        };
        let (first, second) = tokio::join!(
            service.refresh_lists(&lists, true, fast_clock),
            service.refresh_lists(&lists, true, fast_clock),
        );
        assert!(first.unwrap() ^ second.unwrap());
        assert!(
            lock(&service.db)
                .cooldowns()
                .unwrap()
                .contains_key("127.0.0.1")
        );
    }
}
