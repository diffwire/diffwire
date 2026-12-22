INSERT INTO sources (
    id, name, vendor, official, official_web_url, fetch_url,
    adapter, adapter_config_json, followed, refresh_minutes, origin, user_modified
)
VALUES (
    ?, ?, ?, ?, ?, ?, ?, ?, ?, ?,
    CASE WHEN ?11 THEN 'bundled' ELSE 'user' END, NOT ?11
)
ON CONFLICT(id) DO UPDATE SET
    name = excluded.name,
    vendor = excluded.vendor,
    official = excluded.official,
    official_web_url = excluded.official_web_url,
    fetch_url = excluded.fetch_url,
    adapter = excluded.adapter,
    adapter_config_json = excluded.adapter_config_json,
    followed = excluded.followed,
    refresh_minutes = excluded.refresh_minutes,
    user_modified = 1
WHERE NOT ?11;
