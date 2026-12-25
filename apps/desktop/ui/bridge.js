// What the window asks of the app around it (apps/desktop/shell). The tests serve
// their own version of this file.
const { invoke } = window.__TAURI__.core;

/// Run one of the app's commands (crates/desktop). Rejects with { kind, message }.
export const call = (command, args = {}) => invoke("call", { command, args });

/// The path the user chose, or null.
export const pickFile = () => invoke("pick_file");
export const pickFolder = () => invoke("pick_folder");

/// Show a received file in the file manager.
export const reveal = (path) => invoke("reveal", { path });
/// Open a web page in the user's browser.
export const openUrl = (url) => invoke("open_url", { url });

/// macOS: where the user lets apps onto the local network.
export const openNetworkSettings = () => invoke("open_network_settings");
/// Windows: ask an administrator to let the app through the firewall. True if it is.
export const allowFirewall = () => invoke("allow_firewall");

/// Whether the system starts the app when the user signs in.
export const startsAtLogin = () => invoke("starts_at_login");
export const setStartAtLogin = (on) => invoke("set_start_at_login", { on });

/// { version, updates }: `updates` is false in builds that never look for any.
export const appVersion = () => invoke("app_version");
/// The newer version there is, or null.
export const checkUpdate = () => invoke("check_update");
/// Ends the app if it works, and starts the new one.
export const installUpdate = () => invoke("install_update");

export const readClipboard = () => invoke("read_clipboard");
export const writeClipboard = (text) => invoke("write_clipboard", { text });
