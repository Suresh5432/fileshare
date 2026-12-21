-- Optional crash reports from Android. Opt-in is only in the app; a report must
-- arrive with a device bearer token. Report contents are never logged. Account
-- deletion cascades from accounts and devices; retention purges old rows.
CREATE TABLE IF NOT EXISTS crash_reports (
    id BIGSERIAL PRIMARY KEY,
    user_id BYTEA NOT NULL REFERENCES accounts(user_id) ON DELETE CASCADE,
    device_id BYTEA NOT NULL REFERENCES devices(device_id) ON DELETE CASCADE,
    app TEXT NOT NULL,
    version TEXT NOT NULL,
    message TEXT NOT NULL,
    stack TEXT NOT NULL,
    received_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    occurred_at TIMESTAMPTZ NOT NULL
);

CREATE INDEX IF NOT EXISTS crash_reports_received ON crash_reports (received_at);
CREATE INDEX IF NOT EXISTS crash_reports_account ON crash_reports (user_id, received_at);
