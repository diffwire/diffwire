use super::{BTreeSet, Event};

/// Closing a run is unconditional, including cancellation and worker failures.
pub(super) struct Progress<'a> {
    emit: &'a (dyn Fn(Event) + Send + Sync),
    pub pending: BTreeSet<String>,
    pub error: Option<String>,
}

impl<'a> Progress<'a> {
    pub fn new(emit: &'a (dyn Fn(Event) + Send + Sync)) -> Self {
        Self {
            emit,
            pending: BTreeSet::new(),
            error: Some("refresh cancelled".into()),
        }
    }

    pub fn checked(&mut self, event: Event) {
        if let Event::Checked { source_id, .. } = &event {
            self.pending.remove(source_id);
        }
        (self.emit)(event);
    }
}

impl Drop for Progress<'_> {
    fn drop(&mut self) {
        for source_id in std::mem::take(&mut self.pending) {
            (self.emit)(Event::Failed {
                source_id,
                error: self
                    .error
                    .clone()
                    .unwrap_or_else(|| "worker stopped".into()),
            });
        }
        (self.emit)(Event::Completed {
            error: self.error.take(),
        });
    }
}
