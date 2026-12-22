//! Joins the pages of a GitHub release list.

use super::{Files, MergePages, MergedPages, adapters};
use crate::{Result, Status, malformed};
use diffwire_core::{FIRST_SYNC_RELEASES, Release};
use jiff::Timestamp;
use std::collections::HashSet;

/// Releases the feed would show, given the retention window and pre-release setting.
pub fn visible(rows: &[Release], show_prereleases: bool, at: Timestamp) -> usize {
    let cutoff = diffwire_core::retention_cutoff(at).ok();
    rows.iter()
        .filter(|row| show_prereleases || !row.channel.is_prerelease())
        .filter(|row| cutoff.is_none_or(|cutoff| row.published_at.0 >= cutoff))
        .count()
}

fn ids(items: &[serde_json::Value]) -> impl Iterator<Item = String> {
    items
        .iter()
        .filter_map(|release| release["id"].as_u64())
        .map(|id| id.to_string())
}

pub(super) fn merge(job: MergePages) -> Result<MergedPages> {
    let mut items = Vec::new();
    let mut first_ids = HashSet::new();
    let mut later = HashSet::new();
    let mut last = 0;
    for (index, page) in job.pages.iter().enumerate() {
        let page: Vec<serde_json::Value> = serde_json::from_str(page).map_err(malformed)?;
        last = page.len();
        if index == 0 {
            first_ids.extend(ids(&page));
        } else {
            later.extend(ids(&page).filter(|id| !first_ids.contains(id)));
        }
        items.extend(page);
    }
    let merged = match job.pages.as_slice() {
        [_] => None,
        _ => Some(serde_json::to_string(&items).map_err(malformed)?),
    };
    drop(items);
    let body = merged.as_deref().or(job.pages.first().map(|page| &**page));
    let satisfied = job.sources.iter().all(|source| {
        let body = body.unwrap_or_default();
        match adapters::parse(source, &job.url, body, &Files::default(), job.now) {
            Ok(rows) => visible(&rows, job.show_prereleases, job.now) >= FIRST_SYNC_RELEASES,
            // A tag filter can match nothing on the first pages of a shared repository.
            Err(failure) if failure.status == Status::ParserYieldedEmpty => false,
            // Let the normal parse report any other failure.
            Err(_) => true,
        }
    });
    Ok(MergedPages {
        satisfied,
        body: merged.map(Into::into),
        later,
        last,
    })
}
