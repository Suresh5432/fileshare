// The tests' version of ../ui/bridge.js: commands go to the example server
// (crates/desktop/examples/serve.rs), and the test plays the system around the app
// through `window.system`.
export async function call(command, args = {}) {
  const response = await fetch("/call", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ command, args }),
  });
  const reply = await response.json();
  if (!response.ok) throw reply;
  return reply;
}

const system = { file: null, folder: null, clipboard: "", revealed: [], opened: [] };
window.system = system;

export const pickFile = async () => system.file;
export const pickFolder = async () => system.folder;
export const reveal = async (path) => { system.revealed.push(path); };
export const openUrl = async (url) => { system.opened.push(url); };
export const readClipboard = async () => system.clipboard;
export const writeClipboard = async (text) => { system.clipboard = text; };
