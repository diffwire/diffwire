//! What a parse worker can be asked to do. A new way to parse publisher data is a new job here.

use super::{
    adapters::{self, File, Files, articles},
    discovery::{self, FeedSummary, PageSummary},
    models, pages, tidy,
};
use crate::{Failure, Result, malformed, worker::MAX_REPLY_BYTES};
use diffwire_core::{ArticleExpansion, Lab, Release, ReleasedModel, Rumour, Source, TidyNotes};
use jiff::Timestamp;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::{BTreeMap, HashSet},
    sync::Arc,
};
use url::Url;

/// A question for a worker, and the type of its answer.
pub trait Job: Into<Request> + Send + 'static {
    type Reply: Serialize + DeserializeOwned + Send + 'static;
}

/// Kept apart from `Job` and private, so that only `answer` can run one.
trait Run: Job {
    fn run(self) -> Result<Self::Reply>;
}

macro_rules! jobs {
    ($($(#[$attr:meta])* $job:ident => $reply:ty,)+) => {
        #[derive(Serialize, Deserialize)]
        pub enum Request {
            $($(#[$attr])* $job($job),)+
        }

        $(
            $(#[$attr])*
            impl Job for $job {
                type Reply = $reply;
            }

            $(#[$attr])*
            impl From<$job> for Request {
                fn from(job: $job) -> Self {
                    Self::$job(job)
                }
            }
        )+

        fn run(request: Request) -> serde_json::Result<Vec<u8>> {
            match request {
                $($(#[$attr])* Request::$job(job) => serde_json::to_vec(&job.run()),)+
            }
        }
    };
}

jobs! {
    ParseReleases => Parsed,
    MergePages => MergedPages,
    ListDirectory => Vec<File>,
    FindLazyDetails => Vec<String>,
    FindArticles => Vec<(Url, String)>,
    ExtractArticle => Arc<str>,
    InspectFeed => Option<FeedSummary>,
    InspectPage => PageSummary,
    TidyNote => TidyNotes,
    ReadReleasedModels => Vec<ReleasedModel>,
    ReadRumours => Vec<Rumour>,
    #[cfg(test)]
    Fault => String,
}

/// Do the job in a request, and return its result for `Batch::run`. Runs in the worker.
pub fn answer(request: Vec<u8>) -> Vec<u8> {
    let parsed = serde_json::from_slice(&request);
    // The job holds its own copy of the text by now.
    drop(request);
    let reply = parsed.and_then(run).map_err(malformed);
    let failure = match reply {
        Ok(reply) if reply.len() <= MAX_REPLY_BYTES => return reply,
        Ok(_) => malformed("the notes are too long to read at once"),
        Err(failure) => failure,
    };
    // An empty reply counts as a protocol error.
    serde_json::to_vec(&Err::<(), Failure>(failure)).unwrap_or_default()
}

/// Read the releases that a source lists.
#[derive(Serialize, Deserialize)]
pub struct ParseReleases {
    pub source: Source,
    pub base: Url,
    pub raw: Arc<str>,
    pub files: Files,
    pub now: Timestamp,
    /// What the source listed before, unless this is its first sync.
    pub seen: Option<BTreeMap<String, String>>,
}

#[derive(Serialize, Deserialize)]
pub struct Parsed {
    releases: Vec<Release>,
    /// Which releases have `github_body_at_limit`, a mark that is left out of their JSON.
    at_body_limit: HashSet<usize>,
    /// Each day's posts, to compare with the next time.
    pub seen: BTreeMap<String, String>,
    /// Days that may be cut short without us knowing what is missing.
    pub partial_days: HashSet<String>,
}

impl Parsed {
    pub fn into_releases(self) -> Vec<Release> {
        let mut releases = self.releases;
        for (index, release) in releases.iter_mut().enumerate() {
            release.github_body_at_limit = self.at_body_limit.contains(&index);
        }
        releases
    }
}

impl Run for ParseReleases {
    fn run(self) -> Result<Parsed> {
        let (releases, window) = adapters::parse_since(
            &self.source,
            &self.base,
            &self.raw,
            &self.files,
            self.now,
            self.seen.as_ref(),
        )?;
        let marked = releases.iter().enumerate();
        Ok(Parsed {
            at_body_limit: marked
                .filter(|(_, release)| release.github_body_at_limit)
                .map(|(index, _)| index)
                .collect(),
            releases,
            seen: window.seen,
            partial_days: window.partial,
        })
    }
}

/// Join the pages of a release list that is read for the first time, and tell whether the
/// sources need another one.
#[derive(Serialize, Deserialize)]
pub struct MergePages {
    pub pages: Vec<Arc<str>>,
    pub sources: Vec<Source>,
    pub show_prereleases: bool,
    pub url: Url,
    pub now: Timestamp,
}

#[derive(Serialize, Deserialize)]
pub struct MergedPages {
    /// Every page's releases, or nothing if there is only one page.
    pub body: Option<Arc<str>>,
    /// Ids found only on later pages.
    pub later: HashSet<String>,
    /// How many releases the last page has.
    pub last: usize,
    /// Every source has enough releases that it will show.
    pub satisfied: bool,
}

impl Run for MergePages {
    fn run(self) -> Result<MergedPages> {
        pages::merge(self)
    }
}

/// Read a listing of changelog files.
#[derive(Serialize, Deserialize)]
pub struct ListDirectory {
    pub raw: Arc<str>,
}

impl Run for ListDirectory {
    fn run(self) -> Result<Vec<File>> {
        adapters::listing(&self.raw)
    }
}

/// Find the products whose details a page loads separately, in the entries of these selectors.
#[derive(Serialize, Deserialize)]
pub struct FindLazyDetails {
    pub raw: Arc<str>,
    pub entries: Vec<String>,
}

impl Run for FindLazyDetails {
    fn run(self) -> Result<Vec<String>> {
        adapters::lazy_detail_products(&self.raw, &self.entries)
    }
}

/// Find the articles that a feed's teasers link to, with a stamp that tells when one changed.
#[derive(Serialize, Deserialize)]
pub struct FindArticles {
    pub source: Source,
    pub raw: Arc<str>,
    pub base: Url,
}

impl Run for FindArticles {
    fn run(self) -> Result<Vec<(Url, String)>> {
        articles::links(&self.source, &self.raw, &self.base)
    }
}

/// Take the notes out of an article's page.
#[derive(Serialize, Deserialize)]
pub struct ExtractArticle {
    pub raw: Arc<str>,
    pub config: ArticleExpansion,
}

impl Run for ExtractArticle {
    fn run(self) -> Result<Arc<str>> {
        articles::extract(&self.raw, &self.config)
            .map(Arc::from)
            .ok_or_else(|| malformed("missing article content"))
    }
}

/// Describe a feed, or return nothing if this is not one or it is empty.
#[derive(Serialize, Deserialize)]
pub struct InspectFeed {
    pub raw: Arc<str>,
}

impl Run for InspectFeed {
    fn run(self) -> Result<Option<FeedSummary>> {
        Ok(discovery::feed(&self.raw))
    }
}

/// Find a page's title and the feeds it offers.
#[derive(Serialize, Deserialize)]
pub struct InspectPage {
    pub raw: Arc<str>,
    pub url: Url,
}

impl Run for InspectPage {
    fn run(self) -> Result<PageSummary> {
        discovery::page(&self.raw, &self.url)
    }
}

/// Organise a stored note for reading.
#[derive(Serialize, Deserialize)]
pub struct TidyNote {
    release: Release,
    at_body_limit: bool,
    source_name: Option<String>,
}

impl TidyNote {
    pub fn new(release: Release, source_name: Option<String>) -> Self {
        Self {
            at_body_limit: release.github_body_at_limit,
            release,
            source_name,
        }
    }
}

impl Run for TidyNote {
    fn run(mut self) -> Result<TidyNotes> {
        self.release.github_body_at_limit = self.at_body_limit;
        Ok(tidy::tidy_release_with_source(
            &self.release,
            self.source_name.as_deref(),
        ))
    }
}

/// Read which models these labs have released.
#[derive(Serialize, Deserialize)]
pub struct ReadReleasedModels {
    pub raw: Arc<str>,
    pub labs: Vec<Lab>,
}

impl Run for ReadReleasedModels {
    fn run(self) -> Result<Vec<ReleasedModel>> {
        models::released(&self.raw, &self.labs)
    }
}

/// Read the list of rumoured models.
#[derive(Serialize, Deserialize)]
pub struct ReadRumours {
    pub raw: Arc<str>,
}

impl Run for ReadRumours {
    fn run(self) -> Result<Vec<Rumour>> {
        models::rumours(&self.raw)
    }
}

/// Ways for a worker to go wrong, to test that nothing else does.
#[cfg(test)]
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub enum Fault {
    None,
    StackOverflow,
    Hang,
    MemoryBomb,
    Panic,
    MalformedReply,
    OversizedReply,
}

#[cfg(test)]
impl Run for Fault {
    fn run(self) -> Result<String> {
        #[allow(unconditional_recursion)]
        fn descend(depth: u64) -> u64 {
            std::hint::black_box(descend(std::hint::black_box(depth + 1))) + 1
        }
        match self {
            Self::None => return Ok("fine".into()),
            Self::StackOverflow => return Ok(descend(0).to_string()),
            Self::Hang => loop {
                std::thread::park();
            },
            Self::MemoryBomb => {
                let mut held = Vec::new();
                loop {
                    held.push(vec![1_u8; 1 << 20]);
                    std::hint::black_box(&held);
                }
            }
            Self::Panic => panic!("on purpose"),
            Self::MalformedReply | Self::OversizedReply => {}
        }
        // Get past `answer`, which never writes either of these.
        use std::io::Write;
        let reply: &[u8] = match self {
            Self::OversizedReply => &[0xff; 8],
            _ => b"\x04\0\0\0nope",
        };
        let mut pipe = std::io::stdout();
        pipe.write_all(reply).and_then(|()| pipe.flush()).unwrap();
        Ok(String::new())
    }
}
