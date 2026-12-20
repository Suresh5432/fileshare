//! The account's use of its plan's server allowances, ready to show, and the
//! explanation for a request a plan limit refused (`SharelyError::LimitReached`).
//!
//! LAN and internet transfers between devices never count: only what the server
//! keeps (mailbox shares, share links, synced-folder files) does.

use crate::{SharelyClient, SharelyError, network_error};

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct UsageInfo {
    pub plan_id: String,
    /// Mailbox shares not yet downloaded by everyone or expired.
    pub mailbox_used_bytes: u64,
    pub mailbox_quota_bytes: u64,
    pub mailbox_shares: u64,
    pub mailbox_share_bytes: u64,
    pub recipients_per_share: u32,
    pub share_expiry_days: u32,
    pub active_share_links: u64,
    /// `None` means unlimited.
    pub active_share_links_limit: Option<u32>,
    pub link_share_bytes: u64,
    pub kept_files_used_bytes: u64,
    pub kept_files_quota_bytes: u64,
    /// One line per allowance, in the order to show them.
    pub lines: Vec<UsageLine>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct UsageLine {
    /// "Mailbox", "Share links" or "Synced folders".
    pub title: String,
    /// For example "1.2 GB of 5 GB used".
    pub detail: String,
    /// The plan's rules for this allowance, for example "Shares expire after 7 days".
    pub rules: String,
    /// What is used, from 0.0 to 1.0, for a progress bar.
    pub fraction: f64,
    /// Nothing more fits: show it as a warning, with `explanation`.
    pub limit_reached: bool,
    /// Why it is full and what frees it; empty while there is room.
    pub explanation: String,
}

#[uniffi::export]
impl SharelyClient {
    /// What this account uses of its plan's server allowances. LAN and internet
    /// transfers between devices are not counted and have no limit.
    pub fn fetch_usage(&self) -> Result<UsageInfo, SharelyError> {
        let server = self.server()?;
        self.own_user_id()?;
        let usage = server.usage(&self.device.keys).map_err(network_error)?;
        Ok(usage_info(usage))
    }
}

pub(crate) fn usage_info(usage: sharely_net::Usage) -> UsageInfo {
    let lines = usage_lines(&usage);
    UsageInfo {
        plan_id: usage.plan_id,
        mailbox_used_bytes: usage.mailbox_used_bytes,
        mailbox_quota_bytes: usage.mailbox_quota_bytes,
        mailbox_shares: usage.mailbox_shares,
        mailbox_share_bytes: usage.mailbox_share_bytes,
        recipients_per_share: usage.recipients_per_share,
        share_expiry_days: usage.share_expiry_days,
        active_share_links: usage.active_share_links,
        active_share_links_limit: usage.active_share_links_limit,
        link_share_bytes: usage.link_share_bytes,
        kept_files_used_bytes: usage.kept_files_used_bytes,
        kept_files_quota_bytes: usage.kept_files_quota_bytes,
        lines,
    }
}

fn fraction(used: u64, limit: u64) -> f64 {
    if limit == 0 {
        1.0
    } else {
        (used as f64 / limit as f64).min(1.0)
    }
}

fn usage_lines(usage: &sharely_net::Usage) -> Vec<UsageLine> {
    let days = |n: u32| {
        if n == 1 {
            "1 day".to_owned()
        } else {
            format!("{n} days")
        }
    };
    let mailbox_full = usage.mailbox_used_bytes >= usage.mailbox_quota_bytes;
    let mut lines = vec![UsageLine {
        title: "Mailbox".into(),
        detail: format!(
            "{} of {} used",
            format_bytes(usage.mailbox_used_bytes),
            format_bytes(usage.mailbox_quota_bytes)
        ),
        rules: format!(
            "Up to {} a share, {} recipients. Shares expire after {}.",
            format_bytes(usage.mailbox_share_bytes),
            usage.recipients_per_share,
            days(usage.share_expiry_days)
        ),
        fraction: fraction(usage.mailbox_used_bytes, usage.mailbox_quota_bytes),
        limit_reached: mailbox_full,
        explanation: if mailbox_full {
            "The mailbox is full. Space comes back as recipients download shares or \
             shares expire; sending nearby or over the internet still works."
                .into()
        } else {
            String::new()
        },
    }];
    let links_full = usage
        .active_share_links_limit
        .is_some_and(|limit| usage.active_share_links >= u64::from(limit));
    lines.push(UsageLine {
        title: "Share links".into(),
        detail: match usage.active_share_links_limit {
            Some(limit) => format!("{} of {limit} active", usage.active_share_links),
            None => format!("{} active", usage.active_share_links),
        },
        rules: format!(
            "Up to {} a link. Links expire after {}.",
            format_bytes(usage.link_share_bytes),
            days(usage.share_expiry_days)
        ),
        fraction: match usage.active_share_links_limit {
            Some(limit) => fraction(usage.active_share_links, u64::from(limit)),
            None => 0.0,
        },
        limit_reached: links_full,
        explanation: if links_full {
            "All share links are in use. Delete one, or wait for one to expire, to make \
             another."
                .into()
        } else {
            String::new()
        },
    });
    let kept_full = usage.kept_files_used_bytes >= usage.kept_files_quota_bytes;
    lines.push(UsageLine {
        title: "Synced folders".into(),
        detail: format!(
            "{} of {} kept on the server",
            format_bytes(usage.kept_files_used_bytes),
            format_bytes(usage.kept_files_quota_bytes)
        ),
        rules: "Lets devices added later fetch folder files directly.".into(),
        fraction: fraction(usage.kept_files_used_bytes, usage.kept_files_quota_bytes),
        limit_reached: kept_full,
        explanation: if kept_full {
            "Server storage for folders is full. New folder files still reach your \
             devices through the mailbox; removing files from folders frees space."
                .into()
        } else {
            String::new()
        },
    });
    lines
}

/// Sizes the way the plans state them: 1 GB is 1024³ bytes; one decimal unless
/// whole.
pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [(&str, u64); 3] = [("GB", 1 << 30), ("MB", 1 << 20), ("KB", 1 << 10)];
    for (unit, size) in UNITS {
        if bytes >= size {
            let value = bytes as f64 / size as f64;
            let rounded = (value * 10.0).round() / 10.0;
            return if rounded.fract() == 0.0 {
                format!("{rounded:.0} {unit}")
            } else {
                format!("{rounded:.1} {unit}")
            };
        }
    }
    if bytes == 1 {
        "1 byte".into()
    } else {
        format!("{bytes} bytes")
    }
}

/// The explanation for a request the server refused because of a plan limit,
/// or `None` for any other refusal.
pub(crate) fn limit_explanation(status: u16, message: &str) -> Option<String> {
    let text = match (status, message) {
        (402, "mailbox quota exceeded") => {
            "The mailbox is full for this plan. Space comes back as recipients download \
             shares or shares expire. Sending nearby or over the internet has no limit."
        }
        (400, "mailbox share is too large") => {
            "This file is larger than the plan allows for one mailbox share. Send it \
             nearby or over the internet instead; those have no size limit."
        }
        (400, "too many recipients for the plan") => {
            "This plan allows fewer recipients for one share. Send it in smaller groups."
        }
        (402, "active link limit reached for this plan") => {
            "All share links this plan allows are in use. Delete one, or wait for one to \
             expire, to make another."
        }
        (400, "file is too large for a link on this plan") => {
            "This file is larger than the plan allows for a share link."
        }
        (402, "kept files quota exceeded") => {
            "Server storage for synced folders is full for this plan."
        }
        (402, _) => "This plan's limit is reached.",
        _ => return None,
    };
    Some(format!("{text} See Usage under Account."))
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1 << 30;

    fn free(mailbox: u64, links: u64, kept: u64) -> sharely_net::Usage {
        sharely_net::Usage {
            plan_id: "free".into(),
            mailbox_used_bytes: mailbox,
            mailbox_quota_bytes: 5 * GB,
            mailbox_shares: 2,
            mailbox_share_bytes: 2 * GB,
            recipients_per_share: 10,
            share_expiry_days: 7,
            active_share_links: links,
            active_share_links_limit: Some(3),
            link_share_bytes: 2 * GB,
            kept_files_used_bytes: kept,
            kept_files_quota_bytes: GB,
        }
    }

    #[test]
    fn sizes_read_like_the_plan() {
        assert_eq!(format_bytes(5 * GB), "5 GB");
        assert_eq!(format_bytes(GB + GB / 5), "1.2 GB");
        assert_eq!(format_bytes(300 << 20), "300 MB");
        assert_eq!(format_bytes(1536), "1.5 KB");
        assert_eq!(format_bytes(0), "0 bytes");
        assert_eq!(format_bytes(1), "1 byte");
    }

    #[test]
    fn lines_show_use_against_each_allowance() {
        let info = usage_info(free(GB + GB / 5, 1, 300 << 20));
        let lines: Vec<_> = info
            .lines
            .iter()
            .map(|line| {
                (
                    line.title.as_str(),
                    line.detail.as_str(),
                    line.limit_reached,
                )
            })
            .collect();
        assert_eq!(
            lines,
            vec![
                ("Mailbox", "1.2 GB of 5 GB used", false),
                ("Share links", "1 of 3 active", false),
                ("Synced folders", "300 MB of 1 GB kept on the server", false),
            ]
        );
        assert_eq!(
            info.lines[0].rules,
            "Up to 2 GB a share, 10 recipients. Shares expire after 7 days."
        );
        assert!((info.lines[0].fraction - 0.24).abs() < 0.001);
        assert!(info.lines.iter().all(|line| line.explanation.is_empty()));
    }

    #[test]
    fn full_allowances_are_flagged_and_explained() {
        let info = usage_info(free(5 * GB, 3, GB));
        assert!(info.lines.iter().all(|line| line.limit_reached));
        assert!(info.lines.iter().all(|line| !line.explanation.is_empty()));
        assert!(info.lines.iter().all(|line| line.fraction == 1.0));

        let mut unlimited = free(0, 40, 0);
        unlimited.active_share_links_limit = None;
        let links = &usage_info(unlimited).lines[1];
        assert_eq!(links.detail, "40 active");
        assert!(!links.limit_reached);
    }

    #[test]
    fn plan_refusals_are_explained_and_others_are_not() {
        for (status, message) in [
            (402, "mailbox quota exceeded"),
            (400, "mailbox share is too large"),
            (400, "too many recipients for the plan"),
            (402, "active link limit reached for this plan"),
            (400, "file is too large for a link on this plan"),
            (402, "kept files quota exceeded"),
            (402, "something new"),
        ] {
            let text = limit_explanation(status, message).unwrap();
            assert!(text.ends_with("See Usage under Account."), "{text}");
        }
        assert_eq!(limit_explanation(400, "invalid header"), None);
        assert_eq!(limit_explanation(403, "mailbox quota exceeded"), None);
    }
}
