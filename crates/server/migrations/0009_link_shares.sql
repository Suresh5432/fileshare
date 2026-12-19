-- Share links: ciphertext anyone with the link can download. The decryption key and
-- file name live only in the link's #fragment, which browsers never send.
CREATE TABLE IF NOT EXISTS link_shares (
    link_id BYTEA PRIMARY KEY CHECK (length(link_id) = 16),
    owner_id TEXT NOT NULL,
    owner_device BYTEA NOT NULL CHECK (length(owner_device) = 16),
    cipher SMALLINT NOT NULL CHECK (cipher IN (1, 2)),
    chunk_size INTEGER NOT NULL CHECK (chunk_size > 0),
    chunk_count INTEGER NOT NULL CHECK (chunk_count >= 0),
    size_bytes BIGINT NOT NULL CHECK (size_bytes >= 0),
    uploaded_bytes BIGINT NOT NULL DEFAULT 0,
    max_downloads INTEGER CHECK (max_downloads IS NULL OR max_downloads > 0),
    download_count INTEGER NOT NULL DEFAULT 0,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    completed_at TIMESTAMPTZ,
    expires_at TIMESTAMPTZ NOT NULL
);

CREATE INDEX IF NOT EXISTS link_shares_owner ON link_shares (owner_id);
CREATE INDEX IF NOT EXISTS link_shares_expiry ON link_shares (expires_at);

CREATE TABLE IF NOT EXISTS link_chunks (
    link_id BYTEA NOT NULL REFERENCES link_shares(link_id) ON DELETE CASCADE,
    chunk_index INTEGER NOT NULL CHECK (chunk_index >= 0),
    ciphertext BYTEA NOT NULL,
    PRIMARY KEY (link_id, chunk_index)
);
