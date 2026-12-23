// Starts the window: the list of screens, and what runs whichever of them is shown.
import { call, writeClipboard } from "./bridge.js";
import { h, pause, refresh, say, show, showing } from "./ui.js";
import { account, history, settings } from "./account.js";
import { addDropped, documentsChanged, folderSynced, folders, notes } from "./documents.js";
import { arrived, chooseDropped, clipboard, inbox, links, nearby, people } from "./sharing.js";

const screens = [nearby, inbox, people, links, clipboard, notes, folders, history, account, settings];

document.getElementById("nav").append(...screens.map((screen) => {
  const button = h("button", { type: "button", onclick: () => { say(""); show(screen); } }, screen.title);
  button.dataset.screen = screen.name;
  return button;
}));

/// Text copied on the account's other devices arrives here while clipboard sync is on.
async function followClipboard() {
  for (;;) {
    try {
      const status = await call("status");
      if (status.account && status.settings.serverUrl && await call("clipboard")) {
        const text = await call("receive_clipboard", { wait: 20 });
        if (text !== null) {
          await writeClipboard(text);
          say("Copied text from your other device.");
        }
        continue;
      }
    } catch {
      // Offline, or signed out: the screens say so when they are used.
    }
    await pause(5000);
  }
}

/// What happened without the screens asking: see `Desktop::tell`.
const news = {
  async received({ file }) {
    arrived(file);
    if ([nearby, inbox, history].includes(showing())) await refresh();
    say(`Received ${file.fileName}.`);
  },
  async request({ from }) {
    if (showing() === inbox) await refresh();
    say(`${from} wants to send you a file. You can accept it under Inbox.`);
  },
  problem: ({ message }) => say(message, true),
  documents: ({ ids }) => documentsChanged(ids),
  folder: ({ id }) => folderSynced(id),
  update: ({ version }) => say(`Sharely ${version} is available. You can install it under Settings.`),
  async dropped({ paths }) {
    if (!await addDropped(paths)) await chooseDropped(paths);
  },
};

async function followNews() {
  let last;
  for (;;) {
    try {
      const reply = await call("news", { after: last, wait: 20 });
      last = reply.last;
      for (const each of reply.items) await news[each.kind]?.(each);
    } catch {
      await pause(5000);
    }
  }
}

const status = await call("status").catch((error) => ({ error }));
if (status.settings?.serverUrl && status.account) {
  // Learn whether this device was removed while the app was closed. Not worth waiting for.
  call("check_account").then((state) => ["deleted", "removed"].includes(state) && show(account), () => {});
}
await show(status.account || status.settings?.serverUrl ? nearby : account);
followClipboard();
followNews();
