-- Until when an account counts as online (ADR 0017): a little ahead while its page is on a
-- screen, and afterwards when it was last online. Friends see it, unless it is switched
-- off, and who does so sees nobody else's.
ALTER TABLE accounts ADD COLUMN IF NOT EXISTS online_until TIMESTAMPTZ;
ALTER TABLE accounts ADD COLUMN IF NOT EXISTS shows_online BOOLEAN NOT NULL DEFAULT TRUE;
