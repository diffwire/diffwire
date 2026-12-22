-- Chrome is a browser, not a developer tool. Move it only when it is still an unmodified
-- bundled source; the category is created here so the foreign key holds.
INSERT OR IGNORE INTO categories (id, label, parent_id, sort_order, followed, origin, user_modified)
SELECT 'browsers', 'Browsers', NULL, 70, 1, 'bundled', 0
WHERE EXISTS (
    SELECT 1 FROM sources
    WHERE id = 'chrome' AND origin = 'bundled' AND user_modified = 0
);

DELETE FROM source_categories
WHERE source_id = 'chrome'
  AND category_id = 'developer-tools'
  AND EXISTS (SELECT 1 FROM categories WHERE id = 'browsers')
  AND EXISTS (SELECT 1 FROM sources WHERE id = 'chrome' AND origin = 'bundled' AND user_modified = 0);

INSERT OR IGNORE INTO source_categories (source_id, category_id, sort_order)
SELECT 'chrome', 'browsers', 0
WHERE EXISTS (SELECT 1 FROM categories WHERE id = 'browsers')
  AND EXISTS (SELECT 1 FROM sources WHERE id = 'chrome' AND origin = 'bundled' AND user_modified = 0);
