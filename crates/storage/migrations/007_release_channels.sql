ALTER TABLE releases ADD COLUMN channel TEXT NOT NULL DEFAULT 'stable';

CREATE INDEX releases_stable_feed ON releases(undated_backfill, published_at DESC, id) WHERE channel = 'stable';
CREATE INDEX releases_retention ON releases(published_at_estimated, published_at, first_seen_at);
