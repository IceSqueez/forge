CREATE TEMP TABLE overlay_delivered_fields (
    kind_id      TEXT NOT NULL,
    field_key    TEXT NOT NULL,
    default_text TEXT NOT NULL,
    PRIMARY KEY (kind_id, field_key)
);
INSERT INTO overlay_delivered_fields (kind_id, field_key, default_text) VALUES
    ('overlay.alert', 'headline', 'Thanks for the sub!'),
    ('overlay.alert', 'subline', '%sub_cumulative_months% months subscribed'),
    ('overlay.alert', 'speech', ''),
    ('overlay.blank', 'speech', ''),
    ('overlay.card', 'headline', 'Welcome to the stream'),
    ('overlay.card', 'subline', 'Say hi in chat'),
    ('overlay.card', 'speech', ''),
    ('overlay.chat', 'author', '%user_login%'),
    ('overlay.chat', 'author_color', '#89dceb'),
    ('overlay.chat', 'badges', ''),
    ('overlay.chat', 'message', '%message_text%'),
    ('overlay.chat', 'platform', ''),
    ('overlay.chat', 'message_id', ''),
    ('overlay.chat', 'user_id', ''),
    ('overlay.chat', 'event', ''),
    ('overlay.chat', 'avatar', ''),
    ('overlay.chat', 'speech', ''),
    ('overlay.frame', 'headline', ''),
    ('overlay.frame', 'subline', 'LIVE'),
    ('overlay.frame', 'speech', ''),
    ('overlay.goal', 'label', 'Sub goal'),
    ('overlay.goal', 'value', '42'),
    ('overlay.goal', 'target', '100'),
    ('overlay.goal', 'speech', ''),
    ('overlay.latest', 'label', 'Last donation'),
    ('overlay.latest', 'headline', '%user_name%'),
    ('overlay.latest', 'subline', '%amount_formatted%'),
    ('overlay.latest', 'placeholder', 'No donations yet'),
    ('overlay.ticker', 'headline', 'Latest cheer: %bits_amount% bits'),
    ('overlay.ticker', 'subline', '"%message_text%"'),
    ('overlay.ticker', 'speech', '');

CREATE TEMP TABLE overlay_send_steps (
    action_id  TEXT NOT NULL,
    config     TEXT NOT NULL,
    overlay_id TEXT NOT NULL
);
INSERT INTO overlay_send_steps (action_id, config, overlay_id)
SELECT documents.id,
    node.fullkey || '.config',
    json_extract(documents.steps, node.fullkey || '.config.overlay_id.value')
FROM (
    SELECT id, CASE WHEN json_valid(sub_actions) THEN sub_actions ELSE '[]' END AS steps
    FROM actions
) AS documents, json_tree(documents.steps) AS node
WHERE node.type = 'object'
  AND json_type(documents.steps, node.fullkey || '.kind_id') = 'text'
  AND json_extract(documents.steps, node.fullkey || '.kind_id') = 'overlay.send'
  AND json_type(documents.steps, node.fullkey || '.config') = 'object'
  AND json_extract(documents.steps, node.fullkey || '.config.overlay_id.type') = 'string'
  AND json_type(documents.steps, node.fullkey || '.config.overlay_id.value') = 'text'
UNION ALL
SELECT documents.id,
    node.fullkey || '.config.value',
    json_extract(documents.steps, node.fullkey || '.config.value.overlay_id.value')
FROM (
    SELECT id, CASE WHEN json_valid(sub_actions) THEN sub_actions ELSE '[]' END AS steps
    FROM actions
) AS documents, json_tree(documents.steps) AS node
WHERE node.type = 'object'
  AND json_extract(documents.steps, node.fullkey || '.kind_id.type') = 'string'
  AND json_type(documents.steps, node.fullkey || '.kind_id.value') = 'text'
  AND json_extract(documents.steps, node.fullkey || '.kind_id.value') = 'overlay.send'
  AND json_extract(documents.steps, node.fullkey || '.config.type') = 'object'
  AND json_type(documents.steps, node.fullkey || '.config.value') = 'object'
  AND json_extract(documents.steps, node.fullkey || '.config.value.overlay_id.type') = 'string'
  AND json_type(documents.steps, node.fullkey || '.config.value.overlay_id.value') = 'text';

CREATE TEMP TABLE overlay_content_fills (
    action_id TEXT NOT NULL,
    position  INTEGER NOT NULL,
    field     TEXT NOT NULL,
    value     TEXT NOT NULL,
    PRIMARY KEY (action_id, position)
);
INSERT INTO overlay_content_fills (action_id, position, field, value)
SELECT action_id, row_number() OVER (PARTITION BY action_id ORDER BY field), field, value
FROM (
    SELECT step.action_id AS action_id,
        step.config || '.' || roster.field_key AS field,
        CASE
            WHEN json_type(overlay.config, '$.' || roster.field_key) IS NOT NULL
                THEN json_extract(overlay.config, '$.' || roster.field_key)
            ELSE json_object('type', 'string', 'value', roster.default_text)
        END AS value,
        action.sub_actions AS steps
    FROM overlay_send_steps AS step
    JOIN actions AS action ON action.id = step.action_id
    JOIN overlays AS overlay ON overlay.id = step.overlay_id AND json_valid(overlay.config)
    JOIN overlay_delivered_fields AS roster ON roster.kind_id = overlay.kind_id
) AS candidate
WHERE json_valid(candidate.value)
  AND NOT (
      json_extract(candidate.value, '$.type') = 'string'
      AND json_extract(candidate.value, '$.value') = ''
  )
  AND (
      json_type(candidate.steps, candidate.field) IS NULL
      OR (
          json_extract(candidate.steps, candidate.field || '.type') = 'string'
          AND json_extract(candidate.steps, candidate.field || '.value') = ''
      )
  );

CREATE TEMP TABLE overlay_content_rewritten (action_id TEXT PRIMARY KEY NOT NULL, steps TEXT NOT NULL);
INSERT INTO overlay_content_rewritten (action_id, steps)
WITH RECURSIVE applied (action_id, steps, position) AS (
    SELECT id, sub_actions, 0 FROM actions WHERE id IN (SELECT action_id FROM overlay_content_fills)
    UNION ALL
    SELECT applied.action_id,
        json_set(applied.steps, fill.field, json(fill.value)),
        applied.position + 1
    FROM applied
    JOIN overlay_content_fills AS fill
        ON fill.action_id = applied.action_id AND fill.position = applied.position + 1
)
SELECT action_id, steps FROM applied
WHERE position = (
    SELECT count(*) FROM overlay_content_fills WHERE overlay_content_fills.action_id = applied.action_id
);
UPDATE actions SET sub_actions = (SELECT steps FROM overlay_content_rewritten WHERE action_id = actions.id)
WHERE id IN (SELECT action_id FROM overlay_content_rewritten);

DROP TABLE overlay_content_rewritten;
DROP TABLE overlay_content_fills;
DROP TABLE overlay_send_steps;
DROP TABLE overlay_delivered_fields;
