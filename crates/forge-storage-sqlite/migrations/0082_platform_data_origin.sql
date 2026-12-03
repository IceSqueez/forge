ALTER TABLE event_log ADD COLUMN data_origin TEXT NOT NULL DEFAULT 'unattributed';
ALTER TABLE action_history ADD COLUMN data_origin TEXT NOT NULL DEFAULT 'unattributed';
ALTER TABLE scheduled_runs ADD COLUMN data_origin TEXT NOT NULL DEFAULT 'unattributed';

UPDATE event_log
SET data_origin = source
WHERE source IN ('twitch', 'youtube', 'kick');

UPDATE action_history
SET data_origin = 'local'
WHERE triggering_event_id IS NULL;

UPDATE action_history
SET data_origin = (
    SELECT e.data_origin FROM event_log e WHERE e.id = action_history.triggering_event_id
)
WHERE EXISTS (
    SELECT 1 FROM event_log e
    WHERE e.id = action_history.triggering_event_id AND e.data_origin <> 'unattributed'
);

UPDATE scheduled_runs
SET data_origin = 'local'
WHERE trigger_event_id IS NULL;

UPDATE scheduled_runs
SET data_origin = (
    SELECT e.data_origin FROM event_log e WHERE e.id = scheduled_runs.trigger_event_id
)
WHERE EXISTS (
    SELECT 1 FROM event_log e
    WHERE e.id = scheduled_runs.trigger_event_id AND e.data_origin <> 'unattributed'
);

CREATE INDEX IF NOT EXISTS event_log_by_origin ON event_log (data_origin);
CREATE INDEX IF NOT EXISTS event_log_by_cause ON event_log (caused_by);
CREATE INDEX IF NOT EXISTS action_history_by_origin ON action_history (data_origin);
CREATE INDEX IF NOT EXISTS scheduled_runs_by_origin ON scheduled_runs (data_origin);
