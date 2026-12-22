-- Finding a release that got another id compares its text too, so that a source with many
-- notes of one title and date does not read all of them for each one.
DROP INDEX releases_identity;
CREATE INDEX releases_identity ON releases(source_id, published_at, title, content_hash);
