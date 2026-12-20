-- Kept files: encrypted file bodies an account keeps on the server for as long as
-- its devices want them, for example the bodies of synced-folder files. Unlike
-- mailbox shares they do not expire and are not addressed to devices: any device
-- of the account may read them. The server never sees the keys; the folder
-- document, sealed to the account's devices, holds them.
CREATE TABLE IF NOT EXISTS kept_files (
    user_id BYTEA NOT NULL REFERENCES accounts(user_id) ON DELETE CASCADE,
    file_id BYTEA NOT NULL CHECK (length(file_id) = 16),
    chunk_count INTEGER NOT NULL CHECK (chunk_count > 0),
    size_bytes BIGINT NOT NULL CHECK (size_bytes >= 0),
    uploaded_bytes BIGINT NOT NULL DEFAULT 0,
    completed_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, file_id)
);

CREATE TABLE IF NOT EXISTS kept_file_chunks (
    user_id BYTEA NOT NULL,
    file_id BYTEA NOT NULL,
    chunk_index INTEGER NOT NULL CHECK (chunk_index >= 0),
    ciphertext BYTEA NOT NULL,
    PRIMARY KEY (user_id, file_id, chunk_index),
    FOREIGN KEY (user_id, file_id) REFERENCES kept_files (user_id, file_id) ON DELETE CASCADE
);

UPDATE billing_plans SET limits_json = limits_json || '{"kept_files_quota_bytes":1073741824}'::jsonb
    WHERE id = 'free' AND NOT limits_json ? 'kept_files_quota_bytes';
UPDATE billing_plans SET limits_json = limits_json || '{"kept_files_quota_bytes":107374182400}'::jsonb
    WHERE id = 'paid' AND NOT limits_json ? 'kept_files_quota_bytes';
