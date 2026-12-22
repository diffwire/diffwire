mod paging;
mod persistence;
mod progress;
mod releases;
use persistence::{Report, persist};
use progress::Progress;
#[cfg(test)]
mod tests;

use crate::{
    Failure, Status,
    client::{Client, MAX_REQUESTS, Page},
    cooldown::Cooldowns,
    digest, lock, malformed,
    parse::{self, ExtractArticle, Files, FindArticles, FindLazyDetails, ListDirectory, TidyNote},
    worker::{Batch, Lane, Parser},
};
use diffwire_core::{
    Adapter, ArticleExpansion, MAX_MESSAGE_BYTES, Release, Source, SyncState, TidyNotes,
    TidySection, https_url, shorten,
    sync::{Decision, RefreshGate, Schedule},
};
use diffwire_storage::{Database, HttpCache, Ingestion};
use futures_util::{StreamExt, TryStreamExt, stream};
use jiff::Timestamp;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::{Arc, Mutex},
};
use tokio::{sync::Semaphore, task::spawn_blocking};
use url::Url;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Storage(#[from] diffwire_storage::Error),
    #[error(transparent)]
    Worker(#[from] tokio::task::JoinError),
    #[error(transparent)]
    Domain(#[from] diffwire_core::AppError),
    #[error(transparent)]
    SerializeFingerprint(#[from] serde_json::Error),
}

#[derive(Debug)]
pub enum Event {
    Started(Vec<String>),
    Skipped(String, Decision),
    Checking(String),
    Checked {
        source_id: String,
        status: Status,
        count: usize,
        new_count: usize,
        error: Option<String>,
    },
    Failed {
        source_id: String,
        error: String,
    },
    Completed {
        at: Timestamp,
        failed_count: usize,
        error: Option<String>,
    },
}

type Result<T> = std::result::Result<T, Error>;
type Gate = Arc<Mutex<RefreshGate>>;
struct Job {
    gate: Gate,
    source: Source,
    config: String,
    previous: Ingestion,
    /// What the last receipt saw, even when changed settings cleared `previous.blobs`.
    recorded: BTreeMap<String, String>,
    /// The last receipt came from the address that the source has now.
    same_endpoint: bool,
    first_sync: bool,
    reparsed: bool,
}
impl Drop for Job {
    fn drop(&mut self) {
        lock(&self.gate).finish(&self.source.id)
    }
}
impl Job {
    /// Whether the last receipt describes this directory. One at another address counts only
    /// if they share a file, as after a rename. Otherwise nothing recorded matches its files.
    fn knows_directory(&self, blobs: &BTreeMap<String, String>) -> bool {
        !self.first_sync
            && (self.same_endpoint
                || blobs
                    .iter()
                    .any(|(name, sha)| self.recorded.get(name) == Some(sha)))
    }

    /// What the source listed before, for parsing these files. A known directory stays known
    /// after its settings change, so a batch without a match does not hold up the rest.
    fn seen(&self, blobs: &BTreeMap<String, String>) -> parse::Seen<'_> {
        if self.first_sync {
            return None;
        }
        let still_applies = if self.source.adapter == Adapter::GithubDirChangelogs {
            self.knows_directory(blobs)
        } else {
            // A new parser changes nothing about which posts a day had.
            self.reparsed
        };
        Some(if still_applies {
            &self.recorded
        } else {
            &self.previous.blobs
        })
    }
}

struct Group {
    url: Url,
    jobs: Vec<Job>,
    cache: Option<HttpCache>,
    show_prereleases: bool,
    /// Ids read from first-sync pages after the first.
    later_pages: std::collections::HashSet<String>,
    paging_failure: Option<Failure>,
}

enum Scope {
    All,
    Source(String),
    Category(String),
}

const MAX_GROUPS: usize = 4;
/// Files one check of a changelog directory may download, newest versions first.
const MAX_DIRECTORY_FILES: usize = 50;
/// Products one page may ask to load details for. Real pages have a handful.
const MAX_DETAIL_PRODUCTS: usize = 16;
/// Bump when adapter parsing changes so cached ETag/Last-Modified validators
/// do not short-circuit a one-time re-fetch of updated release bodies.
const PARSER_REVISION: u32 = 10;
pub struct RefreshService {
    db: Arc<Mutex<Database>>,
    client: Client,
    parser: Parser,
    gate: Gate,
    slots: Semaphore,
    emit: Arc<dyn Fn(Event) + Send + Sync>,
}

/// Identifies what a source is parsed with: its settings and the parser itself.
fn config(source: &Source, url: &Url, revision: u32) -> Result<String> {
    Ok(digest(serde_json::to_vec(&(
        url.as_str(),
        source.adapter,
        &source.selectors,
        &source.product_filter,
        revision,
    ))?))
}

fn fingerprint(config: &str, cache: &HttpCache) -> String {
    format!(
        "{config}:{}",
        digest(format!("{:?}:{:?}", cache.etag, cache.last_modified))
    )
}

impl RefreshService {
    pub fn new(
        db: Arc<Mutex<Database>>,
        emit: impl Fn(Event) + Send + Sync + 'static,
    ) -> reqwest::Result<Self> {
        let mut client = Client::new()?;
        // Without these, the first check only finds out about a limit again.
        client.cooldowns = Cooldowns::new(lock(&db).cooldowns().unwrap_or_else(|error| {
            tracing::warn!(%error, "Could not read the request limits");
            HashMap::new()
        }));
        Ok(Self {
            db,
            client,
            parser: Parser::default(),
            gate: Gate::default(),
            slots: Semaphore::new(MAX_GROUPS),
            emit: Arc::new(emit),
        })
    }

    pub async fn refresh_all(&self, force: bool, at: Timestamp) -> Result<()> {
        self.refresh(Scope::All, force, at).await
    }
    pub async fn refresh_source(&self, id: &str, force: bool, at: Timestamp) -> Result<()> {
        self.refresh(Scope::Source(id.into()), force, at).await
    }
    pub async fn refresh_category(&self, id: &str, force: bool, at: Timestamp) -> Result<()> {
        self.refresh(Scope::Category(id.into()), force, at).await
    }

    /// Inspect a user-supplied URL and return a ready-to-save source plus up to
    /// 3 preview entries, without writing anything to the database.
    pub async fn discover_source(
        &self,
        input: &str,
        existing: &[Source],
        at: Timestamp,
    ) -> std::result::Result<diffwire_core::DiscoverResult, String> {
        let library = diffwire_core::Catalog::bundled().map_err(|err| err.to_string())?;
        let result = crate::discover::discover_with_client(
            &self.client,
            &self.parser.batch(Lane::User),
            &library,
            existing,
            input,
            at,
        )
        .await;
        let (db, cooldowns) = (self.db.clone(), self.client.cooldowns.clone());
        let saved = spawn_blocking(move || save_cooldowns(&mut lock(&db), &cooldowns, at)).await;
        if let Err(error) = saved.map_err(Error::from).and_then(|saved| Ok(saved?)) {
            tracing::warn!(%error, "Could not save the request limits");
        }
        result
    }

    /// Organise a stored note for reading. One that cannot be tidied is shown as it is.
    pub async fn tidy(&self, release: &Release, source_name: Option<String>) -> TidyNotes {
        let title = diffwire_core::tidy_title(
            &release.title,
            source_name.as_deref(),
            release.version.as_deref(),
        );
        self.parser
            .batch(Lane::User)
            .run(TidyNote::new(release.clone(), source_name))
            .await
            .unwrap_or_else(|failure| {
                tracing::warn!(reason = failure.message, "Could not tidy a note");
                TidyNotes {
                    title,
                    sections: vec![TidySection::untidied(release.body_markdown.clone())],
                    ..TidyNotes::default()
                }
            })
    }

    /// When the next source that the regular poll does not suit is due.
    pub async fn next_due(&self, at: Timestamp) -> Result<Option<Timestamp>> {
        let db = self.db.clone();
        spawn_blocking(move || {
            let db = lock(&db);
            let poll = db.settings()?.poll_interval;
            let targets = db.refresh_targets(None)?;
            let states = states(&db)?;
            let sources = db.catalog()?.sources;
            let schedule = Schedule::new(poll, &sources, &states, at);
            Ok(sources
                .iter()
                .filter(|source| targets.contains(&source.id))
                .filter_map(|source| schedule.wake_at(source, states.get(&source.id)))
                .min())
        })
        .await?
    }

    async fn refresh(&self, scope: Scope, force: bool, at: Timestamp) -> Result<()> {
        let mut progress = Progress::new(self.emit.as_ref(), at);
        let result = self.execute(scope, force, at, &mut progress).await;
        progress.error = result
            .as_ref()
            .err()
            .map(|error| shorten(error.to_string(), MAX_MESSAGE_BYTES));
        result
    }

    async fn execute(
        &self,
        scope: Scope,
        force: bool,
        at: Timestamp,
        progress: &mut Progress<'_>,
    ) -> Result<()> {
        let db = self.db.clone();
        let gate = self.gate.clone();
        let (groups, skipped) =
            spawn_blocking(move || plan(&lock(&db), gate, scope, force, at)).await??;
        progress.pending = groups
            .iter()
            .flat_map(|group| group.jobs.iter().map(|job| job.source.id.clone()))
            .collect();
        (self.emit)(Event::Started(progress.pending.iter().cloned().collect()));
        for event in skipped {
            (self.emit)(event)
        }
        let mut work: stream::FuturesUnordered<_> = groups
            .into_iter()
            .map(|group| self.run(group, at))
            .collect();
        let mut first_error = None;
        while let Some(result) = work.next().await {
            let error = match result {
                Ok(report) => {
                    for event in report.events {
                        progress.checked(event)
                    }
                    report.error
                }
                Err(error) => Some(error),
            };
            if first_error.is_none() {
                first_error = error;
            }
        }
        let db = self.db.clone();
        if let Err(error) = spawn_blocking(move || lock(&db).prune_expired(at)).await?
            && first_error.is_none()
        {
            first_error = Some(Error::Storage(error));
        }
        first_error.map_or(Ok(()), Err)
    }

    async fn run(&self, mut group: Group, at: Timestamp) -> Result<Report> {
        let _permit = self.slots.acquire().await;
        for job in &group.jobs {
            (self.emit)(Event::Checking(job.source.id.clone()))
        }
        let page = match self.client.get(&group.url, group.cache.as_ref(), at).await {
            Ok(Some(first)) if group.pages_first_sync() => {
                self.first_sync_pages(first, &group, at).await.map(|pages| {
                    group.later_pages = pages.later;
                    group.paging_failure = pages.failure;
                    Some(pages.page)
                })
            }
            other => other,
        };
        let files = match &page {
            Ok(Some(page))
                if group
                    .jobs
                    .iter()
                    .any(|job| job.source.adapter == Adapter::GithubDirChangelogs) =>
            {
                self.files(page, &group.jobs, at).await
            }
            Ok(Some(page))
                if group
                    .jobs
                    .iter()
                    .any(|job| job.source.adapter == Adapter::HtmlScraper) =>
            {
                self.lazy_details(page, &group.jobs, at).await
            }
            _ => Ok(Files::default()),
        };
        let articles = match &page {
            Ok(Some(page))
                if group
                    .jobs
                    .iter()
                    .any(|j| parse::article_expansion(&j.source).is_some()) =>
            {
                self.articles(page, &group.jobs, at).await
            }
            _ => HashMap::new(),
        };
        let parsed = self.parse(&group, &page, &files, articles, at).await;
        let (db, cooldowns) = (self.db.clone(), self.client.cooldowns.clone());
        Ok(spawn_blocking(move || persist(db, group, page, parsed, &cooldowns, at)).await?)
    }

    async fn articles(
        &self,
        page: &Page,
        jobs: &[Job],
        at: Timestamp,
    ) -> HashMap<String, crate::Result<Files>> {
        let parser = &self.parser.batch(Lane::Refresh);
        let mut results = HashMap::new();
        let mut plans = HashMap::new();
        // Sources share a download, but each reads it with its own settings.
        let mut pending = BTreeMap::<Url, Vec<ArticleExpansion>>::new();
        for (job, config) in jobs
            .iter()
            .filter_map(|j| Some((j, parse::article_expansion(&j.source)?)))
        {
            let find = FindArticles {
                source: job.source.clone(),
                raw: page.body.clone(),
                base: page.url.clone(),
            };
            let links = match parser.run(find).await {
                Ok(links) => links,
                Err(failure) => {
                    results.insert(job.source.id.clone(), Err(failure));
                    continue;
                }
            };
            for (i, (url, stamp)) in links.iter().enumerate() {
                if i == 0 || job.previous.blobs.get(url.as_str()) != Some(stamp) {
                    let configs = pending.entry(url.clone()).or_default();
                    if !configs.contains(config) {
                        configs.push(config.clone());
                    }
                }
            }
            plans.insert(job.source.id.clone(), (config, links));
        }
        // Limit each response in Client and retain only extracted article content.
        let requests = stream::iter(pending)
            .map(|(url, configs)| async move {
                let bodies = self.article(parser, &url, configs, at).await;
                (url, bodies)
            })
            .buffered(MAX_REQUESTS);
        tokio::pin!(requests);
        let mut remaining = crate::client::MAX_ARTICLE_BYTES;
        let mut downloaded = HashMap::new();
        while let Some((url, mut bodies)) = requests.next().await {
            for (_, body) in &mut bodies {
                if let Ok(text) = body
                    && let Err(failure) = reserve_article(text.len(), &mut remaining)
                {
                    *body = Err(failure);
                }
            }
            downloaded.insert(url, bodies);
        }
        for job in jobs {
            let Some((config, links)) = plans.remove(&job.source.id) else {
                continue;
            };
            let mut files = Files::default();
            let mut warnings = Vec::new();
            for (url, stamp) in links {
                let body = downloaded.get(&url).and_then(|bodies| {
                    let (_, body) = bodies.iter().find(|(used, _)| used == config)?;
                    Some(body)
                });
                match body {
                    Some(Ok(body)) => {
                        files.articles.insert(url.to_string(), body.clone());
                        files.blobs.insert(url.into(), stamp);
                        continue;
                    }
                    Some(Err(failure)) => {
                        warnings.push(format!("{} ({})", url.path(), failure.message))
                    }
                    None => {}
                }
                if let Some(previous) = job.previous.blobs.get(url.as_str()) {
                    files.blobs.insert(url.into(), previous.clone());
                }
            }
            if !warnings.is_empty() {
                files.warning = Some(format!("Article warning: {}", warnings.join(", ")));
            }
            results.insert(job.source.id.clone(), Ok(files));
        }
        results
    }

    /// Download an article once, and extract it with each of these settings.
    async fn article(
        &self,
        parser: &Batch<'_>,
        url: &Url,
        configs: Vec<ArticleExpansion>,
        at: Timestamp,
    ) -> Vec<(ArticleExpansion, crate::Result<Arc<str>>)> {
        let page = self
            .client
            .get(url, None, at)
            .await
            .and_then(|page| page.ok_or_else(|| malformed("missing article")));
        let mut bodies = Vec::with_capacity(configs.len());
        for config in configs {
            let body = match &page {
                Ok(page) => {
                    let raw = page.body.clone();
                    let config = config.clone();
                    parser.run(ExtractArticle { raw, config }).await
                }
                Err(failure) => Err(failure.clone()),
            };
            bodies.push((config, body));
        }
        bodies
    }

    async fn files(&self, page: &Page, jobs: &[Job], at: Timestamp) -> crate::Result<Files> {
        let raw = page.body.clone();
        let parser = self.parser.batch(Lane::Refresh);
        let listing = parser.run(ListDirectory { raw }).await?;
        let mut files = Files::default();
        let mut pending = Vec::new();
        for file in listing {
            files.blobs.insert(file.name.clone(), file.sha.clone());
            if jobs
                .iter()
                .filter(|job| job.source.adapter == Adapter::GithubDirChangelogs)
                .any(|job| job.previous.blobs.get(&file.name) != Some(&file.sha))
            {
                pending.push(file);
            }
        }
        // Each source decides whether the rest is history or waits for a later refresh.
        files.skipped = parse::keep_newest(&mut pending, MAX_DIRECTORY_FILES);
        let requests = stream::iter(pending)
            .map(|file| async move {
                let url = https_url(
                    file.download_url
                        .as_deref()
                        .ok_or_else(|| malformed("no download URL"))?,
                )
                .map_err(malformed)?;
                let page = self
                    .client
                    .get(&url, None, at)
                    .await?
                    .ok_or_else(|| malformed("missing file"))?;
                Ok::<_, Failure>((file, page.body))
            })
            .buffered(MAX_REQUESTS);
        tokio::pin!(requests);
        let mut remaining = crate::client::MAX_RESPONSE_BYTES;
        while let Some((file, body)) = requests.try_next().await? {
            remaining = remaining
                .checked_sub(body.len())
                .ok_or_else(|| malformed("directory exceeds 8 MiB"))?;
            files.changed.push((file, body));
        }
        Ok(files)
    }

    async fn lazy_details(&self, page: &Page, jobs: &[Job], at: Timestamp) -> crate::Result<Files> {
        if !parse::lists_lazy_details(&page.body) {
            return Ok(Files::default());
        }
        let entries = jobs
            .iter()
            .filter(|job| job.source.adapter == Adapter::HtmlScraper)
            .filter_map(|job| job.source.selectors.as_ref().map(|s| s.entry.clone()))
            .collect();
        let raw = page.body.clone();
        let parser = self.parser.batch(Lane::Refresh);
        let products = parser.run(FindLazyDetails { raw, entries }).await?;
        if products.is_empty() {
            return Ok(Files::default());
        }
        if products.len() > MAX_DETAIL_PRODUCTS {
            return Err(malformed("page asks for too many changelog details"));
        }
        let base_url = page.url.clone();
        let requests = stream::iter(products)
            .map(|product| {
                let base_url = base_url.clone();
                async move {
                    if !parse::is_product_slug(&product) {
                        return Err(malformed("invalid changelog details product slug"));
                    }
                    let url =
                        parse::link(&base_url, &format!("/api/changelog-details/{product}.json"))
                            .filter(|resolved| resolved.host_str() == base_url.host_str())
                            .ok_or_else(|| malformed("invalid changelog details URL"))?;
                    let response = self
                        .client
                        .get(&url, None, at)
                        .await?
                        .ok_or_else(|| malformed("missing changelog details JSON"))?;
                    Ok::<_, Failure>((product, response.body))
                }
            })
            .buffered(MAX_REQUESTS);
        tokio::pin!(requests);
        let mut files = Files::default();
        let mut remaining = crate::client::MAX_RESPONSE_BYTES;
        while let Some((product, body)) = requests.try_next().await? {
            remaining = remaining
                .checked_sub(body.len())
                .ok_or_else(|| malformed("changelog details exceed 8 MiB"))?;
            files.details.insert(product, body);
        }
        Ok(files)
    }
}

fn reserve_article(bytes: usize, remaining: &mut usize) -> crate::Result<()> {
    *remaining = remaining
        .checked_sub(bytes)
        .ok_or_else(|| malformed("article skipped: download budget exceeded"))?;
    Ok(())
}

fn states(db: &Database) -> Result<HashMap<String, SyncState>> {
    Ok(db
        .sync_states()?
        .into_iter()
        .map(|state| (state.source_id.clone(), state))
        .collect())
}

/// Call with the database locked, so that an older record cannot replace a newer one.
fn save_cooldowns(
    db: &mut Database,
    cooldowns: &Cooldowns,
    at: Timestamp,
) -> diffwire_storage::Result<()> {
    db.save_cooldowns(&cooldowns.unexpired(at))
}

fn plan(
    db: &Database,
    gate: Gate,
    scope: Scope,
    force: bool,
    at: Timestamp,
) -> Result<(Vec<Group>, Vec<Event>)> {
    let targets = match scope {
        Scope::All => db.refresh_targets(None)?,
        Scope::Category(id) => db.refresh_targets(Some(&id))?,
        Scope::Source(id) => [id].into(),
    };
    let settings = db.settings()?;
    let poll = settings.poll_interval;
    let show_prereleases = settings.show_prereleases == diffwire_core::ShowPrereleases::On;
    let mut caches = db.http_caches()?;
    let mut receipts = db.ingestions()?;
    let mut states = states(db)?;
    let sources = db.catalog()?.sources;
    let schedule = Schedule::new(poll, &sources, &states, at);
    let mut groups = HashMap::new();
    let mut skipped = Vec::new();
    for source in sources
        .into_iter()
        .filter(|source| targets.contains(&source.id))
    {
        let url = source.fetch_url()?;
        let config = config(&source, &url, PARSER_REVISION)?;
        // Read before starting: only a Job releases the gate, so nothing may fail in between.
        let first_sync = db.is_first_sync(&source.id)?;
        let mut previous = receipts.remove(&source.id).unwrap_or_default();
        let prior = previous.fingerprint.split_once(':').map(|(prior, _)| prior);
        let same_config = prior == Some(config.as_str());
        let mut state = states.remove(&source.id);
        // A check with other settings does not make a manual refresh unnecessary.
        if !same_config && let Some(state) = &mut state {
            state.last_success_at = None;
        }
        let decision = lock(&gate).try_start(&source, &schedule, state.as_ref(), force);
        if decision != Decision::Start {
            skipped.push(Event::Skipped(source.id, decision));
            continue;
        }
        let reparsed = prior.is_some_and(|prior| {
            (0..PARSER_REVISION)
                .any(|revision| self::config(&source, &url, revision).is_ok_and(|old| old == prior))
        });
        let recorded = previous.blobs.clone();
        // Older receipts have no endpoint, but their settings include it.
        let same_endpoint =
            same_config || reparsed || previous.endpoint.as_deref() == Some(url.as_str());
        if !same_config {
            previous.blobs.clear();
        }
        // An unchanged listing stores no receipt, so read it once to record the endpoint.
        let lacks_endpoint =
            source.adapter == Adapter::GithubDirChangelogs && previous.endpoint.is_none();
        let group = groups.entry(url.clone()).or_insert_with(|| Group {
            cache: caches.remove(url.as_str()),
            url,
            jobs: Vec::new(),
            show_prereleases,
            later_pages: Default::default(),
            paging_failure: None,
        });
        // A validator is usable only when every due parser consumed that exact representation.
        if lacks_endpoint
            || group
                .cache
                .as_ref()
                .is_some_and(|validators| previous.fingerprint != fingerprint(&config, validators))
        {
            group.cache = None;
        }
        group.jobs.push(Job {
            gate: gate.clone(),
            first_sync,
            reparsed,
            source,
            config,
            previous,
            recorded,
            same_endpoint,
        });
    }
    Ok((groups.into_values().collect(), skipped))
}
