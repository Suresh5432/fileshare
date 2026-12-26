-- Messages between friends and in groups (ADR 0017), sealed to the devices of those who
-- can read them. Kept for 90 days (`workers.rs`).
CREATE TABLE IF NOT EXISTS chat_messages (
    id BIGSERIAL PRIMARY KEY,
    -- Chosen by the browser and bound into the sealed header.
    message_id BYTEA NOT NULL UNIQUE CHECK (length(message_id) = 16),
    sender BYTEA NOT NULL REFERENCES accounts(user_id) ON DELETE CASCADE,
    sender_device BYTEA NOT NULL,
    -- To one friend, or to a group.
    recipient BYTEA REFERENCES accounts(user_id) ON DELETE CASCADE,
    group_id BYTEA REFERENCES share_groups(group_id) ON DELETE CASCADE,
    header BYTEA NOT NULL,
    body BYTEA NOT NULL,
    sent_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK ((recipient IS NULL) <> (group_id IS NULL))
);
CREATE INDEX IF NOT EXISTS chat_messages_group ON chat_messages (group_id, id) WHERE group_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS chat_messages_pair
    ON chat_messages (LEAST(sender, recipient), GREATEST(sender, recipient), id) WHERE group_id IS NULL;
CREATE INDEX IF NOT EXISTS chat_messages_sent ON chat_messages (sent_at);

-- How far someone has read, and for a group where their view of it begins: what was
-- written before they joined is not for them.
CREATE TABLE IF NOT EXISTS chat_reads (
    user_id BYTEA NOT NULL REFERENCES accounts(user_id) ON DELETE CASCADE,
    friend BYTEA REFERENCES accounts(user_id) ON DELETE CASCADE,
    group_id BYTEA REFERENCES share_groups(group_id) ON DELETE CASCADE,
    from_id BIGINT NOT NULL DEFAULT 0,
    last_id BIGINT NOT NULL DEFAULT 0,
    CHECK ((friend IS NULL) <> (group_id IS NULL))
);
CREATE UNIQUE INDEX IF NOT EXISTS chat_reads_friend ON chat_reads (user_id, friend) WHERE friend IS NOT NULL;
CREATE UNIQUE INDEX IF NOT EXISTS chat_reads_group ON chat_reads (user_id, group_id) WHERE group_id IS NOT NULL;
