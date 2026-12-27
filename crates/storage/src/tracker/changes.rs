use super::{TrackerList, TrackerUpdate, saved};
use crate::{
    Database, Result,
    db::{read_stamp, stamp},
};
use diffwire_core::{
    AppError, EvidenceKind, ModelChange, ModelChangeKind, ModelListing, ModelNotifications,
    ModelWatch, Rumour, WireTimestamp, model_key, settle_rumours,
};
use jiff::{SignedDuration, Timestamp, ToSpan, tz::Offset};
use rusqlite::{Connection, params};
use std::collections::{HashMap, HashSet};

fn cutoff(at: Timestamp) -> String {
    stamp(
        at.saturating_sub(SignedDuration::from_hours(90 * 24))
            .unwrap_or(Timestamp::MIN),
    )
}

pub(super) fn prune(db: &Connection, at: Timestamp) -> Result<()> {
    db.execute(
        "DELETE FROM model_changes WHERE at < ? OR id IN
         (SELECT id FROM model_changes ORDER BY id DESC LIMIT -1 OFFSET 200)",
        [cutoff(at)],
    )?;
    Ok(())
}

pub(super) fn record(
    db: &Connection,
    releases: &TrackerUpdate<ModelListing>,
    rumours: &TrackerUpdate<Rumour>,
    notifications: ModelNotifications,
    at: Timestamp,
) -> Result<()> {
    let (old_models, compare_models) = saved::<ModelListing>(db, TrackerList::Released)?;
    let (old_rumours, compare_rumours) = saved::<Rumour>(db, TrackerList::Rumours)?;
    let models = match releases {
        TrackerUpdate::Downloaded(items, _) => items,
        _ => &old_models,
    };
    let items = match rumours {
        TrackerUpdate::Downloaded(items, _) => items,
        _ => &old_rumours,
    };
    let rumours_changed = items != &old_rumours;
    if models == &old_models && !rumours_changed {
        return Ok(());
    }
    let (pending, released) = settle_rumours(items.clone(), models.clone());
    let mut insert = db.prepare_cached(
        "INSERT INTO model_changes(at,lab,model_key,name,change_json,pending)
         VALUES(?1,?2,?3,?4,?5,?6 AND EXISTS
             (SELECT 1 FROM model_watches WHERE lab=?2 AND model_key IN ('',?3)))",
    )?;
    let mut log = |lab: &str, key: &str, name: &str, change: ModelChangeKind| -> Result<()> {
        insert.execute(params![
            stamp(at),
            lab,
            key,
            name,
            serde_json::to_string(&change)?,
            notifications == ModelNotifications::On
        ])?;
        Ok(())
    };

    let mut previous_models: HashSet<_> = old_models
        .iter()
        .map(|model| (model.lab.clone(), model_key(&model.name)))
        .collect();
    let mut previous = HashMap::new();
    if compare_rumours && rumours_changed {
        previous.extend(old_rumours.iter().map(|r| (&r.id, r)));
        for rumour in pending {
            let key = model_key(&rumour.name);
            for change in rumour_changes(previous.get(&rumour.id).copied(), &rumour) {
                log(&rumour.lab, &key, &rumour.name, change)?;
            }
        }
        previous.retain(|_, rumour| {
            !rumour
                .release_keys()
                .any(|key| previous_models.contains(&key))
        });
    }

    let mut remember =
        db.prepare_cached("INSERT OR IGNORE INTO known_models(lab,model_key) VALUES(?,?)")?;
    let today = Offset::UTC.to_datetime(at).date();
    let recent = today.saturating_sub(30.days())..=today;
    for release in released {
        let model = &release.model;
        let key = &release.key;
        let mut rumour_ids = Vec::new();
        for story in release.stories {
            let alias = model_key(&story.rumour.name);
            if alias != *key {
                rename(db, &model.lab, &alias, key)?;
            }
            rumour_ids.push(story.rumour.id);
        }
        let new = !previous_models.remove(&(model.lab.clone(), key.clone()));
        // Sometimes the first download already listed the release, but only a later
        // edit tells us it was the rumoured model. Report either event once.
        let settled = rumour_ids.iter().any(|id| previous.contains_key(id));
        if compare_models
            && (new || settled)
            && recent.contains(&model.released)
            && remember.execute(params![model.lab, key])? != 0
        {
            log(
                &model.lab,
                key,
                &model.name,
                ModelChangeKind::Released { rumour_ids },
            )?;
        } else if rumours_changed && !rumour_ids.is_empty() {
            // A later edit can tell us the final name. Link the existing entry in place.
            db.execute(
                "UPDATE model_changes SET change_json=? WHERE lab=? AND model_key=?
                 AND json_extract(change_json,'$.kind')='released'",
                params![
                    serde_json::to_string(&ModelChangeKind::Released { rumour_ids })?,
                    model.lab,
                    key
                ],
            )?;
        }
    }
    // Even an unreported baseline model must stay quiet if it leaves and returns.
    for (lab, key) in previous_models {
        remember.execute(params![lab, key])?;
    }
    Ok(())
}

fn rename(db: &Connection, lab: &str, alias: &str, key: &str) -> Result<()> {
    // Two rumours may point at one release. Keep only one watch.
    db.prepare_cached(
        "UPDATE OR REPLACE model_watches SET model_key=? WHERE lab=? AND model_key=?",
    )?
    .execute([key, lab, alias])?;
    db.prepare_cached("UPDATE model_changes SET model_key=? WHERE lab=? AND model_key=?")?
        .execute([key, lab, alias])?;
    Ok(())
}

fn rumour_changes(previous: Option<&Rumour>, current: &Rumour) -> Vec<ModelChangeKind> {
    let Some(previous) = previous else {
        return vec![ModelChangeKind::NewRumour];
    };
    let mut changes = Vec::new();
    let (from, to) = (previous.rating(), current.rating());
    if from != to {
        changes.push(ModelChangeKind::RatingChanged { from, to });
    }
    if previous.expected != current.expected {
        changes.push(ModelChangeKind::TimingChanged {
            from: previous.expected.clone(),
            to: current.expected.clone(),
        });
    }
    let denials: HashSet<_> = previous
        .evidence
        .iter()
        .filter(|item| item.kind == EvidenceKind::Denial)
        .map(|item| &item.url)
        .collect();
    for item in &current.evidence {
        if item.kind == EvidenceKind::Denial && !denials.contains(&item.url) {
            changes.push(ModelChangeKind::NewDenial {
                evidence: item.clone(),
            });
        }
    }
    changes
}

fn changes(db: &Connection, at: Timestamp, notify: bool) -> Result<Vec<ModelChange>> {
    let mut stmt = db.prepare_cached(
        "SELECT id,at,lab,model_key,name,seen,change_json FROM model_changes AS c
         WHERE at>=? AND (NOT ? OR (pending AND NOT seen AND EXISTS
             (SELECT 1 FROM model_watches WHERE lab=c.lab AND model_key IN ('',c.model_key))))
         ORDER BY id DESC",
    )?;
    let mut rows = stmt.query(params![cutoff(at), notify])?;
    let mut result = Vec::new();
    while let Some(row) = rows.next()? {
        result.push(ModelChange {
            id: row.get::<_, i64>(0)?.to_string(),
            at: WireTimestamp(read_stamp(row, 1)?),
            lab: row.get(2)?,
            key: row.get(3)?,
            name: row.get(4)?,
            seen: row.get(5)?,
            change: serde_json::from_str(&row.get::<_, String>(6)?)?,
        });
    }
    Ok(result)
}

impl Database {
    pub(crate) fn prune_model_changes(&self, at: Timestamp) -> Result<()> {
        prune(&self.0, at)
    }

    pub fn model_changes(&self, at: Timestamp) -> Result<Vec<ModelChange>> {
        changes(&self.0, at, false)
    }

    /// Claim one group from the latest refresh. Claiming never marks the changes seen.
    pub fn take_model_notifications(&mut self, at: Timestamp) -> Result<Vec<ModelChange>> {
        let tx = self.0.transaction()?;
        let group = changes(&tx, at, true)?;
        super::clear_model_notifications(&tx)?;
        tx.commit()?;
        Ok(group)
    }

    // A window can still be showing the rumoured name when a release arrives.
    fn current_key(&self, lab: &str, name: &str) -> Result<String> {
        let key = model_key(name);
        let rumours = self.tracker_items::<Rumour>(TrackerList::Rumours)?;
        let alias = rumours
            .iter()
            .find(|r| r.lab == lab && r.released_as.is_some() && model_key(&r.name) == key)
            .and_then(|r| r.released_as.as_deref());
        if let Some(alias) = alias {
            let published = model_key(alias);
            if self
                .tracker_items::<ModelListing>(TrackerList::Released)?
                .iter()
                .any(|m| m.lab == lab && model_key(&m.name) == published)
            {
                return Ok(published);
            }
        }
        Ok(key)
    }

    pub fn mark_model_changes_seen(
        &mut self,
        through: &str,
        model: Option<(&str, &str)>,
    ) -> Result<()> {
        let bound: i64 = through.parse().map_err(|_| AppError::InvalidValue {
            field: "through",
            value: through.to_owned(),
        })?;
        let key = model
            .map(|(lab, name)| self.current_key(lab, name))
            .transpose()?;
        self.0.execute(
            "UPDATE model_changes SET seen=1 WHERE id<=?1 AND (?2 IS NULL OR (lab=?2 AND model_key=?3))",
            params![bound, model.map(|(lab, _)| lab), key],
        )?;
        Ok(())
    }

    pub fn model_watches(&self) -> Result<Vec<ModelWatch>> {
        Ok(self
            .0
            .prepare_cached(
                "SELECT lab,nullif(model_key,'') FROM model_watches ORDER BY lab,model_key",
            )?
            .query_map([], |row| {
                Ok(ModelWatch {
                    lab: row.get(0)?,
                    key: row.get(1)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn set_model_watch(&mut self, watch: &ModelWatch, watching: bool) -> Result<()> {
        let key = watch
            .key
            .as_deref()
            .map(|name| self.current_key(&watch.lab, name))
            .transpose()?
            .unwrap_or_default();
        if watch.key.is_some() && key.is_empty() {
            return Err(AppError::InvalidValue {
                field: "key",
                value: key,
            }
            .into());
        }
        let sql = if watching {
            "INSERT OR IGNORE INTO model_watches(lab,model_key) VALUES(?,?)"
        } else {
            "DELETE FROM model_watches WHERE lab=? AND model_key=?"
        };
        self.0.execute(sql, params![watch.lab, key])?;
        Ok(())
    }
}
