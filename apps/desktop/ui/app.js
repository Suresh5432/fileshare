// Starts the window: the list of screens, and what runs whichever of them is shown.
import { call, writeClipboard } from "./bridge.js";
import { ask, h, loadAvatars, notice, pause, refresh, say, show, showing } from "./ui.js";
import { account, history, settings } from "./account.js";
import { addDropped, documentsChanged, folderSynced, folders, notes } from "./documents.js";
import { chatShown, chats, chatsChanged, openChat, sendFileTo } from "./chats.js";
import { arrived, chooseDropped, clipboard, inbox, links, nearby, people } from "./sharing.js";

const screens = [nearby, inbox, chats, people, links, clipboard, notes, folders, history, account, settings];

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
    chatsChanged().catch(() => {});
    if ([nearby, inbox, history].includes(showing())) await refresh();
    say(`Received ${file.fileName}.`);
  },
  async request({ from }) {
    if (showing() === inbox) await refresh();
    say(`${from} wants to send you a file. You can accept it under Inbox.`);
  },
  chats: () => chatsChanged(),
  notice({ chat, title, text }) {
    if (chat) {
      if (chatShown()?.key !== chat) notice(chat, title, text, () => openChat(chat));
    } else {
      notice("people", title, text, () => show(people));
    }
  },
  problem: ({ message }) => say(message, true),
  documents: ({ ids }) => documentsChanged(ids),
  folder: ({ id }) => folderSynced(id),
  update: ({ version }) => say(`Sharely ${version} is available. You can install it under Settings.`),
  async dropped({ paths }) {
    const chat = chatShown();
    if (chat?.canWrite) {
      const names = paths.map((path) => path.split(/[\\/]/).pop()).join(", ");
      if (!await ask(`Send to ${chat.name}?`, names, "Send")) return;
      for (const path of paths) await sendFileTo(chat.key, path);
    } else if (!await addDropped(paths)) await chooseDropped(paths);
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

/// Friends see that this account is online while the window is in view.
async function sayHere() {
  const status = await call("status").catch(() => null);
  if (!status?.account || !status.settings.serverUrl) return;
  await call("here", { here: document.visibilityState === "visible" }).catch(() => {});
}
setInterval(() => { if (document.visibilityState === "visible") sayHere(); }, 30_000);
document.addEventListener("visibilitychange", sayHere);

await loadAvatars().catch(() => {});
const status = await call("status").catch((error) => ({ error }));
if (status.settings?.serverUrl && status.account) {
  // Learn whether this device was removed while the app was closed. Not worth waiting for.
  call("check_account").then((state) => ["deleted", "removed"].includes(state) && show(account), () => {});
}
await show(status.account || status.settings?.serverUrl ? nearby : account);
followClipboard();
followNews();
sayHere();
if (status.account && status.settings?.serverUrl) chatsChanged().catch(() => {});
