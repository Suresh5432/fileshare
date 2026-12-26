-- People who agreed to exchange files, and groups of them (ADR 0015).
CREATE TABLE IF NOT EXISTS connections (
    asker BYTEA NOT NULL REFERENCES accounts(user_id) ON DELETE CASCADE,
    asked BYTEA NOT NULL REFERENCES accounts(user_id) ON DELETE CASCADE,
    -- Someone who was declined is not told, and still sees `asked`.
    state TEXT NOT NULL DEFAULT 'asked' CHECK (state IN ('asked', 'accepted', 'declined')),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (asker, asked),
    CHECK (asker <> asked)
);
-- One row for two people, whoever asked.
CREATE UNIQUE INDEX IF NOT EXISTS connections_pair
    ON connections (LEAST(asker, asked), GREATEST(asker, asked));
CREATE INDEX IF NOT EXISTS connections_asked ON connections (asked);

CREATE TABLE IF NOT EXISTS share_groups (
    group_id BYTEA PRIMARY KEY CHECK (length(group_id) = 16),
    owner BYTEA NOT NULL REFERENCES accounts(user_id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS share_groups_owner ON share_groups (owner);
CREATE TABLE IF NOT EXISTS share_group_members (
    group_id BYTEA NOT NULL REFERENCES share_groups(group_id) ON DELETE CASCADE,
    user_id BYTEA NOT NULL REFERENCES accounts(user_id) ON DELETE CASCADE,
    accepted BOOLEAN NOT NULL DEFAULT FALSE,
    PRIMARY KEY (group_id, user_id)
);
CREATE INDEX IF NOT EXISTS share_group_members_user ON share_group_members (user_id);
