// The account and its devices, past transfers, and the app's settings.
import { appVersion, call, checkUpdate, installUpdate, openUrl, pickFolder, setStartAtLogin, startsAtLogin, writeClipboard } from "./bridge.js";
import {
  ask, button, card, check, danger, date, fail, field, h, item, note, plain, qr, refresh, revealButton, row, say, size,
} from "./ui.js";

/// Joining takes trips to the other device: what was typed and made stays meanwhile.
let joining = { user: "", request: "" };
let approving = null;

const left = {
  deleted: "The account was deleted, from this device or another one.",
  removed: "Another device of the account removed this one.",
};

function serverCard(settings) {
  const url = h("input", { type: "url", value: settings.serverUrl ?? "", placeholder: "https://…", autocomplete: "off" });
  return card("Server",
    !settings.serverUrl && h("p", {}, "Sharely needs a server for accounts, the inbox and links. Nearby transfers work without one."),
    field("Server address", url),
    button("Save server", async () => {
      await call("set_server", { url: url.value });
      return "Server saved.";
    }));
}

async function startCards(status) {
  const user = h("input", { value: joining.user, spellcheck: false, autocomplete: "off" });
  return [
    status.left !== "none" && left[status.left] && card("This device left its account",
      h("p", {}, left[status.left]), note("Your contacts, received files and notes are still here."),
      plain("Dismiss", async () => { await call("dismiss_notice"); return ""; })),
    card("Start",
      h("p", {}, "Create a new account with this device, or add this device to an account you already use."),
      button("Create account", async () => { await call("create_account"); return "Account created."; })),
    card("Join an existing account",
      h("p", {}, "On a device already in the account, open Account and copy its account ID."),
      field("Account ID", user),
      button("Make join request", async () => {
        joining = { user: user.value.trim(), request: "" };
        joining.request = await call("join_request", { user: joining.user });
        return "Send this request to the other device and approve it there.";
      }),
      joining.request && [
        h("p", {}, "Scan or paste this request on the other device:"),
        await qr(joining.request),
        h("p", {}, h("code", { id: "request" }, joining.request)),
        note(`The other device will show this fingerprint: ${status.device.fingerprint}`),
        row(
          plain("Copy request", async () => { await writeClipboard(joining.request); say("Copied."); }),
          button("I approved it, join", async () => {
            await call("join_account", { user: joining.user });
            joining = { user: "", request: "" };
            return "This device joined the account.";
          })),
      ]),
  ];
}

async function accountCards({ account: mine }) {
  const request = h("input", { spellcheck: false, autocomplete: "off" });
  // Shown when it arrives, so the rest of the screen works offline.
  const usage = card("Usage", note("Loading…"));
  Promise.all([call("usage"), call("plan")]).then(([lines, plan]) => usage.replaceChildren(
    h("h2", {}, `Usage (${plan.id} plan)`),
    ...lines.map((line) => h("div", {},
      h("p", {}, `${line.title}: ${line.detail}`),
      h("progress", { value: line.fraction, "aria-label": line.title }),
      note(line.rules),
      line.full ? h("p", { className: "error" }, line.explanation) : "")),
    note("Sending nearby does not count and has no limit."),
    plan.cardCheckout ? row(
      button("Upgrade", async () => { await openUrl(await call("checkout_url")); }),
      plain("Manage billing", async () => { await openUrl(await call("billing_url")); })) : "",
  ), (error) => usage.replaceChildren(h("h2", {}, "Usage"), h("p", { className: "error" }, error.message)));
  return [
    card("Account ID",
      await qr(mine.user),
      h("p", {}, h("code", { id: "account-id" }, mine.user)),
      plain("Copy", async () => { await writeClipboard(mine.user); say("Copied."); })),
    card("Devices",
      mine.devices.map((device) => item(device.name, device.thisDevice ? "This device" : null,
        !device.thisDevice && danger("Remove", async () => {
          if (!await ask(`Remove ${device.name}?`, "It will no longer be able to sign in or receive anything sent after this. Files it already has stay on it.", "Remove")) return undefined;
          await call("revoke_device", { device: device.id });
          return `Removed ${device.name}.`;
        }))),
      plain("Refresh", async () => {
        const state = await call("check_account");
        if (state !== "active") return left[state] ?? "";
        await call("refresh_account");
        return "Device list is up to date.";
      })),
    card("Add a device",
      note("On the new device, open Account, enter this account's ID and make a join request."),
      field("Join request", request),
      button("Check request", async () => {
        const text = request.value.trim();
        approving = { ...await call("describe_request", { request: text }), text };
        return "Compare the fingerprint with the new device's screen.";
      }),
      approving && [
        h("p", {}, `Add “${approving.name}”? Its fingerprint:`),
        h("p", {}, h("code", { id: "fingerprint" }, approving.fingerprint)),
        note("Approve only if this matches the fingerprint on the new device."),
        row(
          button("Fingerprints match, approve", async () => {
            await call("approve_request", { request: approving.text });
            approving = null;
            return "Approved. Now choose “I approved it, join” on the new device.";
          }),
          plain("Do not add", () => { approving = null; return ""; })),
      ]),
    usage,
    card("Delete account",
      h("p", {}, "Deletes the account and everything it stored on the server. Contacts, received files and notes stay on this device."),
      danger("Delete account…", async () => {
        if (!await ask("Delete your account?", "This removes the account and all its devices, shares, links and synced documents from the server. It cannot be undone.", "Delete account")) return undefined;
        await call("delete_account");
        return "Your account was deleted.";
      })),
  ];
}

export async function account(signal) {
  const status = await call("status");
  if (status.account && status.settings.serverUrl) {
    // The account may have been deleted, or this device removed, from another one.
    call("check_account").then((state) => state !== "active" && !signal.aborted && refresh(), () => {});
  }
  return [
    status.account ? null : serverCard(status.settings),
    ...(status.account ? await accountCards(status) : status.settings.serverUrl ? await startCards(status) : []),
  ];
}
account.title = "Account";

export async function history() {
  const records = await call("history");
  return [
    card(null,
      records.length === 0 && note("Nothing sent or received yet."),
      records.map((record) => item(
        `${record.sent ? "Sent" : "Received"} ${record.fileName || "a file"}${record.peer ? ` ${record.sent ? "to" : "from"} ${record.peer}` : ""}`,
        [date(record.at), record.succeeded ? size(record.size) : `Failed: ${record.error ?? "unknown reason"}`].join(" · "),
        !record.sent && record.path && revealButton(record.path)))),
    records.length > 0 && danger("Clear history", async () => {
      if (!await ask("Clear the history?", "The files themselves stay.", "Clear")) return undefined;
      await call("clear_history");
      return "Cleared.";
    }),
  ];
}
history.title = "History";

/// The newer version found last.
let newer = null;

const versionCard = ({ version, updates }) => card("Version",
  h("p", {}, `Sharely ${version}`),
  newer && [
    h("p", {}, `Version ${newer} is available. Sharely closes to install it, and opens again.`),
    button(`Update to ${newer}`, async () => { say("Updating…"); await installUpdate(); }), " ",
  ],
  updates && plain("Check for updates", async () => {
    newer = await checkUpdate();
    return newer ? "" : "This is the newest version.";
  }));

export async function settings() {
  const [{ settings: now, device, account: mine }, version, atLogin] =
    await Promise.all([call("status"), appVersion(), startsAtLogin()]);
  const knownOnly = h("input", {
    type: "checkbox", checked: now.knownOnly,
    onchange: () => call("set_known_only", { knownOnly: knownOnly.checked }).then(refresh).catch(fail),
  });
  const background = h("input", {
    type: "checkbox", checked: now.background,
    onchange: () => call("set_background", { background: background.checked }).then(refresh).catch(fail),
  });
  const login = h("input", {
    type: "checkbox", checked: atLogin,
    onchange: () => setStartAtLogin(login.checked).then(refresh).catch(async (error) => { await refresh(); fail(error); }),
  });
  const crashReports = h("input", {
    type: "checkbox", checked: now.crashReports,
    onchange: () => call("set_crash_reports", { crashReports: crashReports.checked }).then(refresh).catch(fail),
  });
  return [
    card("Receiving",
      check("Nearby: only from my devices and contacts", knownOnly),
      check("Receive by itself from my devices and contacts", background),
      note("Files they send, nearby or through the inbox, are saved without asking, and so are files your own devices send directly over the internet. With this on, closing the window leaves Sharely running, with an icon by the clock; choose Quit there to stop it."),
      check("Start Sharely when I sign in to this computer", login),
      note("If Sharely receives by itself or keeps a folder in sync, it then starts without its window."),
      h("p", {}, "Received files are saved in:"),
      h("p", {}, h("code", {}, now.downloads)),
      plain("Choose another folder", async () => {
        const folder = await pickFolder();
        if (folder === null) return undefined;
        await call("set_downloads", { folder });
        return "Folder changed.";
      })),
    mine && serverCard(now),
    card("Crash reports",
      check("Send crash reports", crashReports),
      note("When Sharely fails, it keeps where in its code that happened, its version and the time, and sends them to your account's server later. Nothing from your files, contacts or messages is included. Changing this deletes reports not sent yet.")),
    card("This device", item(device.name, null), h("p", {}, "Fingerprint:"), h("p", {}, h("code", {}, device.fingerprint))),
    versionCard(version),
  ];
}
settings.title = "Settings";
