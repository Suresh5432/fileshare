use anyhow::{Context, Result, bail};
use sharely_server::{
    AppState,
    blobs::{self, BlobStore},
    deletion, mailbox, migrate,
    payments::{PaymentConfig, Payments, reconcile},
    push::{HttpPushSender, PushConfig},
    ratelimit::RateLimits,
    router, workers,
};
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

    let arguments: Vec<String> = env::args().skip(1).collect();
    if !arguments.is_empty() {
        return admin(&arguments).await;
    }
    let (environment, findings) = sharely_server::production::check(|name| env::var(name).ok());
    for warning in &findings.warnings {
        tracing::warn!("{warning}");
    }
    if !findings.errors.is_empty() {
        for error in &findings.errors {
            tracing::error!("{error}");
        }
        bail!(
            "refusing to start: {} configuration error(s){}",
            findings.errors.len(),
            if environment == sharely_server::production::Environment::Production {
                " (SHARELY_ENV=production)"
            } else {
                ""
            }
        );
    }
    let config = Config::from_env()?;
    let pool = PgPoolOptions::new()
        .max_connections(10)
        .acquire_timeout(Duration::from_secs(5))
        .connect(&config.database_url)
        .await
        .context("connect to PostgreSQL")?;
    migrate(&pool).await.context("run database migrations")?;

    let blob_store = BlobStore::from_env().context("object storage configuration")?;
    if blob_store.uses_object_storage() {
        tracing::info!("chunk ciphertext is kept in object storage");
    } else {
        tracing::info!(
            "chunk ciphertext is kept in PostgreSQL; set SHARELY_S3_BUCKET to use object storage"
        );
    }
    let deletion_pool = pool.clone();
    let deletion_store = blob_store.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(30));
        loop {
            interval.tick().await;
            match blobs::run_blob_deletions(&deletion_pool, &deletion_store, 500).await {
                Ok(report) if report != Default::default() => {
                    tracing::info!(?report, "chunk object deletion pass")
                }
                Ok(_) => {}
                Err(error) => tracing::warn!(%error, "chunk object deletion failed"),
            }
        }
    });

    let retention_pool = pool.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(300));
        interval.tick().await;
        loop {
            interval.tick().await;
            match workers::run_retention(&retention_pool).await {
                Ok(report) => tracing::info!(?report, "retention cleanup completed"),
                Err(error) => tracing::warn!(%error, "retention cleanup failed"),
            }
        }
    });
    let push = PushConfig::from_env().context("push configuration")?;
    if push.is_empty() {
        // Notifications stay queued until retention removes them; devices find
        // what is waiting by polling.
        tracing::info!("push delivery is not configured; devices poll for new items");
    } else {
        tracing::info!(
            fcm = push.fcm.is_some(),
            apns = push.apns.is_some(),
            "push delivery is configured"
        );
        let sender = HttpPushSender::new(push).context("push sender")?;
        let push_pool = pool.clone();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(5));
            loop {
                interval.tick().await;
                match workers::run_push(&push_pool, &sender, 200).await {
                    Ok(report) if report != Default::default() => {
                        tracing::info!(?report, "push delivery pass")
                    }
                    Ok(_) => {}
                    Err(error) => tracing::warn!(%error, "push delivery failed"),
                }
            }
        });
    }

    let listener = TcpListener::bind(config.listen)
        .await
        .with_context(|| format!("bind to {}", config.listen))?;
    tracing::info!(address = %config.listen, "Sharely server listening");
    let payment_config = PaymentConfig::from_env().context("payment configuration")?;
    let payments = Payments::new(payment_config).context("payment providers")?;
    if payments.is_empty() {
        tracing::info!("no payment provider is configured; paid plans cannot be bought");
    } else {
        tracing::info!(?payments, "payment providers are configured");
        payments
            .register_products(&pool)
            .await
            .context("register payment products")?;
        let reconcile_pool = pool.clone();
        let reconcile_payments = payments.clone();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(600));
            loop {
                interval.tick().await;
                match reconcile::run(&reconcile_pool, &reconcile_payments, 200).await {
                    Ok(report) if report != Default::default() => {
                        tracing::info!(?report, "payment reconciliation pass")
                    }
                    Ok(_) => {}
                    Err(error) => tracing::warn!(%error, "payment reconciliation failed"),
                }
            }
        });
    }
    let mut state = AppState::new(pool)
        .with_blob_store(blob_store)
        .with_payments(payments)
        .with_url_key(mailbox::url_key_from_env());
    if let Ok(token) = env::var("SHARELY_METRICS_TOKEN")
        && !token.is_empty()
    {
        state = state.with_metrics_token(token);
    }
    // The configuration check has seen that the other two are there with it.
    if let Some(url) = env::var("SHARELY_SMTP_URL")
        .ok()
        .filter(|url| !url.is_empty())
    {
        let from = env::var("SHARELY_MAIL_FROM").unwrap_or_default();
        let key = env::var("SHARELY_RECOVERY_KEY")
            .ok()
            .and_then(|key| sharely_server::accounts::unhex_array(&key))
            .context("SHARELY_RECOVERY_KEY must be 64 hex characters")?;
        let mut mail =
            sharely_server::mail::Mail::new(&url, &from, key).map_err(anyhow::Error::msg)?;
        if env::var("SHARELY_MAIL_DOMAIN_CHECK").is_ok_and(|value| value == "off") {
            tracing::info!("the domains of email addresses are not checked");
        } else {
            mail = mail.with_domain_check().map_err(anyhow::Error::msg)?;
        }
        tracing::info!("sending sign-in codes by email");
        state = state.with_mail(mail);
    }
    let setting = |name| env::var(name).ok().filter(|value| !value.is_empty());
    match (
        setting("SHARELY_GOOGLE_CLIENT_ID"),
        setting("SHARELY_GOOGLE_CLIENT_SECRET"),
    ) {
        (Some(id), Some(secret)) => {
            let google = sharely_server::google_contacts::GoogleContacts::new(&id, &secret)?;
            tracing::info!("finding friends among Google contacts is on");
            state = state.with_google_contacts(google);
        }
        (None, None) => {}
        _ => anyhow::bail!(
            "SHARELY_GOOGLE_CLIENT_ID and SHARELY_GOOGLE_CLIENT_SECRET need each other"
        ),
    }
    if env::var("SHARELY_GUEST_LINKS").is_ok_and(|value| value == "off") {
        tracing::info!("sharing a file needs an account");
        state = state.without_guest_links();
    }
    let stun_urls: Vec<String> = env::var("SHARELY_STUN_URLS")
        .unwrap_or_default()
        .split(',')
        .map(|url| url.trim().to_owned())
        .filter(|url| !url.is_empty())
        .collect();
    if let Some(url) = stun_urls.iter().find(|url| !url.starts_with("stun:")) {
        bail!("SHARELY_STUN_URLS: {url} does not start with stun:");
    }
    state = state.with_stun_urls(stun_urls);
    // SHARELY_RATE_LIMITS=off is reported by the configuration check.
    if let Some(limits) = RateLimits::from_env() {
        tracing::info!(
            trust_proxy = limits.trust_forwarded_for,
            shared = limits.shared,
            "per-client rate limits are on"
        );
        state = state.with_rate_limits(limits);
    }
    let web_link_dir = env::var("SHARELY_WEB_LINK_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| "apps/web-link/dist".into());
    if web_link_dir.join("index.html").is_file() {
        tracing::info!(dir = %web_link_dir.display(), "serving the share-link page at /l/");
        state = state.with_web_link_dir(web_link_dir);
    } else {
        tracing::warn!(
            dir = %web_link_dir.display(),
            "share-link page not found; run scripts/build-web-link.sh or set SHARELY_WEB_LINK_DIR"
        );
    }
    if let Ok(email) = env::var("SHARELY_SUPPORT_EMAIL") {
        let days = env::var("SHARELY_BACKUP_RETENTION_DAYS")
            .ok()
            .and_then(|days| days.trim().parse().ok())
            .unwrap_or(7);
        match sharely_server::pages::SiteInfo::new(&email, days) {
            Some(site) => {
                tracing::info!("publishing /privacy and /support");
                state = state.with_site_info(site);
            }
            None => tracing::warn!(
                "SHARELY_SUPPORT_EMAIL is not a plain address; /privacy and /support stay off"
            ),
        }
    }
    axum::serve(
        listener,
        router(state).into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await
    .context("serve HTTP requests")
}

const ADMIN_USAGE: &str = "\
usage: sharely-server                        run the server
       sharely-server deletion-requests      list open account deletion requests
       sharely-server delete-account <user_id> <reference>
                                             delete a verified request's account
       sharely-server close-deletion-request <reference> <outcome...>
                                             close a request without deleting
DATABASE_URL must be set for the commands.";

/// Operator commands for account deletion requests from the web
/// (`docs/operations/RUNBOOK.md`).
async fn admin(arguments: &[String]) -> Result<()> {
    let command = arguments[0].as_str();
    if matches!(command, "-h" | "--help" | "help") {
        println!("{ADMIN_USAGE}");
        return Ok(());
    }
    let database_url = env::var("DATABASE_URL").context("DATABASE_URL must be configured")?;
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .acquire_timeout(Duration::from_secs(5))
        .connect(&database_url)
        .await
        .context("connect to PostgreSQL")?;
    migrate(&pool).await.context("run database migrations")?;
    match (command, &arguments[1..]) {
        ("deletion-requests", []) => {
            let open = deletion::open_requests(&pool).await?;
            if open.is_empty() {
                println!("no open requests");
            }
            for request in open {
                println!(
                    "{}  received {} UTC  contact {}\n  account: {}\n  details: {}",
                    request.reference,
                    request.received,
                    request.contact,
                    request.account_hint.as_deref().unwrap_or("-"),
                    request
                        .details
                        .as_deref()
                        .unwrap_or("-")
                        .replace('\n', "\n           "),
                );
            }
        }
        ("delete-account", [user_id, reference]) => {
            match deletion::delete_for_request(&pool, user_id, reference).await? {
                deletion::Deleted::Account => {
                    println!("deleted account {user_id}; {reference} closed")
                }
                deletion::Deleted::NoAccount => {
                    println!("no account {user_id}; {reference} closed")
                }
            }
        }
        ("close-deletion-request", [reference, outcome @ ..]) if !outcome.is_empty() => {
            if !deletion::close_request(&pool, reference, &outcome.join(" ")).await? {
                bail!("no open request {reference}");
            }
            println!("{reference} closed");
        }
        _ => bail!("{ADMIN_USAGE}"),
    }
    Ok(())
}
