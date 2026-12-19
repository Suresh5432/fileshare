-- Accounts are device chains (ADR 0005). The server stores the signed entries and a
-- projection of the devices they enroll; it can verify the chain but not forge it.
CREATE TABLE IF NOT EXISTS accounts (
    user_id BYTEA PRIMARY KEY CHECK (length(user_id) = 32),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE IF NOT EXISTS account_chain_entries (
    user_id BYTEA NOT NULL REFERENCES accounts(user_id) ON DELETE CASCADE,
    seq BIGINT NOT NULL CHECK (seq >= 0),
    entry BYTEA NOT NULL,
    PRIMARY KEY (user_id, seq)
);

CREATE TABLE IF NOT EXISTS devices (
    device_id BYTEA PRIMARY KEY CHECK (length(device_id) = 16),
    user_id BYTEA NOT NULL REFERENCES accounts(user_id) ON DELETE CASCADE,
    signing_public BYTEA NOT NULL CHECK (length(signing_public) = 32),
    encryption_public BYTEA NOT NULL CHECK (length(encryption_public) = 32),
    name TEXT NOT NULL,
    revoked_at TIMESTAMPTZ
);

CREATE INDEX IF NOT EXISTS devices_user ON devices (user_id);

-- One-time login challenges; consumed on use.
CREATE TABLE IF NOT EXISTS auth_challenges (
    nonce BYTEA PRIMARY KEY,
    device_id BYTEA NOT NULL,
    expires_at TIMESTAMPTZ NOT NULL
);

CREATE INDEX IF NOT EXISTS auth_challenges_expiry ON auth_challenges (expires_at);

-- Short-lived bearer tokens. Only a hash of each token is stored.
CREATE TABLE IF NOT EXISTS auth_tokens (
    token_hash BYTEA PRIMARY KEY,
    device_id BYTEA NOT NULL REFERENCES devices(device_id) ON DELETE CASCADE,
    expires_at TIMESTAMPTZ NOT NULL
);

CREATE INDEX IF NOT EXISTS auth_tokens_expiry ON auth_tokens (expires_at);
