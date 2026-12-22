-- Whether the source was Official when this text was fetched. An address can change later,
-- so notes from a custom one must not inherit the badge.
ALTER TABLE releases ADD COLUMN official INTEGER NOT NULL DEFAULT 0;
