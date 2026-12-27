-- The lists that the model tracker downloads, as they were last read.
CREATE TABLE tracker_lists (
    name           TEXT PRIMARY KEY NOT NULL,
    items_json     TEXT NOT NULL DEFAULT '[]',
    etag           TEXT,
    last_modified  TEXT,
    -- The app version that read the list. Another version may read more from the same download.
    reader         TEXT,
    checked_at     TEXT,
    success_at     TEXT,
    error          TEXT
);
