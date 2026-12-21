-- Concurrent-device and live-session caps belong to the plan. Seeded from the
-- plans already present: free gets 5 devices and 5 sessions per device, paid gets
-- 20 devices and 10 sessions. An operator can change a plan's caps here.
CREATE TABLE IF NOT EXISTS account_limits (
    plan_id TEXT PRIMARY KEY REFERENCES billing_plans(id) ON DELETE CASCADE,
    max_active_devices INTEGER NOT NULL CHECK (max_active_devices > 0),
    max_sessions_per_device INTEGER NOT NULL CHECK (max_sessions_per_device > 0)
);

INSERT INTO account_limits (plan_id, max_active_devices, max_sessions_per_device)
SELECT id,
       CASE id WHEN 'paid' THEN 20 ELSE 5 END,
       CASE id WHEN 'paid' THEN 10 ELSE 5 END
FROM billing_plans
WHERE id IN ('free', 'paid')
ON CONFLICT (plan_id) DO NOTHING;
