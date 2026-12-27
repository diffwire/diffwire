mod changes;
#[cfg(test)]
mod tests;

use crate::{
    Database, HttpCache, Result,
    db::{optional_stamp, stamp},
};
use diffwire_core::{MAX_MESSAGE_BYTES, ModelListing, Rumour, TrackModels, shorten};
use jiff::Timestamp;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Serialize, de::DeserializeOwned};

/// A list that the model tracker downloads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackerList {
    Released,
    Rumours,
}

impl TrackerList {
    fn name(self) -> &'static str {
        match self {
            Self::Released => "released",
            Self::Rumours => "rumours",
        }
    }
}

/// How the last check of a list went.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TrackerCheck {
    pub cache: Option<HttpCache>,
    pub reader: Option<String>,
    pub checked_at: Option<Timestamp>,
    pub success_at: Option<Timestamp>,
    pub error: Option<String>,
}

pub enum TrackerUpdate<T> {
    Skipped,
    NotModified,
    Failed(String),
    Downloaded(Vec<T>, HttpCache),
}

pub(super) fn clear_model_notifications(db: &Connection) -> Result<()> {
    db.execute("UPDATE model_changes SET pending=0 WHERE pending=1", [])?;
    Ok(())
}

impl Database {
    pub fn tracker_check(&self, list: TrackerList) -> Result<TrackerCheck> {
        let mut stmt = self.0.prepare_cached(
            "SELECT etag,last_modified,reader,checked_at,success_at,error
             FROM tracker_lists WHERE name=?",
        )?;
        let mut rows = stmt.query([list.name()])?;
        let Some(row) = rows.next()? else {
            return Ok(TrackerCheck::default());
        };
        Ok(TrackerCheck {
            cache: Some(HttpCache {
                etag: row.get(0)?,
                last_modified: row.get(1)?,
            }),
            reader: row.get(2)?,
            checked_at: optional_stamp(row, 3)?,
            success_at: optional_stamp(row, 4)?,
            error: row.get(5)?,
        })
    }

    pub fn tracker_items<T: DeserializeOwned>(&self, list: TrackerList) -> Result<Vec<T>> {
        Ok(saved(&self.0, list)?.0)
    }

    /// Compare both downloads together: a release and its rumour can change in either order.
    pub fn save_tracker_refresh(
        &mut self,
        released: TrackerUpdate<ModelListing>,
        rumours: TrackerUpdate<Rumour>,
        reader: &str,
        at: Timestamp,
    ) -> Result<()> {
        let settings = self.settings()?;
        // Tracking might have been switched off while a request was in flight.
        if settings.track_models == TrackModels::Off {
            return Ok(());
        }
        let tx = self.0.transaction()?;
        clear_model_notifications(&tx)?;
        if matches!(released, TrackerUpdate::Downloaded(..))
            || matches!(rumours, TrackerUpdate::Downloaded(..))
        {
            changes::record(&tx, &released, &rumours, settings.model_notifications, at)?;
        }
        save(&tx, TrackerList::Released, released, reader, at)?;
        save(&tx, TrackerList::Rumours, rumours, reader, at)?;
        changes::prune(&tx, at)?;
        tx.commit()?;
        Ok(())
    }
}

/// A failed first check also creates a row, but only a download sets the reader.
fn saved<T: DeserializeOwned>(db: &Connection, list: TrackerList) -> Result<(Vec<T>, bool)> {
    let stored: Option<(String, bool)> = db
        .prepare_cached("SELECT items_json, reader IS NOT NULL FROM tracker_lists WHERE name=?")?
        .query_row([list.name()], |row| Ok((row.get(0)?, row.get(1)?)))
        .optional()?;
    match stored {
        Some((json, baseline)) => Ok((serde_json::from_str(&json)?, baseline)),
        None => Ok((vec![], false)),
    }
}

fn save<T: Serialize>(
    db: &Connection,
    list: TrackerList,
    update: TrackerUpdate<T>,
    reader: &str,
    at: Timestamp,
) -> Result<()> {
    let error = match update {
        TrackerUpdate::Skipped => return Ok(()),
        TrackerUpdate::Failed(message) => Some(shorten(message, MAX_MESSAGE_BYTES)),
        TrackerUpdate::NotModified => None,
        TrackerUpdate::Downloaded(items, cache) => {
            db.prepare_cached(
                "INSERT INTO tracker_lists
                 (name,items_json,etag,last_modified,reader,checked_at,success_at)
                 VALUES(?1,?2,?3,?4,?5,?6,?6)
                 ON CONFLICT(name) DO UPDATE SET items_json=excluded.items_json,
                 etag=excluded.etag,last_modified=excluded.last_modified,reader=excluded.reader,
                 checked_at=excluded.checked_at,success_at=excluded.success_at,error=NULL",
            )?
            .execute(params![
                list.name(),
                serde_json::to_string(&items)?,
                cache.etag,
                cache.last_modified,
                reader,
                stamp(at)
            ])?;
            return Ok(());
        }
    };
    // A failed or unchanged check leaves the saved list intact.
    db.prepare_cached(
        "INSERT INTO tracker_lists(name,checked_at,success_at,error)
         VALUES(?1,?2,iif(?3 IS NULL,?2,NULL),?3)
         ON CONFLICT(name) DO UPDATE SET checked_at=excluded.checked_at,
         success_at=coalesce(excluded.success_at,success_at),error=excluded.error",
    )?
    .execute(params![list.name(), stamp(at), error])?;
    Ok(())
}
