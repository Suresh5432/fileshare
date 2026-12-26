// The account's profile: its picture, and what it sent and received, as the server
// counts it (ADR 0016). It learns no file names. No DOM here.
import { api } from "./api.js";
import { toHex } from "./device.js";
import { formatBytes } from "./sharely-link-core.js";

export const loadProfile = ({ token }) => api("/v1/profile", { token });
export const chooseAvatar = ({ token }, avatar) =>
  api("/v1/profile", { method: "PUT", token, json: { avatar } });

/// The newest transfers, or those before one: `{ transfers, more }`.
export function loadHistory({ token }, { direction, before } = {}) {
  const wanted = new URLSearchParams();
  if (direction) wanted.set("direction", direction);
  if (before) wanted.set("before", before);
  return api(`/v1/profile/history?${wanted}`, { token });
}
export const clearHistory = ({ token }) => api("/v1/profile/history", { method: "DELETE", token });

/// Count a completed transfer. It is no reason to disturb anyone when that fails.
export function countTransfer(session, { direction, size, time }) {
  if (!session) return;
  api("/v1/profile/history", {
    method: "POST",
    token: session.token,
    // The page may be closed as soon as the file is there.
    keepalive: true,
    json: {
      transfer_id: toHex(crypto.getRandomValues(new Uint8Array(16))),
      direction, size_bytes: size, duration_ms: Math.round(time),
    },
  }).catch(() => {});
}

/// How long something took, in words.
export function duration(ms) {
  if (ms < 1000) return ms === 0 ? "0 s" : "under 1 s";
  const seconds = Math.round(ms / 1000);
  if (seconds < 60) return `${seconds} s`;
  const minutes = Math.floor(seconds / 60);
  if (minutes < 60) return `${minutes} min ${seconds % 60} s`;
  return `${Math.floor(minutes / 60)} h ${minutes % 60} min`;
}

export const speed = (bytes, ms) => (bytes > 0 && ms > 0 ? `${formatBytes(Math.round((bytes * 1000) / ms))}/s` : "–");
