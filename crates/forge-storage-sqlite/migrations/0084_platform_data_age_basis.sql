ALTER TABLE ban_ledger ADD COLUMN last_reported_at INTEGER NOT NULL DEFAULT 0;

UPDATE ban_ledger SET last_reported_at = banned_at;

CREATE INDEX IF NOT EXISTS idx_ban_ledger_last_reported_at ON ban_ledger (last_reported_at);
CREATE INDEX IF NOT EXISTS idx_follow_knowledge_observed_at ON follow_knowledge (observed_at);
CREATE INDEX IF NOT EXISTS idx_latest_values_occurred_at ON latest_values (occurred_at);
CREATE INDEX IF NOT EXISTS action_history_by_started_at ON action_history (started_at);
CREATE INDEX IF NOT EXISTS scheduled_runs_by_scheduled_at ON scheduled_runs (scheduled_at);
