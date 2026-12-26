//! The public home, privacy-policy and support pages.
//!
//! They are published only when the operator names a support address
//! (`SHARELY_SUPPORT_EMAIL`): a policy with nobody to write to would be worse than
//! none. The pages are static files beside the link page, with the address and the
//! backup retention period filled in here.

use axum::{
    Json,
    body::Body,
    extract::State,
    http::{StatusCode, header},
    response::Response,
};

use crate::accounts::error;
use crate::links::{hardened, read_asset};
use crate::{ApiError, AppState};

/// What the operator publishes on the pages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SiteInfo {
    support_email: String,
    backup_days: u32,
}

impl SiteInfo {
    /// `None` unless `support_email` is a plain address: one `@`, no spaces or
    /// characters that mean something in HTML.
    pub fn new(support_email: &str, backup_days: u32) -> Option<Self> {
        let email = support_email.trim();
        let (name, host) = email.split_once('@')?;
        let plain = |part: &str| {
            !part.is_empty()
                && part
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "._+-".contains(c))
        };
        (email.len() <= 254 && plain(name) && plain(host) && host.contains('.')).then(|| Self {
            support_email: email.to_owned(),
            backup_days,
        })
    }
}

async fn page(state: &AppState, file: &str) -> Result<Response, (StatusCode, Json<ApiError>)> {
    let site = state
        .site
        .as_ref()
        .ok_or_else(|| error(StatusCode::NOT_FOUND, "not found"))?;
    let html = String::from_utf8_lossy(&read_asset(state, file).await?)
        .replace("{{SUPPORT_EMAIL}}", &site.support_email)
        .replace("{{BACKUP_DAYS}}", &site.backup_days.to_string());
    Ok(hardened(Response::builder())
        .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
        .body(Body::from(html))
        .expect("static headers are valid"))
}

/// `GET /`: what Sharely is, with links to the pages below.
pub async fn home(State(state): State<AppState>) -> Result<Response, (StatusCode, Json<ApiError>)> {
    page(&state, "home.html").await
}

/// `GET /privacy`.
pub async fn privacy(
    State(state): State<AppState>,
) -> Result<Response, (StatusCode, Json<ApiError>)> {
    page(&state, "privacy.html").await
}

/// `GET /support`.
pub async fn support(
    State(state): State<AppState>,
) -> Result<Response, (StatusCode, Json<ApiError>)> {
    page(&state, "support.html").await
}

#[cfg(test)]
mod tests {
    use super::SiteInfo;

    #[test]
    fn only_a_plain_address_is_published() {
        assert!(SiteInfo::new(" support@sharely.shop ", 7).is_some());
        for bad in [
            "",
            "support",
            "support@host",
            "a b@sharely.shop",
            "x@sharely.shop\"><script>",
            "<a>@sharely.shop",
            "@sharely.shop",
        ] {
            assert!(SiteInfo::new(bad, 7).is_none(), "{bad}");
        }
    }
}
