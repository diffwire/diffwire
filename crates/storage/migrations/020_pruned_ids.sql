-- Undated notes that retention removed. Kept apart from external_ids_json, which being
-- empty marks a baseline that only knows a date.
ALTER TABLE sync_baseline ADD COLUMN pruned_ids_json TEXT NOT NULL DEFAULT '[]';
