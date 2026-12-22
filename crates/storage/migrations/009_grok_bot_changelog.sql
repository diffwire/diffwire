-- 1. Switch bundled, unmodified grok-bot from the shared summary page
--    (https://grok.com/product/changelog) to its dedicated full changelog page
--    (https://grok.com/product/bot/changelog) without touching user-modified sources.
UPDATE sources
SET
    fetch_url = 'https://grok.com/product/bot/changelog',
    official_web_url = 'https://grok.com/product/bot/changelog',
    adapter_config_json = json_set(
        json_set(
            COALESCE(NULLIF(adapter_config_json, ''), '{}'),
            '$.selectors',
            json('{"entry":"article[id]","title":"h3","body":"article > div","date":"time","link":"a[href^=\"#\"]","version":null}')
        ),
        '$.product_filter',
        NULL
    )
WHERE id = 'grok-bot'
  AND origin = 'bundled'
  AND user_modified = 0;

-- 2. Normalize existing bundled grok-bot external_id values from the shared-page
--    href ("/product/bot/changelog#2026-12-18") to the bare date anchor ("2026-12-18")
--    so the first full-page fetch updates existing rows in place and preserves read state.
UPDATE releases
SET external_id = substr(external_id, instr(external_id, '#') + 1)
WHERE source_id IN (
    SELECT id FROM sources
    WHERE id = 'grok-bot'
      AND origin = 'bundled'
      AND user_modified = 0
)
  AND external_id GLOB '/product/bot/changelog#[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]'
  AND NOT EXISTS (
      SELECT 1
      FROM releases AS clash
      WHERE clash.source_id = releases.source_id
        AND clash.external_id = substr(releases.external_id, instr(releases.external_id, '#') + 1)
  );

-- 3. Also normalize any remaining legacy version-anchored grok-bot rows whose date is
--    unambiguous to their bare date anchor so they update in place too.
UPDATE releases
SET external_id = substr(published_at, 1, 10)
WHERE source_id IN (
    SELECT id FROM sources
    WHERE id = 'grok-bot'
      AND origin = 'bundled'
      AND user_modified = 0
)
  AND published_at_estimated = 0
  AND external_id GLOB '/product/bot/changelog#[vV][0-9]*'
  AND substr(published_at, 1, 10) GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]'
  AND (
      SELECT COUNT(*)
      FROM releases AS same_day
      WHERE same_day.source_id = releases.source_id
        AND substr(same_day.published_at, 1, 10) = substr(releases.published_at, 1, 10)
  ) = 1
  AND NOT EXISTS (
      SELECT 1
      FROM releases AS clash
      WHERE clash.source_id = releases.source_id
        AND clash.external_id = substr(releases.published_at, 1, 10)
  );
