-- 1. Deduplicate bundled grok-bot rows after upstream switched from #v... to #YYYY-MM-DD anchors.
-- Carry read state and legacy version onto the kept date-anchored row, then delete the legacy copy.
UPDATE releases
SET
    read_at = COALESCE(
        read_at,
        (
            SELECT MIN(legacy.read_at)
            FROM releases AS legacy
            WHERE legacy.source_id = releases.source_id
              AND legacy.title = releases.title
              AND legacy.published_at = releases.published_at
              AND legacy.external_id GLOB '*/changelog#[vV][0-9]*'
              AND legacy.read_at IS NOT NULL
        )
    ),
    version = COALESCE(
        NULLIF(version, ''),
        (
            SELECT legacy.version
            FROM releases AS legacy
            WHERE legacy.source_id = releases.source_id
              AND legacy.title = releases.title
              AND legacy.published_at = releases.published_at
              AND legacy.external_id GLOB '*/changelog#[vV][0-9]*'
              AND legacy.version IS NOT NULL
              AND legacy.version <> ''
            ORDER BY legacy.release_key DESC
            LIMIT 1
        )
    )
WHERE source_id IN (
    SELECT id FROM sources WHERE id = 'grok-bot' AND origin = 'bundled'
)
  AND external_id GLOB '*/changelog#[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]'
  AND EXISTS (
      SELECT 1
      FROM releases AS legacy
      WHERE legacy.source_id = releases.source_id
        AND legacy.title = releases.title
        AND legacy.published_at = releases.published_at
        AND legacy.external_id GLOB '*/changelog#[vV][0-9]*'
  );

DELETE FROM releases
WHERE source_id IN (
    SELECT id FROM sources WHERE id = 'grok-bot' AND origin = 'bundled'
)
  AND external_id GLOB '*/changelog#[vV][0-9]*'
  AND EXISTS (
      SELECT 1
      FROM releases AS keep
      WHERE keep.source_id = releases.source_id
        AND keep.title = releases.title
        AND keep.published_at = releases.published_at
        AND keep.external_id GLOB '*/changelog#[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]'
  );

-- 2. Canonicalize stored version labels by stripping a leading v/V before an ASCII digit.
UPDATE releases
SET version = substr(version, 2)
WHERE version GLOB '[vV][0-9]*';

-- 3. Remove Android app releases from bundled, unmodified orca and t3code sources
-- and apply their product_filter exclude rule so future refreshes stay desktop-only.
DELETE FROM releases
WHERE source_id IN (
    SELECT id FROM sources
    WHERE id IN ('orca', 't3code')
      AND origin = 'bundled'
      AND user_modified = 0
)
  AND version IS NOT NULL
  AND lower(version) LIKE 'android-%';

UPDATE sources
SET adapter_config_json = json_set(
    COALESCE(NULLIF(adapter_config_json, ''), '{}'),
    '$.product_filter',
    json('{"include_keywords":[],"exclude_keywords":["android-"],"tag_selector":null,"feed_category":null,"heading_regex":null}')
)
WHERE id IN ('orca', 't3code')
  AND origin = 'bundled'
  AND user_modified = 0;

-- 4. Index for anchor-migration lookup on unseen external_id upserts.
CREATE INDEX releases_identity ON releases(source_id, published_at, title);
