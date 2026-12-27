use crate::{
    Database, HttpCache, Result,
    db::{optional_stamp, stamp},
};
use jiff::Timestamp;
use rusqlite::{OptionalExtension, params};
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
        let stored: Option<String> = self
            .0
            .prepare_cached("SELECT items_json FROM tracker_lists WHERE name=?")?
            .query_row([list.name()], |row| row.get(0))
            .optional()?;
        Ok(stored.map_or(Ok(Vec::new()), |json| serde_json::from_str(&json))?)
    }

    pub fn save_tracker_items<T: Serialize>(
        &mut self,
        list: TrackerList,
        items: &[T],
        cache: &HttpCache,
        reader: &str,
        at: Timestamp,
    ) -> Result<()> {
        self.0
            .prepare_cached(
                "INSERT INTO tracker_lists
                 (name,items_json,etag,last_modified,reader,checked_at,success_at)
                 VALUES(?1,?2,?3,?4,?5,?6,?6)
                 ON CONFLICT(name) DO UPDATE SET items_json=excluded.items_json,
                 etag=excluded.etag,last_modified=excluded.last_modified,reader=excluded.reader,
                 checked_at=excluded.checked_at,success_at=excluded.success_at,error=NULL",
            )?
            .execute(params![
                list.name(),
                serde_json::to_string(items)?,
                cache.etag,
                cache.last_modified,
                reader,
                stamp(at)
            ])?;
        Ok(())
    }

    /// Record a check that brought nothing new, or failed. The saved list stays.
    pub fn save_tracker_check(
        &mut self,
        list: TrackerList,
        at: Timestamp,
        error: Option<&str>,
    ) -> Result<()> {
        self.0
            .prepare_cached(
                "INSERT INTO tracker_lists(name,checked_at,success_at,error)
                 VALUES(?1,?2,iif(?3 IS NULL,?2,NULL),?3)
                 ON CONFLICT(name) DO UPDATE SET checked_at=excluded.checked_at,
                 success_at=coalesce(excluded.success_at,success_at),error=excluded.error",
            )?
            .execute(params![list.name(), stamp(at), error])?;
        Ok(())
    }
}
