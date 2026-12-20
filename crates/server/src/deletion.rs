//! Account deletion requests for people who no longer have the app.
//!
//! In the app, "Delete account" deletes at once, confirmed by the device's
//! signature. Without the app there is no key to sign with, so the page at
//! `/account/delete` takes a request instead: a contact address and whatever
//! identifies the account (the user id or a device fingerprint from the
//! Account tab, a store order number). A request deletes nothing by itself.
//! Support verifies it and deletes the account with
//! `sharely-server delete-account <user_id> <reference>`
//! (`docs/operations/RUNBOOK.md`).

use axum::{
    Json,
    body::Body,
    extract::State,
    http::{StatusCode, header},
    response::Response,
};
use serde::{Deserialize, Serialize};
use sqlx::{PgPool, Row};

use crate::accounts::{database_error, erase_account, error, hex, unhex_array};
use crate::links::{hardened, read_asset};
use crate::{ApiError, AppState};

const MAX_CONTACT: usize = 254;
const MAX_HINT: usize = 300;
const MAX_DETAILS: usize = 2000;
/// Past this many open requests the form is refused, so it cannot be used to
/// fill the database; support should never be this far behind.
const MAX_OPEN_REQUESTS: i64 = 10_000;

#[derive(Debug, Deserialize)]
pub struct NewDeletionRequest {
    /// An email address or other way to reach the person.
    pub contact: String,
    pub account_hint: Option<String>,
    pub details: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct DeletionRequestReceipt {
    /// Quote this when writing to support.
    pub reference: String,
}

fn clean(text: &str, max: usize) -> Option<String> {
    let text = text.trim();
    (text.chars().count() <= max
        && !text
            .chars()
            .any(|c| c.is_control() && c != '\n' && c != '\t'))
    .then(|| text.to_owned())
}

/// `POST /v1/deletion-requests`: record a request for support. No sign-in.
pub async fn create(
    State(state): State<AppState>,
    Json(request): Json<NewDeletionRequest>,
) -> Result<(StatusCode, Json<DeletionRequestReceipt>), (StatusCode, Json<ApiError>)> {
    let contact = clean(&request.contact, MAX_CONTACT)
        .filter(|contact| contact.len() >= 3 && contact.contains('@') && !contact.contains('\n'))
        .ok_or_else(|| error(StatusCode::BAD_REQUEST, "enter an email address to answer"))?;
    let optional = |text: &Option<String>, max: usize| match text.as_deref().map(str::trim) {
        None | Some("") => Ok(None),
        Some(text) => clean(text, max).map(Some).ok_or_else(|| {
            error(
                StatusCode::BAD_REQUEST,
                "text is too long or not plain text",
            )
        }),
    };
    let account_hint = optional(&request.account_hint, MAX_HINT)?;
    let details = optional(&request.details, MAX_DETAILS)?;

    let open: i64 =
        sqlx::query_scalar("SELECT count(*) FROM deletion_requests WHERE closed_at IS NULL")
            .fetch_one(&state.pool)
            .await
            .map_err(database_error)?;
    if open >= MAX_OPEN_REQUESTS {
        return Err(error(
            StatusCode::SERVICE_UNAVAILABLE,
            "requests are not being accepted right now; write to support",
        ));
    }
    let reference = new_reference();
    sqlx::query(
        "INSERT INTO deletion_requests (reference, contact, account_hint, details)
         VALUES ($1, $2, $3, $4)",
    )
    .bind(&reference)
    .bind(&contact)
    .bind(&account_hint)
    .bind(&details)
    .execute(&state.pool)
    .await
    .map_err(database_error)?;
    tracing::info!(%reference, "an account deletion request was received");
    Ok((
        StatusCode::CREATED,
        Json(DeletionRequestReceipt { reference }),
    ))
}

/// `DR-` and 12 characters without look-alikes (no 0/O, 1/I/L).
fn new_reference() -> String {
    const ALPHABET: &[u8] = b"23456789ABCDEFGHJKMNPQRSTUVWXYZ";
    let random = crypto::random_key();
    let code: String = random[..12]
        .iter()
        .map(|byte| ALPHABET[usize::from(*byte) % ALPHABET.len()] as char)
        .collect();
    format!("DR-{}-{}-{}", &code[..4], &code[4..8], &code[8..])
}

/// `GET /account/delete`: how to delete an account, with the request form.
pub async fn page(State(state): State<AppState>) -> Result<Response, (StatusCode, Json<ApiError>)> {
    let html = read_asset(&state, "delete.html").await?;
    Ok(hardened(Response::builder())
        .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
        .body(Body::from(html))
        .expect("static headers are valid"))
}

/// An open request, for support.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenRequest {
    pub reference: String,
    pub contact: String,
    pub account_hint: Option<String>,
    pub details: Option<String>,
    /// UTC, `YYYY-MM-DD HH:MM`.
    pub received: String,
}

/// Open requests, oldest first.
pub async fn open_requests(pool: &PgPool) -> Result<Vec<OpenRequest>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT reference, contact, account_hint, details,
                to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD HH24:MI') AS received
         FROM deletion_requests WHERE closed_at IS NULL ORDER BY created_at",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows
        .iter()
        .map(|row| OpenRequest {
            reference: row.get("reference"),
            contact: row.get("contact"),
            account_hint: row.get("account_hint"),
            details: row.get("details"),
            received: row.get("received"),
        })
        .collect())
}

/// Close a request without deleting anything, for example when it could not be
/// verified. False if there is no open request with that reference.
pub async fn close_request(
    pool: &PgPool,
    reference: &str,
    outcome: &str,
) -> Result<bool, sqlx::Error> {
    Ok(sqlx::query(
        "UPDATE deletion_requests SET closed_at = now(), outcome = $2
         WHERE reference = $1 AND closed_at IS NULL",
    )
    .bind(reference)
    .bind(outcome)
    .execute(pool)
    .await?
    .rows_affected()
        > 0)
}

#[derive(Debug, PartialEq, Eq)]
pub enum Deleted {
    /// The account was deleted and the request closed.
    Account,
    /// No such account (already deleted?); the request was closed anyway.
    NoAccount,
}

/// Delete a verified request's account and close the request, in one
/// transaction. Fails if the request is not open or the user id is malformed.
pub async fn delete_for_request(
    pool: &PgPool,
    user_id: &str,
    reference: &str,
) -> anyhow::Result<Deleted> {
    let user: [u8; 32] =
        unhex_array(user_id).ok_or_else(|| anyhow::anyhow!("a user id is 64 hex characters"))?;
    let mut transaction = pool.begin().await?;
    let open: Option<i64> = sqlx::query_scalar(
        "SELECT id FROM deletion_requests WHERE reference = $1 AND closed_at IS NULL FOR UPDATE",
    )
    .bind(reference)
    .fetch_optional(&mut *transaction)
    .await?;
    anyhow::ensure!(open.is_some(), "no open request {reference}");
    let existed = erase_account(&mut transaction, &user).await?;
    let outcome = if existed {
        format!("deleted account {}", hex(&user))
    } else {
        format!("no account {}", hex(&user))
    };
    sqlx::query(
        "UPDATE deletion_requests SET closed_at = now(), outcome = $2 WHERE reference = $1",
    )
    .bind(reference)
    .bind(&outcome)
    .execute(&mut *transaction)
    .await?;
    transaction.commit().await?;
    tracing::info!(%reference, existed, "an account was deleted for a verified web request");
    Ok(if existed {
        Deleted::Account
    } else {
        Deleted::NoAccount
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn references_are_readable_and_distinct() {
        let a = new_reference();
        let b = new_reference();
        assert_ne!(a, b);
        assert_eq!(a.len(), "DR-XXXX-XXXX-XXXX".len());
        assert!(a.starts_with("DR-"));
        assert!(!a[3..].contains(['0', 'O', '1', 'I', 'L']));
    }

    #[test]
    fn text_is_trimmed_and_limited() {
        assert_eq!(clean("  a@b.c \n", 10).as_deref(), Some("a@b.c"));
        assert_eq!(clean("line\nline", 20).as_deref(), Some("line\nline"));
        assert_eq!(clean("bell\u{7}", 20), None);
        assert_eq!(clean(&"x".repeat(11), 10), None);
    }
}
