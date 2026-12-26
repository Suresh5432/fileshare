-- Signing in with a username and password (ADR 0013). The server checks a proof made
-- from the password and keeps sealed boxes it cannot open.
CREATE TABLE IF NOT EXISTS logins (
    user_id BYTEA PRIMARY KEY REFERENCES accounts(user_id) ON DELETE CASCADE,
    username TEXT NOT NULL UNIQUE CHECK (username ~ '^[a-z0-9][a-z0-9._-]{2,29}$'),
    -- An email address or a phone number with its country code, as the person typed it:
    -- nothing has confirmed that it is theirs. It only stands in for the username.
    contact TEXT NOT NULL UNIQUE CHECK (contact ~ '^(\+[0-9]{8,15}|[^@ ]+@[^@ ]+)$'),
    -- For stretching the password and the recovery code.
    salt BYTEA NOT NULL CHECK (length(salt) = 16),
    -- Names the key the boxes are sealed under, so a browser that holds an older one
    -- cannot replace them.
    vault_id BYTEA NOT NULL CHECK (length(vault_id) = 16),
    -- BLAKE3 hashes of the proofs.
    password_proof BYTEA NOT NULL CHECK (length(password_proof) = 32),
    password_lock BYTEA NOT NULL,
    recovery_proof BYTEA NOT NULL CHECK (length(recovery_proof) = 32),
    recovery_lock BYTEA NOT NULL,
    -- The seed of `key_device`, which lets new devices into the account.
    sealed_key BYTEA NOT NULL,
    key_device BYTEA NOT NULL CHECK (length(key_device) = 16),
    -- Whether that device was signed out, so the next sign-in takes it over.
    parked BOOLEAN NOT NULL DEFAULT FALSE,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
