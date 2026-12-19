//! The facade's server methods against the real server and a real PostgreSQL.
//!
//! Set TEST_DATABASE_URL to run; without it the test prints a note and passes.

use sharely_ffi::{SharelyClient, SharelyError};
use sharely_server::{AppState, migrate, router};
use sqlx::postgres::PgPoolOptions;

fn database(name: &str) -> String {
    let directory =
        std::env::temp_dir().join(format!("sharely-ffi-server-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    directory
        .join("client.sqlite")
        .to_string_lossy()
        .into_owned()
}

#[test]
fn account_is_created_registered_and_reused() {
    let Ok(database_url) = std::env::var("TEST_DATABASE_URL") else {
        eprintln!("TEST_DATABASE_URL not set; skipping server integration test");
        return;
    };
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let url = runtime.block_on(async {
        let pool = PgPoolOptions::new()
            .max_connections(5)
            .connect(&database_url)
            .await
            .expect("connect to TEST_DATABASE_URL");
        migrate(&pool).await.expect("migrations apply");
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let app = router(AppState::new(pool));
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        format!("http://{address}")
    });

    let path = database("phone");
    let client = SharelyClient::new(path.clone()).unwrap();

    // Server methods need a server, and an https one unless it is local.
    assert!(matches!(client.sign_in(), Err(SharelyError::Operation(_))));
    assert!(client.connect_server("http://example.org".into()).is_err());

    // With the server down, the account is still created locally and the failure
    // is reported as a network error.
    let dead_port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    client
        .connect_server(format!("http://127.0.0.1:{dead_port}"))
        .unwrap();
    assert!(matches!(
        client.create_account(),
        Err(SharelyError::Network(_))
    ));
    let local = client.own_account().unwrap().expect("saved locally");

    // The retry registers that same account.
    client.connect_server(url.clone()).unwrap();
    let account = client.create_account().unwrap();
    assert_eq!(account.user_id, local.user_id);
    assert_eq!(account.devices.len(), 1);
    assert!(account.devices[0].is_this_device);

    // Calling it again adopts what the server holds.
    assert_eq!(client.create_account().unwrap().user_id, account.user_id);

    client.sign_in().unwrap();
    let entitlement = client.fetch_entitlement().unwrap();
    assert_eq!(entitlement.plan_id, "free");
    let account_id: String = account
        .user_id
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let cached = client.get_entitlement(account_id).unwrap().unwrap();
    assert_eq!(cached.mailbox_quota_bytes, entitlement.mailbox_quota_bytes);

    // After a restart the same device signs in to the same account.
    drop(client);
    let client = SharelyClient::new(path).unwrap();
    client.connect_server(url.clone()).unwrap();
    assert_eq!(client.refresh_account().unwrap().user_id, account.user_id);
    client.fetch_entitlement().unwrap();

    // A device with no account is told so.
    let stranger = SharelyClient::new(database("stranger")).unwrap();
    stranger.connect_server(url).unwrap();
    assert!(matches!(
        stranger.fetch_entitlement(),
        Err(SharelyError::Operation(_))
    ));
    assert!(stranger.sign_in().is_err());
}
