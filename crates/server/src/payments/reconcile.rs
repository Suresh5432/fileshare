//! The background pass that keeps subscriptions honest when a webhook is lost
//! or its processing failed: retry stored events, and ask each provider again
//! about live subscriptions.

use sqlx::{PgPool, Row};

use super::{PaymentError, Payments, appstore, play, stripe};

/// An event is retried this many times before it is left for an operator.
pub const MAX_EVENT_ATTEMPTS: i32 = 10;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct ReconcileReport {
    pub events_retried: u32,
    pub events_failed: u32,
    pub subscriptions_checked: u32,
    pub subscriptions_failed: u32,
}

/// One pass over at most `batch` events and `batch` subscriptions.
pub async fn run(
    pool: &PgPool,
    payments: &Payments,
    batch: i64,
) -> Result<ReconcileReport, sqlx::Error> {
    let mut report = ReconcileReport::default();

    let events = sqlx::query(
        r#"SELECT provider, event_id, payload FROM billing_provider_events
           WHERE processed_at IS NULL
             AND attempts < $1
             AND received_at < now() - interval '1 minute'
           ORDER BY received_at
           LIMIT $2"#,
    )
    .bind(MAX_EVENT_ATTEMPTS)
    .bind(batch)
    .fetch_all(pool)
    .await?;
    for row in events {
        let provider: String = row.try_get("provider")?;
        let event_id: String = row.try_get("event_id")?;
        let payload: serde_json::Value = row.try_get("payload")?;
        let outcome = match provider.as_str() {
            stripe::PROVIDER => match &payments.stripe {
                Some(stripe) => stripe.process(pool, &payload).await,
                None => Err(PaymentError::NotConfigured),
            },
            play::PROVIDER => match &payments.play {
                Some(play) => play.process(pool, &payload).await,
                None => Err(PaymentError::NotConfigured),
            },
            appstore::PROVIDER => match &payments.appstore {
                Some(appstore) => appstore.process(pool, &payload).await,
                None => Err(PaymentError::NotConfigured),
            },
            _ => Err(PaymentError::NotConfigured),
        };
        report.events_retried += 1;
        if let Err(error) = &outcome {
            report.events_failed += 1;
            tracing::warn!(provider, event_id, %error, "payment event retry failed");
        }
        super::lifecycle::finish_event(pool, &provider, &event_id, outcome.as_ref().map(|_| ()))
            .await?;
    }

    // Live subscriptions twice a day, and more often near the end of a period,
    // when renewals and lapses happen. Long-dead ones are left alone.
    let due = sqlx::query(
        r#"SELECT provider, provider_ref FROM billing_subscriptions
           WHERE state IN ('active', 'grace', 'canceled', 'on_hold', 'paused', 'pending')
             AND (period_end IS NULL OR period_end > now() - interval '30 days')
             AND (last_checked_at IS NULL
                  OR last_checked_at < now() - interval '12 hours'
                  OR (period_end < now() + interval '1 hour'
                      AND last_checked_at < now() - interval '15 minutes'))
           ORDER BY last_checked_at NULLS FIRST
           LIMIT $1"#,
    )
    .bind(batch)
    .fetch_all(pool)
    .await?;
    for row in due {
        let provider: String = row.try_get("provider")?;
        let provider_ref: String = row.try_get("provider_ref")?;
        let outcome = match provider.as_str() {
            stripe::PROVIDER => match &payments.stripe {
                Some(stripe) => stripe.sync(pool, &provider_ref, None).await,
                None => Ok(()),
            },
            play::PROVIDER => match &payments.play {
                Some(play) => play.sync(pool, &provider_ref).await,
                None => Ok(()),
            },
            appstore::PROVIDER => match &payments.appstore {
                Some(appstore) => appstore.sync(pool, &provider_ref).await,
                None => Ok(()),
            },
            _ => Ok(()),
        };
        report.subscriptions_checked += 1;
        if let Err(error) = outcome {
            report.subscriptions_failed += 1;
            tracing::warn!(provider, %error, "subscription check failed");
        }
        // Whatever happened, do not ask again on the next pass.
        sqlx::query(
            "UPDATE billing_subscriptions SET last_checked_at = now()
             WHERE provider = $1 AND provider_ref = $2",
        )
        .bind(&provider)
        .bind(&provider_ref)
        .execute(pool)
        .await?;
    }
    Ok(report)
}
