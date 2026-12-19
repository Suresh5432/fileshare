use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{delete, get, post, put},
};
use serde::Deserialize;
use serde::Serialize;
use sqlx::PgPool;

#[derive(Clone)]
pub struct AppState {
    pool: PgPool,
}

impl AppState {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[derive(Serialize)]
struct HealthStatus {
    status: &'static str,
}

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(liveness))
        .route("/readyz", get(readiness))
        .route("/billing/plans", get(list_plans))
        .route("/billing/entitlement", get(get_entitlement))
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

pub trait EntitlementService {
    fn limits_for(&self, plan_id: &str) -> Option<serde_json::Value>;
}

#[derive(Debug, Serialize)]
struct PresenceRecord {
    device_id: String,
    relay_url: Option<String>,
    endpoints: serde_json::Value,
}

#[derive(Debug, Deserialize)]
pub struct SignalRequest {
    sender_device_id: String,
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
struct ApiError {
    error: &'static str,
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
    State(state): State<AppState>,
    Path(recipient_device_id): Path<String>,
    Json(request): Json<SignalRequest>,
) -> Result<(StatusCode, Json<serde_json::Value>), (StatusCode, Json<ApiError>)> {
    if !valid_device_id(&recipient_device_id) || !valid_device_id(&request.sender_device_id) {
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
    .bind(&request.sender_device_id)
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

#[derive(Debug, Deserialize)]
struct EntitlementQuery {
    user_id: Option<String>,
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
    Query(query): Query<EntitlementQuery>,
) -> Result<Json<EntitlementRecord>, (StatusCode, Json<ApiError>)> {
    let plan_id = match query.user_id {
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

async fn liveness() -> Json<HealthStatus> {
    Json(HealthStatus { status: "ok" })
}

async fn readiness(State(state): State<AppState>) -> (StatusCode, Json<HealthStatus>) {
    match sqlx::query("SELECT 1").execute(&state.pool).await {
        Ok(_) => (StatusCode::OK, Json(HealthStatus { status: "ready" })),
        Err(error) => {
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
        assert!(!valid_endpoints(&vec!["x".repeat(2049)]));
    }
}
