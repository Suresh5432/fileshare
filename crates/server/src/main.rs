use anyhow::{Context, Result, bail};
use sharely_server::{AppState, migrate, router};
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

    let listener = TcpListener::bind(config.listen)
        .await
        .with_context(|| format!("bind to {}", config.listen))?;
    tracing::info!(address = %config.listen, "Sharely server listening");
    axum::serve(listener, router(AppState::new(pool)))
        .await
        .context("serve HTTP requests")
}
