//! Reading someone's Google contacts, once, when they ask for it (ADR 0015).
//!
//! The page sends them to Google, which sends them back with a code. Only this server's
//! secret together with the page's own verifier (PKCE) turns that code into access. The
//! contacts go to the page, which looks up who of them is here; nothing is stored, and the
//! access is given back at once.

use axum::{Json, extract::State, http::StatusCode};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

use crate::accounts::{AuthDevice, database_error, error};
use crate::{ApiError, AppState};

type ApiResult<T> = Result<T, (StatusCode, Json<ApiError>)>;

/// As many as Google gives at once, and how often it is asked for more.
const PAGE: usize = 1000;
const PAGES: usize = 10;
/// For one account: this many at once, then one in every so many seconds.
const READS: (f64, f64) = (10.0, 360.0);

#[derive(Clone)]
pub struct GoogleContacts {
    client: reqwest::Client,
    pub(crate) client_id: Arc<str>,
    secret: Arc<str>,
    /// Google's addresses for sign-in and for contacts; others in tests.
    oauth: Arc<str>,
    people: Arc<str>,
}

impl GoogleContacts {
    pub fn new(client_id: &str, secret: &str) -> anyhow::Result<Self> {
        Ok(Self {
            client: crate::payments::http_client()?,
            client_id: client_id.into(),
            secret: secret.into(),
            oauth: "https://oauth2.googleapis.com".into(),
            people: "https://people.googleapis.com".into(),
        })
    }

    /// Ask this server in place of Google. For tests.
    pub fn at(mut self, address: &str) -> Self {
        self.oauth = address.into();
        self.people = address.into();
        self
    }

    async fn form(
        &self,
        path: &str,
        fields: &[(&str, &str)],
    ) -> reqwest::Result<reqwest::Response> {
        let mut url = reqwest::Url::parse("https://form.invalid").expect("a valid address");
        url.query_pairs_mut().extend_pairs(fields);
        self.client
            .post(format!("{}{path}", self.oauth))
            .header("content-type", "application/x-www-form-urlencoded")
            .body(url.query().unwrap_or_default().to_owned())
            .send()
            .await
    }

    async fn read(&self, access: &str) -> ApiResult<Vec<Contact>> {
        let mut contacts = Vec::new();
        let mut next = String::new();
        for _ in 0..PAGES {
            let mut url = reqwest::Url::parse(&format!("{}/v1/people/me/connections", self.people))
                .map_err(|_| unreachable())?;
            url.query_pairs_mut()
                .append_pair("personFields", "names,emailAddresses,phoneNumbers")
                .append_pair("pageSize", &PAGE.to_string());
            if !next.is_empty() {
                url.query_pairs_mut().append_pair("pageToken", &next);
            }
            let response = self
                .client
                .get(url)
                .header("authorization", format!("Bearer {access}"))
                .send()
                .await
                .map_err(|_| unreachable())?;
            if response.status().as_u16() == 403 {
                return Err(error(
                    StatusCode::BAD_REQUEST,
                    "Google did not allow it. Try again, and tick the box for your contacts",
                ));
            }
            if !response.status().is_success() {
                tracing::warn!(status = %response.status(), "Google refused to list contacts");
                return Err(unreachable());
            }
            let page: Page = response.json().await.map_err(|_| unreachable())?;
            contacts.extend(page.connections.into_iter().map(Contact::from));
            next = page.next_page_token;
            if next.is_empty() {
                break;
            }
        }
        Ok(contacts)
    }
}

fn unreachable() -> (StatusCode, Json<ApiError>) {
    error(
        StatusCode::BAD_GATEWAY,
        "Google did not answer; try again in a moment",
    )
}

#[derive(Deserialize)]
struct Issued {
    access_token: String,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Page {
    connections: Vec<Connection>,
    next_page_token: String,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Connection {
    names: Vec<Name>,
    email_addresses: Vec<Value>,
    phone_numbers: Vec<Value>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Name {
    display_name: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Value {
    value: String,
}

#[derive(Debug, Serialize)]
pub struct Contact {
    name: String,
    emails: Vec<String>,
    phones: Vec<String>,
}

impl From<Connection> for Contact {
    fn from(one: Connection) -> Self {
        let values = |list: Vec<Value>| list.into_iter().map(|one| one.value).collect();
        Self {
            name: one
                .names
                .into_iter()
                .next()
                .map(|name| name.display_name)
                .unwrap_or_default(),
            emails: values(one.email_addresses),
            phones: values(one.phone_numbers),
        }
    }
}

#[derive(Deserialize)]
pub struct ReadRequest {
    /// What Google sent the page back with.
    code: String,
    verifier: String,
    redirect_uri: String,
}

#[derive(Debug, Serialize)]
pub struct Contacts {
    contacts: Vec<Contact>,
}

/// `POST /v1/people/google`: the contacts of the Google account that `code` is for.
pub async fn read(
    auth: AuthDevice,
    State(state): State<AppState>,
    Json(request): Json<ReadRequest>,
) -> ApiResult<Json<Contacts>> {
    let google = state.google.as_ref().ok_or_else(|| {
        error(
            StatusCode::BAD_REQUEST,
            "this server is not connected to Google",
        )
    })?;
    let granted: f64 = sqlx::query_scalar("SELECT granted FROM rate_limit_take($1, 1, $2, $3)")
        .bind(format!("google:{}", auth.user_id))
        .bind(READS.0)
        .bind(READS.1)
        .fetch_one(&state.pool)
        .await
        .map_err(database_error)?;
    if granted < 1.0 {
        return Err(error(
            StatusCode::TOO_MANY_REQUESTS,
            "too many requests; try again later",
        ));
    }
    let response = google
        .form(
            "/token",
            &[
                ("grant_type", "authorization_code"),
                ("client_id", &google.client_id),
                ("client_secret", &google.secret),
                ("code", &request.code),
                ("code_verifier", &request.verifier),
                ("redirect_uri", &request.redirect_uri),
            ],
        )
        .await
        .map_err(|_| unreachable())?;
    if !response.status().is_success() {
        // Never what was sent: it holds the secret.
        tracing::warn!(status = %response.status(), "Google refused a sign-in code");
        return Err(error(
            StatusCode::BAD_REQUEST,
            "Google did not accept the sign-in; connect again",
        ));
    }
    let issued: Issued = response.json().await.map_err(|_| unreachable())?;
    let contacts = google.read(&issued.access_token).await;
    if google
        .form("/revoke", &[("token", &issued.access_token)])
        .await
        .is_err()
    {
        tracing::warn!("access to Google contacts could not be given back; it ends in an hour");
    }
    Ok(Json(Contacts {
        contacts: contacts?,
    }))
}
