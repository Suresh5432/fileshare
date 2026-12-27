// Chats with friends and in groups (ADR 0017). The screen stays as it is while messages
// come and go, so nothing typed is lost; `chatsChanged` brings it up to date.
import { call, pickFile, reveal } from "./bridge.js";
import {
  ask, avatar, button, card, check, danger, date, dismiss, fail, form, h, note, picture, plain, refresh, row, sheet, show, showing,
  size, transfer,
} from "./ui.js";

/// What `call("chats")` last said, the chat that is open, and what is in each.
let known = null;
let open = null;
const pages = new Map();
const drafts = new Map();
let pictures = null;
let visit = null;

const chatOf = (key) => known?.chats.find((chat) => chat.key === key);
const time = (seconds) => new Date(seconds * 1000).toLocaleTimeString([], { timeStyle: "short" });
const day = (seconds) => new Date(seconds * 1000).toLocaleDateString([], { dateStyle: "medium" });
const act = (label, action, props = {}) => h("button", {
  type: "button", className: "plain", ...props,
  onclick: async (event) => {
    const button = event.currentTarget;
    button.disabled = true;
    try { await action(); } catch (error) { fail(error); } finally { button.disabled = false; }
  },
}, label);

/// A message in a line of text.
function inWords(message) {
  if (!message) return "No messages yet";
  const said = message.deleted ? "Message deleted"
    : message.text ?? (message.sticker ? `Sticker${message.sticker.words ? `: ${message.sticker.words}` : ""}`
      : message.file ? `📎 ${message.file.name}` : "Written before this device joined");
  return message.mine ? `You: ${said}` : said;
}

function about(chat) {
  if (chat.group) {
    const joined = chat.group.members.filter((one) => one.accepted);
    const names = joined.map((one) => (one.me ? "you" : one.name)).join(", ");
    return `${chat.group.public ? "Public · " : ""}${joined.length === 1 ? "Nobody else has joined yet" : names}`;
  }
  if (chat.blocked) return "Blocked";
  if (chat.online) return "Online";
  return chat.lastOnline ? `Last online ${date(chat.lastOnline)}` : "Friend";
}

function badge() {
  const unread = (known?.chats ?? []).reduce((sum, chat) => sum + (chat.muted ? 0 : chat.unread), 0);
  const asks = known ? known.people.filter((one) => one.state === "asks").length + known.groups.filter((one) => !one.accepted).length : 0;
  for (const [screen, count] of [["chats", unread], ["people", asks]]) {
    const button = document.querySelector(`nav [data-screen="${screen}"]`);
    if (button) button.dataset.count = count || "";
  }
}

async function loadChats() {
  known = await call("chats");
  badge();
  return known;
}

/// Put the newest page together with older ones that are shown.
async function loadPage(key) {
  const newest = await call("messages", { chat: key });
  const shown = pages.get(key);
  const first = newest.messages[0]?.id ?? Infinity;
  const joined = shown && (!newest.more || shown.messages.some((one) => one.id >= first));
  const older = joined && newest.more ? shown.messages.filter((one) => one.id < first) : [];
  pages.set(key, { messages: [...older, ...newest.messages], more: older.length ? shown.more : newest.more });
}

/// Something changed in a chat, among friends or in a group.
export async function chatsChanged() {
  await loadChats();
  if (showing() !== chats || !visit) return;
  if (open && !chatOf(open)) open = null;
  if (open) await loadPage(open);
  visit.draw();
}

/// Show the chats, with this one open.
export async function openChat(key) {
  open = key;
  await show(chats);
}
/// The chat on the screen, or null.
export const chatShown = () => (showing() === chats && document.visibilityState === "visible" ? open && chatOf(open) : null);

export async function sendFileTo(key, path) {
  const name = path.split(/[\\/]/).pop();
  await transfer(`Sending ${name}…`, "send_chat_file", { chat: key, path });
  await chatsChanged();
}

const loadPictures = async () => { pictures ??= await call("chat_pictures"); return pictures; };
function sticker(one, className = "sticker") {
  const own = one.picture ?? pictures?.stickers.find(({ id }) => id === one.id)?.picture;
  if (!own) return h("em", {}, "A sticker from a newer Sharely. Update Sharely to see it.");
  return h("img", { className, src: picture(own), alt: `Sticker${one.words ? `: ${one.words}` : ""}` });
}

// --- What can be done with a chat and its messages ----------------------------------

const changed = async (command, args) => { await call(command, args); await chatsChanged(); };

function messageMenu(chat, message) {
  const menu = sheet("Message",
    chat.canWrite && h("div", { className: "row" }, pictures.reactions.map((emoji) => {
      const mine = message.reactions.some((one) => one.mine && one.emoji === emoji);
      return act(emoji, async () => {
        menu.close();
        await changed("react", { chat: chat.key, message: message.message, emoji: mine ? null : emoji });
      }, { className: mine ? "emoji chosen" : "emoji", "aria-label": mine ? `Take back ${emoji}` : `React with ${emoji}` });
    })),
    message.reactions.length > 0 && note(message.reactions.map((one) => `${one.emoji} ${one.name}`).join(" · ")),
    row(
      message.mine && message.text && chat.canWrite && act("Edit", async () => {
        menu.close();
        const words = await ask("Edit message", "", "Save", message.text);
        if (words !== null && words !== message.text) await changed("edit_message", { chat: chat.key, message: message.message, text: words });
      }),
      act("Delete for me", async () => {
        menu.close();
        await changed("delete_message", { message: message.message, everyone: false });
      }),
      message.mine && act("Delete for everyone", async () => {
        menu.close();
        await changed("delete_message", { message: message.message, everyone: true });
      }, { className: "danger" })));
}

async function chatSettings() {
  const now = await call("chat_settings");
  const boxes = {
    saveFiles: ["Save files automatically", now.saveFiles],
    showWords: ["Show what was written in notifications", now.showWords],
    seen: ["Show others when I have seen a message", known.showsSeen],
    online: ["Show friends when I am online", known.showsOnline],
  };
  await form("Chat settings", {
    text: "Files from friends and groups go to your downloads folder as they come. If you hide when you have seen a message or are online, you do not see it of others either.",
    fields: Object.entries(boxes).map(([name, [label, value]]) => ({ name, label, value, type: "checkbox" })),
    yes: "Save",
  }, async ({ saveFiles, showWords, seen, online }) => {
    await call("set_chat_settings", { saveFiles, showWords });
    await call("set_chat_shown", { seen, online });
    await chatsChanged();
  });
}

function chatMenu(chat) {
  const { group } = chat;
  const later = (action) => async () => { menu.close(); await action(); };
  const sure = async (title, text, yes, command, args) => { if (await ask(title, text, yes)) await changed(command, args); };
  const menu = sheet(chat.name, h("div", { className: "menu" },
    group && act("Group members", later(() => groupSheet(group.id))),
    act(chat.muted ? "Unmute notifications" : "Mute notifications", later(() => changed("set_chat_settings", { chat: chat.key, muted: !chat.muted }))),
    act("Chat settings", later(chatSettings)),
    act("Clear chat", later(() => sure("Clear this chat?", "It is emptied for you only.", "Clear", "clear_chat", { chat: chat.key })), { className: "danger" }),
    !group && act(chat.blocked ? "Unblock" : "Block", later(() => (chat.blocked
      ? changed("block_person", { user: chat.key, blocked: false })
      : sure(`Block ${chat.name}?`, "Neither of you can send to the other or see when the other is online until you unblock them.", "Block", "block_person", { user: chat.key, blocked: true }))),
    { className: "danger" }),
    !group && act("Remove friend", later(() => sure(`Remove ${chat.name}?`, "The chat goes for both of you.", "Remove", "remove_person", { user: chat.key })), { className: "danger" }),
    group && !group.admin && act("Leave group", later(() => sure(`Leave ${group.name}?`, "You no longer get what is sent in it.", "Leave", "leave_group", { group: group.id })), { className: "danger" }),
    group?.admin && act("Delete group", later(() => sure(`Delete ${group.name}?`, "The group and its chat go for everyone.", "Delete", "delete_shared_group", { group: group.id })), { className: "danger" })));
}

/// Who is in a group, and for its admin, who can join and write.
export function groupSheet(id) {
  const group = known.groups.find((one) => one.id === id);
  const others = known.people.filter((one) => one.state === "friend" && !group.members.some(({ user }) => user === one.user));
  const later = (action) => async () => { members.close(); await action(); await chatsChanged(); };
  const members = sheet(group.name,
    note(`${group.public ? "Public: friends of the admin can find and join it." : "Private: only people the admin invites are in it."}${group.adminOnly ? " Only the admin writes in it." : ""}`),
    h("div", {}, group.members.map((one) => h("div", { className: "item" }, avatar(one.avatar, one.name),
      h("div", {}, h("p", {}, one.me ? "You" : one.name), note(one.admin ? "Admin" : one.accepted ? "Member" : "Invited")),
      group.admin && !one.me && act("Remove", later(() => call("leave_group", { group: id, user: one.user })), { className: "danger" })))),
    group.admin && row(
      others.length > 0 && act("Invite friends", async () => {
        members.close();
        await form(`Invite to ${group.name}`, {
          fields: others.map((one) => ({ name: one.user, label: one.name, type: "checkbox" })), yes: "Invite",
        }, async (chosen) => {
          await call("invite_to_group", { group: id, users: others.map(({ user }) => user).filter((user) => chosen[user]) });
          await chatsChanged();
        });
      }),
      act("Group settings", async () => {
        members.close();
        await form("Group settings", { fields: groupFields(group), yes: "Save" }, async (chosen) => {
          await call("change_shared_group", { group: id, public: chosen.public, adminOnly: chosen.adminOnly });
          await chatsChanged();
        });
      })));
}
const groupFields = (group) => [
  { name: "public", label: "Public: my friends can find and join it", type: "checkbox", value: group?.public },
  { name: "adminOnly", label: "Only I can write in it", type: "checkbox", value: group?.adminOnly },
];

export async function newGroup() {
  const { people } = await loadChats();
  const friends = people.filter((one) => one.state === "friend" && !one.blocked);
  let made;
  await form("New group", {
    text: friends.length ? "Friends you choose get an invitation." : "You can invite friends later.",
    fields: [{ name: "name", label: "Group name" }, ...groupFields(),
      ...friends.map((one) => ({ name: one.user, label: `Invite ${one.name}`, type: "checkbox" }))],
    yes: "Create",
  }, async (chosen) => {
    made = await call("create_shared_group", {
      name: chosen.name, public: chosen.public, adminOnly: chosen.adminOnly,
      users: friends.map(({ user }) => user).filter((user) => chosen[user]),
    });
  });
  if (made) await openChat(`group:${made}`);
}

export async function findGroup() {
  const found = h("div", {});
  const name = h("input", { type: "search", "aria-label": "Group name", placeholder: "Group name" });
  const look = async () => {
    const groups = await call("public_groups", { name: name.value });
    found.replaceChildren(...groups.map((group) => h("div", { className: "item" }, avatar(null, group.name),
      h("div", {}, h("p", {}, group.name), note(`${group.members} joined${group.admin ? ` · by ${group.admin}` : ""}`)),
      act("Join", async () => { await call("join_group", { group: group.id }); all.close(); await openChat(`group:${group.id}`); }, { className: "" }))),
    ...(groups.length ? [] : [note("Your friends have no public groups with that name.")]));
  };
  const all = sheet("Find a group", note("Public groups of your friends."), h("div", { className: "search" }, name, act("Search", look, { className: "" })), found);
  await look();
}

// --- Stickers and emoji ---------------------------------------------------------------

/// Make a picture small enough to go inside a message, with rounded corners and words.
async function drawSticker(file, words) {
  const image = await createImageBitmap(file).catch(() => { throw new Error("That picture cannot be opened."); });
  for (const side of [256, 200, 150, 110]) {
    const scale = side / Math.max(image.width, image.height);
    const canvas = h("canvas", { width: Math.max(1, Math.round(image.width * scale)), height: Math.max(1, Math.round(image.height * scale)) });
    const { width, height } = canvas;
    const pen = canvas.getContext("2d");
    pen.fillStyle = "#fff";
    pen.fillRect(0, 0, width, height);
    pen.drawImage(image, 0, 0, width, height);
    if (words) {
      let letters = Math.min(side * .15, height * .4);
      const font = () => { pen.font = `800 ${letters}px system-ui, sans-serif`; };
      font();
      letters = Math.max(8, Math.min(letters, letters * width * .88 / pen.measureText(words).width));
      font();
      Object.assign(pen, { textAlign: "center", lineJoin: "round", lineWidth: letters * .28, strokeStyle: "#fff", fillStyle: "#1d1848" });
      pen.strokeText(words, width / 2, height - letters * .45, width * .88);
      pen.fillText(words, width / 2, height - letters * .45, width * .88);
    }
    for (const quality of [.8, .6, .4]) {
      // JPEG, which every system's web view can write.
      const text = canvas.toDataURL("image/jpeg", quality).split(",")[1];
      if (text.length * 3 / 4 <= 11000) return text;
    }
  }
  throw new Error("That picture cannot be made small enough.");
}

async function makeSticker() {
  const file = h("input", { type: "file", accept: "image/*" });
  let made = false;
  await form("Make a sticker", {
    extra: h("label", {}, "Picture", file), fields: [{ name: "words", label: "Words on it (optional)", maxLength: 24, optional: true }], yes: "Make",
  }, async ({ words }) => {
    if (!file.files[0]) throw new Error("Choose a picture first.");
    await call("add_own_sticker", { picture: await drawSticker(file.files[0], words.trim()), words });
    made = true;
  });
  return made;
}

async function stickerTray(chat, insert) {
  const own = await call("own_stickers");
  const send = (one) => async () => {
    tray.close();
    await changed("send_sticker", { chat: chat.key, sticker: one.id, picture: one.id ? null : one.picture, words: one.words });
  };
  const tray = sheet("Stickers and emoji",
    h("div", { className: "tray" },
      h("div", { className: "stickers" },
        pictures.stickers.map((one) => act(sticker(one, ""), send({ id: one.id }), { className: "bare", title: one.words })),
        own.map((one) => h("span", {}, act(sticker(one, ""), send(one), { className: "bare", title: one.words ?? "Your sticker" }),
          act("×", async () => { await call("remove_own_sticker", { picture: one.picture }); tray.close(); await stickerTray(chat, insert); }, { className: "remove", "aria-label": "Remove this sticker" })))),
      row(plain("Make a sticker", async () => { tray.close(); await makeSticker(); await stickerTray(chat, insert); })),
      pictures.emoji.map((group) => [h("h3", {}, group.name),
        h("div", { className: "row tight" }, group.emoji.map((emoji) => act(emoji, () => insert(emoji), { className: "emoji" })))])));
}

// --- The screen ------------------------------------------------------------------------

function fileBody(chat, message) {
  const { file } = message;
  return h("div", { className: "file" },
    h("div", {}, h("p", {}, file.name), h("p", { className: "small" }, size(file.size))),
    file.path ? act("Show in folder", () => reveal(file.path))
      : file.share && act("Save", async () => {
        await transfer(`Receiving ${file.name}…`, "receive_chat_file", { sender: message.sender, share: file.share }, { cancellable: true });
        await chatsChanged();
      }));
}

function bubble(chat, message, withName) {
  const body = message.deleted ? h("p", { className: "quiet" }, "Message deleted")
    : message.text ? h("p", {}, message.text)
      : message.sticker ? sticker(message.sticker)
        : message.file ? fileBody(chat, message)
          : h("p", { className: "quiet" }, "Written before this device joined the account.");
  const seen = message.id <= chat.seen;
  const reactions = [...new Set(message.reactions.map((one) => one.emoji))].join("");
  return h("div", { className: `message${message.mine ? " mine" : ""}${message.sticker ? " loose" : ""}` },
    h("div", { className: "bubble" },
      withName && h("p", { className: "who" }, message.name),
      body,
      h("p", { className: "when" }, message.edited && "Edited · ", time(message.at),
        message.mine && !message.deleted && h("span", { className: seen ? "ticks seen" : "ticks", title: seen ? "Seen" : "Sent" }, seen ? " ✓✓" : " ✓")),
      reactions && h("p", { className: "reactions" }, reactions)),
    !message.deleted && act("⋯", () => messageMenu(chat, message), { className: "more", "aria-label": "React, edit or delete" }));
}

export async function chats(signal) {
  const { account, settings } = await call("status");
  if (!settings.serverUrl || !account) return [note("To chat with friends, sign in or create an account under Account.")];
  await Promise.all([loadChats(), loadPictures()]);
  if (open && !chatOf(open)) open = null;
  if (open) await loadPage(open);

  const list = h("div", { className: "card chat-list" });
  const room = h("section", { className: "card room", "aria-label": "Chat" });
  const messages = h("div", { className: "messages", tabIndex: 0, "aria-label": "Messages" });
  const words = h("textarea", { rows: 1, placeholder: "Message", "aria-label": "Message" });
  const composer = h("div", { className: "composer" },
    act("📎", async () => { const path = await pickFile(); if (path) await sendFileTo(open, path); }, { "aria-label": "Send a file", title: "Send a file" }),
    act("☺", () => stickerTray(chatOf(open), (emoji) => { words.value += emoji; drafts.set(open, words.value); }), { "aria-label": "Stickers and emoji", title: "Stickers and emoji" }),
    words, act("Send", send, { className: "" }));
  let drawn = null;

  async function send() {
    const [key, text] = [open, words.value];
    if (!text.trim()) return;
    words.value = "";
    drafts.delete(key);
    try {
      await call("send_text", { chat: key, text });
    } catch (error) {
      // What was typed is not lost.
      drafts.set(key, text);
      if (open === key && !words.value) words.value = text;
      throw error;
    }
    await chatsChanged();
  }
  words.addEventListener("input", () => drafts.set(open, words.value));
  words.addEventListener("keydown", (event) => {
    if (event.key !== "Enter" || event.shiftKey || event.isComposing) return;
    event.preventDefault();
    send().catch(fail);
  });

  const choose = async (key) => {
    open = key;
    await loadPage(key);
    draw();
    words.focus();
  };

  function drawList() {
    list.replaceChildren(
      ...known.chats.map((chat) => h("button", { type: "button", className: "chat", "aria-current": String(chat.key === open), onclick: () => choose(chat.key).catch(fail) },
        avatar(chat.avatar, chat.name, chat.online),
        h("span", { className: "words" }, h("strong", {}, chat.name), h("span", { className: "small" }, inWords(chat.last))),
        chat.muted && h("span", { title: "Muted" }, "🔕"),
        chat.unread > 0 && h("span", { className: "count", "aria-label": `${chat.unread} unread` }, chat.unread > 99 ? "99+" : String(chat.unread)))),
      ...(known.chats.length ? [] : [note("No chats yet. Add a friend under People, or start a group.")]));
  }

  function drawRoom() {
    const chat = open && chatOf(open);
    if (!chat) {
      room.replaceChildren(h("p", { className: "muted empty" }, "Choose a chat to read and write in it."));
      drawn = null;
      return;
    }
    const page = pages.get(open);
    const atEnd = drawn !== open || messages.scrollTop + messages.clientHeight >= messages.scrollHeight - 60;
    const fromEnd = messages.scrollHeight - messages.scrollTop;
    const rows = [];
    page.messages.forEach((message, at) => {
      const before = page.messages[at - 1];
      if (!before || day(before.at) !== day(message.at)) rows.push(h("p", { className: "day" }, day(message.at)));
      rows.push(bubble(chat, message, chat.group && !message.mine && before?.sender !== message.sender));
    });
    messages.replaceChildren(
      page.more ? act("Show older messages", async () => {
        const older = await call("messages", { chat: chat.key, before: page.messages[0].id });
        pages.set(chat.key, { messages: [...older.messages, ...page.messages], more: older.more });
        draw();
      }) : "",
      ...rows, ...(rows.length ? [] : [h("p", { className: "muted empty" }, `Say hello to ${chat.name}.`)]));
    if (drawn !== open) {
      words.value = drafts.get(open) ?? "";
      room.replaceChildren();
    }
    const head = h("header", {}, avatar(chat.avatar, chat.name, chat.online),
      h("div", {}, h("h2", {}, chat.name), h("p", { className: "small muted" }, about(chat))),
      act("⋯", () => chatMenu(chat), { "aria-label": "Chat menu" }));
    const foot = chat.canWrite ? composer : h("p", { className: "muted small foot" },
      chat.blocked ? "You blocked them. Unblock them in the menu to write." : "Only the admin can write in this group.");
    if (room.children.length === 3 && room.lastChild === foot) room.firstChild.replaceWith(head);
    else room.replaceChildren(head, messages, foot);
    drawn = open;
    dismiss(open);
    messages.scrollTop = atEnd ? messages.scrollHeight : messages.scrollHeight - fromEnd;
    const newest = page.messages.at(-1)?.id ?? 0;
    if (chat.unread > 0 && newest && document.visibilityState === "visible") {
      chat.unread = 0;
      badge();
      call("read_chat", { chat: chat.key, id: newest }).catch(() => {});
    }
  }

  function draw() {
    if (signal.aborted) return;
    drawRoom();
    drawList();
  }
  visit = { draw };
  draw();
  requestAnimationFrame(() => { messages.scrollTop = messages.scrollHeight; });
  return [
    h("div", { className: "row bar" }, act("New group", newGroup), act("Find a group", findGroup), act("Chat settings", chatSettings)),
    h("div", { className: "panes" }, list, room),
  ];
}
chats.title = "Chats";

// --- Friends, on the People screen ------------------------------------------------------

export async function friendCards() {
  dismiss("people");
  const now = await loadChats();
  const name = h("input", { autocomplete: "off", spellcheck: false });
  const findable = h("input", {
    type: "checkbox", checked: now.findable,
    onchange: () => call("set_findable", { findable: findable.checked }).then(refresh).catch(fail),
  });
  const line = (one, detail, ...buttons) => h("div", { className: "item" }, avatar(one.avatar, one.name), h("div", {}, h("p", {}, one.name), detail && note(detail)), ...buttons);
  const asks = now.people.filter((one) => one.state === "asks");
  const invited = now.groups.filter((one) => !one.accepted);
  const done = (command, args, message) => async () => { await call(command, args); return message; };
  return [
    asks.length + invited.length > 0 && card("Waiting for your answer",
      asks.map((one) => line(one, "Wants to be your friend",
        button("Accept", done("accept_person", { user: one.user }, `${one.name} is your friend now.`)),
        plain("Decline", done("remove_person", { user: one.user }, "Declined.")))),
      invited.map((one) => line(one, "Invites you to this group",
        button("Join", done("join_group", { group: one.id }, `You joined ${one.name}.`)),
        plain("Decline", done("leave_group", { group: one.id }, "Declined."))))),
    card("Friends",
      now.people.filter((one) => one.state === "friend").map((one) => line(one, one.blocked ? "Blocked" : "Friend",
        plain("Chat", async () => { await openChat(one.user); }),
        danger("Remove", async () => {
          if (!await ask(`Remove ${one.name}?`, "You can no longer send each other files or messages, and the chat goes for both.", "Remove")) return undefined;
          await call("remove_person", { user: one.user });
          return `Removed ${one.name}.`;
        }))),
      now.people.filter((one) => one.state === "asked").map((one) => line(one, "Has not answered yet",
        plain("Take back", done("remove_person", { user: one.user }, "Taken back.")))),
      h("label", {}, "Username or email address", name),
      button("Add friend", async () => {
        const state = await call("ask_person", { name: name.value });
        return state === "friend" ? "You are friends now." : "Request sent. You can send to each other once they accept.";
      }),
      h("p", {}),
      check("Let others find me by my email address", findable)),
    card("Groups",
      now.groups.filter((one) => one.accepted).map((one) => line(one,
        `${one.members.filter((member) => member.accepted).length} joined${one.public ? " · Public" : ""}${one.admin ? " · You are the admin" : ""}`,
        plain("Chat", async () => { await openChat(`group:${one.id}`); }),
        plain("Members", async () => { groupSheet(one.id); }))),
      row(button("New group", async () => { await newGroup(); }), plain("Find a group", async () => { await findGroup(); }))),
    now.blocked.length > 0 && card("Blocked",
      now.blocked.map((one) => line(one, null, plain("Unblock", done("block_person", { user: one.user, blocked: false }, `Unblocked ${one.name}.`))))),
  ];
}

export const isFriend = (user) => Boolean(known?.people.some((one) => one.state === "friend" && one.user === user));

/// The number of a friend's picture, if they chose one.
export const pictureOf = (user) => known?.people.find((one) => one.user === user)?.avatar;

/// Where a file can be sent besides contacts: groups this account can write in.
export const writableGroups = async () => (await loadChats()).groups.filter((one) => one.canWrite);
