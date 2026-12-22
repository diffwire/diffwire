WITH counts AS (
    SELECT s.id, count(r.release_key) AS n
    FROM sources s
    LEFT JOIN combined_sources visible ON visible.id = s.id
    LEFT JOIN releases r ON r.source_id = visible.id
        AND r.read_at IS NULL
        AND (?1 OR r.channel = 'stable')
    GROUP BY s.id
)
SELECT 'source', id, n FROM counts
UNION ALL
SELECT 'total', '', coalesce(sum(n), 0) FROM counts
UNION ALL
SELECT 'category', c.id, coalesce(sum(n), 0)
FROM categories c
LEFT JOIN category_memberships m ON m.category_id = c.id
LEFT JOIN counts ON counts.id = m.source_id
GROUP BY c.id;
