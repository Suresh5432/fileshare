//! Subscriptions, the entitlement they add up to, and the provider event log.
//!
//! Every provider reports a subscription's state in its own words; each maps it
//! to a [`SubState`] and calls [`apply`]. `apply` stores the subscription and
//! then recomputes the account's entitlement from all of its subscriptions, so
//! the result depends only on the latest known state of each, never on the
//! order or number of events that led there.

use serde_json::Value;
use sqlx::{PgPool, Postgres, Row, Transaction};

use super::PaymentError;
use crate::EntitlementRecord;

/// A subscription's state, in the server's words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubState {
    /// Paid up and renewing.
    Active,
    /// A renewal payment failed; the provider is retrying and access continues.
    Grace,
    /// Will not renew, but paid up until `period_end`.
    Canceled,
    /// A renewal payment failed and access is suspended while the provider retries.
    OnHold,
    Paused,
    /// Bought but not paid yet (a pending Play payment, an incomplete Stripe one).
    Pending,
    Expired,
    /// Refunded, charged back or revoked by the provider. Final.
    Revoked,
    /// Replaced by another purchase (a Play upgrade or resubscription).
    Replaced,
}

/// The states that grant the subscription's plan until `period_end`.
const ENTITLED: [&str; 3] = ["active", "grace", "canceled"];

impl SubState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Grace => "grace",
            Self::Canceled => "canceled",
            Self::OnHold => "on_hold",
            Self::Paused => "paused",
            Self::Pending => "pending",
            Self::Expired => "expired",
            Self::Revoked => "revoked",
            Self::Replaced => "replaced",
        }
    }

    pub fn entitled(self) -> bool {
        ENTITLED.contains(&self.as_str())
    }
}

/// What a provider says about one subscription.
#[derive(Debug, Clone)]
pub struct SubscriptionUpdate {
    pub provider: &'static str,
    /// The provider's id for the subscription: a Stripe subscription id, a Play
    /// purchase token, an App Store original transaction id.
    pub provider_ref: String,
    pub user_id: String,
    pub product_id: String,
    pub state: SubState,
    /// End of the paid (or grace) period, Unix seconds.
    pub period_end: Option<i64>,
    pub auto_renew: Option<bool>,
    /// When the provider produced this state, Unix seconds. An update older
    /// than the one stored is ignored.
    pub observed_at: i64,
}

/// Store `update` and recompute the account's entitlement.
///
/// Refuses a product that maps to no plan, and a subscription already recorded
/// for another account. A revoked subscription stays revoked.
pub async fn apply(pool: &PgPool, update: &SubscriptionUpdate) -> Result<(), PaymentError> {
    if update.provider_ref.is_empty() || update.provider_ref.len() > 4096 {
        return Err(PaymentError::Invalid("subscription id"));
    }
    let mut transaction = pool.begin().await?;
    let plan_id: Option<String> = sqlx::query_scalar(
        "SELECT plan_id FROM billing_products WHERE provider = $1 AND product_id = $2",
    )
    .bind(update.provider)
    .bind(&update.product_id)
    .fetch_optional(&mut *transaction)
    .await?;
    let Some(plan_id) = plan_id else {
        tracing::warn!(
            provider = update.provider,
            product = %update.product_id,
            "purchase of a product that maps to no plan"
        );
        return Err(PaymentError::Invalid("unknown product"));
    };
    let stored = sqlx::query(
        r#"INSERT INTO billing_subscriptions
               (user_id, provider, provider_ref, plan_id, product_id, state, period_end,
                auto_renew, observed_at, last_checked_at, updated_at)
           VALUES ($1, $2, $3, $4, $5, $6, to_timestamp($7::bigint), $8,
                   to_timestamp($9::bigint), now(), now())
           ON CONFLICT (provider, provider_ref) DO UPDATE
           SET plan_id = EXCLUDED.plan_id,
               product_id = EXCLUDED.product_id,
               state = CASE WHEN billing_subscriptions.state = 'revoked' THEN 'revoked'
                            ELSE EXCLUDED.state END,
               period_end = EXCLUDED.period_end,
               auto_renew = EXCLUDED.auto_renew,
               observed_at = EXCLUDED.observed_at,
               last_checked_at = now(),
               updated_at = now()
           WHERE billing_subscriptions.user_id = EXCLUDED.user_id
             AND (billing_subscriptions.observed_at IS NULL
                  OR billing_subscriptions.observed_at <= EXCLUDED.observed_at)
           RETURNING id"#,
    )
    .bind(&update.user_id)
    .bind(update.provider)
    .bind(&update.provider_ref)
    .bind(&plan_id)
    .bind(&update.product_id)
    .bind(update.state.as_str())
    .bind(update.period_end)
    .bind(update.auto_renew)
    .bind(update.observed_at)
    .fetch_optional(&mut *transaction)
    .await?;
    if stored.is_none() {
        let owner: Option<String> = sqlx::query_scalar(
            "SELECT user_id FROM billing_subscriptions WHERE provider = $1 AND provider_ref = $2",
        )
        .bind(update.provider)
        .bind(&update.provider_ref)
        .fetch_optional(&mut *transaction)
        .await?;
        if owner.as_deref() != Some(update.user_id.as_str()) {
            return Err(PaymentError::NotYours);
        }
        // Older than what is stored: nothing changes, but note that we checked.
        sqlx::query(
            "UPDATE billing_subscriptions SET last_checked_at = now()
             WHERE provider = $1 AND provider_ref = $2",
        )
        .bind(update.provider)
        .bind(&update.provider_ref)
        .execute(&mut *transaction)
        .await?;
    }
    recompute(&mut transaction, &update.user_id).await?;
    transaction.commit().await?;
    Ok(())
}

/// Mark a subscription revoked (refund, chargeback, voided purchase) and take
/// its plan away. Returns the account it belonged to, if it is known.
pub async fn revoke(
    pool: &PgPool,
    provider: &str,
    provider_ref: &str,
) -> Result<Option<String>, PaymentError> {
    let mut transaction = pool.begin().await?;
    let user_id: Option<String> = sqlx::query_scalar(
        "UPDATE billing_subscriptions SET state = 'revoked', updated_at = now()
         WHERE provider = $1 AND provider_ref = $2
         RETURNING user_id",
    )
    .bind(provider)
    .bind(provider_ref)
    .fetch_optional(&mut *transaction)
    .await?;
    if let Some(user_id) = &user_id {
        recompute(&mut transaction, user_id).await?;
    }
    transaction.commit().await?;
    Ok(user_id)
}

/// Mark `provider_ref` replaced by a newer purchase of the same account.
pub async fn replace(
    pool: &PgPool,
    provider: &str,
    provider_ref: &str,
    user_id: &str,
) -> Result<(), PaymentError> {
    let mut transaction = pool.begin().await?;
    sqlx::query(
        "UPDATE billing_subscriptions SET state = 'replaced', updated_at = now()
         WHERE provider = $1 AND provider_ref = $2 AND user_id = $3 AND state <> 'revoked'",
    )
    .bind(provider)
    .bind(provider_ref)
    .bind(user_id)
    .execute(&mut *transaction)
    .await?;
    recompute(&mut transaction, user_id).await?;
    transaction.commit().await?;
    Ok(())
}

/// The account's entitlement follows its best current subscription: the one in
/// an entitled state that runs longest. Without one, the subscription-sourced
/// entitlement goes and the account is on the free plan. A grant an operator
/// made by hand (no source subscription) is left alone while it lasts.
async fn recompute(
    transaction: &mut Transaction<'_, Postgres>,
    user_id: &str,
) -> Result<(), sqlx::Error> {
    let granted = sqlx::query(
        r#"INSERT INTO billing_entitlements
               (user_id, plan_id, valid_until, source_subscription, updated_at)
           SELECT s.user_id, s.plan_id, s.period_end, s.provider || ':' || s.provider_ref, now()
           FROM billing_subscriptions s
           JOIN billing_plans p ON p.id = s.plan_id AND p.active
           WHERE s.user_id = $1
             AND s.state = ANY($2)
             AND s.period_end > now()
           ORDER BY s.period_end DESC
           LIMIT 1
           ON CONFLICT (user_id) DO UPDATE
           SET plan_id = EXCLUDED.plan_id,
               valid_until = EXCLUDED.valid_until,
               source_subscription = EXCLUDED.source_subscription,
               updated_at = now()
           WHERE billing_entitlements.source_subscription IS NOT NULL
              OR billing_entitlements.valid_until <= now()
           RETURNING 1"#,
    )
    .bind(user_id)
    .bind(&ENTITLED[..])
    .fetch_optional(&mut **transaction)
    .await?;
    if granted.is_none() {
        sqlx::query(
            r#"DELETE FROM billing_entitlements
               WHERE user_id = $1
                 AND source_subscription IS NOT NULL
                 AND NOT EXISTS (SELECT 1 FROM billing_subscriptions s
                                 JOIN billing_plans p ON p.id = s.plan_id AND p.active
                                 WHERE s.user_id = $1 AND s.state = ANY($2)
                                   AND s.period_end > now())"#,
        )
        .bind(user_id)
        .bind(&ENTITLED[..])
        .execute(&mut **transaction)
        .await?;
    }
    Ok(())
}

/// Whether the account has a subscription that grants a plan right now.
pub async fn has_live_subscription(pool: &PgPool, user_id: &str) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM billing_subscriptions
                        WHERE user_id = $1 AND state = ANY($2) AND period_end > now())",
    )
    .bind(user_id)
    .bind(&ENTITLED[..])
    .fetch_one(pool)
    .await
}

/// The account's current plan and limits: a current entitlement, or the free plan.
pub async fn entitlement(pool: &PgPool, user_id: &str) -> Result<EntitlementRecord, sqlx::Error> {
    let row = sqlx::query(
        r#"SELECT e.plan_id, p.limits_json, e.valid_until::text AS valid_until,
                  EXTRACT(EPOCH FROM e.valid_until)::bigint AS valid_until_unix
           FROM billing_entitlements e
           JOIN billing_plans p ON p.id = e.plan_id
           WHERE e.user_id = $1
             AND p.active = TRUE
             AND (e.valid_until IS NULL OR e.valid_until > now())"#,
    )
    .bind(user_id)
    .fetch_optional(pool)
    .await?;
    if let Some(row) = row {
        return Ok(EntitlementRecord {
            plan_id: row.try_get("plan_id")?,
            limits: row.try_get("limits_json")?,
            valid_until: row.try_get("valid_until")?,
            valid_until_unix: row.try_get("valid_until_unix")?,
        });
    }
    let limits = sqlx::query_scalar::<_, Value>(
        "SELECT limits_json FROM billing_plans WHERE id = 'free' AND active = TRUE",
    )
    .fetch_optional(pool)
    .await?
    .unwrap_or_else(|| serde_json::json!({}));
    Ok(EntitlementRecord {
        plan_id: "free".into(),
        limits,
        valid_until: None,
        valid_until_unix: None,
    })
}

/// Bind the account to its identity at a provider. Refuses an identity already
/// bound to another account; an account keeps the first identity it was given.
pub async fn link_customer(
    pool: &PgPool,
    provider: &str,
    customer_id: &str,
    user_id: &str,
) -> Result<(), PaymentError> {
    if customer_id.is_empty() || customer_id.len() > 255 {
        return Err(PaymentError::Invalid("customer id"));
    }
    sqlx::query(
        "INSERT INTO billing_customers (provider, customer_id, user_id) VALUES ($1, $2, $3)
         ON CONFLICT DO NOTHING",
    )
    .bind(provider)
    .bind(customer_id)
    .bind(user_id)
    .execute(pool)
    .await?;
    match customer_user(pool, provider, customer_id).await? {
        Some(owner) if owner != user_id => Err(PaymentError::NotYours),
        _ => Ok(()),
    }
}

/// The account a provider identity belongs to.
pub async fn customer_user(
    pool: &PgPool,
    provider: &str,
    customer_id: &str,
) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT user_id FROM billing_customers WHERE provider = $1 AND customer_id = $2",
    )
    .bind(provider)
    .bind(customer_id)
    .fetch_optional(pool)
    .await
}

/// The account's identity at a provider.
pub async fn user_customer(
    pool: &PgPool,
    provider: &str,
    user_id: &str,
) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT customer_id FROM billing_customers WHERE provider = $1 AND user_id = $2",
    )
    .bind(provider)
    .bind(user_id)
    .fetch_optional(pool)
    .await
}

/// The account's subscriptions at one provider, newest first.
pub async fn user_subscriptions(
    pool: &PgPool,
    provider: &str,
    user_id: &str,
) -> Result<Vec<(String, String)>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT provider_ref, state FROM billing_subscriptions
         WHERE provider = $1 AND user_id = $2 ORDER BY id DESC",
    )
    .bind(provider)
    .bind(user_id)
    .fetch_all(pool)
    .await?;
    rows.into_iter()
        .map(|row| Ok((row.try_get("provider_ref")?, row.try_get("state")?)))
        .collect()
}

/// Store a provider event. Returns whether it still needs processing: false for
/// a replay of an event already processed.
pub async fn record_event(
    pool: &PgPool,
    provider: &str,
    event_id: &str,
    payload: &Value,
) -> Result<bool, PaymentError> {
    if event_id.is_empty() || event_id.len() > 256 {
        return Err(PaymentError::Invalid("event id"));
    }
    let pending: bool = sqlx::query_scalar(
        r#"INSERT INTO billing_provider_events (provider, event_id, payload)
           VALUES ($1, $2, $3)
           ON CONFLICT (provider, event_id) DO UPDATE SET provider = EXCLUDED.provider
           RETURNING processed_at IS NULL"#,
    )
    .bind(provider)
    .bind(event_id)
    .bind(payload)
    .fetch_one(pool)
    .await?;
    Ok(pending)
}

/// Record how processing an event went. A failed event is retried by
/// [`super::reconcile`] until it succeeds or runs out of attempts.
pub async fn finish_event(
    pool: &PgPool,
    provider: &str,
    event_id: &str,
    outcome: Result<(), &PaymentError>,
) -> Result<(), sqlx::Error> {
    let error = outcome.err().map(ToString::to_string);
    sqlx::query(
        r#"UPDATE billing_provider_events
           SET attempts = attempts + 1,
               processed_at = CASE WHEN $3::text IS NULL THEN now() ELSE NULL END,
               last_error = $3
           WHERE provider = $1 AND event_id = $2"#,
    )
    .bind(provider)
    .bind(event_id)
    .bind(error)
    .execute(pool)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_paid_up_states_grant_a_plan() {
        for state in [SubState::Active, SubState::Grace, SubState::Canceled] {
            assert!(state.entitled(), "{state:?}");
        }
        for state in [
            SubState::OnHold,
            SubState::Paused,
            SubState::Pending,
            SubState::Expired,
            SubState::Revoked,
            SubState::Replaced,
        ] {
            assert!(!state.entitled(), "{state:?}");
        }
    }
}
