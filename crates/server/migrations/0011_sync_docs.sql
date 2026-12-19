-- Synced documents: an ordered log of encrypted ops per account and document. The
-- server cannot read them; `op` is an encoded proto::SyncOpItem. A snapshot op
-- replaces the ops it covers, which is how the log is compacted.
CREATE TABLE IF NOT EXISTS sync_ops (
    seq BIGSERIAL PRIMARY KEY,
    user_id BYTEA NOT NULL REFERENCES accounts(user_id) ON DELETE CASCADE,
    doc_id BYTEA NOT NULL CHECK (length(doc_id) = 16),
    sender_device BYTEA NOT NULL,
    op BYTEA NOT NULL,
    is_snapshot BOOLEAN NOT NULL DEFAULT false,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS sync_ops_doc ON sync_ops (user_id, doc_id, seq);
CREATE INDEX IF NOT EXISTS sync_ops_user ON sync_ops (user_id, seq);
