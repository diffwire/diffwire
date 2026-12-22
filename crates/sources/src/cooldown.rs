//! Remembers how long hosts asked us to stay away.
use crate::{Failure, Status, lock};
use diffwire_core::GITHUB_API_HOST;
use jiff::{SignedDuration, Timestamp, tz::TimeZone};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

/// The longest a host can ask us to stay away.
const MAX_COOLDOWN: SignedDuration = SignedDuration::from_hours(24);

/// When each host may be asked again. Clones share the same record.
#[derive(Clone, Default)]
pub(crate) struct Cooldowns(Arc<Mutex<HashMap<String, Timestamp>>>);

/// An end further away than any host can ask for means the clock was set back.
fn is_active(until: Timestamp, now: Timestamp) -> bool {
    until > now && until.duration_since(now) <= MAX_COOLDOWN
}

impl Cooldowns {
    pub fn new(saved: HashMap<String, Timestamp>) -> Self {
        Self(Arc::new(Mutex::new(saved)))
    }

    /// Fails while the host still wants us to stay away.
    pub fn check(&self, host: &str, now: Timestamp) -> crate::Result<()> {
        match lock(&self.0).get(host) {
            Some(&until) if is_active(until, now) => Err(limited(host, until, now)),
            _ => Ok(()),
        }
    }

    /// Stay away until this Unix time, or for as long as the host asked before if that is later.
    pub fn start(&self, host: &str, until: i64, now: Timestamp) -> Failure {
        let latest = now.checked_add(MAX_COOLDOWN).unwrap_or(Timestamp::MAX);
        let until = Timestamp::from_second(until.min(latest.as_second())).unwrap_or(now);
        let mut cooldowns = lock(&self.0);
        let entry = cooldowns.entry(host.to_owned()).or_insert(until);
        if !is_active(*entry, now) || *entry < until {
            *entry = until;
        }
        limited(host, *entry, now)
    }

    /// What to remember after a restart. `at` can be a while ago, when the refresh started.
    pub fn unexpired(&self, at: Timestamp) -> HashMap<String, Timestamp> {
        let mut cooldowns = lock(&self.0).clone();
        cooldowns.retain(|_, until| *until > at);
        cooldowns
    }
}

fn limited(host: &str, until: Timestamp, now: Timestamp) -> Failure {
    Failure::new(
        Status::RateLimited,
        message(host, until, now, &TimeZone::system()),
    )
}

fn message(host: &str, until: Timestamp, now: Timestamp, zone: &TimeZone) -> String {
    let reason = if host == GITHUB_API_HOST {
        "GitHub limit reached".to_owned()
    } else {
        format!("{host} asked Diffwire to wait")
    };
    // Rounded up, because at the start of that minute it can still be too early.
    let until = until
        .checked_add(SignedDuration::from_secs(59))
        .unwrap_or(until)
        .to_zoned_datetime(zone.clone());
    let format = if until.date() == now.to_zoned_datetime(zone.clone()).date() {
        "%H:%M"
    } else {
        "%H:%M on %-d %B"
    };
    format!("{reason}, can update again at {}", until.strftime(format))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_limit_names_the_host_and_the_local_time() {
        let zone = TimeZone::fixed(jiff::tz::offset(2));
        let now = "2026-12-24T11:30:00Z".parse().unwrap();
        for (host, until, expected) in [
            (
                GITHUB_API_HOST,
                "2026-12-24T12:05:00Z",
                "GitHub limit reached, can update again at 14:05",
            ),
            (
                "feeds.example",
                "2026-12-24T12:04:01Z",
                "feeds.example asked Diffwire to wait, can update again at 14:05",
            ),
            (
                GITHUB_API_HOST,
                "2026-12-24T22:10:00Z",
                "GitHub limit reached, can update again at 00:10 on 25 December",
            ),
        ] {
            assert_eq!(message(host, until.parse().unwrap(), now, &zone), expected);
        }
    }

    #[test]
    fn a_clock_set_back_cannot_extend_a_cooldown() {
        let at = |hours: i64| Timestamp::from_second(hours * 3600).unwrap();
        let cooldowns = Cooldowns::new(HashMap::from([("host".to_owned(), at(100))]));
        assert!(cooldowns.check("host", at(99)).is_err());
        assert!(cooldowns.check("host", at(76)).is_err());
        assert!(cooldowns.check("host", at(75)).is_ok());
        // A new limit replaces the one that no longer applies.
        cooldowns.start("host", at(51).as_second(), at(50));
        assert_eq!(cooldowns.unexpired(at(50))["host"], at(51));
        assert!(cooldowns.unexpired(at(51)).is_empty());
    }

    #[test]
    fn the_longest_cooldown_is_kept_by_a_refresh_that_started_earlier() {
        let at = |seconds| Timestamp::from_second(seconds).unwrap();
        let cooldowns = Cooldowns::default();
        cooldowns.start("host", i64::MAX, at(20));
        let end = at(20 + 24 * 60 * 60);
        assert_eq!(cooldowns.unexpired(at(0))["host"], end);
        assert!(cooldowns.check("host", at(20)).is_err());
        assert!(cooldowns.check("host", end).is_ok());
    }
}
