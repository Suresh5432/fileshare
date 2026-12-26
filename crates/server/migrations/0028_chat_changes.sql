-- Edited and deleted messages, and reactions (ADR 0017).
-- An edited message is sealed anew, under an id of its own.
ALTER TABLE chat_messages ADD COLUMN IF NOT EXISTS seal_id BYTEA CHECK (length(seal_id) = 16);
-- Deleted for everyone: the row stays, to say so, without what it held.
ALTER TABLE chat_messages ADD COLUMN IF NOT EXISTS deleted BOOLEAN NOT NULL DEFAULT FALSE;

-- Messages someone deleted for themselves only.
CREATE TABLE IF NOT EXISTS chat_hidden (
    user_id BYTEA NOT NULL REFERENCES accounts(user_id) ON DELETE CASCADE,
    id BIGINT NOT NULL REFERENCES chat_messages(id) ON DELETE CASCADE,
    PRIMARY KEY (user_id, id)
);
CREATE INDEX IF NOT EXISTS chat_hidden_message ON chat_hidden (id);

-- One from each person for a message, sealed like it.
CREATE TABLE IF NOT EXISTS chat_reactions (
    id BIGINT NOT NULL REFERENCES chat_messages(id) ON DELETE CASCADE,
    user_id BYTEA NOT NULL REFERENCES accounts(user_id) ON DELETE CASCADE,
    seal_id BYTEA NOT NULL CHECK (length(seal_id) = 16),
    sender_device BYTEA NOT NULL,
    header BYTEA NOT NULL,
    body BYTEA NOT NULL,
    reacted_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (id, user_id)
);

-- Counts such changes in an account's chats, for its open pages to look again.
ALTER TABLE accounts ADD COLUMN IF NOT EXISTS chat_changes BIGINT NOT NULL DEFAULT 0;
