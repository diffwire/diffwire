//! Call try_start under one coordinator lock. Finish after persisting the check,
//! including errors and cancellation. No clock, network or runtime dependency.
use crate::{GITHUB_API_HOST, PollInterval, Source, SyncState};
use jiff::{SignedDuration, Timestamp};
use std::collections::{HashMap, HashSet};
use url::Url;

const MANUAL_DEBOUNCE_SECONDS: i64 = 15;
/// A manual refresh leaves out GitHub sources that were checked successfully this recently.
const GITHUB_RECENT_SECONDS: i64 = 5 * 60;
/// Half of what GitHub allows without a token. The rest is for manual refreshes, first syncs
/// and other programs. An unchanged response (304) counts as well.
const GITHUB_AUTOMATIC_REQUESTS_PER_HOUR: i64 = 30;

#[derive(Default)]
pub struct RefreshGate {
    active: HashSet<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Decision {
    Start,
    InFlight,
    Fresh,
    Debounced,
    /// A manual refresh of a GitHub source that was just checked.
    RecentlyChecked,
    Unfollowed,
}

/// Minutes a source stays fresh: its own setting, else the polling interval. Without
/// polling, opening a source still checks one that is older than the default interval.
fn fresh_minutes(source: &Source, poll: PollInterval) -> Option<u16> {
    source
        .refresh_minutes
        .map(u16::from)
        .or(poll.minutes())
        .or_else(|| PollInterval::default().minutes())
}

/// The address of a source that counts towards GitHub's limit.
fn github_url(source: &Source) -> Option<Url> {
    source
        .fetch_url()
        .ok()
        .filter(|url| url.host_str() == Some(GITHUB_API_HOST))
}

fn last_checked(state: Option<&SyncState>) -> Option<Timestamp> {
    Some(state?.last_checked_at?.0)
}

/// Decides when sources are checked without the user asking. Sources on GitHub's API wait
/// longer than their interval if all of them together would use too much of its limit.
pub struct Schedule {
    poll: PollInterval,
    now: Timestamp,
    /// GitHub addresses that are checked automatically, and when a source last read each one.
    github: HashMap<Url, Option<Timestamp>>,
}

impl Schedule {
    /// `counts` tells which sources are checked automatically and so share GitHub's limit.
    pub fn new(
        poll: PollInterval,
        sources: &[Source],
        counts: impl Fn(&Source) -> bool,
        states: &HashMap<String, SyncState>,
        now: Timestamp,
    ) -> Self {
        let counted = sources.iter().filter(|source| counts(source));
        let mut github: HashMap<_, _> = counted
            .filter_map(github_url)
            .map(|url| (url, None))
            .collect();
        // Any source that read a counted address used a request for it.
        for source in sources {
            if let Some(latest) = github_url(source).and_then(|url| github.get_mut(&url)) {
                // A time in the future means the clock was set back.
                let last = last_checked(states.get(&source.id)).filter(|last| *last <= now);
                *latest = last.max(*latest);
            }
        }
        Self { poll, now, github }
    }

    /// The shortest time between two automatic requests to one GitHub address.
    fn github_interval(&self) -> SignedDuration {
        let addresses = i64::try_from(self.github.len()).unwrap_or(i64::MAX);
        SignedDuration::from_secs(
            addresses.saturating_mul(60 * 60 / GITHUB_AUTOMATIC_REQUESTS_PER_HOUR),
        )
    }

    /// When a source is due by its own interval alone.
    fn unpaced_due(&self, source: &Source, state: Option<&SyncState>) -> Option<Timestamp> {
        let minutes = i64::from(fresh_minutes(source, self.poll)?);
        last_checked(state)?
            .checked_add(SignedDuration::from_mins(minutes))
            .ok()
    }

    /// When a source is next due. `None` if it was never checked, so it is due already.
    fn due_at(&self, source: &Source, state: Option<&SyncState>) -> Option<Timestamp> {
        let due = self.unpaced_due(source, state)?;
        // Sources that share an address share its requests, so they wait for the latest one.
        let paced = github_url(source)
            .and_then(|url| *self.github.get(&url)?)
            .and_then(|last| last.checked_add(self.github_interval()).ok());
        Some(paced.map_or(due, |paced| paced.max(due)))
    }

    /// When polling has to wake up for this source, if the regular poll does not suit it:
    /// its own interval is shorter, or GitHub's limit moved it to another time.
    pub fn wake_at(&self, source: &Source, state: Option<&SyncState>) -> Option<Timestamp> {
        self.poll.minutes()?;
        let due = self.due_at(source, state);
        (self.poll.is_longer_than(source) || due > self.unpaced_due(source, state))
            .then(|| due.unwrap_or(Timestamp::MIN))
    }

    /// Whether the last check worked and is too recent to spend a GitHub request on another.
    fn recently_checked(&self, source: &Source, state: Option<&SyncState>) -> bool {
        state
            .filter(|state| state.last_error.is_none())
            .filter(|state| state.last_success_at == state.last_checked_at)
            .and_then(|state| last_checked(Some(state)))
            .is_some_and(|last| {
                (0..GITHUB_RECENT_SECONDS).contains(&self.now.duration_since(last).as_secs())
            })
            && github_url(source).is_some()
    }
}

impl RefreshGate {
    pub fn try_start(
        &mut self,
        source: &Source,
        schedule: &Schedule,
        state: Option<&SyncState>,
        force: bool,
    ) -> Decision {
        if self.active.contains(&source.id) {
            return Decision::InFlight;
        }
        if !force && !source.followed {
            return Decision::Unfollowed;
        }
        let now = schedule.now;
        if let Some(last) = last_checked(state).filter(|last| *last <= now) {
            if force {
                if schedule.recently_checked(source, state) {
                    return Decision::RecentlyChecked;
                }
                if now.duration_since(last).as_secs() < MANUAL_DEBOUNCE_SECONDS {
                    return Decision::Debounced;
                }
            } else {
                if schedule.due_at(source, state).is_some_and(|due| now < due) {
                    return Decision::Fresh;
                }
            }
        }
        self.active.insert(source.id.clone());
        Decision::Start
    }

    pub fn finish(&mut self, source_id: &str) {
        self.active.remove(source_id);
    }
}
