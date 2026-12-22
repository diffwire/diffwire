CREATE TABLE categories (
    id             TEXT PRIMARY KEY NOT NULL,
    label          TEXT NOT NULL,
    parent_id      TEXT REFERENCES categories(id) ON DELETE SET NULL DEFERRABLE INITIALLY DEFERRED,
    sort_order     INTEGER NOT NULL DEFAULT 0,
    followed       INTEGER NOT NULL DEFAULT 1,
    origin         TEXT NOT NULL DEFAULT 'user',
    user_modified  INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE sources (
    id                   TEXT PRIMARY KEY NOT NULL,
    name                 TEXT NOT NULL,
    vendor               TEXT NOT NULL,
    official             INTEGER NOT NULL,
    official_web_url     TEXT NOT NULL,
    fetch_url            TEXT NOT NULL,
    adapter              TEXT NOT NULL,
    adapter_config_json  TEXT,
    followed             INTEGER NOT NULL DEFAULT 1,
    refresh_minutes      INTEGER,
    origin               TEXT NOT NULL DEFAULT 'user',
    user_modified        INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE source_categories (
    source_id    TEXT NOT NULL REFERENCES sources(id) ON DELETE CASCADE,
    category_id  TEXT NOT NULL REFERENCES categories(id) ON DELETE CASCADE,
    sort_order   INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (source_id, category_id)
);

-- UNION deduplicates each source even when several tags lead to the same ancestor.
CREATE VIEW category_memberships AS
WITH RECURSIVE members(category_id, source_id) AS (
    SELECT category_id, source_id FROM source_categories
    UNION
    SELECT c.parent_id, m.source_id
    FROM members m JOIN categories c ON c.id = m.category_id
    WHERE c.parent_id IS NOT NULL
)
SELECT category_id, source_id FROM members;

-- Descend only through followed nodes. A disabled branch contributes no direct tags.
CREATE VIEW combined_sources AS
WITH RECURSIVE effective_categories(id) AS (
    SELECT id FROM categories WHERE parent_id IS NULL AND followed = 1
    UNION ALL
    SELECT child.id FROM categories child
    JOIN effective_categories parent ON child.parent_id = parent.id
    WHERE child.followed = 1
)
SELECT id FROM sources
WHERE followed = 1 AND (
    NOT EXISTS (SELECT 1 FROM source_categories WHERE source_id = sources.id)
    OR id IN (
        SELECT source_id FROM source_categories
        WHERE category_id IN (SELECT id FROM effective_categories)
    )
);

-- Tracks every bundled category/source ID ever seeded so upgrades add new defaults
-- without re-adding items the user intentionally deleted or overwriting user edits.
CREATE TABLE seeded_defaults (
    kind       TEXT NOT NULL,
    id         TEXT NOT NULL,
    seeded_at  TEXT NOT NULL,
    PRIMARY KEY (kind, id)
);

-- Shared per-URL HTTP caching (deduplicates fetches across sources sharing one URL)
CREATE TABLE http_cache (
    url            TEXT PRIMARY KEY NOT NULL,
    etag           TEXT,
    last_modified  TEXT,
    last_fetched   TEXT
);

-- Per-source check/error telemetry (drives sidebar spinner, "Last checked", and error badges)
CREATE TABLE source_sync_state (
    source_id        TEXT PRIMARY KEY REFERENCES sources(id) ON DELETE CASCADE,
    last_checked_at  TEXT,
    last_success_at  TEXT,
    last_status      TEXT NOT NULL DEFAULT 'never',
    last_error       TEXT
);

CREATE TABLE releases (
    release_key     INTEGER PRIMARY KEY AUTOINCREMENT,
    id              TEXT NOT NULL UNIQUE,
    source_id       TEXT NOT NULL REFERENCES sources(id) ON DELETE CASCADE,
    external_id     TEXT NOT NULL,
    version         TEXT,
    title           TEXT NOT NULL,
    published_at    TEXT NOT NULL,
    fetched_at      TEXT NOT NULL,
    first_seen_at   TEXT NOT NULL,
    url             TEXT NOT NULL,
    body_markdown   TEXT NOT NULL,
    body_plain      TEXT NOT NULL,
    content_hash    TEXT NOT NULL,
    read_at         TEXT,
    UNIQUE(source_id, external_id)
);

CREATE VIRTUAL TABLE releases_fts USING fts5(
    title,
    body_plain,
    content='releases',
    content_rowid='release_key'
);

-- Runtime settings & app metadata (SQLite is source of truth; no runtime settings.toml)
CREATE TABLE app_meta (
    key    TEXT PRIMARY KEY NOT NULL,
    value  TEXT NOT NULL
);

CREATE INDEX categories_tree ON categories(parent_id, sort_order, id);
CREATE INDEX category_members ON source_categories(category_id, source_id);
CREATE INDEX feed ON releases(published_at DESC, id);
CREATE INDEX source_feed ON releases(source_id, published_at DESC, id);
CREATE INDEX unread_feed ON releases(published_at DESC, id) WHERE read_at IS NULL;
CREATE INDEX source_unread ON releases(source_id) WHERE read_at IS NULL;

CREATE TRIGGER releases_insert AFTER INSERT ON releases BEGIN
    INSERT INTO releases_fts(rowid, title, body_plain)
    VALUES (new.release_key, new.title, new.body_plain);
END;
CREATE TRIGGER releases_delete AFTER DELETE ON releases BEGIN
    INSERT INTO releases_fts(releases_fts, rowid, title, body_plain)
    VALUES ('delete', old.release_key, old.title, old.body_plain);
END;
CREATE TRIGGER releases_update AFTER UPDATE OF title, body_plain ON releases
WHEN old.title <> new.title OR old.body_plain <> new.body_plain BEGIN
    INSERT INTO releases_fts(releases_fts, rowid, title, body_plain)
    VALUES ('delete', old.release_key, old.title, old.body_plain);
    INSERT INTO releases_fts(rowid, title, body_plain)
    VALUES (new.release_key, new.title, new.body_plain);
END;
