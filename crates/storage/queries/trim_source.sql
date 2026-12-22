-- Keep what a source listed most recently, and drop the rest once it is too much.
DELETE FROM releases WHERE release_key IN (
    SELECT release_key FROM (
        SELECT release_key,
               NOT published_at_estimated AND row_number() OVER (
                   PARTITION BY title, published_at
                   ORDER BY fetched_at DESC, release_key
               ) > ?2 AS is_extra_repeat,
               row_number() OVER latest AS position,
               sum(bytes) OVER latest AS total_bytes
        FROM (
            SELECT release_key, title, published_at, published_at_estimated, fetched_at,
                   -- Unlike length(), this does not read the text.
                   octet_length(title) + octet_length(external_id) + octet_length(url)
                       + octet_length(body_markdown) + octet_length(body_plain) AS bytes
            FROM releases WHERE source_id = ?1
        )
        WINDOW latest AS (
            ORDER BY fetched_at DESC, published_at DESC, release_key
            ROWS UNBOUNDED PRECEDING
        )
    )
    WHERE is_extra_repeat OR position > ?3 OR total_bytes > ?4
);
