ALTER TABLE relay_signals
    ADD COLUMN IF NOT EXISTS expires_at TIMESTAMPTZ NOT NULL DEFAULT (now() + interval '24 hours');

CREATE INDEX IF NOT EXISTS relay_signals_expiry
    ON relay_signals (expires_at);
