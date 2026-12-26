-- Whether people who know an account's email address (or phone number) can find it by that
-- (ADR 0015). Its username always works.
ALTER TABLE logins ADD COLUMN IF NOT EXISTS findable BOOLEAN NOT NULL DEFAULT TRUE;
