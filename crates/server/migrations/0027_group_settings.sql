-- What a group's admin, its owner, decides (ADR 0015): whether anyone can find and join
-- it, and whether only the admin writes in it.
ALTER TABLE share_groups ADD COLUMN IF NOT EXISTS is_public BOOLEAN NOT NULL DEFAULT FALSE;
ALTER TABLE share_groups ADD COLUMN IF NOT EXISTS admin_only BOOLEAN NOT NULL DEFAULT FALSE;

-- Whom the admin took out, so that they do not come back to a public group by themselves.
CREATE TABLE IF NOT EXISTS share_group_removed (
    group_id BYTEA NOT NULL REFERENCES share_groups(group_id) ON DELETE CASCADE,
    user_id BYTEA NOT NULL REFERENCES accounts(user_id) ON DELETE CASCADE,
    PRIMARY KEY (group_id, user_id)
);
