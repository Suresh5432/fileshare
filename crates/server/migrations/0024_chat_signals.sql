-- What two friends' browsers pass each other to connect directly for a chat (ADR 0017).
-- Sealed to one device, handed over once, and gone in a minute. Unlogged, as for Nearby.
CREATE UNLOGGED TABLE IF NOT EXISTS chat_signals (
    id BIGSERIAL PRIMARY KEY,
    recipient_device BYTEA NOT NULL,
    signal_id BYTEA NOT NULL,
    sender BYTEA NOT NULL,
    sender_device BYTEA NOT NULL,
    header BYTEA NOT NULL,
    body BYTEA NOT NULL,
    expires_at TIMESTAMPTZ NOT NULL DEFAULT now() + interval '1 minute'
);
CREATE INDEX IF NOT EXISTS chat_signals_recipient ON chat_signals (recipient_device, id);
CREATE INDEX IF NOT EXISTS chat_signals_expiry ON chat_signals (expires_at);
