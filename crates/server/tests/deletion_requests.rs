//! Account deletion requests from the web, and their handling by support.

mod common;

use axum::{
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode, header},
};
use common::{call, login, new_account};
use crypto::chain::verify_chain;
use crypto::keys::DeviceKeys;
use serde_json::json;
use sharely_server::accounts::hex;
use sharely_server::deletion::{self, Deleted};
use sharely_server::{AppState, router};
use tower::ServiceExt;

fn page_dir() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/web-link/public")
}

async fn get(app: &axum::Router, uri: &str) -> (StatusCode, axum::http::HeaderMap, String) {
    let response = app
        .clone()
        .oneshot(Request::get(uri).body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let body = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    (status, headers, String::from_utf8_lossy(&body).into_owned())
}

#[tokio::test]
async fn a_web_request_is_recorded_and_support_deletes_the_account() {
    let Some(pool) = common::pool().await else {
        return;
    };
    let app = router(AppState::new(pool.clone()).with_web_link_dir(page_dir()));

    // The page and its script are served with the link page's strict headers.
    let (status, headers, html) = get(&app, "/account/delete").await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("Delete your account"));
    assert!(
        headers[header::CONTENT_SECURITY_POLICY]
            .to_str()
            .unwrap()
            .contains("default-src 'none'")
    );
    let (status, headers, script) = get(&app, "/l/assets/delete.js").await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        headers[header::CONTENT_TYPE]
            .to_str()
            .unwrap()
            .starts_with("text/javascript")
    );
    assert!(script.contains("/v1/deletion-requests"));

    // Requests need a reply address and plain, bounded text.
    for bad in [
        json!({ "contact": "nobody" }),
        json!({ "contact": "a@b.c\nBcc: x@y.z" }),
        json!({ "contact": "a@b.c", "details": "x".repeat(2001) }),
        json!({ "contact": "a@b.c", "account_hint": "bell\u{7}" }),
    ] {
        let (status, _) = call(&app, Method::POST, "/v1/deletion-requests", None, Some(bad)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }

    // An account with a device, and a request that names it.
    let keys = DeviceKeys::generate();
    let chain = new_account(&app, &keys).await;
    let user_id = hex(&verify_chain(&chain).unwrap().user_id);
    assert!(login(&app, &keys).await.1.is_some());
    let (status, body) = call(
        &app,
        Method::POST,
        "/v1/deletion-requests",
        None,
        Some(json!({
            "contact": "  owner@example.com ",
            "account_hint": user_id,
            "details": "Lost my phone.\nPlease delete everything.",
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let reference = body["reference"].as_str().unwrap().to_owned();
    assert!(reference.starts_with("DR-"));

    // Nothing is deleted by the request itself.
    assert!(login(&app, &keys).await.1.is_some());
    let open = deletion::open_requests(&pool).await.unwrap();
    let listed = open.iter().find(|r| r.reference == reference).unwrap();
    assert_eq!(listed.contact, "owner@example.com");
    assert_eq!(listed.account_hint.as_deref(), Some(user_id.as_str()));

    // Support deletes the account and closes the request in one step.
    assert!(
        deletion::delete_for_request(&pool, "not-hex", &reference)
            .await
            .is_err()
    );
    assert!(
        deletion::delete_for_request(&pool, &user_id, "DR-NONE")
            .await
            .is_err()
    );
    assert_eq!(
        deletion::delete_for_request(&pool, &user_id, &reference)
            .await
            .unwrap(),
        Deleted::Account
    );
    let (status, _) = login(&app, &keys).await;
    assert_ne!(status, StatusCode::OK, "the device can no longer sign in");
    let accounts: i64 = sqlx::query_scalar("SELECT count(*) FROM accounts WHERE user_id = $1")
        .bind(verify_chain(&chain).unwrap().user_id.as_slice())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(accounts, 0);
    assert!(
        deletion::open_requests(&pool)
            .await
            .unwrap()
            .iter()
            .all(|r| r.reference != reference)
    );
    // A closed request cannot be used again.
    assert!(
        deletion::delete_for_request(&pool, &user_id, &reference)
            .await
            .is_err()
    );

    // A request for an account that is gone is closed with that outcome, and one
    // that cannot be verified is closed without deleting anything.
    let reference_for = |contact: &str| {
        let app = app.clone();
        let contact = contact.to_owned();
        async move {
            call(
                &app,
                Method::POST,
                "/v1/deletion-requests",
                None,
                Some(json!({ "contact": contact })),
            )
            .await
            .1["reference"]
                .as_str()
                .unwrap()
                .to_owned()
        }
    };
    let gone = reference_for("again@example.com").await;
    assert_eq!(
        deletion::delete_for_request(&pool, &user_id, &gone)
            .await
            .unwrap(),
        Deleted::NoAccount
    );
    let unverified = reference_for("who@example.com").await;
    assert!(
        deletion::close_request(&pool, &unverified, "could not be verified")
            .await
            .unwrap()
    );
    assert!(
        !deletion::close_request(&pool, &unverified, "twice")
            .await
            .unwrap()
    );
    let outcome: String =
        sqlx::query_scalar("SELECT outcome FROM deletion_requests WHERE reference = $1")
            .bind(&gone)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(outcome.starts_with("no account"));

    // Closed requests leave 30 days after closing; open ones stay.
    let still_open = reference_for("open@example.com").await;
    sqlx::query(
        "UPDATE deletion_requests SET closed_at = now() - interval '31 days'
         WHERE reference = ANY($1)",
    )
    .bind(vec![reference.clone(), gone.clone()])
    .execute(&pool)
    .await
    .unwrap();
    sharely_server::workers::run_retention(&pool).await.unwrap();
    let left: Vec<String> =
        sqlx::query_scalar("SELECT reference FROM deletion_requests WHERE reference = ANY($1)")
            .bind(vec![
                reference,
                gone,
                unverified.clone(),
                still_open.clone(),
            ])
            .fetch_all(&pool)
            .await
            .unwrap();
    assert!(left.contains(&unverified) && left.contains(&still_open));
    assert_eq!(left.len(), 2);
}

#[tokio::test]
async fn the_privacy_and_support_pages_need_a_support_address() {
    let Some(pool) = common::pool().await else {
        return;
    };
    let unpublished = router(AppState::new(pool.clone()).with_web_link_dir(page_dir()));
    for path in ["/", "/privacy", "/support"] {
        assert_eq!(get(&unpublished, path).await.0, StatusCode::NOT_FOUND);
    }

    let site = sharely_server::pages::SiteInfo::new("help@sharely.test", 9).unwrap();
    let app = router(
        AppState::new(pool)
            .with_web_link_dir(page_dir())
            .with_site_info(site),
    );
    let (status, headers, privacy) = get(&app, "/privacy").await;
    assert_eq!(status, StatusCode::OK);
    assert!(privacy.contains("mailto:help@sharely.test"));
    assert!(privacy.contains("up to 9 days"));
    assert!(
        headers[header::CONTENT_SECURITY_POLICY]
            .to_str()
            .unwrap()
            .contains("default-src 'none'")
    );
    let (status, _, support) = get(&app, "/support").await;
    assert_eq!(status, StatusCode::OK);
    assert!(support.contains("mailto:help@sharely.test"));
    let (status, _, home) = get(&app, "/").await;
    assert_eq!(status, StatusCode::OK);
    for link in ["/l/dashboard", "/privacy", "/support", "/account/delete"] {
        assert!(home.contains(&format!("href=\"{link}\"")), "{link}");
    }
    for page in [home, privacy, support] {
        assert!(!page.contains("{{"), "a placeholder was left in the page");
    }
}
