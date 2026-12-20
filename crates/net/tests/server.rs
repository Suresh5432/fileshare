//! `ServerClient` against the real server and a real PostgreSQL.
//!
//! Set TEST_DATABASE_URL to run; without it the tests print a note and pass.

use crypto::chain::{append, device_record, genesis, possession_proof};
use crypto::keys::DeviceKeys;
use proto::ChainOp;
use sharely_net::{NetError, ServerClient};
use sharely_server::{AppState, migrate, router};
use sqlx::postgres::PgPoolOptions;

struct TestServer {
    url: String,
    pool: sqlx::PgPool,
    // Dropping the runtime stops the server.
    _runtime: tokio::runtime::Runtime,
}

/// The client is blocking, so the server runs on its own runtime and the test
/// body stays synchronous.
fn server() -> Option<TestServer> {
    let Ok(database_url) = std::env::var("TEST_DATABASE_URL") else {
        eprintln!("TEST_DATABASE_URL not set; skipping server integration test");
        return None;
    };
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let (url, pool) = runtime.block_on(async {
        let pool = PgPoolOptions::new()
            .max_connections(5)
            .connect(&database_url)
            .await
            .expect("connect to TEST_DATABASE_URL");
        migrate(&pool).await.expect("migrations apply");
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let app = router(AppState::new(pool.clone()).with_blob_store(
            sharely_server::blobs::BlobStore::from_env().expect("SHARELY_S3_* configuration"),
        ));
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (format!("http://{address}"), pool)
    });
    Some(TestServer {
        url,
        pool,
        _runtime: runtime,
    })
}

#[test]
fn account_sign_in_chain_and_entitlement() {
    let Some(server) = server() else { return };
    let client = ServerClient::new(&server.url).unwrap();
    let phone = DeviceKeys::generate();
    let chain = vec![genesis(&phone, "phone", 1).unwrap()];

    // An unknown device cannot sign in.
    let error = client.sign_in(&phone).unwrap_err();
    assert_eq!(error.status(), Some(401), "{error}");
    assert!(!client.is_signed_in());

    let user_id = client.create_account(&chain).unwrap();
    let error = client.create_account(&chain).unwrap_err();
    assert_eq!(error.status(), Some(409), "{error}");

    let (fetched, set) = client.fetch_chain(&user_id).unwrap();
    assert_eq!(fetched, chain);
    assert_eq!(set.user_id, user_id);
    let error = client.fetch_chain(&[9; 32]).unwrap_err();
    assert_eq!(error.status(), Some(404), "{error}");

    client.sign_in(&phone).unwrap();
    assert!(client.is_signed_in());

    // A new account is on the free plan, with the limits the server seeds.
    let entitlement = client.entitlement(&phone).unwrap();
    assert_eq!(entitlement.plan_id, "free");
    assert_eq!(entitlement.mailbox_quota_bytes, 5 * 1024 * 1024 * 1024);
    assert_eq!(entitlement.active_share_links, Some(3));
    assert_eq!(entitlement.valid_until, None);

    // A paid entitlement carries its expiry as Unix seconds and no link cap.
    server._runtime.block_on(async {
        sqlx::query(
            r#"INSERT INTO billing_entitlements (user_id, plan_id, valid_until)
               VALUES ($1, 'paid', to_timestamp(4102444800))"#,
        )
        .bind(sharely_net::hex(&user_id))
        .execute(&server.pool)
        .await
        .unwrap();
    });
    let entitlement = client.entitlement(&phone).unwrap();
    assert_eq!(entitlement.plan_id, "paid");
    assert_eq!(entitlement.active_share_links, None);
    assert_eq!(entitlement.valid_until, Some(4_102_444_800));

    // Authorized calls sign in on their own, and again after the server drops the
    // token.
    client.sign_out();
    assert!(!client.is_signed_in());
    client.entitlement(&phone).unwrap();
    assert!(client.is_signed_in());
    server._runtime.block_on(async {
        sqlx::query("DELETE FROM auth_tokens WHERE device_id = $1")
            .bind(phone.public().device_id().as_slice())
            .execute(&server.pool)
            .await
            .unwrap();
    });
    client.entitlement(&phone).unwrap();

    // Adding a second device extends the chain; the new device can then sign in.
    let laptop = DeviceKeys::generate();
    let device = device_record(&laptop, "laptop");
    let possession = possession_proof(&laptop, &user_id, &device).unwrap();
    let entry = append(&chain, &phone, ChainOp::Add { device, possession }, 2).unwrap();
    let mut extended = chain.clone();
    extended.push(entry);
    client.update_chain(&user_id, &extended).unwrap();
    let (_, set) = client.fetch_chain(&user_id).unwrap();
    assert_eq!(set.active.len(), 2);
    let laptop_client = ServerClient::new(&server.url).unwrap();
    laptop_client.sign_in(&laptop).unwrap();

    // The shorter chain no longer extends what the server holds.
    let error = client.update_chain(&user_id, &chain).unwrap_err();
    assert_eq!(error.status(), Some(409), "{error}");
}

#[test]
fn unreachable_server_is_a_transport_error() {
    // Bind then drop to get a port nothing listens on.
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let client = ServerClient::new(&format!("http://127.0.0.1:{port}")).unwrap();
    let error = client.sign_in(&DeviceKeys::generate()).unwrap_err();
    assert!(matches!(error, NetError::Transport(_)), "{error}");
}
