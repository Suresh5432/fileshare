-- Whether friends and groups are told how far someone has read (ADR 0017). Who switches it
-- off is not told of others either.
ALTER TABLE accounts ADD COLUMN IF NOT EXISTS shows_seen BOOLEAN NOT NULL DEFAULT TRUE;
