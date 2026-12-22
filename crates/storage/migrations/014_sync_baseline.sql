CREATE TABLE sync_baseline (
    source_id TEXT PRIMARY KEY REFERENCES sources(id) ON DELETE CASCADE,
    newest_published_at TEXT,
    external_ids_json TEXT NOT NULL
);
