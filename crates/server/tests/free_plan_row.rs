//! Accounts without a paid plan get the `free` plan row's limits: the ones
//! `GET /billing/entitlement` shows are the ones enforced, so an operator can
//! change them in the database. One test alone in its binary, because it edits
//! the shared `free` row while it runs. Needs TEST_DATABASE_URL.

use axum::http::{Method, StatusCode};
use crypto::keys::DeviceKeys;
use serde_json::{Value, json};
use sharely_server::{AppState, router};

mod common;
use common::*;

#[tokio::test]
async fn the_free_plan_row_sets_what_is_enforced() {
    let Some(pool) = pool().await else { return };
    let app = router(AppState::new(pool.clone()).with_blob_store(common::blob_store()));
    let alice = DeviceKeys::generate();
    new_account(&app, &alice).await;
    let token = login(&app, &alice).await.1.unwrap();
    let original: Value =
        sqlx::query_scalar("SELECT limits_json FROM billing_plans WHERE id = 'free'")
            .fetch_one(&pool)
            .await
            .unwrap();

    let mut lowered = original.clone();
    lowered["active_share_links"] = json!(1);
    sqlx::query("UPDATE billing_plans SET limits_json = $1 WHERE id = 'free'")
        .bind(&lowered)
        .execute(&pool)
        .await
        .unwrap();
    let request = json!({ "size_bytes": 10, "chunk_size": 1024, "chunk_count": 1, "cipher": 1 });
    let (_, shown) = call(
        &app,
        Method::GET,
        "/billing/entitlement",
        Some(&token),
        None,
    )
    .await;
    let first = call(
        &app,
        Method::POST,
        "/v1/links",
        Some(&token),
        Some(request.clone()),
    )
    .await;
    let second = call(&app, Method::POST, "/v1/links", Some(&token), Some(request)).await;
    // Put the row back before asserting, so a failure leaves it as it was.
    sqlx::query("UPDATE billing_plans SET limits_json = $1 WHERE id = 'free'")
        .bind(&original)
        .execute(&pool)
        .await
        .unwrap();

    assert_eq!(shown["limits"]["active_share_links"], 1);
    assert_eq!(first.0, StatusCode::CREATED, "{}", first.1);
    assert_eq!(second.0, StatusCode::PAYMENT_REQUIRED, "{}", second.1);
}
