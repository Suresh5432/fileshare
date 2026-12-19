CREATE TABLE IF NOT EXISTS mailbox_shares (
    share_id BYTEA PRIMARY KEY,
    owner_id TEXT NOT NULL,
    size_bytes BIGINT NOT NULL CHECK (size_bytes >= 0),
    expires_at TIMESTAMPTZ NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE IF NOT EXISTS mailbox_chunks (
    share_id BYTEA NOT NULL REFERENCES mailbox_shares(share_id) ON DELETE CASCADE,
    chunk_index INTEGER NOT NULL CHECK (chunk_index >= 0),
    ciphertext BYTEA NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (share_id, chunk_index)
);

CREATE INDEX IF NOT EXISTS mailbox_shares_owner
    ON mailbox_shares (owner_id);

CREATE INDEX IF NOT EXISTS mailbox_shares_expiry
    ON mailbox_shares (expires_at);
