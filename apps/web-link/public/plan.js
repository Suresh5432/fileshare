// What the dashboard's plan section says, without the DOM. The numbers and the
// plan come from the server; the page only words them.
import { formatBytes } from "./sharely-link-core.js";

/// Rows of what the account uses of its plan (`GET /v1/usage`). `limit` is null
/// when the plan sets none.
export function usageRows(usage) {
  const row = (label, used, limit, format) => ({
    label,
    used,
    limit,
    text: limit === null ? `${format(used)}, no limit` : `${format(used)} of ${format(limit)}`,
  });
  return [
    row("Files waiting for devices", usage.mailbox_used_bytes, usage.mailbox_quota_bytes, formatBytes),
    row("Folder files", usage.kept_files_used_bytes, usage.kept_files_quota_bytes, formatBytes),
    row("Share links", usage.active_share_links, usage.active_share_links_limit ?? null, String),
  ];
}

/// The per-file limits, as one sentence.
export const limitsText = (usage) =>
  `Up to ${formatBytes(usage.mailbox_share_bytes)} per file sent to devices, kept for `
  + `${usage.share_expiry_days} days, and ${formatBytes(usage.link_share_bytes)} per link.`;

export const isPaid = (entitlement) => entitlement.plan_id !== "free";

export function planText(entitlement) {
  if (!isPaid(entitlement)) return "Free plan";
  const until = entitlement.valid_until_unix;
  if (!until) return "Paid plan";
  return `Paid plan, paid up to ${new Date(until * 1000).toLocaleDateString()}`;
}

/// Why the payment provider sent the user back here: "done", "cancelled" or null.
/// It is only a hint for the wording. The server decides the plan.
export function billingReturn(search) {
  const value = new URLSearchParams(search).get("billing");
  return value === "done" || value === "cancelled" ? value : null;
}
