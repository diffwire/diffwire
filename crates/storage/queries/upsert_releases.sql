INSERT INTO releases (
    id, source_id, external_id, version, channel, title, published_at, fetched_at,
    url, body_markdown, body_plain, content_hash, first_seen_at, published_at_estimated, undated_backfill, published_time_known, github_body_at_limit, official
)
VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?,
    (SELECT official FROM sources WHERE id=?2))
ON CONFLICT(source_id, external_id) DO UPDATE SET
    -- Nothing from a custom address may stay in a note that now counts as official.
    version = CASE WHEN excluded.official > releases.official THEN excluded.version
                   ELSE COALESCE(excluded.version, releases.version) END,
    official = excluded.official,
    channel = excluded.channel,
    github_body_at_limit = excluded.github_body_at_limit,
    title = excluded.title,
    -- Only a publisher-supplied date can replace a stored date or estimate, except that a
    -- custom address's date does not survive on a note that now counts as official.
    published_at = CASE WHEN excluded.published_at_estimated AND excluded.official <= releases.official
                        THEN releases.published_at ELSE excluded.published_at END,
    published_at_estimated = excluded.published_at_estimated
        AND (releases.published_at_estimated OR excluded.official > releases.official),
    undated_backfill = excluded.published_at_estimated
        AND CASE WHEN excluded.official > releases.official
                 THEN excluded.undated_backfill ELSE releases.undated_backfill END,
    published_time_known = CASE WHEN excluded.published_at_estimated AND excluded.official <= releases.official
                                THEN releases.published_time_known
                                ELSE excluded.published_time_known END,
    fetched_at = excluded.fetched_at,
    url = excluded.url,
    body_markdown = excluded.body_markdown,
    body_plain = excluded.body_plain,
    -- A day's note is news again when it gains a bullet.
    read_at = CASE WHEN ?19 THEN NULL ELSE releases.read_at END,
    content_hash = excluded.content_hash
-- A day that may be cut short, without a record of what is missing, keeps the fuller note.
-- The publisher's own text always replaces a copy.
WHERE length(excluded.body_plain) >= length(releases.body_plain)
   OR excluded.official > releases.official
   OR NOT ?18
RETURNING read_at IS NULL;
