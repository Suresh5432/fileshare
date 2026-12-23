// The tests' version of ../ui/bridge.js: commands go to the example server
// (crates/desktop/examples/serve.rs), and the test plays the system around the app
// through `window.system`.
export async function call(command, args = {}) {
  // This computer has neither Windows' firewall nor macOS's permission.
  if (command === "network_access" && system.access) return system.access;
  const response = await fetch("/call", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ command, args }),
  });
  const reply = await response.json();
  if (!response.ok) throw reply;
  return reply;
}

const system = { file: null, folder: null, clipboard: "", access: null, version: "0.1.0", newer: null, atLogin: false, installed: null, revealed: [], opened: [] };
window.system = system;

export const pickFile = async () => system.file;
export const pickFolder = async () => system.folder;
export const reveal = async (path) => { system.revealed.push(path); };
export const openUrl = async (url) => { system.opened.push(url); };
export const openNetworkSettings = async () => { system.opened.push("network settings"); };
export const allowFirewall = async () => { system.access.firewall = "allowed"; return true; };
export const startsAtLogin = async () => system.atLogin;
export const setStartAtLogin = async (on) => { system.atLogin = on; };
export const appVersion = async () => ({ version: system.version, updates: true });
export const checkUpdate = async () => system.newer;
export const installUpdate = async () => { system.installed = system.newer; };
export const readClipboard = async () => system.clipboard;
export const writeClipboard = async (text) => { system.clipboard = text; };
