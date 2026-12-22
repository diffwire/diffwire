ALTER TABLE releases ADD COLUMN published_at_estimated INTEGER NOT NULL DEFAULT 0;
ALTER TABLE releases ADD COLUMN undated_backfill INTEGER NOT NULL DEFAULT 0;

DROP INDEX feed;
DROP INDEX source_feed;
DROP INDEX unread_feed;
CREATE INDEX feed ON releases(undated_backfill, published_at DESC, id);
CREATE INDEX source_feed ON releases(source_id, undated_backfill, published_at DESC, id);
CREATE INDEX unread_feed ON releases(undated_backfill, published_at DESC, id) WHERE read_at IS NULL;
