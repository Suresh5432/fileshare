-- The profile page (ADR 0016): the picture an account chose, by its number in the web
-- pages, and what it sent and received. No file names and nobody else involved.
ALTER TABLE accounts ADD COLUMN IF NOT EXISTS avatar SMALLINT;

CREATE TABLE IF NOT EXISTS transfer_history (
    id BIGSERIAL PRIMARY KEY,
    user_id BYTEA NOT NULL REFERENCES accounts(user_id) ON DELETE CASCADE,
    -- Chosen by the browser, so that a report sent twice counts once.
    transfer_id BYTEA NOT NULL CHECK (length(transfer_id) = 16),
    direction TEXT NOT NULL CHECK (direction IN ('sent', 'received')),
    size_bytes BIGINT NOT NULL CHECK (size_bytes > 0),
    duration_ms BIGINT NOT NULL CHECK (duration_ms >= 0),
    finished_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (user_id, transfer_id)
);
CREATE INDEX IF NOT EXISTS transfer_history_user ON transfer_history (user_id, id DESC);

-- Kept apart, as only the newest rows of the history stay.
CREATE TABLE IF NOT EXISTS transfer_totals (
    user_id BYTEA NOT NULL REFERENCES accounts(user_id) ON DELETE CASCADE,
    direction TEXT NOT NULL CHECK (direction IN ('sent', 'received')),
    files BIGINT NOT NULL,
    size_bytes BIGINT NOT NULL,
    duration_ms BIGINT NOT NULL,
    PRIMARY KEY (user_id, direction)
);
