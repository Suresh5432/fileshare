-- Rate-limit buckets shared by every server instance (SHARELY_RATE_LIMITS=shared).
-- GCRA: `tat` is the theoretical arrival time, in Unix seconds, after which the
-- bucket is full again. Rows past it carry no state and are deleted by retention.
CREATE TABLE IF NOT EXISTS rate_limit_buckets (
    bucket TEXT PRIMARY KEY,
    tat DOUBLE PRECISION NOT NULL
);

-- Take up to `want` tokens from a bucket of `burst` tokens that regains one every
-- `step` seconds. Returns how many were granted (0 when empty) and, if none, how
-- many seconds until one is. The row lock makes concurrent takes serialize.
CREATE OR REPLACE FUNCTION rate_limit_take(
    key TEXT, want DOUBLE PRECISION, burst DOUBLE PRECISION, step DOUBLE PRECISION,
    OUT granted DOUBLE PRECISION, OUT wait DOUBLE PRECISION
) LANGUAGE plpgsql AS $$
DECLARE
    now_s DOUBLE PRECISION := extract(epoch FROM clock_timestamp());
    base DOUBLE PRECISION;
BEGIN
    INSERT INTO rate_limit_buckets (bucket, tat) VALUES (key, now_s)
        ON CONFLICT (bucket) DO NOTHING;
    SELECT greatest(tat, now_s) INTO base
        FROM rate_limit_buckets WHERE bucket = key FOR UPDATE;
    granted := greatest(0, least(want, floor((now_s + burst * step - base) / step)));
    IF granted > 0 THEN
        UPDATE rate_limit_buckets SET tat = base + granted * step WHERE bucket = key;
        wait := 0;
    ELSE
        wait := base + step - burst * step - now_s;
    END IF;
END
$$;
