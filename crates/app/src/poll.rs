use diffwire_core::PollInterval;
use jiff::{SignedDuration, Timestamp};
use std::{future::ready, time::Duration};
use tokio::sync::watch;

/// A check that could not record its result would otherwise repeat at once.
const SHORTEST_DELAY: SignedDuration = SignedDuration::from_secs(60);

/// Decides when to poll next. Checking a source that has a shorter interval of its own
/// does not push back the regular poll, which keeps the other sources in step.
#[derive(Default)]
pub struct Clock {
    regular: Option<(PollInterval, Timestamp)>,
    /// The last delay was for a source with its own interval, ahead of the regular poll.
    early: bool,
}

impl Clock {
    /// `due` is when the next source with a shorter interval has to be checked.
    pub fn delay(
        &mut self,
        poll: PollInterval,
        due: Option<Timestamp>,
        now: Timestamp,
    ) -> Option<Duration> {
        let Some(period) = poll.period() else {
            // Switching back on starts a new interval.
            *self = Self::default();
            return None;
        };
        let period = SignedDuration::try_from(period).ok()?;
        let regular = match self.regular {
            // A later time than one full period away means the clock was set back.
            Some((known, at)) if known == poll && at > now && at.duration_since(now) <= period => {
                at.duration_since(now)
            }
            // That early check ran past the regular poll, which is still owed.
            Some((known, at)) if known == poll && at <= now && self.early => SHORTEST_DELAY,
            _ => {
                self.regular = now.checked_add(period).ok().map(|at| (poll, at));
                period
            }
        };
        let own = due.map(|due| due.duration_since(now).max(SHORTEST_DELAY));
        self.early = own.is_some_and(|own| own < regular);
        own.map_or(regular, |own| own.min(regular)).try_into().ok()
    }
}

// Run every `period(setting)`; `None` pauses until the setting changes.
// Re-arm only after completion. Changes during a run are folded into the next delay.
pub async fn schedule<T: Copy, F: FnMut() -> Fut, Fut: Future<Output = ()>>(
    setting: watch::Receiver<T>,
    period: fn(T) -> Option<Duration>,
    run: F,
) {
    schedule_with(setting, |value| ready(period(value)), |_| {}, run).await;
}

pub async fn schedule_with<
    T: Copy,
    D: FnMut(T) -> Delay,
    Delay: Future<Output = Option<Duration>>,
    A: FnMut(Option<Duration>),
    F: FnMut() -> Fut,
    Fut: Future<Output = ()>,
>(
    mut setting: watch::Receiver<T>,
    mut next: D,
    mut on_arm: A,
    mut run: F,
) {
    loop {
        let value = *setting.borrow_and_update();
        let Some(delay) = next(value).await else {
            on_arm(None);
            if setting.changed().await.is_err() {
                break;
            }
            continue;
        };
        on_arm(Some(delay));
        tokio::select! {
            biased;
            changed = setting.changed() => if changed.is_err() { break },
            () = tokio::time::sleep(delay) => run().await,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::task::yield_now;
    use tokio::time::{advance, sleep};
    async fn seconds(n: u64) {
        advance(Duration::from_secs(n)).await;
        yield_now().await;
    }
    #[test]
    fn a_shorter_source_interval_polls_early_and_keeps_the_regular_poll() {
        let minute = |n: i64| Timestamp::from_second(n * 60).unwrap();
        let minutes = |n: u64| Some(Duration::from_secs(n * 60));
        let sixty = PollInterval::Sixty;
        let mut clock = Clock::default();
        assert_eq!(clock.delay(sixty, Some(minute(5)), minute(0)), minutes(5));
        assert_eq!(clock.delay(sixty, Some(minute(55)), minute(50)), minutes(5));
        // The regular poll is still an hour after the first one.
        assert_eq!(clock.delay(sixty, None, minute(50)), minutes(10));
        assert_eq!(clock.delay(sixty, None, minute(60)), minutes(60));
        // An overdue source does not poll without a pause.
        assert_eq!(clock.delay(sixty, Some(minute(1)), minute(61)), minutes(1));
        // An early check that overruns the regular poll does not postpone it.
        assert_eq!(clock.delay(sixty, Some(minute(65)), minute(62)), minutes(3));
        assert_eq!(clock.delay(sixty, None, minute(122)), minutes(1));
        assert_eq!(clock.delay(sixty, None, minute(123)), minutes(60));
        // A changed interval starts now, a clock set back does not stall polling.
        let five = PollInterval::Five;
        assert_eq!(clock.delay(five, None, minute(124)), minutes(5));
        assert_eq!(clock.delay(five, None, minute(0)), minutes(5));
        assert_eq!(
            clock.delay(PollInterval::Off, Some(minute(0)), minute(1)),
            None
        );
    }

    #[test]
    fn a_due_time_between_regular_polls_is_met_without_extra_polls() {
        let minute = |n: i64| Timestamp::from_second(n * 60).unwrap();
        let mut clock = Clock::default();
        // Due every 24 minutes, polled every 15.
        let (mut now, mut checked, mut polls) = (0, 0, Vec::new());
        while now < 72 {
            let due = Some(minute(checked + 24));
            let delay = clock.delay(PollInterval::Fifteen, due, minute(now));
            now += delay.unwrap().as_secs() as i64 / 60;
            if now >= checked + 24 {
                checked = now;
            }
            polls.push(now);
        }
        assert_eq!(polls, [15, 24, 30, 45, 48, 60, 72]);
    }

    #[test]
    fn switching_polling_back_on_starts_a_full_interval() {
        let minute = |n: i64| Timestamp::from_second(n * 60).unwrap();
        let hour = Some(Duration::from_secs(3600));
        let sixty = PollInterval::Sixty;
        // Back on before the old regular poll, then after one that an early check preceded.
        for (due, on) in [(None, 30), (Some(minute(5)), 70)] {
            let mut clock = Clock::default();
            clock.delay(sixty, due, minute(0));
            assert_eq!(clock.delay(PollInterval::Off, due, minute(10)), None);
            assert_eq!(clock.delay(sixty, None, minute(on)), hour);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn off_and_live_reschedule_without_catchup() {
        let (send, receive) = watch::channel(PollInterval::Off);
        let (started, mut runs) = tokio::sync::mpsc::unbounded_channel();
        let task = tokio::spawn(async move {
            schedule(receive, PollInterval::period, || async {
                started.send(()).unwrap();
                sleep(Duration::from_secs(700)).await;
            })
            .await
        });
        yield_now().await;
        seconds(3600).await;
        send.send(PollInterval::Fifteen).unwrap();
        yield_now().await;
        seconds(610).await;
        send.send(PollInterval::Five).unwrap();
        yield_now().await;
        seconds(299).await;
        assert!(runs.try_recv().is_err());
        seconds(1).await;
        runs.try_recv().unwrap();
        seconds(700).await;
        seconds(299).await;
        assert!(runs.try_recv().is_err());
        seconds(1).await;
        runs.try_recv().unwrap();
        send.send(PollInterval::Off).unwrap();
        seconds(700).await;
        seconds(3600).await;
        assert!(runs.try_recv().is_err());
        drop(send);
        task.await.unwrap();
    }
}
