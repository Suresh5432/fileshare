//! Chunk ciphertext in an S3-compatible bucket. Needs `TEST_DATABASE_URL` and a
//! bucket in `SHARELY_S3_*` (CI uses MinIO); skipped otherwise.

mod common;

use axum::http::{Method, StatusCode};
use common::{call, call_bytes, login, new_account};
use crypto::keys::DeviceKeys;
use serde_json::json;
use sharely_server::accounts::hex;
use sharely_server::blobs::{self, BlobStore, S3Config};
use sharely_server::{AppState, router};

async fn queued(pool: &sqlx::PgPool, keys: &[String]) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM blob_deletions WHERE object_key = ANY($1)")
        .bind(keys)
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn object_keys(pool: &sqlx::PgPool, file_id: &[u8]) -> Vec<String> {
    sqlx::query_scalar(
        "SELECT object_key FROM kept_file_chunks WHERE file_id = $1 AND object_key IS NOT NULL
         ORDER BY chunk_index",
    )
    .bind(file_id)
    .fetch_all(pool)
    .await
    .unwrap()
}

#[tokio::test]
async fn chunks_live_in_the_bucket_and_leave_it_with_their_rows() {
    let Some(pool) = common::pool().await else {
        return;
    };
    let Some(config) = S3Config::from_env().unwrap() else {
        eprintln!("SHARELY_S3_BUCKET not set; skipping object storage test");
        return;
    };
    let store = BlobStore::s3(config.clone()).unwrap();
    let app = router(AppState::new(pool.clone()).with_blob_store(store.clone()));
    let inline_app = router(AppState::new(pool.clone()).with_blob_store(BlobStore::postgres()));
    let keys = DeviceKeys::generate();
    new_account(&app, &keys).await;
    let token = login(&app, &keys).await.1.unwrap();
    let token = Some(token.as_str());

    // A file of two chunks, uploaded through the bucket.
    let file_id = crypto::random_key()[..16].to_vec();
    let path = format!("/v1/files/{}", hex(&file_id));
    let (status, body) = call(
        &app,
        Method::PUT,
        &path,
        token,
        Some(json!({ "chunk_count": 2, "size_bytes": 300 })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let first = vec![1u8; 100];
    let second = vec![2u8; 150];
    let put = |index: u32, bytes: Vec<u8>| {
        let app = app.clone();
        let path = path.clone();
        async move {
            call_bytes(
                &app,
                Method::PUT,
                &format!("{path}/chunks/{index}"),
                token,
                bytes,
            )
            .await
            .0
        }
    };
    assert_eq!(put(0, vec![9u8; 100]).await, StatusCode::NO_CONTENT);
    let replaced = object_keys(&pool, &file_id).await;
    // Uploading chunk 0 again writes a new object and queues the old one.
    assert_eq!(put(0, first.clone()).await, StatusCode::NO_CONTENT);
    assert_eq!(queued(&pool, &replaced).await, 1);
    // An upload the row refuses (over the declared size) leaves no object behind.
    assert_eq!(put(1, vec![0u8; 250]).await, StatusCode::PAYLOAD_TOO_LARGE);
    let abandoned: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM blob_deletions WHERE object_key LIKE 'files/%'
         AND queued_at > now() - interval '1 minute'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(abandoned >= 2);
    assert_eq!(put(1, second.clone()).await, StatusCode::NO_CONTENT);

    // The rows hold keys, not bytes, and the sizes count against the upload.
    let rows: Vec<(Option<Vec<u8>>, Option<String>, i32)> = sqlx::query_as(
        "SELECT ciphertext, object_key, ciphertext_bytes FROM kept_file_chunks
         WHERE file_id = $1 ORDER BY chunk_index",
    )
    .bind(&file_id)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|(inline, key, _)| inline.is_none()
        && key.as_deref().is_some_and(|key| key.starts_with("files/"))));
    assert_eq!(rows[0].2, 100);
    assert_eq!(rows[1].2, 150);
    let live = object_keys(&pool, &file_id).await;
    assert_eq!(
        store.load(None, Some(live[0].clone())).await.unwrap(),
        first.as_slice()
    );

    let (status, _) = call(&app, Method::POST, &format!("{path}/complete"), token, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    for (index, expected) in [(0, &first), (1, &second)] {
        let (status, bytes) = call_bytes(
            &app,
            Method::GET,
            &format!("{path}/chunks/{index}"),
            token,
            Vec::new(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(&bytes, expected);
    }

    // Chunks written while ciphertext stayed in Postgres are still served.
    let old_id = crypto::random_key()[..16].to_vec();
    let old_path = format!("/v1/files/{}", hex(&old_id));
    call(
        &inline_app,
        Method::PUT,
        &old_path,
        token,
        Some(json!({ "chunk_count": 1, "size_bytes": 10 })),
    )
    .await;
    let (status, _) = call_bytes(
        &inline_app,
        Method::PUT,
        &format!("{old_path}/chunks/0"),
        token,
        vec![7u8; 10],
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    call(
        &app,
        Method::POST,
        &format!("{old_path}/complete"),
        token,
        None,
    )
    .await;
    let (status, bytes) = call_bytes(
        &app,
        Method::GET,
        &format!("{old_path}/chunks/0"),
        token,
        Vec::new(),
    )
    .await;
    assert_eq!((status, bytes), (StatusCode::OK, vec![7u8; 10]));

    // Deleting the file queues its objects; the worker removes them from the bucket.
    let (status, _) = call(&app, Method::DELETE, &path, token, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(queued(&pool, &live).await, 2);
    let report = blobs::run_blob_deletions(&pool, &store, 10_000)
        .await
        .unwrap();
    assert!(report.deleted >= 4, "{report:?}");
    assert_eq!(queued(&pool, &live).await, 0);
    assert_eq!(queued(&pool, &replaced).await, 0);
    for key in live.iter().chain(&replaced) {
        let gone = store.load(None, Some(key.clone())).await.unwrap_err();
        assert!(format!("{gone:#}").contains("404"), "{gone:#}");
    }

    // Without a bucket the queue waits instead of dropping keys.
    let report = blobs::run_blob_deletions(&pool, &BlobStore::postgres(), 10)
        .await
        .unwrap();
    assert_eq!(report, Default::default());

    // An unreachable bucket refuses the upload and records nothing.
    let down = BlobStore::s3(S3Config {
        endpoint: "http://127.0.0.1:1".into(),
        ..config
    })
    .unwrap();
    let down_app = router(AppState::new(pool.clone()).with_blob_store(down));
    let down_id = crypto::random_key()[..16].to_vec();
    let down_path = format!("/v1/files/{}", hex(&down_id));
    call(
        &down_app,
        Method::PUT,
        &down_path,
        token,
        Some(json!({ "chunk_count": 1, "size_bytes": 10 })),
    )
    .await;
    let (status, _) = call_bytes(
        &down_app,
        Method::PUT,
        &format!("{down_path}/chunks/0"),
        token,
        vec![1u8; 10],
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM kept_file_chunks WHERE file_id = $1")
        .bind(&down_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(rows, 0);
}
