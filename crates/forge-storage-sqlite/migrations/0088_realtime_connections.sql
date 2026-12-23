CREATE TABLE IF NOT EXISTS realtime_connections (
    platform TEXT PRIMARY KEY NOT NULL,
    provider TEXT NOT NULL,
    settings TEXT NOT NULL CHECK (json_valid(settings))
);

INSERT OR IGNORE INTO realtime_connections (platform, provider, settings)
VALUES ('kick', 'pusher', '{"app_key":"34bf7a0ff419a2a775b9","cluster":"us2"}');
