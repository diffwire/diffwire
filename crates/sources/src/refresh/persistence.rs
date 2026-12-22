use diffwire_core::{MAX_MESSAGE_BYTES, shorten};

use super::{
    Arc, Cooldowns, Database, Error, Event, Group, Mutex, Page, Status, Timestamp, lock,
    releases::{Outcome, SourceResult},
    save_cooldowns,
};

#[derive(Default)]
pub(super) struct Report {
    pub events: Vec<Event>,
    pub error: Option<Error>,
}

fn store(
    db: &mut Database,
    id: &str,
    SourceResult { parsed, warning }: SourceResult,
    at: Timestamp,
) -> diffwire_storage::Result<Event> {
    let (status, count, new_count, error) = match parsed {
        Ok(Some(Outcome { rows, receipt })) => {
            let new_count = db.commit_ingestion(id, &rows, &receipt, at, warning.as_deref())?;
            (Status::Ok, rows.len(), new_count, warning)
        }
        Ok(None) => {
            db.record_check(id, at, Status::Ok, None)?;
            (Status::Ok, 0, 0, None)
        }
        Err(failure) => {
            db.record_check(id, at, failure.status, Some(&failure.message))?;
            (failure.status, 0, 0, Some(failure.message))
        }
    };
    Ok(Event::Checked {
        source_id: id.into(),
        status,
        count,
        new_count,
        error,
    })
}

/// Record what checking each source of a group gave, in the order of its jobs.
pub(super) fn persist(
    db: Arc<Mutex<Database>>,
    group: Group,
    page: crate::Result<Option<Page>>,
    results: Vec<SourceResult>,
    cooldowns: &Cooldowns,
    at: Timestamp,
) -> Report {
    let mut report = Report::default();
    for (job, result) in group.jobs.iter().zip(results) {
        let id = &job.source.id;
        let mut db = lock(&db);
        let event = store(&mut db, id, result, at).unwrap_or_else(|error| {
            // The failed transaction has rolled back. Try a standalone check.
            let mut message = error.to_string();
            if let Err(check_error) = db.record_check(id, at, Status::StorageError, Some(&message))
            {
                message.push_str(&format!(" (check also failed: {check_error})"));
            }
            report.error.get_or_insert(Error::Storage(error));
            Event::Checked {
                source_id: id.clone(),
                status: Status::StorageError,
                count: 0,
                new_count: 0,
                error: Some(shorten(message, MAX_MESSAGE_BYTES)),
            }
        });
        report.events.push(event);
    }
    let mut db = lock(&db);
    if let Ok(Some(page)) = page
        && let Err(error) = db.save_http_cache(group.url.as_str(), &page.cache)
    {
        report.error.get_or_insert(Error::Storage(error));
    }
    if let Err(error) = save_cooldowns(&mut db, cooldowns, at) {
        report.error.get_or_insert(Error::Storage(error));
    }
    if let Err(error) = db.global_last_checked().and_then(|last| {
        if last.is_none_or(|last| last < at) {
            db.set_global_last_checked(at)?
        }
        Ok(())
    }) {
        report.error.get_or_insert(Error::Storage(error));
    }
    report
}
