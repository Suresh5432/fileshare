-- Chunk ciphertext may live in an S3-compatible bucket instead of Postgres. A
-- chunk row holds exactly one of `ciphertext` or `object_key`; `ciphertext_bytes`
-- records the size either way. Rows written before this migration stay inline.
ALTER TABLE mailbox_chunks
    ALTER COLUMN ciphertext DROP NOT NULL,
    ADD COLUMN IF NOT EXISTS object_key TEXT,
    ADD COLUMN IF NOT EXISTS ciphertext_bytes INTEGER;
UPDATE mailbox_chunks SET ciphertext_bytes = length(ciphertext) WHERE ciphertext_bytes IS NULL;
ALTER TABLE mailbox_chunks
    ALTER COLUMN ciphertext_bytes SET NOT NULL,
    ADD CONSTRAINT mailbox_chunks_one_store CHECK ((ciphertext IS NULL) <> (object_key IS NULL));

ALTER TABLE link_chunks
    ALTER COLUMN ciphertext DROP NOT NULL,
    ADD COLUMN IF NOT EXISTS object_key TEXT,
    ADD COLUMN IF NOT EXISTS ciphertext_bytes INTEGER;
UPDATE link_chunks SET ciphertext_bytes = length(ciphertext) WHERE ciphertext_bytes IS NULL;
ALTER TABLE link_chunks
    ALTER COLUMN ciphertext_bytes SET NOT NULL,
    ADD CONSTRAINT link_chunks_one_store CHECK ((ciphertext IS NULL) <> (object_key IS NULL));

ALTER TABLE kept_file_chunks
    ALTER COLUMN ciphertext DROP NOT NULL,
    ADD COLUMN IF NOT EXISTS object_key TEXT,
    ADD COLUMN IF NOT EXISTS ciphertext_bytes INTEGER;
UPDATE kept_file_chunks SET ciphertext_bytes = length(ciphertext) WHERE ciphertext_bytes IS NULL;
ALTER TABLE kept_file_chunks
    ALTER COLUMN ciphertext_bytes SET NOT NULL,
    ADD CONSTRAINT kept_file_chunks_one_store CHECK ((ciphertext IS NULL) <> (object_key IS NULL));

-- Objects whose rows are gone, or were rewritten, waiting to be deleted from the
-- bucket. Filled by the trigger below, so expiry, revocation and account deletion
-- (which cascade through foreign keys) need no changes of their own.
CREATE TABLE IF NOT EXISTS blob_deletions (
    object_key TEXT PRIMARY KEY,
    queued_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    next_attempt_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    attempts INTEGER NOT NULL DEFAULT 0,
    last_error TEXT
);
CREATE INDEX IF NOT EXISTS blob_deletions_due ON blob_deletions (next_attempt_at);

CREATE OR REPLACE FUNCTION queue_chunk_object_deletion() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF OLD.object_key IS NOT NULL
       AND (TG_OP = 'DELETE' OR NEW.object_key IS DISTINCT FROM OLD.object_key) THEN
        INSERT INTO blob_deletions (object_key) VALUES (OLD.object_key)
            ON CONFLICT DO NOTHING;
    END IF;
    RETURN NULL;
END
$$;

CREATE TRIGGER mailbox_chunks_object_deletion
    AFTER DELETE OR UPDATE OF object_key ON mailbox_chunks
    FOR EACH ROW EXECUTE FUNCTION queue_chunk_object_deletion();
CREATE TRIGGER link_chunks_object_deletion
    AFTER DELETE OR UPDATE OF object_key ON link_chunks
    FOR EACH ROW EXECUTE FUNCTION queue_chunk_object_deletion();
CREATE TRIGGER kept_file_chunks_object_deletion
    AFTER DELETE OR UPDATE OF object_key ON kept_file_chunks
    FOR EACH ROW EXECUTE FUNCTION queue_chunk_object_deletion();
