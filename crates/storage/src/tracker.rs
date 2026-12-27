use crate::{
    Database, HttpCache, Result,
    db::{optional_stamp, stamp},
};
use diffwire_core::{MAX_MESSAGE_BYTES, shorten};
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
        let error = error.map(|error| shorten(error.to_owned(), MAX_MESSAGE_BYTES));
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

#[cfg(test)]
mod tests {
    use super::*;
    use diffwire_core::Catalog;

    fn at(minute: i64) -> Timestamp {
        "2026-12-27T00:00:00Z".parse::<Timestamp>().unwrap()
            + jiff::SignedDuration::from_mins(minute)
    }

    #[test]
    fn tracker_checks_keep_saved_items_on_error_and_shorten_long_messages() {
        let catalog = Catalog {
            categories: Vec::new(),
            sources: Vec::new(),
        };
        let mut db = Database::in_memory(&catalog, at(0)).unwrap();
        let cache = HttpCache {
            etag: Some("\"1\"".into()),
            last_modified: None,
        };
        db.save_tracker_items(TrackerList::Rumours, &["a"], &cache, "0.1.0", at(1))
            .unwrap();
        let long = "x".repeat(MAX_MESSAGE_BYTES + 200);
        db.save_tracker_check(TrackerList::Rumours, at(2), Some(&long))
            .unwrap();
        let check = db.tracker_check(TrackerList::Rumours).unwrap();
        assert_eq!(check.checked_at, Some(at(2)));
        assert_eq!(check.success_at, Some(at(1)));
        assert_eq!(
            check.error.as_deref().map(str::len),
            Some(MAX_MESSAGE_BYTES)
        );
        assert_eq!(
            db.tracker_items::<String>(TrackerList::Rumours).unwrap(),
            ["a"]
        );

        db.save_tracker_check(TrackerList::Rumours, at(3), None)
            .unwrap();
        let check = db.tracker_check(TrackerList::Rumours).unwrap();
        assert_eq!(check.success_at, Some(at(3)));
        assert_eq!(check.error, None);
    }
}
