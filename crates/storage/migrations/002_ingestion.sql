CREATE TABLE ingestion (
    source_id TEXT PRIMARY KEY REFERENCES sources(id) ON DELETE CASCADE,
    fingerprint TEXT NOT NULL,
    blobs_json TEXT NOT NULL
);
