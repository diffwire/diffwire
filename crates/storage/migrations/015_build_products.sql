-- The hook chooses replacements from the library upgrade data.
CREATE TEMP TABLE replacement_candidates AS
SELECT id, followed FROM sources WHERE origin='bundled' AND user_modified=0;
