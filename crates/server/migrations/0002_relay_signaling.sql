CREATE TABLE IF NOT EXISTS relay_presence (
    device_id TEXT PRIMARY KEY,
    relay_url TEXT,
    endpoints JSONB NOT NULL DEFAULT '[]'::jsonb,
    expires_at TIMESTAMPTZ NOT NULL
);

CREATE INDEX IF NOT EXISTS relay_presence_expiry
    ON relay_presence (expires_at);

CREATE TABLE IF NOT EXISTS relay_signals (
    signal_id BIGSERIAL PRIMARY KEY,
    recipient_device_id TEXT NOT NULL,
    sender_device_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    payload JSONB NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS relay_signals_recipient
    ON relay_signals (recipient_device_id, signal_id);
