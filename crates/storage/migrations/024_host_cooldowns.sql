-- When each host that limits requests may be asked again, so that a restart keeps waiting.
CREATE TABLE host_cooldowns (
    host TEXT PRIMARY KEY,
    until TEXT NOT NULL
);
