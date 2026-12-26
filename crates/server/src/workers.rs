//! Background jobs: retention cleanup and push delivery.
//!
//! Both are plain functions over the pool so tests can run them directly; `main`
//! runs them on timers. Each is safe to run on several server instances at once.

use sqlx::{PgPool, Row};
use std::time::Duration;

/// Rows deleted by one retention pass.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct RetentionReport {
    pub relay_presence: u64,
    pub relay_signals: u64,
    pub mailbox_shares: u64,
    pub link_shares: u64,
    pub clipboard_items: u64,
    pub auth_challenges: u64,
    pub auth_tokens: u64,
    pub login_codes: u64,
    pub push_notifications: u64,
    pub crash_reports: u64,
    pub rate_limit_buckets: u64,
    pub deletion_requests: u64,
    pub nearby_peers: u64,
    pub chat_messages: u64,
    pub chat_signals: u64,
}

/// Delete everything past its lifetime. Expired mailbox shares take their chunks
/// and recipient rows with them (foreign keys cascade), which releases quota. A guest
/// link that was never finished goes early, as it takes up the space all guests share.
pub async fn run_retention(pool: &PgPool) -> Result<RetentionReport, sqlx::Error> {
    let run = |sql: &'static str| async move {
        sqlx::query(sql)
            .execute(pool)
            .await
            .map(|result| result.rows_affected())
    };
    Ok(RetentionReport {
        relay_presence: run("DELETE FROM relay_presence WHERE expires_at <= now()").await?,
        relay_signals: run("DELETE FROM relay_signals WHERE expires_at <= now()").await?,
        mailbox_shares: run("DELETE FROM mailbox_shares WHERE expires_at <= now()").await?,
        link_shares: run("DELETE FROM link_shares
             WHERE expires_at <= now()
                OR (owner_id LIKE 'guest:%' AND completed_at IS NULL
                    AND created_at < now() - interval '6 hours')")
        .await?,
        clipboard_items: run("DELETE FROM clipboard_items WHERE expires_at <= now()").await?,
        auth_challenges: run("DELETE FROM auth_challenges WHERE expires_at <= now()").await?,
        auth_tokens: run("DELETE FROM auth_tokens WHERE expires_at <= now()").await?,
        login_codes: run("DELETE FROM login_codes WHERE expires_at <= now()").await?,
        push_notifications: run("DELETE FROM push_notifications
             WHERE (delivered_at IS NOT NULL OR abandoned_at IS NOT NULL
                    OR created_at < now() - interval '7 days')
               AND created_at < now() - interval '1 day'")
        .await?,
        // Crash reports are kept for 30 days from receipt, not from the
        // client-supplied occurrence time.
        crash_reports: run("DELETE FROM crash_reports
             WHERE received_at < now() - interval '30 days'")
        .await?,
        // A bucket past its arrival time is full again; its row holds nothing.
        rate_limit_buckets: run("DELETE FROM rate_limit_buckets
             WHERE tat < extract(epoch FROM now()) - 60")
        .await?,
        // Closed requests are kept a month, for questions about them.
        deletion_requests: run("DELETE FROM deletion_requests
             WHERE closed_at < now() - interval '30 days'")
        .await?,
        nearby_peers: run("DELETE FROM nearby_peers WHERE expires_at <= now()").await?,
        chat_signals: run("DELETE FROM chat_signals WHERE expires_at <= now()").await?,
        chat_messages: run("DELETE FROM chat_messages
             WHERE sent_at < now() - interval '90 days'")
        .await?,
    })
}

/// A push provider (APNs, FCM). The payload is content-free JSON.
pub trait PushSender: Send + Sync {
    fn send(
        &self,
        platform: &str,
        token: &str,
        payload: &serde_json::Value,
    ) -> impl std::future::Future<Output = Result<(), PushError>> + Send;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PushError {
    /// Worth retrying later (network, provider 5xx, throttling).
    Temporary(String),
    /// The token is no longer valid; the registration is removed.
    InvalidToken,
}

/// Results of one push pass.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct PushReport {
    pub delivered: u64,
    pub retrying: u64,
    pub abandoned: u64,
}

pub const MAX_PUSH_ATTEMPTS: i32 = 8;

fn backoff(attempts: i32) -> Duration {
    // 30 s, 1 min, 2 min ... capped at one hour.
    Duration::from_secs((30u64 << attempts.clamp(0, 7) as u64).min(3600))
}

/// Deliver up to `batch` due notifications. Devices with no push registration are
/// skipped (they poll the inbox); failures back off and give up after
/// `MAX_PUSH_ATTEMPTS`.
pub async fn run_push<S: PushSender>(
    pool: &PgPool,
    sender: &S,
    batch: i64,
) -> Result<PushReport, sqlx::Error> {
    let mut report = PushReport::default();
    let mut transaction = pool.begin().await?;
    let due = sqlx::query(
        r#"SELECT n.id, n.kind, n.payload, n.attempts, r.platform, r.token
           FROM push_notifications n
           LEFT JOIN push_registrations r ON r.device_id = n.device_id
           WHERE n.delivered_at IS NULL AND n.abandoned_at IS NULL
             AND n.next_attempt_at <= now()
           ORDER BY n.next_attempt_at
           LIMIT $1
           FOR UPDATE OF n SKIP LOCKED"#,
    )
    .bind(batch)
    .fetch_all(&mut *transaction)
    .await?;

    for row in due {
        let id: i64 = row.get("id");
        let attempts: i32 = row.get::<i32, _>("attempts") + 1;
        let (Some(platform), Some(token)) = (
            row.get::<Option<String>, _>("platform"),
            row.get::<Option<String>, _>("token"),
        ) else {
            sqlx::query(
                "UPDATE push_notifications SET abandoned_at = now(), last_error = 'no push registration'
                 WHERE id = $1",
            )
            .bind(id)
            .execute(&mut *transaction)
            .await?;
            report.abandoned += 1;
            continue;
        };
        // The app decides by `kind` what to fetch.
        let mut payload: serde_json::Value = row.get("payload");
        if let Some(fields) = payload.as_object_mut() {
            fields.insert("kind".into(), row.get::<String, _>("kind").into());
        }
        match sender.send(&platform, &token, &payload).await {
            Ok(()) => {
                sqlx::query(
                    "UPDATE push_notifications SET delivered_at = now(), attempts = $2 WHERE id = $1",
                )
                .bind(id)
                .bind(attempts)
                .execute(&mut *transaction)
                .await?;
                report.delivered += 1;
            }
            Err(PushError::InvalidToken) => {
                sqlx::query("DELETE FROM push_registrations WHERE token = $1 AND platform = $2")
                    .bind(&token)
                    .bind(&platform)
                    .execute(&mut *transaction)
                    .await?;
                sqlx::query(
                    "UPDATE push_notifications
                     SET abandoned_at = now(), attempts = $2, last_error = 'invalid token'
                     WHERE id = $1",
                )
                .bind(id)
                .bind(attempts)
                .execute(&mut *transaction)
                .await?;
                report.abandoned += 1;
            }
            Err(PushError::Temporary(reason)) if attempts >= MAX_PUSH_ATTEMPTS => {
                sqlx::query(
                    "UPDATE push_notifications
                     SET abandoned_at = now(), attempts = $2, last_error = $3 WHERE id = $1",
                )
                .bind(id)
                .bind(attempts)
                .bind(reason)
                .execute(&mut *transaction)
                .await?;
                report.abandoned += 1;
            }
            Err(PushError::Temporary(reason)) => {
                sqlx::query(
                    "UPDATE push_notifications
                     SET attempts = $2, last_error = $3,
                         next_attempt_at = now() + make_interval(secs => $4)
                     WHERE id = $1",
                )
                .bind(id)
                .bind(attempts)
                .bind(reason)
                .bind(backoff(attempts).as_secs_f64())
                .execute(&mut *transaction)
                .await?;
                report.retrying += 1;
            }
        }
    }
    transaction.commit().await?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_grows_and_is_capped() {
        assert_eq!(backoff(0), Duration::from_secs(30));
        assert_eq!(backoff(1), Duration::from_secs(60));
        assert_eq!(backoff(3), Duration::from_secs(240));
        assert_eq!(backoff(7), Duration::from_secs(3600));
        assert_eq!(backoff(40), Duration::from_secs(3600));
    }
}
