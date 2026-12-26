//! Share links against a real PostgreSQL. Needs TEST_DATABASE_URL.

use axum::http::{Method, StatusCode};
use crypto::keys::DeviceKeys;
use serde_json::json;
use sharely_core::link::{LINK_CIPHER, link_url, parse_link_url, prepare_link_upload};
use sharely_server::{AppState, router};
use tower::ServiceExt;

mod common;
use common::*;

async fn html(response: axum::response::Response) -> String {
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .unwrap();
    String::from_utf8(bytes.to_vec()).unwrap()
}

#[tokio::test]
async fn a_link_is_created_uploaded_and_downloaded_without_the_key_reaching_the_server() {
    let Some(pool) = pool().await else { return };
    // Stand-ins for the built pages, which apps/web-link tests.
    let page_dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/web-link");
    let app = router(
        AppState::new(pool.clone())
            .with_web_link_dir(page_dir)
            .with_blob_store(common::blob_store()),
    );
    let alice = DeviceKeys::generate();
    let bob = DeviceKeys::generate();
    new_account(&app, &alice).await;
    new_account(&app, &bob).await;
    let alice_token = login(&app, &alice).await.1.unwrap();
    let bob_token = login(&app, &bob).await.1.unwrap();

    // Encrypt a file the way an app would.
    let work = std::env::temp_dir().join(format!("sharely-link-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    let source = work.join("photo.jpg");
    let data: Vec<u8> = (0..5000u32).map(|i| (i * 7 % 256) as u8).collect();
    std::fs::write(&source, &data).unwrap();
    let (chunk_count, size_bytes) = sharely_core::link::link_layout(5000, 2048).unwrap();

    let (status, link) = call(
        &app,
        Method::POST,
        "/v1/links",
        Some(&alice_token),
        Some(json!({
            "size_bytes": size_bytes, "chunk_size": 2048, "chunk_count": chunk_count,
            "cipher": LINK_CIPHER.id(), "max_downloads": 2
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{link}");
    let link_hex = link["link_id"].as_str().unwrap().to_owned();
    let link_id: [u8; 16] = sharely_server::accounts::unhex(&link_hex)
        .unwrap()
        .try_into()
        .unwrap();
    let upload = prepare_link_upload(&source, 2048, &link_id, &work.join("chunks")).unwrap();
    assert_eq!(
        (upload.chunk_count, upload.size_bytes),
        (chunk_count, size_bytes)
    );
    let base = format!("/v1/links/{link_hex}");

    // Not live until complete; only the owner uploads.
    let public = format!("/v1/public/links/{link_hex}");
    assert_eq!(
        call(&app, Method::GET, &public, None, None).await.0,
        StatusCode::NOT_FOUND
    );
    let first = std::fs::read(&upload.chunk_paths[0]).unwrap();
    assert_eq!(
        call_bytes(
            &app,
            Method::PUT,
            &format!("{base}/chunks/0"),
            Some(&bob_token),
            first.clone()
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    for (index, path) in upload.chunk_paths.iter().enumerate() {
        let (status, _) = call_bytes(
            &app,
            Method::PUT,
            &format!("{base}/chunks/{index}"),
            Some(&alice_token),
            std::fs::read(path).unwrap(),
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }
    let (status, done) = call(
        &app,
        Method::POST,
        &format!("{base}/complete"),
        Some(&alice_token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{done}");
    assert_eq!(
        call_bytes(
            &app,
            Method::PUT,
            &format!("{base}/chunks/0"),
            Some(&alice_token),
            first.clone()
        )
        .await
        .0,
        StatusCode::CONFLICT
    );

    // The server holds no key and no name.
    let row: (Vec<u8>, i64) =
        sqlx::query_as("SELECT link_id, size_bytes FROM link_shares WHERE link_id = $1")
            .bind(link_id.as_slice())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(row.1 as u64, size_bytes);

    // Anyone with the link downloads and decrypts.
    let url = link_url("https://share.example", &link_id, &upload.key, "photo.jpg");
    let parsed = parse_link_url(&url).unwrap();
    let (status, meta) = call(&app, Method::GET, &public, None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(meta["chunk_count"], json!(chunk_count));
    assert!(meta.get("owner_id").is_none() && meta.get("name").is_none());
    let (link_ref, parsed_ref) = (&link_hex, &parsed);
    let download = |app: axum::Router| async move {
        let mut plain = Vec::new();
        for index in 0..chunk_count {
            let (status, ciphertext) = call_bytes(
                &app,
                Method::GET,
                &format!("/v1/public/links/{link_ref}/chunks/{index}"),
                None,
                Vec::new(),
            )
            .await;
            if status != StatusCode::OK {
                return Err(status);
            }
            plain.extend_from_slice(
                &crypto::decrypt_chunk_with(
                    LINK_CIPHER,
                    &parsed_ref.key,
                    &parsed_ref.link_id,
                    index,
                    index + 1 == chunk_count,
                    &ciphertext,
                )
                .unwrap(),
            );
        }
        Ok(plain)
    };
    assert_eq!(download(app.clone()).await.unwrap(), data);
    assert_eq!(download(app.clone()).await.unwrap(), data);
    // max_downloads = 2: a third download cannot start.
    assert_eq!(
        download(app.clone()).await.unwrap_err(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        call(&app, Method::GET, &public, None, None).await.0,
        StatusCode::NOT_FOUND
    );

    // The page is served with a strict policy; unknown assets are not.
    let response = app
        .clone()
        .oneshot(
            axum::http::Request::get(format!("/l/{link_hex}"))
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let csp = response.headers()["content-security-policy"]
        .to_str()
        .unwrap();
    assert!(csp.contains("default-src 'none'") && csp.contains("connect-src 'self'"));
    assert_eq!(response.headers()["referrer-policy"], "no-referrer");
    // The pages and the API share an origin; no other site may read either.
    assert!(
        !response
            .headers()
            .contains_key("access-control-allow-origin")
    );
    assert!(html(response).await.contains("The download page"));
    let response = app
        .clone()
        .oneshot(
            axum::http::Request::get("/l/dashboard")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert!(
        response.headers()["content-security-policy"]
            .to_str()
            .unwrap()
            .contains("default-src 'none'")
    );
    assert!(html(response).await.contains("The web account"));
    for (file, content_type) in [
        ("page-Ab12_x-9.js", "text/javascript; charset=utf-8"),
        ("page-Ab12_x-9.css", "text/css; charset=utf-8"),
    ] {
        let response = app
            .clone()
            .oneshot(
                axum::http::Request::get(format!("/l/assets/{file}"))
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK, "{file}");
        assert_eq!(response.headers()["content-type"], content_type);
        assert_eq!(response.headers()["x-content-type-options"], "nosniff");
        let caching: Vec<_> = response.headers().get_all("cache-control").iter().collect();
        assert_eq!(caching, ["public, max-age=31536000, immutable"]);
    }
    // A file that is not there, one that is but is no asset, and one outside the folder.
    for file in [
        "missing.js",
        "notes.txt",
        "index.html",
        "..%2Fsecret",
        "..%2Fweb-link%2Fpage-Ab12_x-9.js",
    ] {
        assert_eq!(
            call(&app, Method::GET, &format!("/l/assets/{file}"), None, None)
                .await
                .0,
            StatusCode::NOT_FOUND,
            "{file}"
        );
    }
    assert_eq!(
        call(&app, Method::GET, "/l/not-a-link", None, None).await.0,
        StatusCode::NOT_FOUND
    );

    // Listing and revoking.
    let (_, links) = call(&app, Method::GET, "/v1/links", Some(&alice_token), None).await;
    assert!(
        links
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l["link_id"] == json!(link_hex))
    );
    assert_eq!(
        call(&app, Method::DELETE, &base, Some(&bob_token), None)
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        call(&app, Method::DELETE, &base, Some(&alice_token), None)
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    let _ = std::fs::remove_dir_all(work);
}

#[tokio::test]
async fn link_limits_follow_the_plan() {
    let Some(pool) = pool().await else { return };
    let app = router(AppState::new(pool.clone()).with_blob_store(common::blob_store()));
    let alice = DeviceKeys::generate();
    new_account(&app, &alice).await;
    let token = login(&app, &alice).await.1.unwrap();
    let request = |size: u64| json!({ "size_bytes": size, "chunk_size": 1 << 20, "chunk_count": 4096, "cipher": 1 });

    // Free plan: 2 GB per link, 3 active links.
    let (status, _) = call(
        &app,
        Method::POST,
        "/v1/links",
        Some(&token),
        Some(request(3 << 30)),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    for _ in 0..3 {
        let (status, body) = call(
            &app,
            Method::POST,
            "/v1/links",
            Some(&token),
            Some(request(10)),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
    }
    let (status, _) = call(
        &app,
        Method::POST,
        "/v1/links",
        Some(&token),
        Some(request(10)),
    )
    .await;
    assert_eq!(status, StatusCode::PAYMENT_REQUIRED);
    let (status, _) = call(
        &app,
        Method::POST,
        "/v1/links",
        Some(&token),
        Some(json!({"size_bytes": 10, "chunk_size": 1024, "chunk_count": 1, "cipher": 7})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = call(&app, Method::POST, "/v1/links", None, Some(request(10))).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn a_guest_shares_a_file_and_only_its_token_changes_the_link() {
    let Some(pool) = pool().await else { return };
    let app = router(AppState::new(pool.clone()).with_blob_store(common::blob_store()));
    let create = |size: u64, chunks: u32| {
        let body = json!({ "size_bytes": size, "chunk_size": 1 << 20, "chunk_count": chunks,
                           "cipher": 1, "expires_days": 30 });
        let app = app.clone();
        async move { call(&app, Method::POST, "/v1/guest/links", None, Some(body)).await }
    };
    let put = |path: String, token: Option<String>| {
        let mut request = axum::http::Request::builder().method(Method::PUT).uri(path);
        if let Some(token) = token {
            request = request.header("authorization", format!("Bearer {token}"));
        }
        let request = request
            .body(axum::body::Body::from(vec![7u8; 100]))
            .unwrap();
        let app = app.clone();
        async move { app.oneshot(request).await.unwrap().status() }
    };

    let (status, link) = create(100, 1).await;
    assert_eq!(status, StatusCode::CREATED, "{link}");
    let token = link["token"].as_str().unwrap().to_owned();
    let id = link["link_id"].as_str().unwrap().to_owned();
    let path = format!("/v1/links/{id}");
    // However long was asked for, it lasts three days.
    let days: f64 = sqlx::query_scalar(
        "SELECT (extract(epoch FROM expires_at - now()) / 86400)::FLOAT8 FROM link_shares WHERE link_id = $1",
    )
    .bind(sharely_server::accounts::unhex(&id).unwrap())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!((2.9..=3.0).contains(&days), "{days}");

    let (_, other) = create(100, 1).await;
    let stranger = other["token"].as_str().unwrap().to_owned();
    let chunk = format!("{path}/chunks/0");
    assert_eq!(put(chunk.clone(), None).await, StatusCode::UNAUTHORIZED);
    assert_eq!(
        put(chunk.clone(), Some("guest-00".into())).await,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        put(chunk.clone(), Some(stranger.clone())).await,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        put(chunk, Some(token.clone())).await,
        StatusCode::NO_CONTENT
    );
    let complete = format!("{path}/complete");
    assert_eq!(
        call(&app, Method::POST, &complete, Some(&token), Some(json!({})))
            .await
            .0,
        StatusCode::OK
    );
    let public = format!("/v1/public/links/{id}");
    assert_eq!(
        call(&app, Method::GET, &public, None, None).await.0,
        StatusCode::OK
    );

    // The token opens nothing an account has.
    assert_eq!(
        call(&app, Method::GET, "/v1/links", Some(&token), None)
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        call(&app, Method::DELETE, &path, Some(&stranger), None)
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        call(&app, Method::DELETE, &path, Some(&token), None)
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        call(&app, Method::GET, &public, None, None).await.0,
        StatusCode::NOT_FOUND
    );

    let (status, _) = create(513 << 20, 600).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // An upload given up on does not hold its space for days.
    let left = sharely_server::accounts::unhex(other["link_id"].as_str().unwrap()).unwrap();
    sqlx::query(
        "UPDATE link_shares SET created_at = now() - interval '7 hours' WHERE link_id = $1",
    )
    .bind(&left)
    .execute(&pool)
    .await
    .unwrap();
    sharely_server::workers::run_retention(&pool).await.unwrap();
    let kept: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM link_shares WHERE link_id = $1")
        .bind(&left)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(kept, 0);

    let closed = router(AppState::new(pool).without_guest_links());
    let body = json!({ "size_bytes": 100, "chunk_size": 1 << 20, "chunk_count": 1, "cipher": 1 });
    let (status, _) = call(&closed, Method::POST, "/v1/guest/links", None, Some(body)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

/// Each client address may share 1 GiB a day.
#[tokio::test]
async fn one_guest_cannot_take_all_the_space() {
    let Some(pool) = pool().await else { return };
    let limits = sharely_server::ratelimit::RateLimits {
        trust_forwarded_for: true,
        ..Default::default()
    };
    let app = router(AppState::new(pool).with_rate_limits(limits));
    let random = crypto::random_key();
    let address = format!("10.{}.{}.{}", random[0], random[1], random[2]);
    let mut tokens = Vec::new();
    for expected in [
        StatusCode::CREATED,
        StatusCode::CREATED,
        StatusCode::TOO_MANY_REQUESTS,
    ] {
        let body = json!({ "size_bytes": 512u64 << 20, "chunk_size": 1 << 20, "chunk_count": 513,
                           "cipher": 1 });
        let request = axum::http::Request::post("/v1/guest/links")
            .header("content-type", "application/json")
            .header("x-forwarded-for", &address)
            .body(axum::body::Body::from(body.to_string()))
            .unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), expected);
        if expected == StatusCode::CREATED {
            let link: serde_json::Value = serde_json::from_str(&html(response).await).unwrap();
            tokens.push((
                format!("/v1/links/{}", link["link_id"].as_str().unwrap()),
                link["token"].as_str().unwrap().to_owned(),
            ));
        }
    }
    // Give the space back to the other tests.
    for (path, token) in tokens {
        let request = axum::http::Request::delete(path)
            .header("authorization", format!("Bearer {token}"))
            .body(axum::body::Body::empty())
            .unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
    }
}
