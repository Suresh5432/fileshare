// Calls to the server: always this page's own, since the Content-Security-Policy allows
// no other.
import { loadCrypto } from "./sharely-link-core.js";

export async function api(path, { method = "GET", json, bytes, token, keepalive } = {}) {
  const headers = {};
  if (token) headers.authorization = `Bearer ${token}`;
  if (json) headers["content-type"] = "application/json";
  if (bytes) headers["content-type"] = "application/octet-stream";
  const response = await fetch(path, {
    method,
    headers,
    body: json ? JSON.stringify(json) : bytes,
    cache: "no-store",
    keepalive,
  }).catch(() => { throw new Error("Sharely cannot be reached. Check your internet connection."); });
  if (!response.ok) {
    const problem = await response.json().catch(() => null);
    const error = new Error(problem?.error ?? `The server answered ${response.status}.`);
    error.status = response.status;
    throw error;
  }
  if (response.status === 204) return null;
  const type = response.headers.get("content-type") ?? "";
  if (type.startsWith("application/octet-stream")) return new Uint8Array(await response.arrayBuffer());
  return type.startsWith("application/json") ? response.json() : null;
}

let cryptoModule;
export async function getCrypto() {
  cryptoModule ??= loadCrypto(await (await fetch("/l/assets/sharely_link.wasm")).arrayBuffer());
  return cryptoModule;
}
