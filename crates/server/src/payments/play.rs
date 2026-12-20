//! Google Play subscriptions.
//!
//! The Android app buys with Play Billing, passing [`super::play_account_id`] as
//! the obfuscated account id, and submits the purchase token to
//! `POST /billing/purchases`. The server never trusts the token by itself: it
//! asks the Play Developer API (`purchases.subscriptionsv2.get`) for the
//! subscription, checks it was bought for this account, records it and
//! acknowledges it (Play refunds purchases left unacknowledged for three days).
//!
//! Real-time Developer Notifications reach `POST /webhooks/play` through a
//! Pub/Sub push subscription with authentication turned on. Each push carries a
//! Google-signed OIDC token, which is checked; the notification itself only says
//! which purchase changed, and the server fetches its state from the API again.
//!
//! Settings: `SHARELY_PLAY_PACKAGE_NAME`, `SHARELY_PLAY_SERVICE_ACCOUNT_FILE` (a
//! service-account key with access to the app in Play Console),
//! `SHARELY_PLAY_PUBSUB_AUDIENCE` (the audience set on the push subscription,
//! normally the endpoint URL), `SHARELY_PLAY_PUBSUB_SERVICE_ACCOUNT` (the
//! service account the push subscription authenticates as) and optionally
//! `SHARELY_PLAY_PRODUCT_IDS` (comma-separated, default `paid.monthly`).

use anyhow::{Context, Result, bail};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::Value;
use sqlx::PgPool;

use super::google::{GOOGLE_CERTS_URL, OidcVerifier, ServiceAccount, TokenSource};
use super::lifecycle::{self, SubState, SubscriptionUpdate};
use super::{PaymentError, time::parse_rfc3339, unix_now};

pub const PROVIDER: &str = "play";
const SCOPE: &str = "https://www.googleapis.com/auth/androidpublisher";
pub const API: &str = "https://androidpublisher.googleapis.com";
/// `voidedPurchaseNotification.productType` for subscriptions.
const VOIDED_SUBSCRIPTION: i64 = 1;

#[derive(Clone)]
pub struct PlayConfig {
    pub package_name: String,
    pub service_account: ServiceAccount,
    pub product_ids: Vec<String>,
    pub pubsub_audience: String,
    pub pubsub_service_account: String,
    /// `https://androidpublisher.googleapis.com`; tests point it elsewhere.
    pub api_base: String,
    /// Google's OIDC signing keys.
    pub certs_url: String,
}

impl PlayConfig {
    pub(crate) fn from_env(var: &impl Fn(&str) -> Option<String>) -> Result<Option<Self>> {
        let names = [
            "SHARELY_PLAY_PACKAGE_NAME",
            "SHARELY_PLAY_SERVICE_ACCOUNT_FILE",
            "SHARELY_PLAY_PUBSUB_AUDIENCE",
            "SHARELY_PLAY_PUBSUB_SERVICE_ACCOUNT",
        ];
        let values: Vec<Option<String>> = names.iter().map(|name| var(name)).collect();
        if values.iter().all(Option::is_none) {
            return Ok(None);
        }
        if let Some(index) = values.iter().position(Option::is_none) {
            bail!(
                "{} must be set with the other SHARELY_PLAY_* settings",
                names[index]
            );
        }
        let [package_name, key_file, audience, push_account] =
            <[Option<String>; 4]>::try_from(values).expect("four settings");
        let key_file = key_file.expect("checked");
        let json = std::fs::read_to_string(&key_file)
            .with_context(|| format!("read SHARELY_PLAY_SERVICE_ACCOUNT_FILE {key_file}"))?;
        let product_ids = var("SHARELY_PLAY_PRODUCT_IDS")
            .unwrap_or_else(|| "paid.monthly".into())
            .split(',')
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .map(str::to_owned)
            .collect();
        Ok(Some(Self {
            package_name: package_name.expect("checked"),
            service_account: ServiceAccount::from_json(&json)?,
            product_ids,
            pubsub_audience: audience.expect("checked"),
            pubsub_service_account: push_account.expect("checked"),
            api_base: API.into(),
            certs_url: GOOGLE_CERTS_URL.into(),
        }))
    }
}

pub struct Play {
    pub(crate) config: PlayConfig,
    client: reqwest::Client,
    tokens: TokenSource,
    push_auth: OidcVerifier,
}

/// What the Play Developer API says about a purchase token.
#[derive(Debug, Clone, PartialEq)]
struct PlaySubscription {
    state: SubState,
    product_id: String,
    expiry: Option<i64>,
    auto_renew: Option<bool>,
    account_id: Option<String>,
    needs_acknowledgement: bool,
    linked_token: Option<String>,
}

impl Play {
    pub fn new(config: PlayConfig, client: reqwest::Client) -> Result<Self> {
        let tokens = TokenSource::new(config.service_account.clone(), SCOPE)?;
        let push_auth = OidcVerifier::new(
            config.certs_url.clone(),
            config.pubsub_audience.clone(),
            config.pubsub_service_account.clone(),
        );
        Ok(Self {
            config,
            client,
            tokens,
            push_auth,
        })
    }

    /// A purchase token the app submitted for `user_id`.
    pub async fn submit(
        &self,
        pool: &PgPool,
        user_id: &str,
        token: &str,
    ) -> Result<(), PaymentError> {
        let subscription = self.fetch(token).await?;
        match &subscription.account_id {
            Some(account) if *account == super::play_account_id(user_id) => {}
            Some(_) => return Err(PaymentError::NotYours),
            None => return Err(PaymentError::Invalid("purchase is not bound to an account")),
        }
        lifecycle::link_customer(pool, PROVIDER, &super::play_account_id(user_id), user_id).await?;
        self.record(pool, token, &subscription, user_id).await
    }

    /// Fetch the purchase's state again and apply it: for notifications and
    /// reconciliation. A purchase no account can be found for is left for the
    /// app to submit.
    pub async fn sync(&self, pool: &PgPool, token: &str) -> Result<(), PaymentError> {
        let subscription = self.fetch(token).await?;
        let known: Option<String> = sqlx::query_scalar(
            "SELECT user_id FROM billing_subscriptions WHERE provider = $1 AND provider_ref = $2",
        )
        .bind(PROVIDER)
        .bind(token)
        .fetch_optional(pool)
        .await?;
        let owner = match known {
            Some(user_id) => Some(user_id),
            None => match &subscription.account_id {
                Some(account) => lifecycle::customer_user(pool, PROVIDER, account).await?,
                None => None,
            },
        };
        let Some(user_id) = owner else {
            tracing::info!("Play notification for a purchase not yet linked to an account");
            return Ok(());
        };
        self.record(pool, token, &subscription, &user_id).await
    }

    async fn record(
        &self,
        pool: &PgPool,
        token: &str,
        subscription: &PlaySubscription,
        user_id: &str,
    ) -> Result<(), PaymentError> {
        lifecycle::apply(
            pool,
            &SubscriptionUpdate {
                provider: PROVIDER,
                provider_ref: token.to_owned(),
                user_id: user_id.to_owned(),
                product_id: subscription.product_id.clone(),
                state: subscription.state,
                period_end: subscription.expiry,
                auto_renew: subscription.auto_renew,
                observed_at: unix_now(),
            },
        )
        .await?;
        if let Some(old) = &subscription.linked_token {
            lifecycle::replace(pool, PROVIDER, old, user_id).await?;
        }
        if subscription.needs_acknowledgement && subscription.state.entitled() {
            // A failure here is retried by reconciliation, which syncs again.
            if let Err(error) = self.acknowledge(&subscription.product_id, token).await {
                tracing::warn!(%error, "could not acknowledge a Play purchase");
            }
        }
        Ok(())
    }

    /// A Pub/Sub push to `/webhooks/play`.
    pub async fn receive_push(
        &self,
        pool: &PgPool,
        authorization: Option<&str>,
        body: &[u8],
    ) -> Result<(), PaymentError> {
        let jwt = authorization
            .and_then(|value| value.strip_prefix("Bearer "))
            .ok_or(PaymentError::Unauthenticated)?;
        self.push_auth.verify(&self.client, jwt, unix_now()).await?;
        let push: Value =
            serde_json::from_slice(body).map_err(|_| PaymentError::Invalid("push body"))?;
        let message_id = push["message"]["messageId"]
            .as_str()
            .or_else(|| push["message"]["message_id"].as_str())
            .ok_or(PaymentError::Invalid("push message id"))?;
        let data = push["message"]["data"]
            .as_str()
            .and_then(|data| STANDARD.decode(data).ok())
            .and_then(|data| serde_json::from_slice::<Value>(&data).ok())
            .ok_or(PaymentError::Invalid("push data"))?;
        if !lifecycle::record_event(pool, PROVIDER, message_id, &data).await? {
            return Ok(());
        }
        let outcome = self.process(pool, &data).await;
        lifecycle::finish_event(pool, PROVIDER, message_id, outcome.as_ref().map(|_| ())).await?;
        super::settle(outcome)
    }

    /// Act on a decoded developer notification.
    pub async fn process(&self, pool: &PgPool, notification: &Value) -> Result<(), PaymentError> {
        if notification["packageName"].as_str() != Some(self.config.package_name.as_str()) {
            return Err(PaymentError::Invalid("notification for another app"));
        }
        if let Some(changed) = notification.get("subscriptionNotification") {
            let token = changed["purchaseToken"]
                .as_str()
                .ok_or(PaymentError::Invalid("purchase token"))?;
            return self.sync(pool, token).await;
        }
        if let Some(voided) = notification.get("voidedPurchaseNotification") {
            if voided["productType"].as_i64() != Some(VOIDED_SUBSCRIPTION) {
                return Ok(());
            }
            let token = voided["purchaseToken"]
                .as_str()
                .ok_or(PaymentError::Invalid("purchase token"))?;
            lifecycle::revoke(pool, PROVIDER, token).await?;
            return Ok(());
        }
        // Test and one-time product notifications need nothing.
        Ok(())
    }

    async fn fetch(&self, token: &str) -> Result<PlaySubscription, PaymentError> {
        if !valid_token(token) {
            return Err(PaymentError::Invalid("purchase token"));
        }
        let url = format!(
            "{}/androidpublisher/v3/applications/{}/purchases/subscriptionsv2/tokens/{token}",
            self.config.api_base, self.config.package_name
        );
        let access = self.tokens.token(&self.client).await?;
        let response = self
            .client
            .get(url)
            .bearer_auth(access)
            .send()
            .await
            .map_err(|error| PaymentError::Provider(format!("Play: {error}")))?;
        match response.status().as_u16() {
            200 => {}
            // The token is unknown, or so old Play no longer keeps it.
            400 | 404 | 410 => return Err(PaymentError::Invalid("unknown purchase token")),
            401 => {
                self.tokens.forget();
                return Err(PaymentError::Provider(
                    "Play refused the access token".into(),
                ));
            }
            status => return Err(PaymentError::Provider(format!("Play answered {status}"))),
        }
        let body: Value = response
            .json()
            .await
            .map_err(|error| PaymentError::Provider(format!("Play: {error}")))?;
        parse_subscription(&body).ok_or(PaymentError::Provider(
            "Play sent a subscription without a product".into(),
        ))
    }

    async fn acknowledge(&self, product_id: &str, token: &str) -> Result<(), PaymentError> {
        if !valid_token(product_id) {
            return Err(PaymentError::Invalid("product id"));
        }
        let url = format!(
            "{}/androidpublisher/v3/applications/{}/purchases/subscriptions/{product_id}/tokens/{token}:acknowledge",
            self.config.api_base, self.config.package_name
        );
        let access = self.tokens.token(&self.client).await?;
        let response = self
            .client
            .post(url)
            .bearer_auth(access)
            .json(&serde_json::json!({}))
            .send()
            .await
            .map_err(|error| PaymentError::Provider(format!("Play: {error}")))?;
        if response.status().is_success() {
            Ok(())
        } else {
            Err(PaymentError::Provider(format!(
                "Play acknowledgement answered {}",
                response.status().as_u16()
            )))
        }
    }
}

/// Purchase tokens and product ids go into URL paths unencoded, so only
/// URL-safe characters are accepted.
fn valid_token(token: &str) -> bool {
    !token.is_empty()
        && token.len() <= 4096
        && token
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_'))
}

fn parse_subscription(body: &Value) -> Option<PlaySubscription> {
    // A subscription has one line item per base plan; the one that runs longest
    // decides.
    let item = body["lineItems"]
        .as_array()?
        .iter()
        .max_by_key(|item| item["expiryTime"].as_str().and_then(parse_rfc3339))?;
    let product_id = item["productId"].as_str()?.to_owned();
    let auto_renew = item["autoRenewingPlan"]["autoRenewEnabled"].as_bool().or(
        // A prepaid plan never renews.
        item.get("prepaidPlan").map(|_| false),
    );
    let state = match body["subscriptionState"].as_str().unwrap_or_default() {
        "SUBSCRIPTION_STATE_ACTIVE" if auto_renew == Some(false) => SubState::Canceled,
        "SUBSCRIPTION_STATE_ACTIVE" => SubState::Active,
        "SUBSCRIPTION_STATE_IN_GRACE_PERIOD" => SubState::Grace,
        "SUBSCRIPTION_STATE_ON_HOLD" => SubState::OnHold,
        "SUBSCRIPTION_STATE_PAUSED" => SubState::Paused,
        "SUBSCRIPTION_STATE_CANCELED" => SubState::Canceled,
        "SUBSCRIPTION_STATE_EXPIRED" | "SUBSCRIPTION_STATE_PENDING_PURCHASE_CANCELED" => {
            SubState::Expired
        }
        // Pending, or a state added after this was written: no access.
        _ => SubState::Pending,
    };
    Some(PlaySubscription {
        state,
        product_id,
        expiry: item["expiryTime"].as_str().and_then(parse_rfc3339),
        auto_renew,
        account_id: body["externalAccountIdentifiers"]["obfuscatedExternalAccountId"]
            .as_str()
            .map(str::to_owned),
        needs_acknowledgement: body["acknowledgementState"] == "ACKNOWLEDGEMENT_STATE_PENDING",
        linked_token: body["linkedPurchaseToken"].as_str().map(str::to_owned),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn maps_play_subscription_states() {
        let body = |state: &str, renew: bool| {
            json!({
                "subscriptionState": state,
                "acknowledgementState": "ACKNOWLEDGEMENT_STATE_PENDING",
                "externalAccountIdentifiers": { "obfuscatedExternalAccountId": "acct" },
                "linkedPurchaseToken": "old-token",
                "lineItems": [
                    { "productId": "paid.monthly", "expiryTime": "2026-01-01T00:00:00Z",
                      "autoRenewingPlan": { "autoRenewEnabled": renew } },
                    { "productId": "paid.yearly", "expiryTime": "2026-06-01T00:00:00.5Z",
                      "autoRenewingPlan": { "autoRenewEnabled": renew } }
                ]
            })
        };
        let active = parse_subscription(&body("SUBSCRIPTION_STATE_ACTIVE", true)).unwrap();
        assert_eq!(active.state, SubState::Active);
        assert_eq!(active.product_id, "paid.yearly");
        assert_eq!(active.expiry, parse_rfc3339("2026-06-01T00:00:00Z"));
        assert_eq!(active.account_id.as_deref(), Some("acct"));
        assert!(active.needs_acknowledgement);
        assert_eq!(active.linked_token.as_deref(), Some("old-token"));

        let cases = [
            ("SUBSCRIPTION_STATE_ACTIVE", false, SubState::Canceled),
            ("SUBSCRIPTION_STATE_IN_GRACE_PERIOD", true, SubState::Grace),
            ("SUBSCRIPTION_STATE_ON_HOLD", true, SubState::OnHold),
            ("SUBSCRIPTION_STATE_PAUSED", true, SubState::Paused),
            ("SUBSCRIPTION_STATE_CANCELED", false, SubState::Canceled),
            ("SUBSCRIPTION_STATE_EXPIRED", false, SubState::Expired),
            ("SUBSCRIPTION_STATE_PENDING", true, SubState::Pending),
            ("SUBSCRIPTION_STATE_SOMETHING_NEW", true, SubState::Pending),
        ];
        for (state, renew, expected) in cases {
            assert_eq!(
                parse_subscription(&body(state, renew)).unwrap().state,
                expected,
                "{state}"
            );
        }
        assert!(parse_subscription(&json!({ "lineItems": [] })).is_none());
    }

    #[test]
    fn tokens_must_be_url_safe() {
        assert!(valid_token("abc.DEF-123_x"));
        assert!(!valid_token(""));
        assert!(!valid_token("a/b"));
        assert!(!valid_token("a?b"));
        assert!(!valid_token(&"a".repeat(4097)));
    }
}
