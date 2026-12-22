-- Consolidate previously split daily bullets offline, keeping unread if any bullet was unread.
CREATE TEMP TABLE daily_bullets AS
SELECT release_key, source_id,
       substr(external_id,1,instr(external_id,'#')) || substr(published_at,1,10) AS daily_id
FROM releases
WHERE source_id IN (SELECT id FROM sources WHERE adapter='rss_atom'
                    AND json_extract(adapter_config_json,'$.product_filter.group_daily'))
  AND published_at_estimated=0 AND title LIKE '% — %' AND instr(external_id,'#') > 0;

-- Include a pre-existing canonical row even if its title or timestamp differs.
INSERT INTO daily_bullets
SELECT release_key, source_id, external_id FROM releases
WHERE (source_id,external_id) IN (SELECT source_id,daily_id FROM daily_bullets)
  AND release_key NOT IN (SELECT release_key FROM daily_bullets);

CREATE TEMP TABLE daily_notes AS
SELECT coalesce(min(release_key) FILTER (WHERE external_id=daily_id), min(release_key)) AS keeper,
       daily_id,
       group_concat(body_markdown, char(10)||char(10) ORDER BY release_key) AS markdown,
       group_concat(body_plain, ' ' ORDER BY release_key) AS plain,
       CASE WHEN count(read_at) = count(*) THEN max(read_at) END AS read_at
FROM releases JOIN daily_bullets USING(release_key,source_id)
GROUP BY source_id,daily_id;

DELETE FROM releases WHERE release_key IN (SELECT release_key FROM daily_bullets)
  AND release_key NOT IN (SELECT keeper FROM daily_notes);
UPDATE releases SET external_id=d.daily_id,
    body_markdown=d.markdown,body_plain=d.plain,read_at=d.read_at
FROM daily_notes d WHERE release_key=d.keeper;
DROP TABLE daily_notes;
DROP TABLE daily_bullets;
