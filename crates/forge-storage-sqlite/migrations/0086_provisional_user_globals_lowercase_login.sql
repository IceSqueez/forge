DELETE FROM user_globals
WHERE platform = ''
  AND EXISTS (
      SELECT 1 FROM user_globals newer
      WHERE newer.platform = ''
        AND newer.broadcaster_id = user_globals.broadcaster_id
        AND newer.name = user_globals.name
        AND lower(newer.user_id) = lower(user_globals.user_id)
        AND (newer.last_modified > user_globals.last_modified
             OR (newer.last_modified = user_globals.last_modified AND newer.rowid > user_globals.rowid))
  );

UPDATE user_globals
SET user_id = lower(user_id)
WHERE platform = ''
  AND user_id <> lower(user_id);
