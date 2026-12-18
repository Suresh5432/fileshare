CREATE SCHEMA IF NOT EXISTS infrastructure;

CREATE TABLE IF NOT EXISTS infrastructure.outbox_events (
    event_id BIGSERIAL PRIMARY KEY,
    topic TEXT NOT NULL,
    aggregate_id BYTEA NOT NULL,
    payload JSONB NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    published_at TIMESTAMPTZ
);

CREATE INDEX IF NOT EXISTS outbox_events_unpublished
    ON infrastructure.outbox_events (event_id)
    WHERE published_at IS NULL;
