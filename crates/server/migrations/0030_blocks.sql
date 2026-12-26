-- Whom an account blocked (ADR 0015). Neither of the two reaches the other then.
CREATE TABLE IF NOT EXISTS blocks (
    user_id BYTEA NOT NULL REFERENCES accounts(user_id) ON DELETE CASCADE,
    blocked BYTEA NOT NULL REFERENCES accounts(user_id) ON DELETE CASCADE,
    PRIMARY KEY (user_id, blocked),
    CHECK (user_id <> blocked)
);
CREATE INDEX IF NOT EXISTS blocks_blocked ON blocks (blocked);

-- Whether one of the two blocked the other.
CREATE OR REPLACE FUNCTION is_blocked(a BYTEA, b BYTEA) RETURNS BOOLEAN LANGUAGE sql STABLE AS $$
    SELECT EXISTS (SELECT 1 FROM blocks
        WHERE (user_id = a AND blocked = b) OR (user_id = b AND blocked = a))
$$;
