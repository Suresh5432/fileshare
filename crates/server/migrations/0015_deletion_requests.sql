-- Account deletion requests from the web page at /account/delete, for people who
-- no longer have the app. A request deletes nothing by itself: support verifies
-- it and runs `sharely-server delete-account`. `contact` is where to answer;
-- `account_hint` and `details` are whatever the person could tell us.
CREATE TABLE IF NOT EXISTS deletion_requests (
    id BIGSERIAL PRIMARY KEY,
    reference TEXT NOT NULL UNIQUE,
    contact TEXT NOT NULL,
    account_hint TEXT,
    details TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    closed_at TIMESTAMPTZ,
    outcome TEXT
);
CREATE INDEX IF NOT EXISTS deletion_requests_open
    ON deletion_requests (created_at) WHERE closed_at IS NULL;
