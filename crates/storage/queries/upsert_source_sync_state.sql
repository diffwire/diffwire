INSERT INTO source_sync_state (
    source_id, last_checked_at, last_success_at, last_status, last_error
)
VALUES (?, ?, ?, ?, ?)
ON CONFLICT(source_id) DO UPDATE SET
    last_checked_at = excluded.last_checked_at,
    last_success_at = coalesce(excluded.last_success_at, last_success_at),
    last_status = excluded.last_status,
    last_error = excluded.last_error;
