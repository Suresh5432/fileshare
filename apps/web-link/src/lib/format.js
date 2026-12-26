/// A short label for a file's badge: its extension, or what kind of file it is.
export function badge(name, type = "") {
  const extension = /\.([a-z0-9]{1,4})$/i.exec(name)?.[1];
  if (extension) return extension.toUpperCase();
  return type.startsWith("image/") ? "IMG" : type.startsWith("video/") ? "VID" : "FILE";
}

/// The day in a server's timestamp, such as "2030-01-01 00:00:00+00", as the visitor
/// writes dates.
export function day(timestamp) {
  const date = new Date(timestamp.replace(" ", "T").replace(/([+-]\d\d)$/, "$1:00"));
  return Number.isNaN(date.getTime()) ? timestamp : date.toLocaleDateString();
}

/// How much longer something lasts, by a server's timestamp.
export function validFor(timestamp, now = Date.now()) {
  const left = new Date(timestamp.replace(" ", "T").replace(/([+-]\d\d)$/, "$1:00")).getTime() - now;
  if (Number.isNaN(left)) return `until ${timestamp}`;
  const hours = Math.floor(left / 3_600_000);
  if (hours < 1) return "less than an hour left";
  if (hours < 24) return hours === 1 ? "1 hour left" : `${hours} hours left`;
  // A link for seven days still has them a moment later.
  const days = Math.round(hours / 24);
  return days === 1 ? "1 day left" : `${days} days left`;
}

/// Time left, in words short enough to sit beside a speed.
export function timeLeft(seconds) {
  if (!Number.isFinite(seconds)) return "";
  if (seconds < 60) return `${Math.max(1, Math.ceil(seconds))} s left`;
  return `${Math.ceil(seconds / 60)} min left`;
}

const clock = (at) => at.toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" });
/// Whole days from `at` until now, by the calendar.
const daysAgo = (at) => {
  const start = (date) => new Date(date.getFullYear(), date.getMonth(), date.getDate());
  return Math.round((start(new Date()) - start(at)) / 86_400_000);
};

/// "Today, 18:25", or the date and the time.
export const formatDay = (at) =>
  `${daysAgo(at) === 0 ? "Today" : at.toLocaleDateString(undefined, { month: "long", day: "numeric" })}, ${clock(at)}`;

/// When a friend was last online, after "Last online".
export const lastOnline = (at) =>
  `${["today", "yesterday"][daysAgo(at)] ?? at.toLocaleDateString(undefined, { month: "long", day: "numeric" })} at ${clock(at)}`;

/// When something was last said, for a list: the time, "Yesterday", the weekday or the date.
export function ago(at) {
  const days = daysAgo(at);
  if (days <= 0) return clock(at);
  if (days === 1) return "Yesterday";
  return days < 7 ? at.toLocaleDateString(undefined, { weekday: "long" }) : at.toLocaleDateString();
}
