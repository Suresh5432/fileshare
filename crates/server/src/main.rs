use anyhow::{Context, Result, bail};
use sharely_server::{AppState, migrate, payments::PaymentConfig, router};
use sqlx::postgres::PgPoolOptions;
use std::{env, net::SocketAddr, time::Duration};
use tokio::net::TcpListener;
use tracing_subscriber::EnvFilter;

struct Config {
    listen: SocketAddr,
    database_url: String,
}

impl Config {
    fn from_env() -> Result<Self> {
        let database_url = env::var("DATABASE_URL").context("DATABASE_URL must be configured")?;
        let listen = env::var("LISTEN_ADDR")
            .unwrap_or_else(|_| "127.0.0.1:8080".into())
            .parse()
            .context("LISTEN_ADDR must be a socket address")?;
        if database_url.is_empty() {
            bail!("DATABASE_URL must not be empty");
        }
        Ok(Self {
            listen,
            database_url,
        })
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let config = Config::from_env()?;
    let pool = PgPoolOptions::new()
        .max_connections(10)
        .acquire_timeout(Duration::from_secs(5))
        .connect(&config.database_url)
        .await
        .context("connect to PostgreSQL")?;
    migrate(&pool).await.context("run database migrations")?;

    let retention_pool = pool.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(300));
        interval.tick().await;
        loop {
            interval.tick().await;
            let relay_presence =
                sqlx::query("DELETE FROM relay_presence WHERE expires_at <= now()")
                    .execute(&retention_pool)
                    .await;
            let relay_signals = sqlx::query("DELETE FROM relay_signals WHERE expires_at <= now()")
                .execute(&retention_pool)
                .await;
            let mailbox = sqlx::query("DELETE FROM mailbox_shares WHERE expires_at <= now()")
                .execute(&retention_pool)
                .await;

            match (relay_presence, relay_signals, mailbox) {
                (Ok(p), Ok(s), Ok(m)) => tracing::info!(
                    relay_presence_deleted = p.rows_affected(),
                    relay_signals_deleted = s.rows_affected(),
                    mailbox_shares_deleted = m.rows_affected(),
                    "retention cleanup completed"
                ),
                (p, s, m) => tracing::warn!(
                    relay_presence_error = p.err().map(|error| error.to_string()).as_deref(),
                    relay_signals_error = s.err().map(|error| error.to_string()).as_deref(),
                    mailbox_error = m.err().map(|error| error.to_string()).as_deref(),
                    "retention cleanup encountered errors"
                ),
            }
        }
    });

    let listener = TcpListener::bind(config.listen)
        .await
        .with_context(|| format!("bind to {}", config.listen))?;
    tracing::info!(address = %config.listen, "Sharely server listening");
    let payments = PaymentConfig::from_env();
    if payments.sandbox {
        tracing::warn!(
            "SHARELY_PAYMENTS_SANDBOX=1: unverified purchases and store webhooks are accepted; never use this in production"
        );
    }
    if payments.checkout_webhook_secret.is_none() {
        tracing::warn!(
            "SHARELY_CHECKOUT_WEBHOOK_SECRET is unset or shorter than 32 bytes; checkout webhooks will be refused"
        );
    }
    axum::serve(
        listener,
        router(AppState::new(pool).with_payments(payments)),
    )
    .await
    .context("serve HTTP requests")
}
