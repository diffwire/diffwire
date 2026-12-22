-- Relabel bundled ai-coding-tools to "Coding tools" when its label is still the default.
UPDATE categories
SET label = 'Coding tools'
WHERE id = 'ai-coding-tools'
  AND origin = 'bundled'
  AND label = 'AI Coding Tools';

-- Ensure ai-assistants exists when upgrading an unmodified bundled assistant source
-- so source_categories foreign keys remain valid.
INSERT OR IGNORE INTO categories (id, label, parent_id, sort_order, followed, origin, user_modified)
SELECT
    'ai-assistants',
    'Assistants',
    CASE WHEN EXISTS (SELECT 1 FROM categories WHERE id = 'ai') THEN 'ai' ELSE NULL END,
    30,
    1,
    'bundled',
    0
WHERE EXISTS (
    SELECT 1 FROM sources
    WHERE id IN ('chatgpt', 'grok-bot')
      AND origin = 'bundled'
      AND user_modified = 0
);

-- Retag unmodified bundled coding-tool sources to ai-coding-tools only.
DELETE FROM source_categories
WHERE source_id IN (
    SELECT id FROM sources
    WHERE id IN (
        'claude-code',
        'codex',
        'antigravity-ide',
        'antigravity-cli',
        't3code',
        'orca',
        'grok-build'
    )
      AND origin = 'bundled'
      AND user_modified = 0
);

INSERT OR IGNORE INTO source_categories (source_id, category_id, sort_order)
SELECT s.id, 'ai-coding-tools', 0
FROM sources s
WHERE s.id IN (
    'claude-code',
    'codex',
    'antigravity-ide',
    'antigravity-cli',
    't3code',
    'orca',
    'grok-build'
)
  AND s.origin = 'bundled'
  AND s.user_modified = 0
  AND EXISTS (SELECT 1 FROM categories WHERE id = 'ai-coding-tools');

-- Retag unmodified bundled assistant sources to ai-assistants only.
DELETE FROM source_categories
WHERE source_id IN (
    SELECT id FROM sources
    WHERE id IN ('chatgpt', 'grok-bot')
      AND origin = 'bundled'
      AND user_modified = 0
);

INSERT OR IGNORE INTO source_categories (source_id, category_id, sort_order)
SELECT s.id, 'ai-assistants', 0
FROM sources s
WHERE s.id IN ('chatgpt', 'grok-bot')
  AND s.origin = 'bundled'
  AND s.user_modified = 0
  AND EXISTS (SELECT 1 FROM categories WHERE id = 'ai-assistants');

-- Delete bundled ai-agents when its label is still the default and no source still references it.
DELETE FROM categories
WHERE id = 'ai-agents'
  AND origin = 'bundled'
  AND label = 'AI Agents'
  AND NOT EXISTS (
      SELECT 1 FROM source_categories WHERE category_id = 'ai-agents'
  );
