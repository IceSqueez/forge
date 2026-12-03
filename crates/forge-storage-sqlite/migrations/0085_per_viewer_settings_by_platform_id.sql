CREATE TABLE user_globals_by_viewer (
    broadcaster_id TEXT    NOT NULL,
    platform       TEXT    NOT NULL,
    user_id        TEXT    NOT NULL,
    name           TEXT    NOT NULL,
    value          TEXT    NOT NULL,
    type_tag       TEXT    NOT NULL,
    last_modified  INTEGER NOT NULL,
    unmapped_since INTEGER,
    PRIMARY KEY (broadcaster_id, platform, user_id, name),
    CHECK ((platform = '') = (unmapped_since IS NOT NULL))
);

INSERT OR IGNORE INTO user_globals_by_viewer
    (broadcaster_id, platform, user_id, name, value, type_tag, last_modified, unmapped_since)
SELECT g.broadcaster_id,
       COALESCE(known.platform, ''),
       COALESCE(known.viewer_id, g.user_id),
       g.name,
       g.value,
       g.type_tag,
       g.last_modified,
       CASE WHEN known.platform IS NULL
            THEN CAST(strftime('%s', 'now') AS INTEGER) * 1000
       END
FROM user_globals g
LEFT JOIN (
    SELECT lower(username) AS login, MIN(platform) AS platform, MIN(viewer_id) AS viewer_id
    FROM viewers
    GROUP BY lower(username)
    HAVING COUNT(*) = 1
) known ON known.login = lower(g.user_id)
ORDER BY g.last_modified DESC;

DROP TABLE user_globals;

ALTER TABLE user_globals_by_viewer RENAME TO user_globals;

CREATE INDEX idx_user_globals_unmapped_since ON user_globals (unmapped_since)
    WHERE unmapped_since IS NOT NULL;

CREATE TEMP TABLE alias_handles AS
SELECT id,
       CASE WHEN instr(alias_key, ':') > 0
                 AND substr(alias_key, 1, instr(alias_key, ':') - 1) IN ('twitch', 'youtube', 'kick')
            THEN substr(alias_key, 1, instr(alias_key, ':') - 1)
       END AS scope,
       CASE WHEN instr(alias_key, ':') > 0
                 AND substr(alias_key, 1, instr(alias_key, ':') - 1) IN ('twitch', 'youtube', 'kick')
            THEN substr(alias_key, instr(alias_key, ':') + 1)
            ELSE alias_key
       END AS handle
FROM voice_aliases;

DELETE FROM alias_handles
WHERE scope IS NOT NULL
  AND EXISTS (
      SELECT 1 FROM viewers v WHERE v.platform = alias_handles.scope AND v.viewer_id = alias_handles.handle
  );

CREATE TEMP TABLE alias_rekeys AS
SELECT h.id AS alias_id, MIN(v.platform || ':' || v.viewer_id) AS new_key
FROM alias_handles h
JOIN viewers v ON v.username = h.handle COLLATE NOCASE
              AND (h.scope IS NULL OR v.platform = h.scope)
GROUP BY h.id
HAVING COUNT(*) = 1;

UPDATE voice_aliases
SET alias_key = (SELECT r.new_key FROM alias_rekeys r WHERE r.alias_id = voice_aliases.id)
WHERE id IN (
    SELECT r.alias_id FROM alias_rekeys r
    WHERE r.new_key NOT IN (SELECT alias_key FROM voice_aliases)
      AND (SELECT COUNT(*) FROM alias_rekeys other WHERE other.new_key = r.new_key) = 1
);

ALTER TABLE voice_aliases ADD COLUMN unmapped_since INTEGER;

UPDATE voice_aliases
SET unmapped_since = CAST(strftime('%s', 'now') AS INTEGER) * 1000
WHERE id IN (SELECT id FROM alias_handles)
  AND id NOT IN (
      SELECT r.alias_id FROM alias_rekeys r
      WHERE r.new_key = (SELECT a.alias_key FROM voice_aliases a WHERE a.id = r.alias_id)
  );

DROP TABLE alias_rekeys;
DROP TABLE alias_handles;

ALTER TABLE voice_aliases DROP COLUMN viewer_name;

CREATE INDEX idx_voice_aliases_unmapped_since ON voice_aliases (unmapped_since)
    WHERE unmapped_since IS NOT NULL;
