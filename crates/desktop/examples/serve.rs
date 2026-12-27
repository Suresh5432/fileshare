//! The app's screens in a browser, with the real app behind them, for the tests in
//! `apps/desktop/test`. Not part of the app.
//!
//!   cargo run -p sharely-desktop --example serve -- <data folder> <device name>
//!
//! Prints the address. `bridge.js` is the tests' own, which posts to `/call`.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::extract::State;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router, routing::post};
use serde_json::{Value, json};
use sharely_desktop::Desktop;
use sharely_ffi::{InternetMode, KeyStore, SharelyError};

/// Hides nothing: the folder is thrown away after the test.
struct NoKeyStore;

impl KeyStore for NoKeyStore {
    fn seal(&self, plaintext: Vec<u8>) -> Result<Vec<u8>, SharelyError> {
        // The app refuses a key store that returns what it was given.
        Ok(plaintext.iter().map(|byte| !byte).collect())
    }

    fn unseal(&self, sealed: Vec<u8>) -> Result<Vec<u8>, SharelyError> {
        self.seal(sealed)
    }
}

async fn call(State(app): State<Arc<Desktop>>, Json(request): Json<Value>) -> Response {
    let done = tokio::task::spawn_blocking(move || {
        let command = request["command"].as_str().unwrap_or_default();
        app.call(command, &request["args"])
    });
    match done.await {
        Ok(Ok(value)) => Json(value).into_response(),
        Ok(Err(failure)) => (StatusCode::BAD_REQUEST, Json(failure.to_json())).into_response(),
        Err(error) => {
            let failure = json!({ "kind": "failed", "message": error.to_string() });
            (StatusCode::INTERNAL_SERVER_ERROR, Json(failure)).into_response()
        }
    }
}

/// Files dropped on the window, which only the shell sees.
async fn dropped(State(app): State<Arc<Desktop>>, Json(paths): Json<Value>) {
    app.tell(json!({ "kind": "dropped", "paths": paths }));
}

async fn asset(uri: axum::http::Uri) -> Response {
    let name = match uri.path() {
        "/" => "index.html",
        path => path.trim_start_matches('/'),
    };
    let apps = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/desktop");
    let file = match name {
        "bridge.js" => apps.join("test/bridge.js"),
        name if name.contains(['/', '\\']) => return StatusCode::NOT_FOUND.into_response(),
        name => apps.join("ui").join(name),
    };
    let kind = match file.extension().and_then(|extension| extension.to_str()) {
        Some("html") => "text/html",
        Some("js") => "text/javascript",
        Some("css") => "text/css",
        Some("svg") => "image/svg+xml",
        Some("webp") => "image/webp",
        _ => "application/octet-stream",
    };
    // The same policy as the app's window, apart from where calls go.
    let policy = "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; connect-src 'self'";
    match std::fs::read(file) {
        Ok(contents) => (
            [
                (header::CONTENT_TYPE, kind),
                (header::CONTENT_SECURITY_POLICY, policy),
            ],
            contents,
        )
            .into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

#[tokio::main]
async fn main() {
    let mut arguments = std::env::args().skip(1);
    let folder = PathBuf::from(arguments.next().expect("a data folder"));
    let name = arguments.next().expect("a device name");
    let downloads = folder.join("downloads");
    let app = Desktop::open(
        &folder.join("data"),
        &downloads,
        &name,
        Arc::new(NoKeyStore),
    )
    .unwrap_or_else(|error| panic!("{}", error.message));
    // Two computers on one machine need no relay, and tests no internet.
    let bind_address = "127.0.0.1:0".into();
    app.set_internet_mode(InternetMode::Direct { bind_address })
        .unwrap();
    let app = Arc::new(app);
    app.start();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    println!("http://{}", listener.local_addr().unwrap());
    let router = Router::new()
        .route("/call", post(call))
        .route("/dropped", post(dropped))
        .fallback(asset)
        .with_state(app);
    axum::serve(listener, router).await.unwrap();
}
