-- Rebuild FTS5 search index to cover release version and source display name,
-- strip straight/curly apostrophes so contractions stay single words without
-- breaking single-quoted terms, and keep '+' and '#' as word characters.

DROP TRIGGER IF EXISTS releases_insert;
DROP TRIGGER IF EXISTS releases_delete;
DROP TRIGGER IF EXISTS releases_update;
DROP TABLE IF EXISTS releases_fts;

CREATE VIEW releases_fts_source AS
SELECT
    r.release_key,
    replace(replace(r.title, '''', ''), '’', '') AS title,
    replace(replace(COALESCE(r.version, ''), '''', ''), '’', '') AS version,
    replace(replace(COALESCE(s.name, ''), '''', ''), '’', '') AS source_name,
    replace(replace(r.body_plain, '''', ''), '’', '') AS body_plain
FROM releases r
LEFT JOIN sources s ON s.id = r.source_id;

CREATE VIRTUAL TABLE releases_fts USING fts5(
    title,
    version,
    source_name,
    body_plain,
    content='releases_fts_source',
    content_rowid='release_key',
    tokenize="unicode61 tokenchars '+#'"
);

CREATE TRIGGER releases_insert AFTER INSERT ON releases BEGIN
    INSERT INTO releases_fts(rowid, title, version, source_name, body_plain)
    VALUES (
        new.release_key,
        replace(replace(new.title, '''', ''), '’', ''),
        replace(replace(COALESCE(new.version, ''), '''', ''), '’', ''),
        replace(replace(COALESCE((SELECT name FROM sources WHERE id = new.source_id), ''), '''', ''), '’', ''),
        replace(replace(new.body_plain, '''', ''), '’', '')
    );
END;

CREATE TRIGGER releases_delete AFTER DELETE ON releases BEGIN
    INSERT INTO releases_fts(releases_fts, rowid, title, version, source_name, body_plain)
    VALUES (
        'delete',
        old.release_key,
        replace(replace(old.title, '''', ''), '’', ''),
        replace(replace(COALESCE(old.version, ''), '''', ''), '’', ''),
        replace(replace(COALESCE((SELECT name FROM sources WHERE id = old.source_id), ''), '''', ''), '’', ''),
        replace(replace(old.body_plain, '''', ''), '’', '')
    );
END;

CREATE TRIGGER releases_update AFTER UPDATE OF title, version, body_plain, source_id ON releases
WHEN old.title <> new.title
  OR COALESCE(old.version, '') <> COALESCE(new.version, '')
  OR old.body_plain <> new.body_plain
  OR old.source_id <> new.source_id
BEGIN
    INSERT INTO releases_fts(releases_fts, rowid, title, version, source_name, body_plain)
    VALUES (
        'delete',
        old.release_key,
        replace(replace(old.title, '''', ''), '’', ''),
        replace(replace(COALESCE(old.version, ''), '''', ''), '’', ''),
        replace(replace(COALESCE((SELECT name FROM sources WHERE id = old.source_id), ''), '''', ''), '’', ''),
        replace(replace(old.body_plain, '''', ''), '’', '')
    );
    INSERT INTO releases_fts(rowid, title, version, source_name, body_plain)
    VALUES (
        new.release_key,
        replace(replace(new.title, '''', ''), '’', ''),
        replace(replace(COALESCE(new.version, ''), '''', ''), '’', ''),
        replace(replace(COALESCE((SELECT name FROM sources WHERE id = new.source_id), ''), '''', ''), '’', ''),
        replace(replace(new.body_plain, '''', ''), '’', '')
    );
END;

-- Keep indexed source names in sync when a source is renamed.
CREATE TRIGGER sources_rename AFTER UPDATE OF name ON sources
WHEN old.name <> new.name BEGIN
    INSERT INTO releases_fts(releases_fts, rowid, title, version, source_name, body_plain)
    SELECT
        'delete',
        release_key,
        replace(replace(title, '''', ''), '’', ''),
        replace(replace(COALESCE(version, ''), '''', ''), '’', ''),
        replace(replace(old.name, '''', ''), '’', ''),
        replace(replace(body_plain, '''', ''), '’', '')
    FROM releases
    WHERE source_id = old.id;

    INSERT INTO releases_fts(rowid, title, version, source_name, body_plain)
    SELECT
        release_key,
        replace(replace(title, '''', ''), '’', ''),
        replace(replace(COALESCE(version, ''), '''', ''), '’', ''),
        replace(replace(new.name, '''', ''), '’', ''),
        replace(replace(body_plain, '''', ''), '’', '')
    FROM releases
    WHERE source_id = new.id;
END;

-- Delete dependent releases before removing a source row so releases_delete still
-- reads the source's name instead of NULL during ON DELETE CASCADE.
CREATE TRIGGER sources_before_delete BEFORE DELETE ON sources BEGIN
    DELETE FROM releases WHERE source_id = old.id;
END;

INSERT INTO releases_fts(releases_fts) VALUES('rebuild');
