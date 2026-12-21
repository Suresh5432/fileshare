use axum::{Json, extract::DefaultBodyLimit, extract::State, http::StatusCode};
use serde::Deserialize;
use serde_json::Value;
use sqlx::PgPool;

use crate::accounts::{AuthDevice, error, unhex_array};
use crate::{ApiError, AppState};

pub const MAX_BODY_BYTES: usize = 16 * 1024;
const MAX_APP: usize = 128;
const MAX_VERSION: usize = 64;
const MAX_MESSAGE: usize = 4096;
const MAX_STACK: usize = 8192;
const MAX_TIMESTAMP_SECONDS: i64 = 253_402_300_799;

pub fn body_limit() -> DefaultBodyLimit {
    DefaultBodyLimit::max(MAX_BODY_BYTES)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CrashReport {
    app: String,
    version: String,
    message: String,
    stack: String,
    occurred_at: Value,
}

fn trimmed(text: &str, max: usize) -> Option<&str> {
    let text = text.trim();
    (!text.is_empty()
        && text.chars().count() <= max
        && !text.chars().any(|character| character == '\0'))
    .then_some(text)
}

fn digits(text: &[u8], at: usize, count: usize) -> Option<i64> {
    let slice = text.get(at..at + count)?;
    let mut value = 0;
    for byte in slice {
        if !byte.is_ascii_digit() {
            return None;
        }
        value = value * 10 + i64::from(byte - b'0');
    }
    Some(value)
}

fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        _ => 0,
    }
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = year - i64::from(month <= 2);
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let shifted_month = if month > 2 { month - 3 } else { month + 9 };
    let day_of_year = (153 * shifted_month + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146097 + day_of_era - 719468
}

fn parse_rfc3339(text: &str) -> Option<i64> {
    let bytes = text.as_bytes();
    if bytes.len() < 20 {
        return None;
    }
    let year = digits(bytes, 0, 4)?;
    if bytes[4] != b'-' || bytes[7] != b'-' || (bytes[10] != b'T' && bytes[10] != b't') {
        return None;
    }
    if bytes[13] != b':' || bytes[16] != b':' {
        return None;
    }
    let month = digits(bytes, 5, 2)?;
    let day = digits(bytes, 8, 2)?;
    let hour = digits(bytes, 11, 2)?;
    let minute = digits(bytes, 14, 2)?;
    let second = digits(bytes, 17, 2)?;
    if !(1..=12).contains(&month)
        || !(1..=days_in_month(year, month)).contains(&day)
        || hour > 23
        || minute > 59
        || second > 59
    {
        return None;
    }
    let mut at = 19;
    if bytes.get(at) == Some(&b'.') {
        at += 1;
        let start = at;
        while bytes.get(at).is_some_and(|byte| byte.is_ascii_digit()) {
            at += 1;
        }
        if at == start || at - start > 9 {
            return None;
        }
    }
    let offset = match bytes.get(at).copied()? {
        b'Z' | b'z' if at + 1 == bytes.len() => 0,
        sign @ (b'+' | b'-') => {
            if at + 6 != bytes.len() || bytes[at + 3] != b':' {
                return None;
            }
            let offset_hour = digits(bytes, at + 1, 2)?;
            let offset_minute = digits(bytes, at + 4, 2)?;
            if offset_hour > 23 || offset_minute > 59 {
                return None;
            }
            let offset = offset_hour * 3600 + offset_minute * 60;
            if sign == b'-' { -offset } else { offset }
        }
        _ => return None,
    };
    let seconds =
        days_from_civil(year, month, day) * 86400 + hour * 3600 + minute * 60 + second - offset;
    (0..=MAX_TIMESTAMP_SECONDS)
        .contains(&seconds)
        .then_some(seconds)
}

fn parse_occurred_at(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => number
            .as_i64()
            .filter(|seconds| (0..=MAX_TIMESTAMP_SECONDS).contains(seconds)),
        Value::String(text) => parse_rfc3339(text),
        _ => None,
    }
}

/// `POST /v1/crash-reports`, as the signed-in device. Report contents are never
/// logged; the table is purged by the retention worker 30 days after receipt.
pub async fn submit(
    auth: AuthDevice,
    State(state): State<AppState>,
    Json(report): Json<CrashReport>,
) -> Result<StatusCode, (StatusCode, Json<ApiError>)> {
    let invalid = || error(StatusCode::BAD_REQUEST, "invalid crash report");
    let app = trimmed(&report.app, MAX_APP).ok_or_else(invalid)?;
    let version = trimmed(&report.version, MAX_VERSION).ok_or_else(invalid)?;
    let message = trimmed(&report.message, MAX_MESSAGE).ok_or_else(invalid)?;
    let stack = trimmed(&report.stack, MAX_STACK).ok_or_else(invalid)?;
    let occurred_at = parse_occurred_at(&report.occurred_at).ok_or_else(invalid)?;
    let user_id = unhex_array::<32>(&auth.user_id).ok_or_else(invalid)?;
    let device_id = unhex_array::<16>(&auth.device_id).ok_or_else(invalid)?;

    insert(
        &state.pool,
        &Row {
            user_id: &user_id,
            device_id: &device_id,
            app,
            version,
            message,
            stack,
            occurred_at,
        },
    )
    .await
    .map_err(|_| error(StatusCode::SERVICE_UNAVAILABLE, "database unavailable"))?;
    Ok(StatusCode::CREATED)
}

/// One validated crash report, ready to store.
struct Row<'a> {
    user_id: &'a [u8; 32],
    device_id: &'a [u8; 16],
    app: &'a str,
    version: &'a str,
    message: &'a str,
    stack: &'a str,
    occurred_at: i64,
}

async fn insert(pool: &PgPool, row: &Row<'_>) -> Result<(), sqlx::Error> {
    sqlx::query(
        r#"INSERT INTO crash_reports
           (user_id, device_id, app, version, message, stack, occurred_at)
           VALUES ($1, $2, $3, $4, $5, $6, to_timestamp($7))"#,
    )
    .bind(row.user_id.as_slice())
    .bind(row.device_id.as_slice())
    .bind(row.app)
    .bind(row.version)
    .bind(row.message)
    .bind(row.stack)
    .bind(row.occurred_at)
    .execute(pool)
    .await
    .map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn unix_and_rfc3339_times_are_accepted() {
        let unix = parse_occurred_at(&json!(1_767_225_600)).unwrap();
        assert_eq!(
            parse_occurred_at(&json!("2026-01-01T00:00:00Z")),
            Some(unix)
        );
        assert_eq!(
            parse_occurred_at(&json!("2026-01-01T01:30:00.123+01:30")),
            Some(unix)
        );
        assert_eq!(
            parse_occurred_at(&json!("2026-01-01T00:00:00z")),
            Some(unix)
        );
    }

    #[test]
    fn malformed_times_are_refused() {
        for text in [
            "2026-02-30T00:00:00Z",
            "2026-01-01T24:00:00Z",
            "2026-01-01T00:00:00",
            "2026-01-01T00:00:00+24:00",
            "2026-01-01T00:00:00.Z",
            "1969-12-31T23:59:59Z",
            "not a time",
        ] {
            assert_eq!(parse_occurred_at(&json!(text)), None, "{text}");
        }
        assert_eq!(parse_occurred_at(&json!(-1)), None);
        assert_eq!(parse_occurred_at(&json!(i64::MAX)), None);
    }

    #[test]
    fn text_must_be_present_and_bounded() {
        assert_eq!(
            trimmed("  NullPointerException  ", MAX_MESSAGE),
            Some("NullPointerException")
        );
        assert_eq!(trimmed("", MAX_MESSAGE), None);
        assert_eq!(trimmed("x\0y", MAX_MESSAGE), None);
        assert_eq!(trimmed(&"x".repeat(MAX_MESSAGE + 1), MAX_MESSAGE), None);
    }
}
