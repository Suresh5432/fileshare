CREATE TABLE IF NOT EXISTS billing_plans (
    id TEXT PRIMARY KEY,
    limits_json JSONB NOT NULL,
    active BOOLEAN NOT NULL DEFAULT TRUE
);

CREATE TABLE IF NOT EXISTS billing_entitlements (
    user_id TEXT PRIMARY KEY,
    plan_id TEXT NOT NULL REFERENCES billing_plans(id),
    valid_until TIMESTAMPTZ,
    source_subscription TEXT,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

INSERT INTO billing_plans (id, limits_json, active) VALUES
    ('free', '{"mailbox_share_bytes":2147483648,"mailbox_quota_bytes":5368709120,"share_expiry_days":7,"recipients_per_share":10,"active_share_links":3,"relay_forwarding":"rate-limited","link_share_bytes":2147483648}'::jsonb, TRUE),
    ('paid', '{"mailbox_share_bytes":10737418240,"mailbox_quota_bytes":53687091200,"share_expiry_days":30,"recipients_per_share":50,"active_share_links":null,"relay_forwarding":"full","link_share_bytes":10737418240}'::jsonb, TRUE)
ON CONFLICT (id) DO NOTHING;
