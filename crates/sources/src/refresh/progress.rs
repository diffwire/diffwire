use super::{BTreeSet, Event, Timestamp};

/// Closing a run is unconditional, including cancellation and worker failures.
pub(super) struct Progress<'a> {
    emit: &'a (dyn Fn(Event) + Send + Sync),
    at: Timestamp,
    pub pending: BTreeSet<String>,
    failed_count: usize,
    pub error: Option<String>,
}

impl<'a> Progress<'a> {
    pub fn new(emit: &'a (dyn Fn(Event) + Send + Sync), at: Timestamp) -> Self {
        Self {
            emit,
            at,
            pending: BTreeSet::new(),
            failed_count: 0,
            error: Some("refresh cancelled".into()),
        }
    }

    pub fn checked(&mut self, event: Event) {
        if let Event::Checked {
            source_id, status, ..
        } = &event
        {
            self.pending.remove(source_id);
            self.failed_count += usize::from(*status != super::Status::Ok);
        }
        (self.emit)(event);
    }
}

impl Drop for Progress<'_> {
    fn drop(&mut self) {
        for source_id in std::mem::take(&mut self.pending) {
            self.failed_count += 1;
            (self.emit)(Event::Failed {
                source_id,
                error: self
                    .error
                    .clone()
                    .unwrap_or_else(|| "worker stopped".into()),
            });
        }
        (self.emit)(Event::Completed {
            at: self.at,
            failed_count: self.failed_count,
            error: self.error.take(),
        });
    }
}
