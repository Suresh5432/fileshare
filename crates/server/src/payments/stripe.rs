//! Stripe, the hosted card checkout for web and desktop.
//!
//! `POST /billing/checkout-session` opens a Stripe Checkout session for the
//! signed-in account and returns its URL; the app opens it in the browser.
//! Card details are only ever typed into Stripe's page. The account is named in
//! the session (`client_reference_id` and subscription metadata), and the
//! success and cancel pages come from the server's settings, never the client.
//! `POST /billing/portal-session` opens the Customer Portal, where the customer
//! changes their card or cancels.
//!
//! Stripe tells the server what happened through webhooks to
//! `POST /webhooks/stripe`, signed with the endpoint's secret. Subscription
//! events are not trusted for their contents: the server fetches the
//! subscription from the API and applies what it says now, so late or repeated
//! events cannot roll it back. A full refund or a dispute revokes the account's
//! Stripe subscriptions and cancels them at Stripe.
//!
//! Settings: `SHARELY_STRIPE_SECRET_KEY` (a secret or restricted key),
//! `SHARELY_STRIPE_WEBHOOK_SECRET` (`whsec_...`), `SHARELY_STRIPE_PRICE_ID` (the
//! paid plan's recurring price), `SHARELY_STRIPE_SUCCESS_URL`,
//! `SHARELY_STRIPE_CANCEL_URL`, and optionally
//! `SHARELY_STRIPE_PORTAL_RETURN_URL` (defaults to the success URL).

use anyhow::{Result, bail};
use serde_json::Value;
use sqlx::PgPool;

use super::lifecycle::{self, SubState, SubscriptionUpdate};
use super::{PaymentError, unix_now, valid_redirect_url, verify_signature};

pub const PROVIDER: &str = "stripe";
pub const API: &str = "https://api.stripe.com";
pub const SIGNATURE_HEADER: &str = "stripe-signature";
/// Metadata key naming the account on sessions and subscriptions.
const USER_METADATA: &str = "sharely_user_id";

#[derive(Clone)]
pub struct StripeConfig {
    pub secret_key: String,
    pub webhook_secret: String,
    pub price_id: String,
    pub success_url: String,
    pub cancel_url: String,
    pub portal_return_url: String,
    /// `https://api.stripe.com`; tests point it elsewhere.
    pub api_base: String,
}

impl StripeConfig {
    pub(crate) fn from_env(var: &impl Fn(&str) -> Option<String>) -> Result<Option<Self>> {
        let names = [
            "SHARELY_STRIPE_SECRET_KEY",
            "SHARELY_STRIPE_WEBHOOK_SECRET",
            "SHARELY_STRIPE_PRICE_ID",
            "SHARELY_STRIPE_SUCCESS_URL",
            "SHARELY_STRIPE_CANCEL_URL",
        ];
        let values: Vec<Option<String>> = names.iter().map(|name| var(name)).collect();
        if values.iter().all(Option::is_none) && var("SHARELY_STRIPE_PORTAL_RETURN_URL").is_none() {
            return Ok(None);
        }
        if let Some(index) = values.iter().position(Option::is_none) {
            bail!(
                "{} must be set with the other SHARELY_STRIPE_* settings",
                names[index]
            );
        }
        let [
            secret_key,
            webhook_secret,
            price_id,
            success_url,
            cancel_url,
        ] = <[Option<String>; 5]>::try_from(values)
            .expect("five settings")
            .map(|value| value.expect("checked"));
        let config = Self {
            portal_return_url: var("SHARELY_STRIPE_PORTAL_RETURN_URL")
                .unwrap_or_else(|| success_url.clone()),
            secret_key,
            webhook_secret,
            price_id,
            success_url,
            cancel_url,
            api_base: API.into(),
        };
        config.validate()?;
        Ok(Some(config))
    }

    pub fn validate(&self) -> Result<()> {
        if !(self.secret_key.starts_with("sk_") || self.secret_key.starts_with("rk_")) {
            bail!("SHARELY_STRIPE_SECRET_KEY is not a Stripe secret or restricted key");
        }
        if self.webhook_secret.len() < 16 {
            bail!("SHARELY_STRIPE_WEBHOOK_SECRET is too short");
        }
        if !self.price_id.starts_with("price_") || !valid_id(&self.price_id) {
            bail!("SHARELY_STRIPE_PRICE_ID is not a Stripe price id");
        }
        for (name, url) in [
            ("SHARELY_STRIPE_SUCCESS_URL", &self.success_url),
            ("SHARELY_STRIPE_CANCEL_URL", &self.cancel_url),
            ("SHARELY_STRIPE_PORTAL_RETURN_URL", &self.portal_return_url),
        ] {
            if !valid_redirect_url(url) {
                bail!("{name} must be an https:// URL");
            }
        }
        Ok(())
    }
}

pub struct Stripe {
    pub(crate) config: StripeConfig,
    client: reqwest::Client,
}

impl Stripe {
    pub fn new(config: StripeConfig, client: reqwest::Client) -> Self {
        Self { config, client }
    }

    /// A Checkout session that subscribes `user_id` to the paid plan.
    pub async fn checkout_url(&self, pool: &PgPool, user_id: &str) -> Result<String, PaymentError> {
        if lifecycle::has_live_subscription(pool, user_id).await? {
            return Err(PaymentError::Conflict("already subscribed"));
        }
        let customer = lifecycle::user_customer(pool, PROVIDER, user_id).await?;
        let mut form = vec![
            ("mode", "subscription"),
            ("line_items[0][price]", self.config.price_id.as_str()),
            ("line_items[0][quantity]", "1"),
            ("client_reference_id", user_id),
            ("success_url", self.config.success_url.as_str()),
            ("cancel_url", self.config.cancel_url.as_str()),
            ("metadata[sharely_user_id]", user_id),
            ("subscription_data[metadata][sharely_user_id]", user_id),
        ];
        if let Some(customer) = &customer {
            form.push(("customer", customer));
        }
        let session = self.post("/v1/checkout/sessions", &form).await?;
        session["url"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| PaymentError::Provider("Stripe sent a session without a URL".into()))
    }

    /// A Customer Portal session for an account that has paid through Stripe.
    pub async fn portal_url(&self, pool: &PgPool, user_id: &str) -> Result<String, PaymentError> {
        let customer = lifecycle::user_customer(pool, PROVIDER, user_id)
            .await?
            .ok_or(PaymentError::NotFound("no Stripe billing account"))?;
        let session = self
            .post(
                "/v1/billing_portal/sessions",
                &[
                    ("customer", customer.as_str()),
                    ("return_url", self.config.portal_return_url.as_str()),
                ],
            )
            .await?;
        session["url"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| PaymentError::Provider("Stripe sent a session without a URL".into()))
    }

    /// A webhook delivery to `/webhooks/stripe`.
    pub async fn receive_webhook(
        &self,
        pool: &PgPool,
        signature: Option<&str>,
        body: &[u8],
    ) -> Result<(), PaymentError> {
        let signed = signature.is_some_and(|header| {
            verify_signature(
                self.config.webhook_secret.as_bytes(),
                header,
                body,
                unix_now(),
            )
        });
        if !signed {
            return Err(PaymentError::Unauthenticated);
        }
        let event: Value =
            serde_json::from_slice(body).map_err(|_| PaymentError::Invalid("webhook body"))?;
        let event_id = event["id"]
            .as_str()
            .ok_or(PaymentError::Invalid("event id"))?;
        if !lifecycle::record_event(pool, PROVIDER, event_id, &event).await? {
            return Ok(());
        }
        let outcome = self.process(pool, &event).await;
        lifecycle::finish_event(pool, PROVIDER, event_id, outcome.as_ref().map(|_| ())).await?;
        super::settle(outcome)
    }

    /// Act on a verified event.
    pub async fn process(&self, pool: &PgPool, event: &Value) -> Result<(), PaymentError> {
        let object = &event["data"]["object"];
        match event["type"].as_str().unwrap_or_default() {
            "checkout.session.completed" | "checkout.session.async_payment_succeeded" => {
                if object["mode"] != "subscription" {
                    return Ok(());
                }
                let user_id = object["client_reference_id"]
                    .as_str()
                    .filter(|user| valid_user_id(user))
                    .ok_or(PaymentError::Invalid("checkout session without an account"))?;
                if let Some(customer) = object["customer"].as_str() {
                    lifecycle::link_customer(pool, PROVIDER, customer, user_id).await?;
                }
                match object["subscription"].as_str() {
                    Some(subscription) => self.sync(pool, subscription, Some(user_id)).await,
                    None => Ok(()),
                }
            }
            "customer.subscription.created"
            | "customer.subscription.updated"
            | "customer.subscription.deleted"
            | "customer.subscription.paused"
            | "customer.subscription.resumed" => {
                let id = object["id"]
                    .as_str()
                    .ok_or(PaymentError::Invalid("subscription id"))?;
                self.sync(pool, id, None).await
            }
            "invoice.paid" | "invoice.payment_succeeded" | "invoice.payment_failed" => {
                // `subscription` moved under `parent` in the 2025 API versions.
                let id = object["subscription"]
                    .as_str()
                    .or_else(|| object["parent"]["subscription_details"]["subscription"].as_str());
                match id {
                    Some(id) => self.sync(pool, id, None).await,
                    None => Ok(()),
                }
            }
            "charge.refunded" => {
                // A partial refund leaves the subscription alone.
                if object["refunded"] != Value::Bool(true) {
                    return Ok(());
                }
                match object["customer"].as_str() {
                    Some(customer) => self.revoke_customer(pool, customer).await,
                    None => Ok(()),
                }
            }
            "charge.dispute.created" => {
                let charge_id = object["charge"]
                    .as_str()
                    .ok_or(PaymentError::Invalid("dispute without a charge"))?;
                let charge = self
                    .get(&format!("/v1/charges/{}", checked(charge_id)?))
                    .await?;
                match charge["customer"].as_str() {
                    Some(customer) => self.revoke_customer(pool, customer).await,
                    None => Ok(()),
                }
            }
            _ => Ok(()),
        }
    }

    /// Fetch a subscription and apply its current state.
    pub async fn sync(
        &self,
        pool: &PgPool,
        subscription_id: &str,
        user_hint: Option<&str>,
    ) -> Result<(), PaymentError> {
        let subscription = self
            .get(&format!("/v1/subscriptions/{}", checked(subscription_id)?))
            .await?;
        let customer = subscription["customer"].as_str();
        let metadata_user = subscription["metadata"][USER_METADATA]
            .as_str()
            .filter(|user| valid_user_id(user));
        let user_id = match metadata_user.or(user_hint) {
            Some(user_id) => Some(user_id.to_owned()),
            None => match customer {
                Some(customer) => lifecycle::customer_user(pool, PROVIDER, customer).await?,
                None => None,
            },
        };
        let Some(user_id) = user_id else {
            tracing::warn!(
                subscription = subscription_id,
                "Stripe subscription for no known account"
            );
            return Ok(());
        };
        if let Some(customer) = customer {
            lifecycle::link_customer(pool, PROVIDER, customer, &user_id).await?;
        }
        let update = parse_subscription(&subscription, &user_id).ok_or(PaymentError::Provider(
            "Stripe sent a subscription without a price".into(),
        ))?;
        lifecycle::apply(pool, &update).await
    }

    /// A full refund or a dispute: take the plan away and stop billing.
    async fn revoke_customer(&self, pool: &PgPool, customer: &str) -> Result<(), PaymentError> {
        let Some(user_id) = lifecycle::customer_user(pool, PROVIDER, customer).await? else {
            return Ok(());
        };
        for (subscription, state) in lifecycle::user_subscriptions(pool, PROVIDER, &user_id).await?
        {
            if matches!(state.as_str(), "revoked" | "expired" | "replaced") {
                continue;
            }
            lifecycle::revoke(pool, PROVIDER, &subscription).await?;
            self.cancel(&subscription).await?;
        }
        Ok(())
    }

    /// Cancel every Stripe subscription of an account that may still bill, for
    /// account deletion.
    pub async fn cancel_for_account(
        &self,
        pool: &PgPool,
        user_id: &str,
    ) -> Result<(), PaymentError> {
        for (subscription, state) in lifecycle::user_subscriptions(pool, PROVIDER, user_id).await? {
            if !matches!(state.as_str(), "revoked" | "expired" | "replaced") {
                self.cancel(&subscription).await?;
            }
        }
        Ok(())
    }

    async fn cancel(&self, subscription_id: &str) -> Result<(), PaymentError> {
        let response = self
            .client
            .delete(format!(
                "{}/v1/subscriptions/{}",
                self.config.api_base,
                checked(subscription_id)?
            ))
            .bearer_auth(&self.config.secret_key)
            .send()
            .await
            .map_err(|error| PaymentError::Provider(format!("Stripe: {error}")))?;
        match response.status().as_u16() {
            // Already canceled or gone.
            200 | 404 => Ok(()),
            status => Err(PaymentError::Provider(format!("Stripe answered {status}"))),
        }
    }

    async fn get(&self, path: &str) -> Result<Value, PaymentError> {
        let response = self
            .client
            .get(format!("{}{path}", self.config.api_base))
            .bearer_auth(&self.config.secret_key)
            .send()
            .await
            .map_err(|error| PaymentError::Provider(format!("Stripe: {error}")))?;
        Self::read(response).await
    }

    async fn post(&self, path: &str, form: &[(&str, &str)]) -> Result<Value, PaymentError> {
        let body = form
            .iter()
            .map(|(name, value)| format!("{}={}", form_encode(name), form_encode(value)))
            .collect::<Vec<_>>()
            .join("&");
        let response = self
            .client
            .post(format!("{}{path}", self.config.api_base))
            .bearer_auth(&self.config.secret_key)
            .header("content-type", "application/x-www-form-urlencoded")
            .body(body)
            .send()
            .await
            .map_err(|error| PaymentError::Provider(format!("Stripe: {error}")))?;
        Self::read(response).await
    }

    async fn read(response: reqwest::Response) -> Result<Value, PaymentError> {
        let status = response.status().as_u16();
        if status == 404 {
            return Err(PaymentError::Invalid("unknown Stripe object"));
        }
        if !(200..300).contains(&status) {
            return Err(PaymentError::Provider(format!("Stripe answered {status}")));
        }
        response
            .json()
            .await
            .map_err(|error| PaymentError::Provider(format!("Stripe: {error}")))
    }
}

fn parse_subscription(subscription: &Value, user_id: &str) -> Option<SubscriptionUpdate> {
    let id = subscription["id"].as_str()?;
    let item = subscription["items"]["data"].as_array()?.first()?;
    let price = item["price"]["id"].as_str()?;
    // The period end moved from the subscription to its items in 2025.
    let period_end = item["current_period_end"]
        .as_i64()
        .or_else(|| subscription["current_period_end"].as_i64());
    let renewing = subscription["cancel_at_period_end"] != Value::Bool(true)
        && subscription["cancel_at"].is_null();
    let state = match subscription["status"].as_str().unwrap_or_default() {
        "active" | "trialing" if renewing => SubState::Active,
        "active" | "trialing" => SubState::Canceled,
        // Stripe is retrying the renewal payment; access continues meanwhile.
        "past_due" => SubState::Grace,
        "unpaid" => SubState::OnHold,
        "paused" => SubState::Paused,
        "incomplete" => SubState::Pending,
        "canceled" | "incomplete_expired" => SubState::Expired,
        _ => SubState::Pending,
    };
    Some(SubscriptionUpdate {
        provider: PROVIDER,
        provider_ref: id.to_owned(),
        user_id: user_id.to_owned(),
        product_id: price.to_owned(),
        state,
        period_end,
        auto_renew: Some(renewing),
        observed_at: unix_now(),
    })
}

/// Stripe ids are letters, digits and underscores; anything else is refused
/// before it reaches a URL path.
fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 255
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

fn checked(id: &str) -> Result<&str, PaymentError> {
    if valid_id(id) {
        Ok(id)
    } else {
        Err(PaymentError::Invalid("Stripe id"))
    }
}

fn valid_user_id(user_id: &str) -> bool {
    user_id.len() == 64
        && user_id
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// `application/x-www-form-urlencoded`, as Stripe's API takes.
fn form_encode(text: &str) -> String {
    let mut encoded = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                encoded.push(byte as char)
            }
            _ => encoded.push_str(&format!("%{byte:02X}")),
        }
    }
    encoded
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn subscription(status: &str, cancel_at_period_end: bool) -> Value {
        json!({
            "id": "sub_123",
            "customer": "cus_1",
            "status": status,
            "cancel_at_period_end": cancel_at_period_end,
            "cancel_at": null,
            "items": { "data": [ { "price": { "id": "price_paid" }, "current_period_end": 1_900_000_000 } ] }
        })
    }

    #[test]
    fn maps_stripe_subscription_states() {
        let user = "a".repeat(64);
        let cases = [
            ("active", false, SubState::Active),
            ("trialing", false, SubState::Active),
            ("active", true, SubState::Canceled),
            ("past_due", false, SubState::Grace),
            ("unpaid", false, SubState::OnHold),
            ("paused", false, SubState::Paused),
            ("incomplete", false, SubState::Pending),
            ("incomplete_expired", false, SubState::Expired),
            ("canceled", false, SubState::Expired),
        ];
        for (status, cancelling, expected) in cases {
            let update = parse_subscription(&subscription(status, cancelling), &user).unwrap();
            assert_eq!(update.state, expected, "{status}");
            assert_eq!(update.product_id, "price_paid");
            assert_eq!(update.period_end, Some(1_900_000_000));
        }
        // The pre-2025 shape keeps the period end on the subscription.
        let mut old = subscription("active", false);
        old["items"]["data"][0]
            .as_object_mut()
            .unwrap()
            .remove("current_period_end");
        old["current_period_end"] = json!(1_800_000_000);
        assert_eq!(
            parse_subscription(&old, &user).unwrap().period_end,
            Some(1_800_000_000)
        );
    }

    #[test]
    fn form_values_are_percent_encoded() {
        assert_eq!(
            form_encode("https://a.example/done?x=1&y=2"),
            "https%3A%2F%2Fa.example%2Fdone%3Fx%3D1%26y%3D2"
        );
        assert_eq!(
            form_encode("line_items[0][price]"),
            "line_items%5B0%5D%5Bprice%5D"
        );
    }

    #[test]
    fn ids_cannot_escape_the_path() {
        assert!(valid_id("sub_1NqX"));
        assert!(!valid_id("sub_1/../charges"));
        assert!(!valid_id(""));
        assert!(checked("cus_1?expand=x").is_err());
    }

    #[test]
    fn configuration_is_validated() {
        let good = StripeConfig {
            secret_key: "sk_test_abc".into(),
            webhook_secret: "whsec_0123456789abcdef".into(),
            price_id: "price_123".into(),
            success_url: "https://sharely.example/paid".into(),
            cancel_url: "https://sharely.example/plans".into(),
            portal_return_url: "https://sharely.example/plans".into(),
            api_base: API.into(),
        };
        assert!(good.validate().is_ok());
        for broken in [
            StripeConfig {
                secret_key: "pk_live_abc".into(),
                ..good.clone()
            },
            StripeConfig {
                price_id: "prod_123".into(),
                ..good.clone()
            },
            StripeConfig {
                success_url: "http://sharely.example/paid".into(),
                ..good.clone()
            },
            StripeConfig {
                webhook_secret: "short".into(),
                ..good.clone()
            },
        ] {
            assert!(broken.validate().is_err());
        }
    }
}
