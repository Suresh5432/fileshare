-- Signing in with a username and password (ADR 0013). The server checks a proof made
-- from the password and keeps the boxes the password opens.
CREATE TABLE IF NOT EXISTS logins (
    user_id BYTEA PRIMARY KEY REFERENCES accounts(user_id) ON DELETE CASCADE,
    username TEXT NOT NULL UNIQUE CHECK (username ~ '^[a-z0-9][a-z0-9._-]{2,29}$'),
    -- An email address or a phone number with its country code. Confirmed as the person's
    -- own when `recovery_key` is set.
    contact TEXT NOT NULL UNIQUE CHECK (contact ~ '^(\+[0-9]{8,15}|[^@ ]+@[^@ ]+)$'),
    -- For stretching the password.
    salt BYTEA NOT NULL CHECK (length(salt) = 16),
    -- Names the key the boxes are sealed under, so a browser that holds an older one
    -- cannot replace them.
    vault_id BYTEA NOT NULL CHECK (length(vault_id) = 16),
    -- BLAKE3 hash of the proof.
    password_proof BYTEA NOT NULL CHECK (length(password_proof) = 32),
    password_lock BYTEA NOT NULL,
    -- What the password opens, sealed under SHARELY_RECOVERY_KEY, for whoever types a
    -- code sent to `contact`. NULL when no code can be sent there.
    recovery_key BYTEA,
    -- The seed of `key_device`, which lets new devices into the account.
    sealed_key BYTEA NOT NULL,
    key_device BYTEA NOT NULL CHECK (length(key_device) = 16),
    -- Whether that device was signed out, so the next sign-in takes it over.
    parked BOOLEAN NOT NULL DEFAULT FALSE,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- Codes sent to an address and not yet used, one of each kind.
CREATE TABLE IF NOT EXISTS login_codes (
    contact TEXT NOT NULL,
    purpose TEXT NOT NULL CHECK (purpose IN ('confirm', 'reset')),
    code_hash BYTEA NOT NULL CHECK (length(code_hash) = 32),
    attempts INTEGER NOT NULL DEFAULT 0,
    expires_at TIMESTAMPTZ NOT NULL,
    PRIMARY KEY (contact, purpose)
);
