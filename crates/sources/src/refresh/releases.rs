//! Reads the releases of a downloaded group, one source at a time.
use super::{
    Adapter, Batch, Files, Group, HashMap, Ingestion, Job, Lane, Page, RefreshService, Release,
    Timestamp, fingerprint,
};
use crate::parse::{ParseReleases, article_expansion, visible};
use diffwire_core::{MAX_MESSAGE_BYTES, shorten};

pub(super) struct Outcome {
    pub rows: Vec<Release>,
    pub receipt: Ingestion,
}

/// What checking one source gave.
pub(super) struct SourceResult {
    /// Nothing if the source has not changed.
    pub parsed: crate::Result<Option<Outcome>>,
    pub warning: Option<String>,
}

impl RefreshService {
    /// Read the group for each of its jobs. A page that stops the parser fails all of them.
    pub(super) async fn parse(
        &self,
        group: &Group,
        page: &crate::Result<Option<Page>>,
        files: &crate::Result<Files>,
        mut articles: HashMap<String, crate::Result<Files>>,
        at: Timestamp,
    ) -> Vec<SourceResult> {
        let parser = self.parser.batch(Lane::Refresh);
        let mut results = Vec::with_capacity(group.jobs.len());
        for job in &group.jobs {
            let details = articles.remove(&job.source.id);
            let files = details.as_ref().unwrap_or(files);
            results.push(SourceResult {
                parsed: read(&parser, group, job, page, files, at).await,
                warning: match &details {
                    // It names every article that failed.
                    Some(Ok(files)) => files
                        .warning
                        .clone()
                        .map(|warning| shorten(warning, MAX_MESSAGE_BYTES)),
                    _ => None,
                },
            });
        }
        results
    }
}

async fn read(
    parser: &Batch<'_>,
    group: &Group,
    job: &Job,
    page: &crate::Result<Option<Page>>,
    files: &crate::Result<Files>,
    at: Timestamp,
) -> crate::Result<Option<Outcome>> {
    let Some(page) = page.as_ref().map_err(Clone::clone)? else {
        return Ok(None);
    };
    let feed = Files::default();
    let files = if matches!(
        job.source.adapter,
        Adapter::GithubDirChangelogs | Adapter::HtmlScraper
    ) || article_expansion(&job.source).is_some()
    {
        files.as_ref().map_err(Clone::clone)?
    } else {
        &feed
    };
    let request = ParseReleases {
        source: job.source.clone(),
        base: page.url.clone(),
        raw: page.body.clone(),
        files: files.clone(),
        now: at,
        seen: job.seen(&files.blobs).cloned(),
    };
    let mut parsed = parser.run(request).await?;
    let (seen, partial_days) = (
        std::mem::take(&mut parsed.seen),
        std::mem::take(&mut parsed.partial_days),
    );
    let mut rows = parsed.into_releases();
    if !job.first_sync {
        // Extra pages are history that only the source being added asked for.
        rows.retain(|row| !group.later_pages.contains(&row.external_id));
    } else if let Some(failure) = &group.paging_failure
        && visible(&rows, group.show_prereleases, at) == 0
    {
        // Nothing to show yet: stay a first sync, so the next refresh pages again.
        return Err(failure.clone());
    }
    // Hidden builds from extra first-sync pages only need their identity remembered.
    let (hidden, rows): (Vec<_>, Vec<_>) = rows.into_iter().partition(|row| {
        job.first_sync
            && group.later_pages.contains(&row.external_id)
            && !group.show_prereleases
            && row.channel.is_prerelease()
    });
    let mut blobs = files.blobs.clone();
    let mut history = files.skipped.clone();
    if job.knows_directory(&files.blobs) {
        // A file that is new or changed since the last receipt stays pending: keep its old
        // stamp, if any, so the next refresh sees the difference again.
        history.retain(|name| job.recorded.get(name) == files.blobs.get(name));
        for name in &files.skipped {
            match job.recorded.get(name) {
                Some(stamp) => blobs.insert(name.clone(), stamp.clone()),
                None => blobs.remove(name),
            };
        }
    }
    let has_backlog = history.len() < files.skipped.len();
    let receipt = Ingestion {
        endpoint: Some(group.url.to_string()),
        unstored_ids: hidden
            .into_iter()
            .map(|row| row.external_id)
            .chain(history)
            .collect(),
        // Retry incomplete details and pending files even if the validators are unchanged.
        fingerprint: if files.warning.is_some() || has_backlog {
            format!("{}:partial", job.config)
        } else {
            fingerprint(&job.config, &page.cache)
        },
        blobs: blobs.into_iter().chain(seen).collect(),
        partial_days,
        reparsed: job.reparsed,
    };
    Ok(Some(Outcome { rows, receipt }))
}
