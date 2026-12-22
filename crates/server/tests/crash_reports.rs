//! Crash report endpoint against the real server and PostgreSQL.
//!
//! Set TEST_DATABASE_URL to run; without it the tests print a note and pass.

mod common;

use axum::{Router, http::Method, http::StatusCode};
use common::{app_with_pool, call, login, new_account, unix_now};
use crypto::chain::verify_chain;
use crypto::keys::DeviceKeys;
use serde_json::{Value, json};
use sharely_server::payments::PaymentConfig;
use sharely_server::{accounts::hex, workers};
use sqlx::{PgPool, Row};

struct SignedIn {
    app: Router,
    pool: PgPool,
    token: String,
    user_id: String,
    device_id: String,
}

async fn signed_in() -> Option<SignedIn> {
    let (app, pool) = app_with_pool(PaymentConfig::default()).await?;
    let keys = DeviceKeys::generate();
    let chain = new_account(&app, &keys).await;
    let (status, token) = login(&app, &keys).await;
    assert_eq!(status, StatusCode::OK, "{token:?}");
    let user_id = verify_chain(&chain).unwrap().user_id;
    Some(SignedIn {
        app,
        pool,
        token: token.expect("bearer token"),
        user_id: hex(&user_id),
        device_id: hex(&keys.public().device_id()),
    })
}

impl SignedIn {
    fn report(&self, occurred_at: Value) -> Value {
        json!({
            "app": "android",
            "version": "0.1.0",
            "message": "java.lang.IllegalStateException",
            "stack": "java.lang.IllegalStateException\n  at dev.sharely.android.MainActivity.onCreate(MainActivity.kt:42)",
            "occurred_at": occurred_at,
        })
    }

    async fn count(&self) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM crash_reports WHERE user_id = decode($1, 'hex')")
            .bind(&self.user_id)
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }
}

#[tokio::test]
async fn a_report_needs_a_device_token() {
    let Some(fixture) = signed_in().await else {
        return;
    };
    let report = fixture.report(json!(unix_now()));
    let (status, body) = call(
        &fixture.app,
        Method::POST,
        "/v1/crash-reports",
        None,
        Some(report.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
    let (status, body) = call(
        &fixture.app,
        Method::POST,
        "/v1/crash-reports",
        Some("00".repeat(32).as_str()),
        Some(report),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
    assert_eq!(fixture.count().await, 0);
}

#[tokio::test]
async fn a_report_is_stored_for_the_authenticated_account_and_device() {
    let Some(fixture) = signed_in().await else {
        return;
    };
    let seconds = unix_now() - 60;
    let (status, body) = call(
        &fixture.app,
        Method::POST,
        "/v1/crash-reports",
        Some(&fixture.token),
        Some(fixture.report(json!("2026-12-20T10:00:00Z"))),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let (status, body) = call(
        &fixture.app,
        Method::POST,
        "/v1/crash-reports",
        Some(&fixture.token),
        Some(fixture.report(json!(seconds))),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");

    let rows = sqlx::query(
        "SELECT encode(user_id, 'hex') AS user_id, encode(device_id, 'hex') AS device_id,
                app, version, message, stack,
                extract(epoch FROM occurred_at)::bigint AS occurred_at,
                extract(epoch FROM received_at)::bigint AS received_at
         FROM crash_reports WHERE user_id = decode($1, 'hex') ORDER BY id",
    )
    .bind(&fixture.user_id)
    .fetch_all(&fixture.pool)
    .await
    .unwrap();
    assert_eq!(rows.len(), 2);
    for row in &rows {
        assert_eq!(row.get::<String, _>("user_id"), fixture.user_id);
        assert_eq!(row.get::<String, _>("device_id"), fixture.device_id);
        assert_eq!(row.get::<String, _>("app"), "android");
        assert_eq!(row.get::<String, _>("version"), "0.1.0");
        assert_eq!(
            row.get::<String, _>("message"),
            "java.lang.IllegalStateException"
        );
        assert!(
            row.get::<String, _>("stack")
                .contains("MainActivity.onCreate")
        );
        assert!(row.get::<i64, _>("received_at") >= seconds);
    }
    assert_eq!(rows[0].get::<i64, _>("occurred_at"), 1_797_760_800);
    assert_eq!(rows[1].get::<i64, _>("occurred_at"), seconds);

    sqlx::query("DELETE FROM accounts WHERE user_id = decode($1, 'hex')")
        .bind(&fixture.user_id)
        .execute(&fixture.pool)
        .await
        .unwrap();
    assert_eq!(fixture.count().await, 0);
}

#[tokio::test]
async fn empty_oversized_and_malformed_reports_are_refused() {
    let Some(fixture) = signed_in().await else {
        return;
    };
    let mut report = fixture.report(json!(unix_now()));
    for field in ["app", "version", "message", "stack"] {
        let mut bad = report.clone();
        bad[field] = json!("   ");
        let (status, body) = call(
            &fixture.app,
            Method::POST,
            "/v1/crash-reports",
            Some(&fixture.token),
            Some(bad),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{field}: {body}");
    }

    report["stack"] = json!("x".repeat(9000));
    let (status, _) = call(
        &fixture.app,
        Method::POST,
        "/v1/crash-reports",
        Some(&fixture.token),
        Some(report.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    report["stack"] = json!("x".repeat(20 * 1024));
    let (status, _) = call(
        &fixture.app,
        Method::POST,
        "/v1/crash-reports",
        Some(&fixture.token),
        Some(report.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);

    report["stack"] = json!("a stack");
    for bad_time in [json!("not a time"), json!(-1), json!(1.5), json!(null)] {
        let mut bad = report.clone();
        bad["occurred_at"] = bad_time.clone();
        let (status, _) = call(
            &fixture.app,
            Method::POST,
            "/v1/crash-reports",
            Some(&fixture.token),
            Some(bad),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad_time}");
    }
    assert_eq!(fixture.count().await, 0);
}

#[tokio::test]
async fn retention_removes_reports_older_than_thirty_days() {
    let Some(fixture) = signed_in().await else {
        return;
    };
    for (age, text) in [("31 days", "old"), ("1 day", "recent")] {
        sqlx::query(
            "INSERT INTO crash_reports
             (user_id, device_id, app, version, message, stack, occurred_at, received_at)
             VALUES (decode($1, 'hex'), decode($2, 'hex'), 'android', '0.1.0', $3, $3, now(),
                     now() - $4::interval)",
        )
        .bind(&fixture.user_id)
        .bind(&fixture.device_id)
        .bind(text)
        .bind(age)
        .execute(&fixture.pool)
        .await
        .unwrap();
    }
    let report = workers::run_retention(&fixture.pool).await.unwrap();
    assert!(report.crash_reports >= 1, "{report:?}");
    assert_eq!(fixture.count().await, 1);
    assert_eq!(
        // Other tests share the table, so look at this account's reports only.
        sqlx::query_scalar::<_, String>(
            "SELECT message FROM crash_reports WHERE user_id = decode($1, 'hex')"
        )
        .bind(&fixture.user_id)
        .fetch_one(&fixture.pool)
        .await
        .unwrap(),
        "recent"
    );
}
