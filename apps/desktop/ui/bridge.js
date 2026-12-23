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

export const readClipboard = () => invoke("read_clipboard");
export const writeClipboard = (text) => invoke("write_clipboard", { text });
