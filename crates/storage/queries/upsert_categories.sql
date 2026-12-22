INSERT INTO categories (id, label, parent_id, sort_order, followed, origin, user_modified)
VALUES (?, ?, ?, ?, ?, CASE WHEN ?6 THEN 'bundled' ELSE 'user' END, NOT ?6)
ON CONFLICT(id) DO UPDATE SET
    label = excluded.label,
    parent_id = excluded.parent_id,
    sort_order = excluded.sort_order,
    followed = excluded.followed,
    user_modified = 1
WHERE NOT ?6;
