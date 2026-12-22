//! First-sync paging for busy `github_releases` repositories.
use super::{Adapter, Arc, Group, Job, Lane, RefreshService, Timestamp};
use crate::{Failure, Result, client::Page, malformed, parse::MergePages};
use diffwire_core::GITHUB_PAGE_SIZE;
use std::collections::HashSet;
use url::Url;

/// Pages read on a first sync, counting the one already fetched.
const MAX_FIRST_SYNC_PAGES: usize = 3;

/// The same endpoint with another page, built here and never taken from a response.
fn page_url(base: &Url, number: usize) -> Option<Url> {
    if !base.path().ends_with("/releases") {
        return None;
    }
    let mut url = base.clone();
    url.query_pairs_mut()
        .clear()
        .append_pair("per_page", &GITHUB_PAGE_SIZE.to_string())
        .append_pair("page", &number.to_string());
    Some(url)
}

impl Job {
    fn pages_first_sync(&self) -> bool {
        self.first_sync && self.source.adapter == Adapter::GithubReleases
    }
}

impl Group {
    pub(super) fn pages_first_sync(&self) -> bool {
        self.jobs.iter().any(Job::pages_first_sync)
    }
}

/// The releases read on a first sync.
pub(super) struct Pages {
    /// The first page's validators with every page's releases.
    pub page: Page,
    /// Ids found only on later pages.
    pub later: HashSet<String>,
    /// Why paging ended early, when it did.
    pub failure: Option<Failure>,
}

impl RefreshService {
    /// Read further pages until enough releases would be visible.
    /// Page one is already a valid first sync, so a failed extra page (rate limit,
    /// server error) ends paging instead of discarding it.
    pub(super) async fn first_sync_pages(
        &self,
        first: Page,
        group: &Group,
        at: Timestamp,
    ) -> Result<Pages> {
        let mut result = Pages {
            page: first,
            later: HashSet::new(),
            failure: None,
        };
        let sources: Vec<_> = group
            .jobs
            .iter()
            .filter(|job| job.pages_first_sync())
            .map(|job| job.source.clone())
            .collect();
        let merge = |pages: &[Arc<str>]| MergePages {
            pages: pages.to_vec(),
            sources: sources.clone(),
            show_prereleases: group.show_prereleases,
            url: result.page.url.clone(),
            now: at,
        };
        let parser = self.parser.batch(Lane::Refresh);
        let mut pages = vec![result.page.body.clone()];
        let mut merged = parser.run(merge(&pages)).await?;
        while pages.len() < MAX_FIRST_SYNC_PAGES
            && merged.last >= GITHUB_PAGE_SIZE
            && !merged.satisfied
        {
            let url = page_url(&group.url, pages.len() + 1)
                .ok_or_else(|| malformed("not a releases URL"))?;
            let more = match self.client.get(&url, None, at).await {
                Ok(Some(next)) => {
                    pages.push(next.body);
                    parser.run(merge(&pages)).await
                }
                Ok(None) => break,
                Err(error) => Err(error),
            };
            match more {
                Ok(more) => merged = more,
                Err(error) => {
                    result.failure = Some(error);
                    break;
                }
            }
        }
        if let Some(body) = merged.body {
            result.page.body = body;
        }
        result.later = merged.later;
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_urls_replace_the_query_and_only_cover_release_lists() {
        let base = Url::parse("https://api.github.com/repos/a/b/releases?per_page=50").unwrap();
        assert_eq!(
            page_url(&base, 2).unwrap().as_str(),
            "https://api.github.com/repos/a/b/releases?per_page=50&page=2"
        );
        let other = Url::parse("https://api.github.com/repos/a/b/tags").unwrap();
        assert!(page_url(&other, 2).is_none());
    }
}
