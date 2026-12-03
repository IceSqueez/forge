DELETE FROM chat_history
WHERE source = 'youtube'
  AND author_id IS NULL
  AND is_event = 1
  AND body_segments = '[]'
  AND event_detail IS NULL
  AND (
      json_extract(moderation, '$.banned') = 1
      OR json_extract(moderation, '$.timed_out') = 1
      OR json_extract(moderation, '$.deleted') = 1
  );
