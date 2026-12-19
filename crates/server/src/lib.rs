use axum::{
    Json, Router,
    body::{Body, Bytes},
    extract::{Path, State},
    http::{Request, StatusCode},
    middleware::{Next, from_fn_with_state},
    response::Response,
    routing::{delete, get, post, put},
};
pub mod accounts;
pub mod payments;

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
    payments: payments::PaymentConfig,
}

impl AppState {
    pub fn new(pool: PgPool) -> Self {
        Self {
            pool,
            metrics: Arc::new(ServerMetrics::default()),
            payments: payments::PaymentConfig::default(),
        }
    }

    /// Payment verification settings. Without them purchases and webhooks are refused.
    pub fn with_payments(mut self, payments: payments::PaymentConfig) -> Self {
        self.payments = payments;
        self
    }
}

#[derive(Serialize)]
struct HealthStatus {
    status: &'static str,
}

pub fn router(state: AppState) -> Router {
    let metrics = state.metrics.clone();
    Router::new()
        .route("/healthz", get(liveness))
        .route("/readyz", get(readiness))
        .route("/metrics", get(metrics_handler))
        .route("/v1/accounts", post(accounts::create_account))
        .route(
            "/v1/accounts/{user_id}/chain",
            get(accounts::get_chain).put(accounts::update_chain),
        )
        .route("/v1/auth/challenge", post(accounts::create_challenge))
        .route("/v1/auth/token", post(accounts::issue_token))
        .route("/billing/plans", get(list_plans))
        .route("/billing/entitlement", get(get_entitlement))
        .route("/billing/purchases", post(submit_purchase))
        .route("/billing/checkout-session", post(create_checkout_session))
        .route("/billing/portal-session", post(create_portal_session))
        .route("/webhooks/{provider}", post(receive_provider_webhook))
        .route(
            "/v1/mailbox/shares/{share_id}",
            put(create_mailbox_share)
                .get(get_mailbox_share)
                .delete(delete_mailbox_share),
        )
        .route(
            "/v1/mailbox/shares/{share_id}/chunks/{chunk_index}",
            put(upload_mailbox_chunk).get(download_mailbox_chunk),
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
}

pub trait PaymentProvider: Send + Sync {
    fn provider_id(&self) -> &'static str;
    fn verify_purchase(&self, token: &str) -> Result<String, String>;
    fn checkout_url(&self, user_id: &str) -> Result<String, String>;
    fn portal_url(&self, user_id: &str) -> Result<String, String>;
}

#[derive(Default)]
pub struct ConfiguredPaymentProvider;

impl PaymentProvider for ConfiguredPaymentProvider {
    fn provider_id(&self) -> &'static str {
        "checkout"
    }
    fn verify_purchase(&self, token: &str) -> Result<String, String> {
        if token.len() < 8 || token.len() > 4096 {
            Err("invalid purchase token".into())
        } else {
            Ok("paid".into())
        }
    }
    fn checkout_url(&self, user_id: &str) -> Result<String, String> {
        if user_id.is_empty() {
            return Err("user_id is required".into());
        }
        Ok(format!(
            "https://checkout.example/subscribe?account={user_id}"
        ))
    }
    fn portal_url(&self, user_id: &str) -> Result<String, String> {
        if user_id.is_empty() {
            return Err("user_id is required".into());
        }
        Ok(format!("https://checkout.example/portal?account={user_id}"))
    }
}

#[derive(Debug, Deserialize)]
pub struct PurchaseRequest {
    pub provider: String,
    pub token: String,
}

#[derive(Debug, Deserialize)]
pub struct CheckoutRequest {
    pub user_id: String,
}

#[derive(Debug, Serialize)]
pub struct PaymentUrlRecord {
    pub url: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProviderEventAction {
    Activate,
    Downgrade,
}

fn provider_event_action(payload: &serde_json::Value) -> Option<ProviderEventAction> {
    let event_type = payload
        .get("event_type")
        .or_else(|| payload.get("type"))
        .and_then(serde_json::Value::as_str)?
        .to_ascii_lowercase();

    match event_type.as_str() {
        "active" | "purchase" | "renew" | "renewed" | "subscription_renewed" => {
            Some(ProviderEventAction::Activate)
        }
        "cancel"
        | "cancelled"
        | "canceled"
        | "expired"
        | "refund"
        | "chargeback"
        | "subscription_cancelled" => Some(ProviderEventAction::Downgrade),
        _ => None,
    }
}

fn required_provider_event_string(payload: &serde_json::Value, field: &str) -> Option<String> {
    payload
        .get(field)
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty() && value.len() <= 256)
        .map(str::to_owned)
}

#[derive(Debug, Deserialize)]
pub struct MailboxShareRequest {
    pub size_bytes: u64,
    pub expires_days: Option<u32>,
}

#[derive(Debug, Serialize)]
pub struct MailboxShareRecord {
    pub share_id: String,
    pub owner_id: String,
    pub size_bytes: i64,
    pub expires_at: String,
}

pub trait EntitlementService {
    fn limits_for(&self, plan_id: &str) -> Option<serde_json::Value>;
}

#[derive(Debug, Clone, Copy)]
struct MailboxLimits {
    mailbox_share_bytes: u64,
    mailbox_quota_bytes: u64,
    share_expiry_days: u32,
}

async fn mailbox_limits_for_owner(
    pool: &PgPool,
    owner_id: &str,
) -> Result<MailboxLimits, sqlx::Error> {
    let limits = sqlx::query_scalar::<_, serde_json::Value>(
        r#"SELECT p.limits_json
           FROM billing_entitlements e
           JOIN billing_plans p ON p.id = e.plan_id
           WHERE e.user_id = $1
             AND p.active = TRUE
             AND (e.valid_until IS NULL OR e.valid_until > now())"#,
    )
    .bind(owner_id)
    .fetch_optional(pool)
    .await?
    .unwrap_or_else(|| {
        // The database migration seeds this plan; a missing row is handled as
        // the conservative 2 GB / 5 GB / 7-day free limits below.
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

async fn get_entitlement(
    State(state): State<AppState>,
    auth: AuthDevice,
) -> Result<Json<EntitlementRecord>, (StatusCode, Json<ApiError>)> {
    let plan_id = match Some(auth.user_id.clone()) {
        Some(user_id) if !user_id.is_empty() => {
            let row = sqlx::query(
                r#"SELECT e.plan_id, p.limits_json, e.valid_until::text AS valid_until
                   FROM billing_entitlements e
                   JOIN billing_plans p ON p.id = e.plan_id
                   WHERE e.user_id = $1
                     AND p.active = TRUE
                     AND (e.valid_until IS NULL OR e.valid_until > now())"#,
            )
            .bind(&user_id)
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
            row.map(|row| {
                use sqlx::Row;
                (
                    row.try_get::<String, _>("plan_id")
                        .unwrap_or_else(|_| "free".into()),
                    row.try_get::<serde_json::Value, _>("limits_json")
                        .unwrap_or_else(|_| serde_json::json!({})),
                    row.try_get::<Option<String>, _>("valid_until")
                        .unwrap_or(None),
                )
            })
        }
        _ => None,
    };

    let (plan_id, limits, valid_until) = match plan_id {
        Some((plan_id, limits, valid_until)) => (plan_id, limits, valid_until),
        None => {
            let limits = sqlx::query_scalar::<_, serde_json::Value>(
                "SELECT limits_json FROM billing_plans WHERE id = 'free' AND active = TRUE",
            )
            .fetch_optional(&state.pool)
            .await
            .map_err(|_| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(ApiError {
                        error: "database unavailable",
                    }),
                )
            })?
            .unwrap_or_else(|| serde_json::json!({}));
            ("free".into(), limits, None)
        }
    };
    Ok(Json(EntitlementRecord {
        plan_id,
        limits,
        valid_until,
    }))
}

fn decode_share_id(share_id: &str) -> Option<Vec<u8>> {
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

async fn create_mailbox_share(
    auth: AuthDevice,
    State(state): State<AppState>,
    Path(share_id): Path<String>,
    Json(request): Json<MailboxShareRequest>,
) -> Result<(StatusCode, Json<MailboxShareRecord>), (StatusCode, Json<ApiError>)> {
    let share_id_bytes = decode_share_id(&share_id).ok_or({
        (
            StatusCode::BAD_REQUEST,
            Json(ApiError {
                error: "invalid share_id",
            }),
        )
    })?;
    if auth.user_id.is_empty() || auth.user_id.len() > 128 {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(ApiError {
                error: "invalid owner_id",
            }),
        ));
    }
    let limits = mailbox_limits_for_owner(&state.pool, &auth.user_id)
        .await
        .map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ApiError {
                    error: "database unavailable",
                }),
            )
        })?;
    if request.size_bytes > limits.mailbox_share_bytes {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(ApiError {
                error: "mailbox share is too large",
            }),
        ));
    }
    let size_bytes = i64::try_from(request.size_bytes).map_err(|_| {
        (
            StatusCode::BAD_REQUEST,
            Json(ApiError {
                error: "invalid size_bytes",
            }),
        )
    })?;
    let expires_days = request
        .expires_days
        .unwrap_or(limits.share_expiry_days)
        .clamp(1, limits.share_expiry_days);

    sqlx::query("DELETE FROM mailbox_shares WHERE expires_at <= now()")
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

    let quota_used: i64 = sqlx::query_scalar(
        "SELECT COALESCE(SUM(size_bytes), 0)::BIGINT FROM mailbox_shares WHERE owner_id = $1",
    )
    .bind(&auth.user_id)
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
    if quota_used.saturating_add(size_bytes) > limits.mailbox_quota_bytes as i64 {
        return Err((
            StatusCode::PAYMENT_REQUIRED,
            Json(ApiError {
                error: "mailbox quota exceeded",
            }),
        ));
    }

    let row = sqlx::query(
        r#"INSERT INTO mailbox_shares (share_id, owner_id, size_bytes, expires_at)
           VALUES ($1, $2, $3, now() + ($4 * interval '1 day'))
           RETURNING expires_at::text AS expires_at"#,
    )
    .bind(&share_id_bytes)
    .bind(&auth.user_id)
    .bind(size_bytes)
    .bind(i64::from(expires_days))
    .fetch_one(&state.pool)
    .await
    .map_err(|_| {
        (
            StatusCode::CONFLICT,
            Json(ApiError {
                error: "share already exists",
            }),
        )
    })?;
    use sqlx::Row;
    let expires_at = row.try_get("expires_at").unwrap_or_default();
    Ok((
        StatusCode::CREATED,
        Json(MailboxShareRecord {
            share_id,
            owner_id: auth.user_id.clone(),
            size_bytes,
            expires_at,
        }),
    ))
}

async fn get_mailbox_share(
    _auth: AuthDevice,
    State(state): State<AppState>,
    Path(share_id): Path<String>,
) -> Result<Json<MailboxShareRecord>, (StatusCode, Json<ApiError>)> {
    let share_id_bytes = decode_share_id(&share_id).ok_or({
        (
            StatusCode::BAD_REQUEST,
            Json(ApiError {
                error: "invalid share_id",
            }),
        )
    })?;
    let row = sqlx::query(
        r#"SELECT owner_id, size_bytes, expires_at::text AS expires_at
           FROM mailbox_shares
           WHERE share_id = $1 AND expires_at > now()"#,
    )
    .bind(&share_id_bytes)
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
    use sqlx::Row;
    match row {
        Some(row) => Ok(Json(MailboxShareRecord {
            share_id,
            owner_id: row.try_get("owner_id").unwrap_or_default(),
            size_bytes: row.try_get("size_bytes").unwrap_or_default(),
            expires_at: row.try_get("expires_at").unwrap_or_default(),
        })),
        None => Err((
            StatusCode::NOT_FOUND,
            Json(ApiError {
                error: "share not found",
            }),
        )),
    }
}

async fn delete_mailbox_share(
    auth: AuthDevice,
    State(state): State<AppState>,
    Path(share_id): Path<String>,
) -> Result<StatusCode, (StatusCode, Json<ApiError>)> {
    let share_id_bytes = decode_share_id(&share_id).ok_or({
        (
            StatusCode::BAD_REQUEST,
            Json(ApiError {
                error: "invalid share_id",
            }),
        )
    })?;
    let result = sqlx::query("DELETE FROM mailbox_shares WHERE share_id = $1 AND owner_id = $2")
        .bind(&share_id_bytes)
        .bind(&auth.user_id)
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
                error: "share not found",
            }),
        ));
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn upload_mailbox_chunk(
    auth: AuthDevice,
    State(state): State<AppState>,
    Path((share_id, chunk_index)): Path<(String, u32)>,
    bytes: Bytes,
) -> Result<StatusCode, (StatusCode, Json<ApiError>)> {
    let share_id_bytes = decode_share_id(&share_id).ok_or({
        (
            StatusCode::BAD_REQUEST,
            Json(ApiError {
                error: "invalid share_id",
            }),
        )
    })?;
    if bytes.len() > 16 * 1024 * 1024 {
        return Err((
            StatusCode::PAYLOAD_TOO_LARGE,
            Json(ApiError {
                error: "chunk is too large",
            }),
        ));
    }
    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM mailbox_shares WHERE share_id = $1 AND owner_id = $2 AND expires_at > now())",
    )
    .bind(&share_id_bytes)
    .bind(&auth.user_id)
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
    if !exists {
        return Err((
            StatusCode::NOT_FOUND,
            Json(ApiError {
                error: "share not found",
            }),
        ));
    }
    sqlx::query(
        r#"INSERT INTO mailbox_chunks (share_id, chunk_index, ciphertext)
           VALUES ($1, $2, $3)
           ON CONFLICT (share_id, chunk_index) DO UPDATE SET ciphertext = EXCLUDED.ciphertext"#,
    )
    .bind(&share_id_bytes)
    .bind(i64::from(chunk_index))
    .bind(bytes.as_ref())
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

async fn download_mailbox_chunk(
    _auth: AuthDevice,
    State(state): State<AppState>,
    Path((share_id, chunk_index)): Path<(String, u32)>,
) -> Result<Bytes, (StatusCode, Json<ApiError>)> {
    let share_id_bytes = decode_share_id(&share_id).ok_or({
        (
            StatusCode::BAD_REQUEST,
            Json(ApiError {
                error: "invalid share_id",
            }),
        )
    })?;
    let ciphertext: Option<Vec<u8>> = sqlx::query_scalar(
        r#"SELECT c.ciphertext
           FROM mailbox_chunks c
           JOIN mailbox_shares s ON s.share_id = c.share_id
           WHERE c.share_id = $1 AND c.chunk_index = $2 AND s.expires_at > now()"#,
    )
    .bind(&share_id_bytes)
    .bind(i64::from(chunk_index))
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
    ciphertext.map(Bytes::from).ok_or((
        StatusCode::NOT_FOUND,
        Json(ApiError {
            error: "chunk not found",
        }),
    ))
}

fn valid_payment_provider(provider: &str) -> bool {
    matches!(provider, "storekit" | "play" | "checkout")
}

async fn submit_purchase(
    auth: AuthDevice,
    State(state): State<AppState>,
    Json(request): Json<PurchaseRequest>,
) -> Result<(StatusCode, Json<EntitlementRecord>), (StatusCode, Json<ApiError>)> {
    if !valid_payment_provider(&request.provider) {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(ApiError {
                error: "invalid payment provider",
            }),
        ));
    }
    if request.token.len() < 8 || request.token.len() > 4096 {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(ApiError {
                error: "invalid purchase request",
            }),
        ));
    }
    if !payments::purchases_allowed(&state.payments) {
        return Err((
            StatusCode::SERVICE_UNAVAILABLE,
            Json(ApiError {
                error: "purchase verification is not configured",
            }),
        ));
    }

    let plan_id = ConfiguredPaymentProvider
        .verify_purchase(&request.token)
        .map_err(|_| {
            (
                StatusCode::BAD_REQUEST,
                Json(ApiError {
                    error: "invalid purchase",
                }),
            )
        })?;

    sqlx::query(
        r#"INSERT INTO billing_subscriptions
           (user_id, provider, provider_ref, plan_id, state, period_end)
           VALUES ($1, $2, $3, 'paid', 'active', now() + interval '30 days')
           ON CONFLICT (provider, provider_ref) DO UPDATE
           SET user_id = EXCLUDED.user_id,
               plan_id = EXCLUDED.plan_id,
               state = 'active',
               period_end = now() + interval '30 days'"#,
    )
    .bind(&auth.user_id)
    .bind(&request.provider)
    .bind(&request.token)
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
        r#"INSERT INTO billing_entitlements (user_id, plan_id, valid_until, source_subscription)
           VALUES ($1, $2, now() + interval '30 days', $3)
           ON CONFLICT (user_id) DO UPDATE
           SET plan_id = EXCLUDED.plan_id,
               valid_until = EXCLUDED.valid_until,
               source_subscription = EXCLUDED.source_subscription,
               updated_at = now()"#,
    )
    .bind(&auth.user_id)
    .bind(&plan_id)
    .bind(&request.token)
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

    let limits = sqlx::query_scalar::<_, serde_json::Value>(
        "SELECT limits_json FROM billing_plans WHERE id = $1",
    )
    .bind(&plan_id)
    .fetch_optional(&state.pool)
    .await
    .ok()
    .flatten()
    .unwrap_or_else(|| serde_json::json!({}));

    Ok((
        StatusCode::OK,
        Json(EntitlementRecord {
            plan_id,
            limits,
            valid_until: None,
        }),
    ))
}

async fn create_checkout_session(
    auth: AuthDevice,
) -> Result<Json<PaymentUrlRecord>, (StatusCode, Json<ApiError>)> {
    let url = ConfiguredPaymentProvider
        .checkout_url(&auth.user_id)
        .map_err(|_| {
            (
                StatusCode::BAD_REQUEST,
                Json(ApiError {
                    error: "invalid checkout request",
                }),
            )
        })?;
    Ok(Json(PaymentUrlRecord { url }))
}

async fn create_portal_session(
    auth: AuthDevice,
) -> Result<Json<PaymentUrlRecord>, (StatusCode, Json<ApiError>)> {
    let url = ConfiguredPaymentProvider
        .portal_url(&auth.user_id)
        .map_err(|_| {
            (
                StatusCode::BAD_REQUEST,
                Json(ApiError {
                    error: "invalid portal request",
                }),
            )
        })?;
    Ok(Json(PaymentUrlRecord { url }))
}

async fn receive_provider_webhook(
    State(state): State<AppState>,
    Path(provider): Path<String>,
    headers: axum::http::HeaderMap,
    body: Bytes,
) -> Result<StatusCode, (StatusCode, Json<ApiError>)> {
    if !valid_payment_provider(&provider) {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(ApiError {
                error: "invalid payment provider",
            }),
        ));
    }
    let signature = headers
        .get(payments::SIGNATURE_HEADER)
        .and_then(|value| value.to_str().ok());
    let now_unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as i64)
        .unwrap_or_default();
    match payments::check_webhook(&state.payments, &provider, signature, &body, now_unix) {
        payments::WebhookCheck::Verified | payments::WebhookCheck::Sandbox => {}
        payments::WebhookCheck::BadSignature => {
            return Err((
                StatusCode::UNAUTHORIZED,
                Json(ApiError {
                    error: "invalid webhook signature",
                }),
            ));
        }
        payments::WebhookCheck::NotConfigured => {
            return Err((
                StatusCode::SERVICE_UNAVAILABLE,
                Json(ApiError {
                    error: "webhook verification is not configured",
                }),
            ));
        }
    }
    let payload: serde_json::Value = serde_json::from_slice(&body).map_err(|_| {
        (
            StatusCode::BAD_REQUEST,
            Json(ApiError {
                error: "webhook body must be JSON",
            }),
        )
    })?;
    let event_id = payload
        .get("event_id")
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned)
        .filter(|event_id| !event_id.is_empty() && event_id.len() <= 256)
        .ok_or({
            (
                StatusCode::BAD_REQUEST,
                Json(ApiError {
                    error: "event_id is required",
                }),
            )
        })?;

    let inserted = sqlx::query(
        r#"INSERT INTO billing_provider_events (provider, event_id, payload)
           VALUES ($1, $2, $3)
           ON CONFLICT (provider, event_id) DO NOTHING"#,
    )
    .bind(&provider)
    .bind(&event_id)
    .bind(&payload)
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
    if inserted.rows_affected() == 1 {
        apply_provider_event(&state.pool, &provider, &payload).await?;
        sqlx::query(
            "UPDATE billing_provider_events SET processed_at = now()
             WHERE provider = $1 AND event_id = $2",
        )
        .bind(&provider)
        .bind(&event_id)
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
    }
    Ok(StatusCode::ACCEPTED)
}

async fn apply_provider_event(
    pool: &PgPool,
    provider: &str,
    payload: &serde_json::Value,
) -> Result<(), (StatusCode, Json<ApiError>)> {
    let action = provider_event_action(payload).ok_or((
        StatusCode::BAD_REQUEST,
        Json(ApiError {
            error: "unsupported event type",
        }),
    ))?;
    let user_id = required_provider_event_string(payload, "user_id").ok_or((
        StatusCode::BAD_REQUEST,
        Json(ApiError {
            error: "user_id is required",
        }),
    ))?;
    let provider_ref = required_provider_event_string(payload, "provider_ref").ok_or((
        StatusCode::BAD_REQUEST,
        Json(ApiError {
            error: "provider_ref is required",
        }),
    ))?;
    let period_end = payload
        .get("period_end")
        .and_then(serde_json::Value::as_str)
        .filter(|value| !value.is_empty());

    let mut transaction = pool.begin().await.map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(ApiError {
                error: "database unavailable",
            }),
        )
    })?;

    match action {
        ProviderEventAction::Activate => {
            sqlx::query(
                r#"INSERT INTO billing_subscriptions
                   (user_id, provider, provider_ref, plan_id, state, period_end)
                   VALUES ($1, $2, $3, 'paid', 'active',
                           CASE WHEN $4::text IS NULL THEN now() + interval '30 days'
                                ELSE CAST($4::text AS timestamptz) END)
                   ON CONFLICT (provider, provider_ref) DO UPDATE
                   SET user_id = EXCLUDED.user_id,
                       plan_id = 'paid',
                       state = 'active',
                       period_end = EXCLUDED.period_end"#,
            )
            .bind(&user_id)
            .bind(provider)
            .bind(&provider_ref)
            .bind(period_end)
            .execute(&mut *transaction)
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
                r#"INSERT INTO billing_entitlements
                   (user_id, plan_id, valid_until, source_subscription)
                   VALUES ($1, 'paid',
                           CASE WHEN $2::text IS NULL THEN now() + interval '30 days'
                                ELSE CAST($2::text AS timestamptz) END,
                           $3)
                   ON CONFLICT (user_id) DO UPDATE
                   SET plan_id = 'paid',
                       valid_until = EXCLUDED.valid_until,
                       source_subscription = EXCLUDED.source_subscription,
                       updated_at = now()"#,
            )
            .bind(&user_id)
            .bind(period_end)
            .bind(&provider_ref)
            .execute(&mut *transaction)
            .await
            .map_err(|_| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(ApiError {
                        error: "database unavailable",
                    }),
                )
            })?;
        }
        ProviderEventAction::Downgrade => {
            sqlx::query(
                r#"INSERT INTO billing_subscriptions
                   (user_id, provider, provider_ref, plan_id, state, period_end)
                   VALUES ($1, $2, $3, 'free', 'cancelled',
                           CASE WHEN $4::text IS NULL THEN now()
                                ELSE CAST($4::text AS timestamptz) END)
                   ON CONFLICT (provider, provider_ref) DO UPDATE
                   SET user_id = EXCLUDED.user_id,
                       plan_id = 'free',
                       state = 'cancelled',
                       period_end = EXCLUDED.period_end"#,
            )
            .bind(&user_id)
            .bind(provider)
            .bind(&provider_ref)
            .bind(period_end)
            .execute(&mut *transaction)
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
                r#"INSERT INTO billing_entitlements
                   (user_id, plan_id, valid_until, source_subscription)
                   VALUES ($1, 'free', now(), $2)
                   ON CONFLICT (user_id) DO UPDATE
                   SET plan_id = 'free',
                       valid_until = now(),
                       source_subscription = EXCLUDED.source_subscription,
                       updated_at = now()"#,
            )
            .bind(&user_id)
            .bind(&provider_ref)
            .execute(&mut *transaction)
            .await
            .map_err(|_| {
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(ApiError {
                        error: "database unavailable",
                    }),
                )
            })?;
        }
    }

    transaction.commit().await.map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(ApiError {
                error: "database unavailable",
            }),
        )
    })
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

async fn metrics_handler(State(state): State<AppState>) -> Response {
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
    fn payment_provider_names_are_bounded() {
        assert!(valid_payment_provider("storekit"));
        assert!(valid_payment_provider("play"));
        assert!(valid_payment_provider("checkout"));
        assert!(!valid_payment_provider("unknown"));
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

    #[test]
    fn sandbox_payment_reconciliation_actions_are_deterministic() {
        let renew: serde_json::Value =
            serde_json::from_slice(include_bytes!("../tests/fixtures/payment-renew.json")).unwrap();
        let cancel: serde_json::Value =
            serde_json::from_slice(include_bytes!("../tests/fixtures/payment-cancel.json"))
                .unwrap();
        let refund: serde_json::Value =
            serde_json::from_slice(include_bytes!("../tests/fixtures/payment-refund.json"))
                .unwrap();
        let chargeback: serde_json::Value =
            serde_json::from_slice(include_bytes!("../tests/fixtures/payment-chargeback.json"))
                .unwrap();

        assert_eq!(
            provider_event_action(&renew),
            Some(ProviderEventAction::Activate)
        );
        assert_eq!(
            provider_event_action(&cancel),
            Some(ProviderEventAction::Downgrade)
        );
        assert_eq!(
            provider_event_action(&refund),
            Some(ProviderEventAction::Downgrade)
        );
        assert_eq!(
            provider_event_action(&chargeback),
            Some(ProviderEventAction::Downgrade)
        );
        assert_eq!(provider_event_action(&renew), provider_event_action(&renew));
    }
}
