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

/// Time left, in words short enough to sit beside a speed.
export function timeLeft(seconds) {
  if (!Number.isFinite(seconds)) return "";
  if (seconds < 60) return `${Math.max(1, Math.ceil(seconds))} s left`;
  return `${Math.ceil(seconds / 60)} min left`;
}
