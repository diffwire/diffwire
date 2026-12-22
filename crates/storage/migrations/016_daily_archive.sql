-- A version summary can coexist with a full daily entry after migration 009.
-- Only consolidate when the summary text is already in the full entry.
CREATE TEMP TABLE duplicate_summaries AS
SELECT old.release_key AS summary, day.release_key AS canonical, old.read_at
FROM sources s JOIN releases old ON old.source_id=s.id
JOIN releases day ON day.source_id=s.id AND day.external_id=substr(old.published_at,1,10)
WHERE s.origin='bundled' AND s.user_modified=0 AND s.adapter='html_scraper'
  AND json_extract(s.adapter_config_json,'$.selectors.entry')='article[id]'
  AND old.external_id GLOB '/*#v[0-9]*'
  AND old.published_at=day.published_at AND old.published_at_estimated=0
  AND old.body_plain GLOB '?* And [0-9]* more.'
  AND substr(old.body_plain,instr(old.body_plain,' And ')+5,length(old.body_plain)-instr(old.body_plain,' And ')-10) NOT GLOB '*[^0-9]*'
  AND instr(day.body_plain,substr(old.body_plain,1,instr(old.body_plain,' And ')-1))>0;
UPDATE releases SET read_at=NULL WHERE release_key IN
    (SELECT canonical FROM duplicate_summaries WHERE read_at IS NULL);
DELETE FROM releases WHERE release_key IN (SELECT summary FROM duplicate_summaries);
DROP TABLE duplicate_summaries;

-- Older caches have no first-sync receipt. Expanding a paginated daily feed
-- should repair their existing entries without flooding them with older dates.
INSERT OR IGNORE INTO sync_baseline(source_id,newest_published_at,external_ids_json)
SELECT s.id,max(r.published_at),'[]'
FROM sources s JOIN releases r ON r.source_id=s.id
WHERE s.origin='bundled' AND s.user_modified=0 AND s.adapter='html_scraper'
  AND json_extract(s.adapter_config_json,'$.selectors.entry')='article[id]'
  AND r.external_id=substr(r.published_at,1,10) AND r.published_at_estimated=0
GROUP BY s.id;
