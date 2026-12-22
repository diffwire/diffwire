ALTER TABLE releases ADD COLUMN published_time_known INTEGER NOT NULL DEFAULT 0
    CHECK (published_time_known IN (0,1));
ALTER TABLE releases ADD COLUMN github_body_at_limit INTEGER NOT NULL DEFAULT 0 CHECK (github_body_at_limit IN (0,1));
-- Legacy rows lack precision metadata. A fresh parse restores explicit midnight times.
UPDATE releases SET published_time_known = 1
WHERE published_at_estimated = 0 AND substr(published_at,12,8) <> '00:00:00';
