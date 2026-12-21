//! Plan caps for active devices and live server sessions. Needs
//! TEST_DATABASE_URL; see `accounts_auth.rs`.

use axum::Router;
use axum::http::{Method, StatusCode};
use crypto::chain::{append, device_record, possession_proof, verify_chain};
use crypto::keys::DeviceKeys;
use proto::{ChainEntry, ChainOp};
use serde_json::Value;
use sharely_server::accounts::{hex, unhex};
use sharely_server::payments::PaymentConfig;
use sharely_server::{AppState, router};
use sqlx::PgPool;

mod common;
use common::*;

struct Account {
    keys: DeviceKeys,
    user_id: [u8; 32],
    chain: Vec<ChainEntry>,
    path: String,
}

impl Account {
    async fn new(app: &Router) -> Self {
        let keys = DeviceKeys::generate();
        let chain = new_account(app, &keys).await;
        let user_id = verify_chain(&chain).unwrap().user_id;
        Self {
            keys,
            user_id,
            path: format!("/v1/accounts/{}/chain", hex(&user_id)),
            chain,
        }
    }

    async fn put_chain(&self, app: &Router, chain: &[ChainEntry]) -> (StatusCode, Value) {
        call(app, Method::PUT, &self.path, None, Some(chain_json(chain))).await
    }

    async fn add_keys(
        &mut self,
        app: &Router,
        keys: &DeviceKeys,
        name: &str,
    ) -> (StatusCode, Value) {
        let device = device_record(keys, name);
        let possession = possession_proof(keys, &self.user_id, &device).unwrap();
        let entry = append(
            &self.chain,
            &self.keys,
            ChainOp::Add { device, possession },
            unix_now() as u64,
        )
        .unwrap();
        let mut proposed = self.chain.clone();
        proposed.push(entry);
        let (status, body) = self.put_chain(app, &proposed).await;
        if status.is_success() {
            self.chain = proposed;
        }
        (status, body)
    }

    async fn add(&mut self, app: &Router, name: &str) -> (StatusCode, Value, DeviceKeys) {
        let keys = DeviceKeys::generate();
        let (status, body) = self.add_keys(app, &keys, name).await;
        (status, body, keys)
    }

    async fn revoke(&mut self, app: &Router, device_id: [u8; 16]) -> (StatusCode, Value) {
        let entry = append(
            &self.chain,
            &self.keys,
            ChainOp::Revoke { device_id },
            unix_now() as u64,
        )
        .unwrap();
        let mut proposed = self.chain.clone();
        proposed.push(entry);
        let (status, body) = self.put_chain(app, &proposed).await;
        if status.is_success() {
            self.chain = proposed;
        }
        (status, body)
    }
}

async fn grant_paid(pool: &PgPool, user_id: &[u8; 32]) {
    sqlx::query("INSERT INTO billing_entitlements (user_id, plan_id) VALUES ($1, 'paid')")
        .bind(hex(user_id))
        .execute(pool)
        .await
        .unwrap();
}

async fn live_tokens(pool: &PgPool, device_id: &[u8; 16]) -> i64 {
    sqlx::query_scalar(
        "SELECT COUNT(*) FROM auth_tokens WHERE device_id = $1 AND expires_at > now()",
    )
    .bind(device_id.as_slice())
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn usable(app: &Router, token: &str) -> StatusCode {
    call(app, Method::GET, "/v1/usage", Some(token), None)
        .await
        .0
}

#[tokio::test]
async fn free_plan_refuses_an_add_beyond_five_active_devices() {
    let Some(pool) = pool().await else { return };
    let app = router(AppState::new(pool.clone()));
    let mut account = Account::new(&app).await;
    for name in ["laptop", "tablet", "watch", "desktop"] {
        let (status, body, _) = account.add(&app, name).await;
        assert_eq!(status, StatusCode::OK, "{name}: {body}");
    }
    assert_eq!(account.chain.len(), 5);

    let (status, body, _) = account.add(&app, "spare").await;
    assert_eq!(status, StatusCode::PAYMENT_REQUIRED, "{body}");
    assert_eq!(body["error"], "device limit reached for this plan");
    let (_, stored) = call(&app, Method::GET, &account.path, None, None).await;
    assert_eq!(stored["chain"].as_array().unwrap().len(), 5);
}

#[tokio::test]
async fn paid_plan_allows_devices_and_sessions_past_the_free_caps() {
    let Some((app, pool)) = app_with_pool(PaymentConfig::default()).await else {
        return;
    };
    let mut account = Account::new(&app).await;
    grant_paid(&pool, &account.user_id).await;
    for name in ["laptop", "tablet", "watch", "desktop", "studio", "spare"] {
        let (status, body, _) = account.add(&app, name).await;
        assert_eq!(status, StatusCode::OK, "{name}: {body}");
        assert_eq!(
            body["active_devices"].as_u64(),
            Some(account.chain.len() as u64)
        );
    }
    assert_eq!(account.chain.len(), 7);

    let mut tokens = Vec::new();
    for _ in 0..6 {
        tokens.push(login(&app, &account.keys).await.1.unwrap());
    }
    assert_eq!(
        live_tokens(&pool, &account.keys.public().device_id()).await,
        6
    );
    for token in &tokens {
        assert_eq!(usable(&app, token).await, StatusCode::OK);
    }
}

#[tokio::test]
async fn revoking_a_device_frees_a_slot() {
    let Some(pool) = pool().await else { return };
    let app = router(AppState::new(pool.clone()));
    let mut account = Account::new(&app).await;
    let (status, _, laptop) = account.add(&app, "laptop").await;
    assert_eq!(status, StatusCode::OK);
    for name in ["tablet", "watch", "desktop"] {
        assert_eq!(account.add(&app, name).await.0, StatusCode::OK);
    }
    assert_eq!(
        account.add(&app, "spare").await.0,
        StatusCode::PAYMENT_REQUIRED
    );

    let (status, body) = account.revoke(&app, laptop.public().device_id()).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["active_devices"].as_u64(), Some(4));
    assert_eq!(login(&app, &laptop).await.0, StatusCode::UNAUTHORIZED);

    let (status, body, _) = account.add(&app, "spare").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["active_devices"].as_u64(), Some(5));
}

#[tokio::test]
async fn a_new_token_is_usable_when_all_sessions_have_the_same_expiry() {
    let Some(pool) = pool().await else { return };
    let app = router(AppState::new(pool.clone()));
    let account = Account::new(&app).await;
    let device_id = account.keys.public().device_id();
    let mut tokens = Vec::new();
    for _ in 0..5 {
        tokens.push(login(&app, &account.keys).await.1.unwrap());
    }
    let (status, newest) = login(&app, &account.keys).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(usable(&app, &newest.unwrap()).await, StatusCode::OK);
    assert_eq!(live_tokens(&pool, &device_id).await, 5);
}

#[tokio::test]
async fn a_new_token_prunes_the_oldest_sessions_of_that_device_only() {
    let Some(pool) = pool().await else { return };
    let app = router(AppState::new(pool.clone()));
    let mut account = Account::new(&app).await;
    let mut tokens = Vec::new();
    for _ in 0..5 {
        tokens.push(login(&app, &account.keys).await.1.unwrap());
    }
    let device_id = account.keys.public().device_id();
    assert_eq!(live_tokens(&pool, &device_id).await, 5);

    let (status, _, other) = account.add(&app, "laptop").await;
    assert_eq!(status, StatusCode::OK);
    let other_token = login(&app, &other).await.1.unwrap();

    // Every token has the same lifetime, so give the first one a definite
    // earlier expiry to make the pruning order unambiguous.
    let oldest = blake3::hash(&unhex(&tokens[0]).unwrap());
    sqlx::query(
        "UPDATE auth_tokens SET expires_at = now() + interval '60 seconds' WHERE token_hash = $1",
    )
    .bind(oldest.as_bytes().as_slice())
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(usable(&app, &tokens[0]).await, StatusCode::OK);

    let (status, newest) = login(&app, &account.keys).await;
    assert_eq!(status, StatusCode::OK);
    let newest = newest.unwrap();
    assert_eq!(live_tokens(&pool, &device_id).await, 5);
    assert_eq!(usable(&app, &tokens[0]).await, StatusCode::UNAUTHORIZED);
    assert_eq!(usable(&app, &tokens[4]).await, StatusCode::OK);
    assert_eq!(usable(&app, &newest).await, StatusCode::OK);
    assert_eq!(live_tokens(&pool, &other.public().device_id()).await, 1);
    assert_eq!(usable(&app, &other_token).await, StatusCode::OK);
}
