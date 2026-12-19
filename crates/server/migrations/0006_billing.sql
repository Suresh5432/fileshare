CREATE TABLE IF NOT EXISTS billing_products (
    provider TEXT NOT NULL,
    product_id TEXT NOT NULL,
    plan_id TEXT NOT NULL REFERENCES billing_plans(id),
    PRIMARY KEY (provider, product_id)
);

CREATE TABLE IF NOT EXISTS billing_subscriptions (
    id BIGSERIAL PRIMARY KEY,
    user_id TEXT NOT NULL,
    provider TEXT NOT NULL,
    provider_ref TEXT NOT NULL,
    plan_id TEXT NOT NULL REFERENCES billing_plans(id),
    state TEXT NOT NULL,
    period_end TIMESTAMPTZ,
    UNIQUE (provider, provider_ref)
);

CREATE TABLE IF NOT EXISTS billing_provider_events (
    provider TEXT NOT NULL,
    event_id TEXT NOT NULL,
    payload JSONB NOT NULL,
    processed_at TIMESTAMPTZ,
    received_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (provider, event_id)
);

INSERT INTO billing_products (provider, product_id, plan_id) VALUES
    ('storekit', 'paid.monthly', 'paid'),
    ('play', 'paid.monthly', 'paid'),
    ('checkout', 'paid.monthly', 'paid')
ON CONFLICT (provider, product_id) DO NOTHING;
