//! The billing HTTP API.
//!
//! - `GET /billing/entitlement`: the account's plan and limits.
//! - `GET /billing/purchase-options`: which providers this server takes, their
//!   product ids, and the account identifiers the apps must pass to Play
//!   Billing and StoreKit.
//! - `POST /billing/purchases`: a Play purchase token or a StoreKit signed
//!   transaction, verified with the store before it changes anything.
//! - `POST /billing/checkout-session`, `POST /billing/portal-session`: Stripe.
//! - `POST /webhooks/{stripe,play,storekit}`: provider notifications.

use axum::{
    Json,
    body::Bytes,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
};
use serde::{Deserialize, Serialize};

use super::{PaymentError, appstore, lifecycle, play, stripe};
use crate::accounts::AuthDevice;
use crate::{ApiError, AppState, EntitlementRecord};

type ApiResult<T> = Result<T, (StatusCode, Json<ApiError>)>;

/// Signed transactions from StoreKit run to a few kilobytes.
const MAX_PURCHASE_TOKEN: usize = 16 * 1024;

fn reject(error: PaymentError) -> (StatusCode, Json<ApiError>) {
    let (status, error) = match error {
        PaymentError::NotConfigured => (
            StatusCode::SERVICE_UNAVAILABLE,
            "payment provider is not configured",
        ),
        PaymentError::Unauthenticated => (StatusCode::UNAUTHORIZED, "invalid webhook signature"),
        PaymentError::Invalid(why) => (StatusCode::BAD_REQUEST, why),
        PaymentError::NotYours => (StatusCode::FORBIDDEN, "purchase belongs to another account"),
        PaymentError::Conflict(why) => (StatusCode::CONFLICT, why),
        PaymentError::NotFound(why) => (StatusCode::NOT_FOUND, why),
        PaymentError::Provider(detail) => {
            tracing::warn!(%detail, "payment provider error");
            (StatusCode::BAD_GATEWAY, "payment provider unavailable")
        }
        PaymentError::Database(error) => {
            tracing::warn!(%error, "payment database error");
            (StatusCode::INTERNAL_SERVER_ERROR, "database unavailable")
        }
    };
    (status, Json(ApiError { error }))
}

pub async fn entitlement(
    State(state): State<AppState>,
    auth: AuthDevice,
) -> ApiResult<Json<EntitlementRecord>> {
    lifecycle::entitlement(&state.pool, &auth.user_id)
        .await
        .map(Json)
        .map_err(|error| reject(error.into()))
}

#[derive(Debug, Serialize)]
pub struct PurchaseOptions {
    /// Stripe Checkout is available (`POST /billing/checkout-session`).
    pub stripe: bool,
    pub play: Option<StoreOptions>,
    pub storekit: Option<StoreOptions>,
}

#[derive(Debug, Serialize)]
pub struct StoreOptions {
    pub product_ids: Vec<String>,
    /// Play: the `obfuscatedAccountId`. StoreKit: the `appAccountToken`.
    pub account_token: String,
}

pub async fn purchase_options(
    State(state): State<AppState>,
    auth: AuthDevice,
) -> ApiResult<Json<PurchaseOptions>> {
    let payments = &state.payments;
    let mut options = PurchaseOptions {
        stripe: payments.stripe.is_some(),
        play: None,
        storekit: None,
    };
    // Record the identifiers now, so notifications that arrive before the app
    // submits its purchase can be matched to the account.
    if let Some(play) = &payments.play {
        let account_token = super::play_account_id(&auth.user_id);
        lifecycle::link_customer(&state.pool, play::PROVIDER, &account_token, &auth.user_id)
            .await
            .map_err(reject)?;
        options.play = Some(StoreOptions {
            product_ids: play.config.product_ids.clone(),
            account_token,
        });
    }
    if let Some(appstore) = &payments.appstore {
        let account_token = super::app_account_token(&auth.user_id);
        lifecycle::link_customer(
            &state.pool,
            appstore::PROVIDER,
            &account_token,
            &auth.user_id,
        )
        .await
        .map_err(reject)?;
        options.storekit = Some(StoreOptions {
            product_ids: appstore.config.product_ids.clone(),
            account_token,
        });
    }
    Ok(Json(options))
}

#[derive(Debug, Deserialize)]
pub struct PurchaseRequest {
    /// `play` or `storekit`.
    pub provider: String,
    /// A Play purchase token, or a StoreKit transaction's JWS representation.
    pub token: String,
}

pub async fn submit_purchase(
    State(state): State<AppState>,
    auth: AuthDevice,
    Json(request): Json<PurchaseRequest>,
) -> ApiResult<Json<EntitlementRecord>> {
    if request.token.is_empty() || request.token.len() > MAX_PURCHASE_TOKEN {
        return Err(reject(PaymentError::Invalid("invalid purchase request")));
    }
    let outcome = match request.provider.as_str() {
        play::PROVIDER => match &state.payments.play {
            Some(play) => {
                play.submit(&state.pool, &auth.user_id, &request.token)
                    .await
            }
            None => Err(PaymentError::NotConfigured),
        },
        appstore::PROVIDER => match &state.payments.appstore {
            Some(appstore) => {
                appstore
                    .submit(&state.pool, &auth.user_id, &request.token)
                    .await
            }
            None => Err(PaymentError::NotConfigured),
        },
        _ => Err(PaymentError::Invalid("invalid payment provider")),
    };
    outcome.map_err(reject)?;
    lifecycle::entitlement(&state.pool, &auth.user_id)
        .await
        .map(Json)
        .map_err(|error| reject(error.into()))
}

#[derive(Debug, Serialize)]
pub struct PaymentUrlRecord {
    pub url: String,
}

pub async fn checkout_session(
    State(state): State<AppState>,
    auth: AuthDevice,
) -> ApiResult<Json<PaymentUrlRecord>> {
    let stripe = state
        .payments
        .stripe
        .as_ref()
        .ok_or_else(|| reject(PaymentError::NotConfigured))?;
    let url = stripe
        .checkout_url(&state.pool, &auth.user_id)
        .await
        .map_err(reject)?;
    Ok(Json(PaymentUrlRecord { url }))
}

pub async fn portal_session(
    State(state): State<AppState>,
    auth: AuthDevice,
) -> ApiResult<Json<PaymentUrlRecord>> {
    let stripe = state
        .payments
        .stripe
        .as_ref()
        .ok_or_else(|| reject(PaymentError::NotConfigured))?;
    let url = stripe
        .portal_url(&state.pool, &auth.user_id)
        .await
        .map_err(reject)?;
    Ok(Json(PaymentUrlRecord { url }))
}

/// Provider notifications. A notification that verifies is stored before it is
/// processed; if processing fails for a reason that may pass (the provider's
/// API, the database), the answer is an error so the provider redelivers, and
/// reconciliation retries it too.
pub async fn webhook(
    State(state): State<AppState>,
    Path(provider): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<StatusCode> {
    let header = |name: &str| headers.get(name).and_then(|value| value.to_str().ok());
    let outcome = match provider.as_str() {
        stripe::PROVIDER => match &state.payments.stripe {
            Some(stripe) => {
                stripe
                    .receive_webhook(&state.pool, header(stripe::SIGNATURE_HEADER), &body)
                    .await
            }
            None => Err(PaymentError::NotConfigured),
        },
        play::PROVIDER => match &state.payments.play {
            Some(play) => {
                play.receive_push(&state.pool, header("authorization"), &body)
                    .await
            }
            None => Err(PaymentError::NotConfigured),
        },
        appstore::PROVIDER => match &state.payments.appstore {
            Some(appstore) => appstore.receive_notification(&state.pool, &body).await,
            None => Err(PaymentError::NotConfigured),
        },
        _ => {
            return Err((
                StatusCode::NOT_FOUND,
                Json(ApiError {
                    error: "unknown payment provider",
                }),
            ));
        }
    };
    outcome.map(|()| StatusCode::OK).map_err(reject)
}
