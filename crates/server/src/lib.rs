use axum::{
    Json, Router,
    body::Body,
    extract::{Path, State},
    http::{Request, StatusCode},
    middleware::{Next, from_fn_with_state},
    response::Response,
    routing::{delete, get, post, put},
};
pub mod accounts;
pub mod blobs;
pub mod chat;
pub mod clipboard;
pub mod crash_reports;
pub mod deletion;
pub mod documents;
pub mod files;
pub mod google_contacts;
pub mod links;
pub mod logins;
pub mod mail;
pub mod mailbox;
pub mod nearby;
pub mod pages;
pub mod payments;
pub mod people;
pub mod production;
pub mod profile;
pub mod push;
pub mod ratelimit;
pub mod usage;
pub mod workers;

use accounts::AuthDevice;
use serde::Deserialize;
use serde::Serialize;
use sqlx::PgPool;
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

#[derive(Default)]
pub struct ServerMetrics {
    requests: AtomicU64,
    responses_2xx: AtomicU64,
    responses_3xx: AtomicU64,
    responses_4xx: AtomicU64,
    responses_5xx: AtomicU64,
    readiness_checks: AtomicU64,
    readiness_failures: AtomicU64,
}

impl ServerMetrics {
    fn record_response(&self, status: StatusCode) {
        match status.as_u16() {
            200..=299 => self.responses_2xx.fetch_add(1, Ordering::Relaxed),
            300..=399 => self.responses_3xx.fetch_add(1, Ordering::Relaxed),
            400..=499 => self.responses_4xx.fetch_add(1, Ordering::Relaxed),
            500..=599 => self.responses_5xx.fetch_add(1, Ordering::Relaxed),
            _ => 0,
        };
    }

    fn prometheus(&self) -> String {
        format!(
            "# HELP sharely_http_requests_total Total HTTP requests received.\n\
             # TYPE sharely_http_requests_total counter\n\
             sharely_http_requests_total {}\n\
             # HELP sharely_http_responses_total HTTP responses grouped by status class.\n\
             # TYPE sharely_http_responses_total counter\n\
             sharely_http_responses_total{{class=\"2xx\"}} {}\n\
             sharely_http_responses_total{{class=\"3xx\"}} {}\n\
             sharely_http_responses_total{{class=\"4xx\"}} {}\n\
             sharely_http_responses_total{{class=\"5xx\"}} {}\n\
             # HELP sharely_readiness_checks_total Readiness checks performed.\n\
             # TYPE sharely_readiness_checks_total counter\n\
             sharely_readiness_checks_total {}\n\
             # HELP sharely_readiness_failures_total Failed readiness checks.\n\
             # TYPE sharely_readiness_failures_total counter\n\
             sharely_readiness_failures_total {}\n",
            self.requests.load(Ordering::Relaxed),
            self.responses_2xx.load(Ordering::Relaxed),
            self.responses_3xx.load(Ordering::Relaxed),
            self.responses_4xx.load(Ordering::Relaxed),
            self.responses_5xx.load(Ordering::Relaxed),
            self.readiness_checks.load(Ordering::Relaxed),
            self.readiness_failures.load(Ordering::Relaxed),
        )
    }
}

async fn observe_request(
    State(metrics): State<Arc<ServerMetrics>>,
    request: Request<Body>,
    next: Next,
) -> Response {
    metrics.requests.fetch_add(1, Ordering::Relaxed);
    let response = next.run(request).await;
    metrics.record_response(response.status());
    response
}

#[derive(Clone)]
pub struct AppState {
    pool: PgPool,
    metrics: Arc<ServerMetrics>,
    payments: payments::Payments,
    /// Signs mailbox chunk URLs.
    url_key: Arc<[u8; 32]>,
    /// Bearer token `/metrics` requires, if set (`SHARELY_METRICS_TOKEN`).
    metrics_token: Option<Arc<str>>,
    /// Built share-link page (`scripts/build-web-link.sh`), if installed.
    web_link_dir: Option<Arc<std::path::PathBuf>>,
    /// Contact details for the privacy and support pages, if published.
    site: Option<Arc<pages::SiteInfo>>,
    /// Wakes clipboard long polls when an item is posted.
    clipboard: Arc<tokio::sync::Notify>,
    /// Wakes `GET /v1/sync/changes` long polls when an op is posted.
    documents: Arc<tokio::sync::Notify>,
    /// Wakes `POST /v1/nearby/news` when a browser comes, goes or sends a message.
    nearby: Arc<tokio::sync::Notify>,
    /// Wakes `GET /v1/chat/news` when a message was sent.
    chat: Arc<tokio::sync::Notify>,
    /// STUN servers browsers may use to connect across networks. None by default.
    stun_urls: Arc<[String]>,
    /// Per-client request limits; off unless set.
    rate_limiter: Option<ratelimit::RateLimiter>,
    /// Sends sign-in codes, if configured.
    mail: Option<mail::Mail>,
    /// Reads Google contacts for whoever asks, if configured.
    google: Option<google_contacts::GoogleContacts>,
    /// Whether files can be shared without an account.
    guest_links: bool,
    /// Where chunk ciphertext is kept.
    blobs: blobs::BlobStore,
}

impl AppState {
    pub fn new(pool: PgPool) -> Self {
        Self {
            pool,
            metrics: Arc::new(ServerMetrics::default()),
            payments: payments::Payments::default(),
            url_key: Arc::new(crypto::random_key()),
            metrics_token: None,
            web_link_dir: None,
            site: None,
            clipboard: Arc::new(tokio::sync::Notify::new()),
            documents: Arc::new(tokio::sync::Notify::new()),
            nearby: Arc::new(tokio::sync::Notify::new()),
            chat: Arc::new(tokio::sync::Notify::new()),
            stun_urls: Arc::new([]),
            rate_limiter: None,
            guest_links: true,
            mail: None,
            google: None,
            blobs: blobs::BlobStore::postgres(),
        }
    }

    /// Keep chunk ciphertext in this store (Postgres by default).
    pub fn with_blob_store(mut self, blobs: blobs::BlobStore) -> Self {
        self.blobs = blobs;
        self
    }

    /// Send codes by email, to confirm addresses and reset passwords.
    pub fn with_mail(mut self, mail: mail::Mail) -> Self {
        self.mail = Some(mail);
        self
    }

    /// Offer finding friends among one's Google contacts.
    pub fn with_google_contacts(mut self, google: google_contacts::GoogleContacts) -> Self {
        self.google = Some(google);
        self
    }

    /// Let browsers on different networks find a direct way to each other through these
    /// STUN servers, which then see their addresses.
    pub fn with_stun_urls(mut self, urls: Vec<String>) -> Self {
        self.stun_urls = urls.into();
        self
    }

    /// Require an account to share a file.
    pub fn without_guest_links(mut self) -> Self {
        self.guest_links = false;
        self
    }

    /// Limit requests per client address. Serve the router with
    /// `into_make_service_with_connect_info::<SocketAddr>()` so the address is known.
    /// With `limits.shared`, the buckets live in this state's database.
    pub fn with_rate_limits(mut self, limits: ratelimit::RateLimits) -> Self {
        self.rate_limiter = Some(if limits.shared {
            ratelimit::RateLimiter::shared(limits, self.pool.clone())
        } else {
            ratelimit::RateLimiter::new(limits)
        });
        self
    }

    /// The key mailbox chunk URLs are signed with. Instances behind one address must
    /// share it; by default each process picks a random one.
    /// Require `Authorization: Bearer <token>` on `/metrics`.
    pub fn with_metrics_token(mut self, token: impl Into<Arc<str>>) -> Self {
        self.metrics_token = Some(token.into());
        self
    }

    pub fn with_url_key(mut self, key: [u8; 32]) -> Self {
        self.url_key = Arc::new(key);
        self
    }

    /// Publish the privacy and support pages (`/privacy`, `/support`).
    pub fn with_site_info(mut self, site: pages::SiteInfo) -> Self {
        self.site = Some(Arc::new(site));
        self
    }

    /// Serve the share-link page from this directory (the output of
    /// `scripts/build-web-link.sh`).
    pub fn with_web_link_dir(mut self, dir: impl Into<std::path::PathBuf>) -> Self {
        self.web_link_dir = Some(Arc::new(dir.into()));
        self
    }

    /// The payment providers. Without them purchases and webhooks are refused.
    pub fn with_payments(mut self, payments: payments::Payments) -> Self {
        self.payments = payments;
        self
    }
}

#[derive(Serialize)]
struct HealthStatus {
    status: &'static str,
}

/// Chunk uploads carry up to `MAX_CHUNK_BYTES` of ciphertext; axum's default
/// 2 MB request limit would refuse most of them. Other routes keep the default.
fn chunk_body_limit() -> axum::extract::DefaultBodyLimit {
    axum::extract::DefaultBodyLimit::max(mailbox::MAX_CHUNK_BYTES)
}

pub fn router(state: AppState) -> Router {
    let metrics = state.metrics.clone();
    let rate_limiter = state.rate_limiter.clone();
    Router::new()
        .route("/healthz", get(liveness))
        .route("/readyz", get(readiness))
        .route("/metrics", get(metrics_handler))
        .route("/v1/accounts", post(accounts::create_account))
        .route(
            "/v1/accounts/{user_id}/delete",
            post(accounts::delete_account),
        )
        .route(
            "/v1/accounts/{user_id}/chain",
            get(accounts::get_chain).put(accounts::update_chain),
        )
        .route("/v1/auth/challenge", post(accounts::create_challenge))
        .route("/v1/auth/token", post(accounts::issue_token))
        .route("/v1/auth/options", get(logins::options))
        .route("/v1/auth/salt", post(logins::salt))
        .route("/v1/auth/confirm", post(logins::confirm_new))
        .route("/v1/auth/forgot", post(logins::forgot))
        .route("/v1/auth/reset", post(logins::reset))
        .route("/v1/login/confirm", post(logins::confirm_own))
        .route("/v1/auth/login", post(logins::open))
        .route(
            "/v1/login",
            get(logins::get).put(logins::put).patch(logins::patch),
        )
        .route("/v1/login/park", post(logins::park))
        .route("/v1/login/claim", post(logins::claim))
        .route(
            "/v1/crash-reports",
            post(crash_reports::submit).layer(crash_reports::body_limit()),
        )
        .route("/v1/usage", get(usage::usage))
        .route("/billing/plans", get(list_plans))
        .route("/billing/entitlement", get(payments::routes::entitlement))
        .route(
            "/billing/purchase-options",
            get(payments::routes::purchase_options),
        )
        .route(
            "/billing/purchases",
            post(payments::routes::submit_purchase),
        )
        .route(
            "/billing/checkout-session",
            post(payments::routes::checkout_session),
        )
        .route(
            "/billing/portal-session",
            post(payments::routes::portal_session),
        )
        .route("/webhooks/{provider}", post(payments::routes::webhook))
        .route(
            "/v1/mailbox/shares/{share_id}",
            put(mailbox::create_share)
                .get(mailbox::get_share)
                .delete(mailbox::delete_share),
        )
        .route(
            "/v1/mailbox/shares/{share_id}/chunks/{chunk_index}",
            put(mailbox::upload_chunk)
                .get(mailbox::download_chunk)
                .layer(chunk_body_limit()),
        )
        .route(
            "/v1/mailbox/shares/{share_id}/complete",
            post(mailbox::complete_share),
        )
        .route(
            "/v1/mailbox/shares/{share_id}/downloaded",
            post(mailbox::mark_downloaded),
        )
        .route(
            "/v1/mailbox/shares/{share_id}/chunk-urls",
            post(mailbox::chunk_urls),
        )
        .route(
            "/v1/mailbox/blobs/{share_id}/{chunk_index}",
            put(mailbox::put_blob)
                .get(mailbox::get_blob)
                .layer(chunk_body_limit()),
        )
        .route("/v1/mailbox/inbox", get(mailbox::inbox))
        .route("/v1/files", get(files::list_files))
        .route(
            "/v1/files/{file_id}",
            put(files::create_file).delete(files::delete_file),
        )
        .route(
            "/v1/files/{file_id}/chunks/{chunk_index}",
            put(files::upload_chunk)
                .get(files::download_chunk)
                .layer(chunk_body_limit()),
        )
        .route("/v1/files/{file_id}/complete", post(files::complete_file))
        .route(
            "/v1/clipboard",
            post(clipboard::post_item)
                .get(clipboard::poll_item)
                .delete(clipboard::clear),
        )
        .route("/v1/sync/changes", get(documents::changes))
        .route("/v1/sync/docs/{doc_id}", delete(documents::delete_doc))
        .route(
            "/v1/sync/docs/{doc_id}/ops",
            post(documents::post_op).get(documents::list_ops),
        )
        .route("/v1/people", get(people::list).post(people::ask))
        .route("/v1/people/{user_id}", delete(people::remove))
        .route("/v1/people/{user_id}/accept", post(people::accept))
        .route("/v1/profile", get(profile::show).put(profile::change))
        .route(
            "/v1/profile/history",
            get(profile::history)
                .post(profile::report)
                .delete(profile::clear),
        )
        .route("/v1/people/find", post(people::find))
        .route("/v1/people/devices", post(people::owners))
        .route("/v1/people/google", post(google_contacts::read))
        .route(
            "/v1/people/{user_id}/block",
            put(people::block).delete(people::unblock),
        )
        .route("/v1/people/findable", put(people::set_findable))
        .route("/v1/groups", post(people::create_group))
        .route("/v1/groups/public", get(people::public_groups))
        .route(
            "/v1/groups/{group_id}",
            put(people::change_group).delete(people::delete_group),
        )
        .route("/v1/groups/{group_id}/accept", post(people::join_group))
        .route("/v1/groups/{group_id}/members", post(people::invite_more))
        .route(
            "/v1/groups/{group_id}/members/{user_id}",
            delete(people::remove_member),
        )
        .route("/v1/chat", get(chat::list))
        .route("/v1/chat/messages", get(chat::messages).post(chat::send))
        .route(
            "/v1/chat/messages/{message_id}",
            put(chat::edit).delete(chat::remove),
        )
        .route(
            "/v1/chat/messages/{message_id}/reaction",
            put(chat::react).delete(chat::unreact),
        )
        .route("/v1/chat/clear", post(chat::clear))
        .route("/v1/chat/read", post(chat::read))
        .route("/v1/chat/shown", put(chat::set_shown))
        .route("/v1/chat/here", post(chat::here))
        .route("/v1/chat/signals", post(chat::signal))
        .route("/v1/chat/news", get(chat::news))
        .route("/v1/nearby", post(nearby::arrive).delete(nearby::leave))
        .route("/v1/nearby/news", post(nearby::news))
        .route("/v1/nearby/room", post(nearby::change_room))
        .route("/v1/nearby/messages", post(nearby::send))
        .route("/v1/links", post(links::create_link).get(links::list_links))
        .route("/v1/guest/links", post(links::create_guest_link))
        .route("/v1/links/{link_id}", delete(links::delete_link))
        .route(
            "/v1/links/{link_id}/chunks/{chunk_index}",
            put(links::upload_chunk).layer(chunk_body_limit()),
        )
        .route("/v1/links/{link_id}/complete", post(links::complete_link))
        .route("/v1/public/links/{link_id}", get(links::public_link))
        .route(
            "/v1/public/links/{link_id}/chunks/{chunk_index}",
            get(links::public_chunk),
        )
        .route("/account/delete", get(deletion::page))
        .route("/", get(pages::home))
        .route("/privacy", get(pages::privacy))
        .route("/support", get(pages::support))
        .route("/v1/deletion-requests", post(deletion::create))
        .route("/l/{link_id}", get(links::page))
        .route("/l/dashboard", get(links::dashboard))
        .route("/l/nearby", get(links::nearby))
        .route("/l/profile", get(links::profile))
        .route("/l/sw.js", get(links::service_worker))
        .route("/l/assets/{file}", get(links::asset))
        .route(
            "/v1/push/registration",
            put(mailbox::register_push).delete(mailbox::unregister_push),
        )
        .route(
            "/v1/presence/{device_id}",
            put(register_presence)
                .delete(remove_presence)
                .get(get_presence),
        )
        .route(
            "/v1/signals/{device_id}",
            post(send_signal).get(list_signals),
        )
        .route(
            "/v1/signals/{device_id}/{signal_id}",
            delete(acknowledge_signal),
        )
        .with_state(state)
        .layer(from_fn_with_state(rate_limiter, ratelimit::limit))
        .layer(from_fn_with_state(metrics, observe_request))
}

#[derive(Debug, Deserialize)]
pub struct PresenceRequest {
    relay_url: Option<String>,
    endpoints: Vec<String>,
    ttl_seconds: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PlanLimits {
    pub mailbox_share_bytes: u64,
    pub mailbox_quota_bytes: u64,
    pub share_expiry_days: u32,
    pub recipients_per_share: u32,
    pub active_share_links: Option<u32>,
    pub relay_forwarding: String,
    pub link_share_bytes: u64,
}

#[derive(Debug, Serialize)]
pub struct PlanRecord {
    pub id: String,
    pub limits: serde_json::Value,
    pub active: bool,
}

#[derive(Debug, Serialize)]
pub struct EntitlementRecord {
    pub plan_id: String,
    pub limits: serde_json::Value,
    pub valid_until: Option<String>,
    /// `valid_until` as Unix seconds, for clients.
    pub valid_until_unix: Option<i64>,
}

pub trait EntitlementService {
    fn limits_for(&self, plan_id: &str) -> Option<serde_json::Value>;
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct MailboxLimits {
    pub mailbox_share_bytes: u64,
    pub mailbox_quota_bytes: u64,
    pub share_expiry_days: u32,
    pub recipients_per_share: u32,
    pub link_share_bytes: u64,
    /// `None` means unlimited.
    pub active_share_links: Option<u32>,
    pub kept_files_quota_bytes: u64,
}

pub(crate) async fn mailbox_limits_for_owner(
    pool: &PgPool,
    owner_id: &str,
) -> Result<MailboxLimits, sqlx::Error> {
    // An account without a current paid plan is on the `free` plan row, the
    // same one `GET /billing/entitlement` shows, so changing that row changes
    // what is enforced.
    let limits = sqlx::query_scalar::<_, Option<serde_json::Value>>(
        r#"SELECT COALESCE(
               (SELECT p.limits_json
                FROM billing_entitlements e
                JOIN billing_plans p ON p.id = e.plan_id
                WHERE e.user_id = $1
                  AND p.active = TRUE
                  AND (e.valid_until IS NULL OR e.valid_until > now())),
               (SELECT limits_json FROM billing_plans WHERE id = 'free' AND active = TRUE))"#,
    )
    .bind(owner_id)
    .fetch_one(pool)
    .await?
    .unwrap_or_else(|| {
        // The database migration seeds the free plan; without it the
        // conservative 2 GB / 5 GB / 7-day free limits below apply.
        serde_json::json!({})
    });

    Ok(MailboxLimits {
        mailbox_share_bytes: limits
            .get("mailbox_share_bytes")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(2 * 1024 * 1024 * 1024),
        mailbox_quota_bytes: limits
            .get("mailbox_quota_bytes")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(5 * 1024 * 1024 * 1024),
        share_expiry_days: limits
            .get("share_expiry_days")
            .and_then(serde_json::Value::as_u64)
            .and_then(|days| u32::try_from(days).ok())
            .unwrap_or(7),
        recipients_per_share: limits
            .get("recipients_per_share")
            .and_then(serde_json::Value::as_u64)
            .and_then(|count| u32::try_from(count).ok())
            .unwrap_or(10),
        link_share_bytes: limits
            .get("link_share_bytes")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(2 * 1024 * 1024 * 1024),
        // A plan without the key gets the free plan's 3; an explicit null is unlimited.
        active_share_links: match limits.get("active_share_links") {
            Some(serde_json::Value::Null) => None,
            Some(value) => Some(
                value
                    .as_u64()
                    .and_then(|n| u32::try_from(n).ok())
                    .unwrap_or(3),
            ),
            None => Some(3),
        },
        kept_files_quota_bytes: limits
            .get("kept_files_quota_bytes")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(1024 * 1024 * 1024),
    })
}

#[derive(Debug, Serialize)]
struct PresenceRecord {
    device_id: String,
    relay_url: Option<String>,
    endpoints: serde_json::Value,
}

#[derive(Debug, Deserialize)]
pub struct SignalRequest {
    kind: String,
    payload: serde_json::Value,
}

#[derive(Debug, Serialize)]
struct SignalRecord {
    signal_id: i64,
    sender_device_id: String,
    kind: String,
    payload: serde_json::Value,
    created_at: String,
}

#[derive(Debug, Serialize)]
pub struct ApiError {
    pub error: &'static str,
}

fn valid_device_id(device_id: &str) -> bool {
    device_id.len() == 32
        && device_id
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn ttl_seconds(request: &PresenceRequest) -> Result<i64, (StatusCode, Json<ApiError>)> {
    let ttl = request.ttl_seconds.unwrap_or(300).min(3600);
    if !(30..=3600).contains(&ttl) {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(ApiError {
                error: "ttl_seconds must be between 30 and 3600",
            }),
        ));
    }
    Ok(ttl as i64)
}

fn valid_relay_url(relay_url: &Option<String>) -> bool {
    match relay_url {
        None => true,
        Some(url) => {
            url.len() <= 2048 && (url.starts_with("http://") || url.starts_with("https://"))
        }
    }
}

fn valid_endpoints(endpoints: &[String]) -> bool {
    endpoints.iter().all(|endpoint| endpoint.len() <= 2048)
}

async fn register_presence(
    auth: AuthDevice,
    State(state): State<AppState>,
    Path(device_id): Path<String>,
    Json(request): Json<PresenceRequest>,
) -> Result<(StatusCode, Json<PresenceRecord>), (StatusCode, Json<ApiError>)> {
    if !valid_device_id(&device_id) {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(ApiError {
                error: "invalid device_id",
            }),
        ));
    }
    if device_id != auth.device_id {
        return Err((
            StatusCode::FORBIDDEN,
            Json(ApiError {
                error: "device may only act as itself",
            }),
        ));
    }
    if !valid_relay_url(&request.relay_url) {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(ApiError {
                error: "invalid relay_url",
            }),
        ));
    }
    if request.endpoints.len() > 16 {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(ApiError {
                error: "too many endpoints",
            }),
        ));
    }
    if !valid_endpoints(&request.endpoints) {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(ApiError {
                error: "invalid endpoint",
            }),
        ));
    }
    let ttl = ttl_seconds(&request)?;
    let endpoints = serde_json::to_value(&request.endpoints).map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(ApiError {
                error: "invalid endpoint payload",
            }),
        )
    })?;

    sqlx::query("DELETE FROM relay_presence WHERE expires_at <= now()")
        .execute(&state.pool)
        .await
        .map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ApiError {
                    error: "database unavailable",
                }),
            )
        })?;

    sqlx::query(
        r#"INSERT INTO relay_presence (device_id, relay_url, endpoints, expires_at)
           VALUES ($1, $2, $3, now() + ($4 * interval '1 second'))
           ON CONFLICT (device_id) DO UPDATE
           SET relay_url = EXCLUDED.relay_url,
               endpoints = EXCLUDED.endpoints,
               expires_at = EXCLUDED.expires_at"#,
    )
    .bind(&device_id)
    .bind(&request.relay_url)
    .bind(&endpoints)
    .bind(ttl)
    .execute(&state.pool)
    .await
    .map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(ApiError {
                error: "database unavailable",
            }),
        )
    })?;

    Ok((
        StatusCode::OK,
        Json(PresenceRecord {
            device_id,
            relay_url: request.relay_url,
            endpoints,
        }),
    ))
}

async fn get_presence(
    _auth: AuthDevice,
    State(state): State<AppState>,
    Path(device_id): Path<String>,
) -> Result<Json<PresenceRecord>, (StatusCode, Json<ApiError>)> {
    if !valid_device_id(&device_id) {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(ApiError {
                error: "invalid device_id",
            }),
        ));
    }

    let row = sqlx::query(
        r#"SELECT relay_url, endpoints
           FROM relay_presence
           WHERE device_id = $1 AND expires_at > now()"#,
    )
    .bind(&device_id)
    .fetch_optional(&state.pool)
    .await
    .map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(ApiError {
                error: "database unavailable",
            }),
        )
    })?;

    match row {
        Some(row) => {
            use sqlx::Row;
            Ok(Json(PresenceRecord {
                device_id,
                relay_url: row.try_get("relay_url").ok(),
                endpoints: row
                    .try_get("endpoints")
                    .unwrap_or_else(|_| serde_json::json!([])),
            }))
        }
        None => Err((
            StatusCode::NOT_FOUND,
            Json(ApiError {
                error: "presence not found",
            }),
        )),
    }
}

async fn remove_presence(
    auth: AuthDevice,
    State(state): State<AppState>,
    Path(device_id): Path<String>,
) -> Result<StatusCode, (StatusCode, Json<ApiError>)> {
    if !valid_device_id(&device_id) {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(ApiError {
                error: "invalid device_id",
            }),
        ));
    }
    if device_id != auth.device_id {
        return Err((
            StatusCode::FORBIDDEN,
            Json(ApiError {
                error: "device may only act as itself",
            }),
        ));
    }
    sqlx::query("DELETE FROM relay_presence WHERE device_id = $1")
        .bind(&device_id)
        .execute(&state.pool)
        .await
        .map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ApiError {
                    error: "database unavailable",
                }),
            )
        })?;
    Ok(StatusCode::NO_CONTENT)
}

async fn send_signal(
    auth: AuthDevice,
    State(state): State<AppState>,
    Path(recipient_device_id): Path<String>,
    Json(request): Json<SignalRequest>,
) -> Result<(StatusCode, Json<serde_json::Value>), (StatusCode, Json<ApiError>)> {
    if !valid_device_id(&recipient_device_id) {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(ApiError {
                error: "invalid device_id",
            }),
        ));
    }
    if request.kind.is_empty() || request.kind.len() > 64 {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(ApiError {
                error: "invalid signal kind",
            }),
        ));
    }
    let payload_size = serde_json::to_vec(&request.payload)
        .map(|bytes| bytes.len())
        .unwrap_or(usize::MAX);
    if payload_size > 64 * 1024 {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(ApiError {
                error: "signal payload too large",
            }),
        ));
    }

    sqlx::query("DELETE FROM relay_signals WHERE expires_at <= now()")
        .execute(&state.pool)
        .await
        .map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ApiError {
                    error: "database unavailable",
                }),
            )
        })?;

    let queue_count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM relay_signals WHERE recipient_device_id = $1")
            .bind(&recipient_device_id)
            .fetch_one(&state.pool)
            .await
            .map_err(|_| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(ApiError {
                        error: "database unavailable",
                    }),
                )
            })?;
    if queue_count >= 100 {
        return Err((
            StatusCode::TOO_MANY_REQUESTS,
            Json(ApiError {
                error: "recipient signal queue is full",
            }),
        ));
    }

    let row = sqlx::query(
        r#"INSERT INTO relay_signals
           (recipient_device_id, sender_device_id, kind, payload, expires_at)
           VALUES ($1, $2, $3, $4, now() + interval '24 hours')
           RETURNING signal_id"#,
    )
    .bind(&recipient_device_id)
    .bind(&auth.device_id)
    .bind(&request.kind)
    .bind(&request.payload)
    .fetch_one(&state.pool)
    .await
    .map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(ApiError {
                error: "database unavailable",
            }),
        )
    })?;
    use sqlx::Row;
    let signal_id: i64 = row.try_get("signal_id").unwrap_or_default();

    // Wake the recipient, once for however many signals are waiting. Best effort: it
    // also finds the signal when it next asks.
    let woken = sqlx::query(
        r#"INSERT INTO push_notifications (device_id, kind, payload)
           SELECT d.device_id, 'signal', '{}'::jsonb FROM devices d
           WHERE d.device_id = decode($1, 'hex') AND d.revoked_at IS NULL
             AND NOT EXISTS (
               SELECT 1 FROM push_notifications n
               WHERE n.device_id = d.device_id AND n.kind = 'signal'
                 AND n.delivered_at IS NULL AND n.abandoned_at IS NULL)"#,
    )
    .bind(&recipient_device_id)
    .execute(&state.pool)
    .await;
    if let Err(cause) = woken {
        tracing::warn!(%cause, "could not queue a signal wake-up");
    }

    Ok((
        StatusCode::ACCEPTED,
        Json(serde_json::json!({ "signal_id": signal_id })),
    ))
}

async fn list_signals(
    auth: AuthDevice,
    State(state): State<AppState>,
    Path(recipient_device_id): Path<String>,
) -> Result<Json<Vec<SignalRecord>>, (StatusCode, Json<ApiError>)> {
    if !valid_device_id(&recipient_device_id) {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(ApiError {
                error: "invalid device_id",
            }),
        ));
    }
    if recipient_device_id != auth.device_id {
        return Err((
            StatusCode::FORBIDDEN,
            Json(ApiError {
                error: "device may only act as itself",
            }),
        ));
    }
    sqlx::query("DELETE FROM relay_signals WHERE expires_at <= now()")
        .execute(&state.pool)
        .await
        .map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ApiError {
                    error: "database unavailable",
                }),
            )
        })?;
    let rows = sqlx::query(
        r#"SELECT signal_id, sender_device_id, kind, payload, created_at::text AS created_at
           FROM relay_signals
           WHERE recipient_device_id = $1
           ORDER BY signal_id
           LIMIT 100"#,
    )
    .bind(&recipient_device_id)
    .fetch_all(&state.pool)
    .await
    .map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(ApiError {
                error: "database unavailable",
            }),
        )
    })?;

    use sqlx::Row;
    let records = rows
        .into_iter()
        .map(|row| SignalRecord {
            signal_id: row.try_get("signal_id").unwrap_or_default(),
            sender_device_id: row.try_get("sender_device_id").unwrap_or_default(),
            kind: row.try_get("kind").unwrap_or_default(),
            payload: row
                .try_get("payload")
                .unwrap_or_else(|_| serde_json::json!({})),
            created_at: row.try_get("created_at").unwrap_or_default(),
        })
        .collect();
    Ok(Json(records))
}

async fn acknowledge_signal(
    auth: AuthDevice,
    State(state): State<AppState>,
    Path((recipient_device_id, signal_id)): Path<(String, i64)>,
) -> Result<StatusCode, (StatusCode, Json<ApiError>)> {
    if !valid_device_id(&recipient_device_id) {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(ApiError {
                error: "invalid device_id",
            }),
        ));
    }
    if recipient_device_id != auth.device_id {
        return Err((
            StatusCode::FORBIDDEN,
            Json(ApiError {
                error: "device may only act as itself",
            }),
        ));
    }
    let result =
        sqlx::query("DELETE FROM relay_signals WHERE recipient_device_id = $1 AND signal_id = $2")
            .bind(&recipient_device_id)
            .bind(signal_id)
            .execute(&state.pool)
            .await
            .map_err(|_| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(ApiError {
                        error: "database unavailable",
                    }),
                )
            })?;
    if result.rows_affected() == 0 {
        return Err((
            StatusCode::NOT_FOUND,
            Json(ApiError {
                error: "signal not found",
            }),
        ));
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn list_plans(
    State(state): State<AppState>,
) -> Result<Json<Vec<PlanRecord>>, (StatusCode, Json<ApiError>)> {
    let rows = sqlx::query(
        r#"SELECT id, limits_json, active
           FROM billing_plans
           WHERE active = TRUE
           ORDER BY id"#,
    )
    .fetch_all(&state.pool)
    .await
    .map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(ApiError {
                error: "database unavailable",
            }),
        )
    })?;
    use sqlx::Row;
    let plans = rows
        .into_iter()
        .map(|row| PlanRecord {
            id: row.try_get("id").unwrap_or_default(),
            limits: row
                .try_get("limits_json")
                .unwrap_or_else(|_| serde_json::json!({})),
            active: row.try_get("active").unwrap_or(false),
        })
        .collect();
    Ok(Json(plans))
}

pub(crate) fn decode_share_id(share_id: &str) -> Option<Vec<u8>> {
    if share_id.len() != 32
        || !share_id
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return None;
    }
    (0..32)
        .step_by(2)
        .map(|index| u8::from_str_radix(&share_id[index..index + 2], 16).ok())
        .collect()
}

async fn liveness() -> Json<HealthStatus> {
    Json(HealthStatus { status: "ok" })
}

async fn readiness(State(state): State<AppState>) -> (StatusCode, Json<HealthStatus>) {
    state
        .metrics
        .readiness_checks
        .fetch_add(1, Ordering::Relaxed);
    match sqlx::query("SELECT 1").execute(&state.pool).await {
        Ok(_) => (StatusCode::OK, Json(HealthStatus { status: "ready" })),
        Err(error) => {
            state
                .metrics
                .readiness_failures
                .fetch_add(1, Ordering::Relaxed);
            tracing::error!(%error, "database readiness check failed");
            (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(HealthStatus {
                    status: "unavailable",
                }),
            )
        }
    }
}

async fn metrics_handler(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
) -> Response {
    if let Some(token) = &state.metrics_token {
        let presented = headers
            .get(axum::http::header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("Bearer "))
            .unwrap_or_default();
        if !production::token_matches(token, presented) {
            return Response::builder()
                .status(StatusCode::UNAUTHORIZED)
                .header(axum::http::header::WWW_AUTHENTICATE, "Bearer")
                .body(Body::from("metrics need the operator's token\n"))
                .unwrap();
        }
    }
    Response::builder()
        .header("content-type", "text/plain; version=0.0.4")
        .body(Body::from(state.metrics.prometheus()))
        .unwrap()
}

pub async fn migrate(pool: &PgPool) -> Result<(), sqlx::migrate::MigrateError> {
    sqlx::migrate!("./migrations").run(pool).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, http::Request};
    use tower::ServiceExt;

    #[tokio::test]
    async fn metrics_need_the_token_when_one_is_set() {
        let pool = PgPool::connect_lazy("postgres://sharely:sharely@127.0.0.1/sharely").unwrap();
        let token = "a-metrics-token-of-at-least-32-characters";
        let app = router(AppState::new(pool.clone()).with_metrics_token(token));
        let status = |authorization: Option<String>| {
            let app = app.clone();
            async move {
                let mut request = Request::builder().uri("/metrics");
                if let Some(value) = authorization {
                    request = request.header("authorization", value);
                }
                app.oneshot(request.body(Body::empty()).unwrap())
                    .await
                    .unwrap()
                    .status()
            }
        };
        assert_eq!(status(None).await, StatusCode::UNAUTHORIZED);
        assert_eq!(
            status(Some("Bearer wrong".into())).await,
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(status(Some(token.into())).await, StatusCode::UNAUTHORIZED);
        assert_eq!(
            status(Some(format!("Bearer {token}"))).await,
            StatusCode::OK
        );

        // Without a token they stay open, as before.
        let open = router(AppState::new(pool))
            .oneshot(Request::get("/metrics").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(open.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn liveness_does_not_depend_on_database() {
        let pool = PgPool::connect_lazy("postgres://sharely:sharely@127.0.0.1/sharely").unwrap();
        let response = router(AppState::new(pool))
            .oneshot(
                Request::builder()
                    .uri("/healthz")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK);
    }

    #[test]
    fn device_ids_must_be_lowercase_hex() {
        assert!(valid_device_id("0123456789abcdef0123456789abcdef"));
        assert!(!valid_device_id("0123456789ABCDEF0123456789abcdef"));
        assert!(!valid_device_id("short"));
    }

    #[test]
    fn presence_ttl_is_bounded() {
        let default_request = PresenceRequest {
            relay_url: None,
            endpoints: Vec::new(),
            ttl_seconds: None,
        };
        assert_eq!(ttl_seconds(&default_request).unwrap(), 300);

        let invalid_request = PresenceRequest {
            relay_url: None,
            endpoints: Vec::new(),
            ttl_seconds: Some(5),
        };
        assert!(ttl_seconds(&invalid_request).is_err());
    }

    #[test]
    fn presence_urls_must_be_http() {
        assert!(valid_relay_url(&None));
        assert!(valid_relay_url(&Some(
            "https://relay.example.com".to_string()
        )));
        assert!(!valid_relay_url(&Some("relay.example.com".to_string())));
    }

    #[test]
    fn presence_endpoints_are_bounded() {
        assert!(valid_endpoints(&["udp://192.0.2.1:46821".to_string()]));
        assert!(!valid_endpoints(&["x".repeat(2049)]));
    }

    #[test]
    fn mailbox_share_ids_must_be_lowercase_hex() {
        assert_eq!(
            decode_share_id("0123456789abcdef0123456789abcdef")
                .unwrap()
                .len(),
            16
        );
        assert!(decode_share_id("0123456789ABCDEF0123456789abcdef").is_none());
        assert!(decode_share_id("short").is_none());
    }

    #[test]
    fn prometheus_metrics_include_health_counters() {
        let metrics = ServerMetrics::default();
        metrics.requests.store(3, Ordering::Relaxed);
        metrics.responses_2xx.store(2, Ordering::Relaxed);
        metrics.responses_5xx.store(1, Ordering::Relaxed);
        metrics.readiness_checks.store(4, Ordering::Relaxed);
        metrics.readiness_failures.store(1, Ordering::Relaxed);
        let text = metrics.prometheus();
        assert!(text.contains("sharely_http_requests_total 3"));
        assert!(text.contains("sharely_http_responses_total{class=\"2xx\"} 2"));
        assert!(text.contains("sharely_readiness_failures_total 1"));
    }
}
