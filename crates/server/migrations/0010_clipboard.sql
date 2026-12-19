-- Clipboard sync between a user's own devices. The server keeps only the newest
-- item per account, for ten minutes, and cannot read it: `item` is an encoded
-- proto::ClipboardItem (signed header plus one encrypted chunk).
CREATE TABLE IF NOT EXISTS clipboard_items (
    seq BIGSERIAL PRIMARY KEY,
    user_id BYTEA NOT NULL REFERENCES accounts(user_id) ON DELETE CASCADE,
    sender_device BYTEA NOT NULL,
    recipients BYTEA[] NOT NULL,
    item BYTEA NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    expires_at TIMESTAMPTZ NOT NULL
);

CREATE INDEX IF NOT EXISTS clipboard_items_user ON clipboard_items (user_id, seq DESC);
CREATE INDEX IF NOT EXISTS clipboard_items_expiry ON clipboard_items (expires_at);
