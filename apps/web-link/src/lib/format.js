/// A short label for a file's badge: its extension, or what kind of file it is.
export function badge(name, type = "") {
  const extension = /\.([a-z0-9]{1,4})$/i.exec(name)?.[1];
  if (extension) return extension.toUpperCase();
  return type.startsWith("image/") ? "IMG" : type.startsWith("video/") ? "VID" : "FILE";
}

/// Time left, in words short enough to sit beside a speed.
export function timeLeft(seconds) {
  if (!Number.isFinite(seconds)) return "";
  if (seconds < 60) return `${Math.max(1, Math.ceil(seconds))} s left`;
  return `${Math.ceil(seconds / 60)} min left`;
}
