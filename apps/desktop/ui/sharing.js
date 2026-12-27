// Sending and receiving: Nearby, Inbox, People, Links and Clipboard.
import { allowFirewall, call, openNetworkSettings, pickFile, readClipboard, writeClipboard } from "./bridge.js";
import {
  ask, avatar, button, card, check, danger, fail, field, h, item, note, pause, plain, qr, refresh, revealButton, row,
  say, show, showing, size, transfer,
} from "./ui.js";
import { friendCards, isFriend, pictureOf, writableGroups } from "./chats.js";

/// The file to send next, kept while the user goes from screen to screen.
let chosen = null;
let peers = null;
/// The last file received, and the last device the app could not vouch for.
let received = null;
/// The last link made. Its address holds the key, so only this window ever has it.
let made = null;
let stranger = null;

const nameOf = (path) => path.split(/[\\/]/).pop();

/// A file that arrived without this window asking for it.
export const arrived = (file) => { received = file; };

/// Files dropped on the window are chosen as if picked, ready to send.
export async function chooseDropped(paths) {
  [chosen] = paths;
  await show([nearby, inbox, links].includes(showing()) ? showing() : nearby);
  say(paths.length > 1 ? `Sharely sends one file at a time. ${nameOf(chosen)} is chosen.` : `${nameOf(chosen)} is chosen.`);
}

const copyButton = (text, label = "Copy") => plain(label, async () => {
  await writeClipboard(text);
  say("Copied.");
});

const fileCard = () => card("File",
  h("p", {}, chosen ? nameOf(chosen) : "No file chosen. Choose one, or drop it on this window."),
  plain(chosen ? "Choose another file" : "Choose a file", async () => {
    const path = await pickFile();
    if (path === null) return undefined;
    chosen = path;
    return "";
  }));

const receivedCard = () => received && card("Received",
  item(received.fileName, received.path, revealButton(received.path)));

/// Transfers with a device nobody vouched for end by showing its fingerprint.
const strangerCard = () => stranger && card("Do you know this device?",
  h("p", {}, "It is not one of your devices or contacts. If this fingerprint matches the one on its screen, you can keep it as a contact:"),
  h("p", {}, h("code", {}, stranger.fingerprint)),
  row(
    button("It matches, save as a contact", async () => {
      const name = await ask("Save contact", "What should this contact be called?", "Save", "");
      if (name === null) return undefined;
      await call("save_peer", { device: stranger.device, name });
      stranger = null;
      return `Saved ${name} as a contact.`;
    }),
    plain("Dismiss", () => { stranger = null; return ""; }),
  ));

const finished = (summary, checked) => {
  stranger = checked || summary.contactName ? null : summary;
};

/// Windows' firewall keeps senders out without the app hearing of it, so say so first.
const firewallCard = (state) => state && state !== "allowed" && card("Windows may block receiving",
  h("p", {}, state === "blocked"
    ? "Windows Firewall blocks Sharely, so other devices cannot find this computer or send to it."
    : "Windows Firewall has no rule for Sharely yet. Without one, other devices may not find this computer."),
  note("Allowing it needs an administrator, and lets in only devices on your own network."),
  button("Allow Sharely", async () => {
    if (!await allowFirewall()) throw new Error("Nothing was changed: Windows needs an administrator's yes.");
    return "Windows lets nearby devices in now.";
  }));

const macHelp = () => [
  note("If they are there, macOS may be keeping Sharely off the local network. Turn it on under Privacy & Security → Local Network."),
  plain("Open System Settings", async () => { await openNetworkSettings(); }), " ",
];

/// Send the chosen file, or one chosen now, to a device on the radar.
async function sendTo(peer, account) {
  chosen ??= await pickFile();
  if (chosen === null) return undefined;
  const to = peer.own && account ? "own" : peer.contact ? "contact" : "anyone";
  if (to === "anyone" && !await ask("Send to an unknown device?",
    "Sharely cannot tell whose device this is. Send only if you know it is the right one.", "Send anyway")) return undefined;
  const name = nameOf(chosen);
  const summary = await transfer(`Sending ${name}…`, "send_nearby",
    { path: chosen, address: peer.address, to, id: peer.contact });
  finished(summary, to !== "anyone");
  chosen = null;
  return `Sent ${name}.`;
}

/// The devices nearby around this one. It keeps looking while the screen is open.
function radar(signal, account, access) {
  const found = h("div", { className: "blips" });
  const count = h("p", { className: "muted count-line", role: "status" }, "Looking for devices…");
  const help = h("div", {});
  let drawn = "";
  const draw = (contacts) => {
    // Drawn again only for a change, so nobody's button goes from under the pointer.
    const now = JSON.stringify(peers);
    if (now === drawn) return;
    drawn = now;
    found.replaceChildren(...peers.map((peer, at) => {
      const user = contacts.find((one) => one.id === peer.contact)?.user;
      const name = peer.name ?? "Unknown device";
      const turn = -Math.PI / 2 + (2 * Math.PI * at) / peers.length + .5;
      const far = peers.length > 5 && at % 2 ? 26 : 40;
      const blip = button("", () => sendTo(peer, account), { kind: "blip" });
      blip.ariaLabel = `Send to ${name}`;
      blip.title = peer.own ? "Your device" : peer.contact ? "Contact" : peer.address;
      blip.style.left = `${50 + far * Math.cos(turn)}%`;
      blip.style.top = `${50 + far * Math.sin(turn)}%`;
      blip.append(avatar(pictureOf(user), name), h("span", {}, name));
      return blip;
    }));
    count.textContent = peers.length === 0
      ? "Nobody yet. On the other device, choose Receive and keep Sharely open."
      : `${peers.length} nearby. Click one to send.`;
    help.replaceChildren(...(peers.length === 0 && access.system === "macos" ? macHelp().filter((each) => each !== " ") : []));
  };
  (async () => {
    const contacts = await call("contacts");
    if (peers) draw(contacts);
    while (!signal.aborted) {
      if (document.visibilityState === "visible") {
        peers = await call("peers");
        if (!signal.aborted) draw(contacts);
      }
      await pause(4000, signal);
    }
  })().catch((error) => { if (!signal.aborted) count.textContent = error.message; });
  return [
    h("div", { className: "radar" }, h("i"), h("i"), h("i"), h("div", { className: "sweep" }), avatar(null, "Me"), found),
    count, help,
  ];
}

export async function nearby(signal) {
  const [{ settings, account }, access] = await Promise.all([call("status"), call("network_access")]);
  const knownOnly = h("input", {
    type: "checkbox", checked: settings.knownOnly,
    onchange: () => call("set_known_only", { knownOnly: knownOnly.checked }).catch(fail),
  });
  return [
    note("Files go straight to a device on the same network."),
    firewallCard(access.firewall),
    strangerCard(),
    receivedCard(),
    card("Receive",
      check("Only from my devices and contacts", knownOnly),
      button("Receive a file", async () => {
        const checked = knownOnly.checked;
        received = await transfer("Waiting for a sender…", "receive_nearby", {}, { cancellable: true });
        finished(received, checked);
        return `Received ${received.fileName}.`;
      })),
    fileCard(),
    card("Send to someone nearby", radar(signal, account, access)),
  ];
}
nearby.title = "Nearby";

export async function inbox() {
  const { settings, account } = await call("status");
  if (!settings.serverUrl || !account) {
    return [note("The inbox keeps files until your devices are online. To use it, create or join an account under Account.")];
  }
  // First, since friends become contacts by it.
  const shared = await writableGroups().catch(() => []);
  const [waiting, contacts, groups, requests, devices] = await Promise.all(
    ["inbox", "contacts", "groups", "requests", "internet_devices"].map((each) => call(each)));
  const to = h("select", {},
    h("option", { value: "own" }, "My other devices"),
    ...contacts.map((contact) => h("option", { value: `contact ${contact.id}` }, contact.name)),
    ...shared.map((group) => h("option", { value: `chat group:${group.id}` }, `${group.name} (group)`)),
    ...groups.map((group) => h("option", { value: `group ${group.id}` }, `${group.name} (contact group)`)));
  const device = h("select", {}, ...devices.map((each) => h("option", { value: each.id }, each.name)));
  return [
    note("Files for devices that are not nearby or not online now."),
    requests.length > 0 && card("Waiting for your yes",
      requests.map((each) => item(`${each.name} wants to send you a file`, "Straight from that device, over the internet.",
        button("Accept", async () => {
          received = await transfer(`Connecting to ${each.name}…`, "accept_request", { device: each.device }, { cancellable: true });
          return `Received ${received.fileName}.`;
        }),
        plain("Dismiss", async () => { await call("dismiss_request", { device: each.device }); return ""; })))),
    receivedCard(),
    card("Waiting for you",
      waiting.map((entry) => item(`From ${entry.from ?? "an unknown device"}`, size(entry.size),
        button("Receive", async () => {
          received = await transfer("Receiving…", "receive_mailbox", { share: entry.share }, { cancellable: true });
          return `Received ${received.fileName}.`;
        }))),
      waiting.length === 0 && note("Nothing is waiting."),
      plain("Refresh", () => "")),
    fileCard(),
    card("Send", field("To", to), button("Send", async () => {
      const [kind, id] = to.value.split(" ");
      const name = nameOf(chosen);
      if (kind === "chat") {
        await transfer(`Sending ${name}…`, "send_chat_file", { path: chosen, chat: id });
        chosen = null;
        return `Sent ${name}. It is in the group's chat too.`;
      }
      const { devices } = await transfer(`Sending ${name}…`, "send_mailbox", { path: chosen, to: kind, id });
      chosen = null;
      return `Sent ${name} to ${devices} device${devices === 1 ? "" : "s"}.`;
    }, { disabled: !chosen })),
    devices.length > 0 && card("Send directly over the internet",
      field("To device", device),
      button("Ask to send", async () => {
        const name = nameOf(chosen);
        const to = devices.find((each) => each.id === device.value).name;
        await transfer(`Sending ${name}. Waiting for ${to} to accept…`, "send_internet",
          { path: chosen, device: device.value }, { cancellable: true });
        chosen = null;
        return `Sent ${name} to ${to}.`;
      }, { disabled: !chosen }),
      note("Nothing is stored on the server. The other device has to accept within 5 minutes. If the two cannot connect directly, a public relay passes on the encrypted data: it sees both internet addresses, as does the other device.")),
  ];
}
inbox.title = "Inbox";

const verification = { first_use: "Not verified", fingerprint: "Verified", qr: "Verified" };

export async function people() {
  const { device, account, settings } = await call("status");
  const friends = account && settings.serverUrl
    ? await friendCards().catch((error) => [card("Friends", h("p", { className: "error" }, error.message))])
    : [card("Friends", note("To add friends and chat with them, sign in or create an account under Account."))];
  const [contacts, groups] = await Promise.all([call("contacts"), call("groups")]);
  const code = account ? account.user : device.key;
  const name = h("input", { maxLength: 100 });
  const theirs = h("input", { spellcheck: false, autocomplete: "off" });
  const verified = h("input", { type: "checkbox" });
  const groupName = h("input", { maxLength: 100 });
  const members = contacts.map((contact) => ({ id: contact.id, name: contact.name, box: h("input", { type: "checkbox" }) }));
  return [
    ...friends,
    card(account ? "Your account ID" : "This device's key",
      note(account ? "Give this to people who want to send to all your devices." : "With an account, people can send to all your devices instead."),
      await qr(code),
      h("p", {}, h("code", { id: "my-code" }, code)),
      copyButton(code)),
    card("Contacts",
      contacts.length === 0 && note("No contacts yet."),
      contacts.map((contact) => item(contact.name,
        `${contact.isAccount ? "Account" : "Single device"} · ${verification[contact.verification] ?? contact.verification} · ${contact.devices.filter((each) => !each.revoked).length} device(s)`,
        contact.verification === "first_use" && plain("Verify", async () => {
          const prints = contact.devices.filter((each) => !each.revoked).map((each) => `${each.name}: ${each.fingerprint}`).join("\n");
          if (!await ask(`Verify ${contact.name}?`, `Compare with their screen: ${prints}`, "They match")) return undefined;
          await call("verify_contact", { id: contact.id });
          return `${contact.name} is verified.`;
        }),
        contact.isAccount && plain("Update", async () => {
          await call("refresh_contact", { id: contact.id });
          return `${contact.name}'s devices are up to date.`;
        }),
        plain("Rename", async () => {
          const renamed = await ask("Rename contact", "", "Rename", contact.name);
          if (renamed === null) return undefined;
          await call("rename_contact", { id: contact.id, name: renamed });
          return "Renamed.";
        }),
        !isFriend(contact.user) && danger("Remove", async () => {
          if (!await ask(`Remove ${contact.name}?`, "You will no longer be able to send to or receive from their devices until you add them again.", "Remove")) return undefined;
          await call("remove_contact", { id: contact.id });
          return "Removed.";
        })))),
    card("Add a contact",
      field("Name", name),
      field("Their account ID or device key", theirs),
      check("I got this from them directly, or compared it with their screen", verified),
      button("Add contact", async () => {
        const contact = await call("add_contact", { name: name.value, code: theirs.value, verified: verified.checked });
        return `Added ${contact.name}.`;
      })),
    card("Contact groups",
      note("Lists of contacts to send to at once, on this device only."),
      groups.map((group) => item(group.name, `${group.size} member(s)`, danger("Delete", async () => {
        if (!await ask(`Delete ${group.name}?`, "The contacts in it stay.", "Delete")) return undefined;
        await call("delete_group", { id: group.id });
        return "Deleted.";
      }))),
      contacts.length === 0 ? note("Add contacts to make a group.") : [
        field("New contact group name", groupName),
        ...members.map((member) => check(member.name, member.box)),
        button("Create contact group", async () => {
          await call("create_group", {
            name: groupName.value, contacts: members.filter((member) => member.box.checked).map((member) => member.id),
          });
          return "Group created.";
        }),
      ]),
  ];
}
people.title = "People";

export async function links() {
  const { settings, account } = await call("status");
  const url = h("input", { type: "url", placeholder: "https://…", autocomplete: "off" });
  const open = card("Open a link", field("Link", url), button("Download", async () => {
    received = await transfer("Downloading…", "open_link", { url: url.value });
    return `Received ${received.fileName}.`;
  }));
  if (!settings.serverUrl || !account) {
    return [receivedCard(), open, note("To make links, create or join an account under Account.")];
  }
  const mine = await call("links");
  const days = h("input", { type: "number", min: 1, max: 365, value: 7 });
  const downloads = h("input", { type: "number", min: 1, placeholder: "No limit" });
  return [
    note("Anyone with the link can download the file in a browser."),
    receivedCard(),
    fileCard(),
    card("Make a link",
      field("Expires after (days)", days),
      field("Downloads allowed", downloads),
      button("Make link", async () => {
        const link = await transfer(`Uploading ${nameOf(chosen)}…`, "create_link",
          { path: chosen, days: Number(days.value) || null, downloads: Number(downloads.value) || null });
        chosen = null;
        made = link.url;
        await writeClipboard(made);
        return "Link made and copied.";
      }, { disabled: !chosen }),
      made && [
        h("p", {}, h("code", { id: "link" }, made)),
        note("Keep it now: it holds the key to the file, so Sharely cannot show it again later."),
        copyButton(made),
      ]),
    card("Your links",
      mine.length === 0 && note("No active links."),
      mine.map((link) => item(`${size(link.size)} file`,
        `${link.downloads}${link.maxDownloads ? ` of ${link.maxDownloads}` : ""} downloads · expires ${new Date(link.expires).toLocaleDateString()}`,
        danger("Delete", async () => {
          if (!await ask("Delete this link?", "It stops working for everyone who has it.", "Delete")) return undefined;
          await call("delete_link", { id: link.id });
          made = null;
          return "Deleted.";
        })))),
    open,
  ];
}
links.title = "Links";

export async function clipboard() {
  const { settings, account } = await call("status");
  if (!settings.serverUrl || !account) return [note("To share copied text between your devices, create or join an account under Account.")];
  const enabled = await call("clipboard");
  const toggle = h("input", {
    type: "checkbox", checked: enabled,
    onchange: () => call("set_clipboard", { enabled: toggle.checked }).then(refresh).then(
      () => say(toggle.checked ? "On." : "Off."), fail),
  });
  return [
    card(null,
      check("Share copied text with my other devices", toggle),
      note("It is encrypted for your devices. Text you send from another device is copied here while Sharely is open. Nothing is sent until you choose to."),
      enabled && button("Send what I copied", async () => {
        const text = await readClipboard();
        if (!text) throw new Error("There is no text on the clipboard.");
        await call("send_clipboard", { text });
        return "Sent to your other devices.";
      })),
  ];
}
clipboard.title = "Clipboard";
