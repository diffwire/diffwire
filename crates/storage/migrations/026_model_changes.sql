-- Existing installations may have switched tracking off before the upgrade.
UPDATE tracker_lists SET reader=NULL, checked_at=NULL
WHERE NOT EXISTS (SELECT 1 FROM app_meta WHERE key='track_models' AND value='on');

-- Never reuse a window's mark-seen bound, even after pruning every row.
CREATE TABLE model_changes (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    at TEXT NOT NULL,
    lab TEXT NOT NULL,
    model_key TEXT NOT NULL,
    name TEXT NOT NULL,
    change_json TEXT NOT NULL,
    seen INTEGER NOT NULL DEFAULT 0,
    pending INTEGER NOT NULL DEFAULT 0
);

-- Releases already reported or removed from the list, even after pruning the log.
CREATE TABLE known_models (
    lab TEXT NOT NULL,
    model_key TEXT NOT NULL,
    PRIMARY KEY (lab, model_key)
) WITHOUT ROWID;

-- An empty key watches the whole lab.
CREATE TABLE model_watches (
    lab TEXT NOT NULL,
    model_key TEXT NOT NULL,
    PRIMARY KEY (lab, model_key)
) WITHOUT ROWID;
