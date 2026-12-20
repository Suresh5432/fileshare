-- Real payment providers: Stripe for web and desktop, Google Play and the App Store
-- for the mobile apps. See `crates/server/src/payments/`.

-- What the provider last told us about a subscription, and when we last asked.
ALTER TABLE billing_subscriptions
    ADD COLUMN IF NOT EXISTS product_id TEXT,
    ADD COLUMN IF NOT EXISTS auto_renew BOOLEAN,
    ADD COLUMN IF NOT EXISTS observed_at TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS last_checked_at TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    ADD COLUMN IF NOT EXISTS updated_at TIMESTAMPTZ NOT NULL DEFAULT now();

CREATE INDEX IF NOT EXISTS billing_subscriptions_user ON billing_subscriptions (user_id);
CREATE INDEX IF NOT EXISTS billing_subscriptions_check
    ON billing_subscriptions (last_checked_at NULLS FIRST)
    WHERE state IN ('active', 'grace', 'canceled', 'on_hold', 'paused', 'pending');

-- An account's identity at each provider: the Stripe customer, the obfuscated
-- account id the app gives Google Play, and the appAccountToken it gives StoreKit.
-- Notifications name these, not our user id.
CREATE TABLE IF NOT EXISTS billing_customers (
    provider TEXT NOT NULL,
    customer_id TEXT NOT NULL,
    user_id TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (provider, customer_id),
    UNIQUE (provider, user_id)
);

-- Events are stored before they are processed; failed ones are retried.
ALTER TABLE billing_provider_events
    ADD COLUMN IF NOT EXISTS attempts INTEGER NOT NULL DEFAULT 0,
    ADD COLUMN IF NOT EXISTS last_error TEXT;

CREATE INDEX IF NOT EXISTS billing_provider_events_pending
    ON billing_provider_events (received_at)
    WHERE processed_at IS NULL;

-- The hosted card checkout is Stripe. Its price ids come from the server's
-- configuration and are added to billing_products at start-up.
DELETE FROM billing_products WHERE provider = 'checkout';
