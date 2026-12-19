-- Mailbox shares are now created from the sender's signed share header, which names
-- the recipient devices. Shares from before this (no header, no recipients) cannot be
-- delivered to anyone and are dropped.
DELETE FROM mailbox_shares;

ALTER TABLE mailbox_shares
    ADD COLUMN IF NOT EXISTS owner_device BYTEA NOT NULL CHECK (length(owner_device) = 16),
    ADD COLUMN IF NOT EXISTS header BYTEA NOT NULL,
    ADD COLUMN IF NOT EXISTS chunk_count INTEGER NOT NULL CHECK (chunk_count >= 0),
    ADD COLUMN IF NOT EXISTS uploaded_bytes BIGINT NOT NULL DEFAULT 0,
    ADD COLUMN IF NOT EXISTS completed_at TIMESTAMPTZ;

-- "Recipients who still need this share" (build design 2.4). When the last one has
-- downloaded it, the share is deleted and its quota released.
CREATE TABLE IF NOT EXISTS mailbox_recipients (
    share_id BYTEA NOT NULL REFERENCES mailbox_shares(share_id) ON DELETE CASCADE,
    device_id BYTEA NOT NULL CHECK (length(device_id) = 16),
    downloaded_at TIMESTAMPTZ,
    PRIMARY KEY (share_id, device_id)
);

CREATE INDEX IF NOT EXISTS mailbox_recipients_waiting
    ON mailbox_recipients (device_id) WHERE downloaded_at IS NULL;

CREATE TABLE IF NOT EXISTS push_registrations (
    device_id BYTEA PRIMARY KEY REFERENCES devices(device_id) ON DELETE CASCADE,
    platform TEXT NOT NULL CHECK (platform IN ('apns', 'fcm')),
    token TEXT NOT NULL,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- Content-free wake-ups ("a share is waiting"); devices fetch details over the API.
CREATE TABLE IF NOT EXISTS push_notifications (
    id BIGSERIAL PRIMARY KEY,
    device_id BYTEA NOT NULL,
    kind TEXT NOT NULL,
    payload JSONB NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    next_attempt_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    attempts INTEGER NOT NULL DEFAULT 0,
    delivered_at TIMESTAMPTZ,
    abandoned_at TIMESTAMPTZ,
    last_error TEXT
);

CREATE INDEX IF NOT EXISTS push_notifications_due
    ON push_notifications (next_attempt_at)
    WHERE delivered_at IS NULL AND abandoned_at IS NULL;
