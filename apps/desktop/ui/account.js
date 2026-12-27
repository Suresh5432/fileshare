// The account and its devices, past transfers, and the app's settings.
import { appVersion, call, checkUpdate, installUpdate, openUrl, pickFolder, setStartAtLogin, startsAtLogin, writeClipboard } from "./bridge.js";
import {
  ask, avatar, button, card, check, danger, date, fail, field, form, h, item, loadAvatars, note, picture, plain, qr, refresh,
  revealButton, row, say, sheet, size,
} from "./ui.js";

/// Joining takes trips to the other device: what was typed and made stays meanwhile.
let joining = { user: "", request: "" };
let approving = null;

/// The form shown before there is an account, and what was typed into it. Kept while a code
/// is fetched from the mail; passwords go once they were used.
let start = { step: "in", name: "", email: "", username: "", password: "" };
const goTo = (step, more = {}) => { start = { ...start, ...more, step }; return ""; };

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

const typed = (label, name, props = {}) => {
  const input = h("input", { value: start[name] ?? "", spellcheck: false, autocomplete: "off", ...props, oninput: () => { start[name] = input.value; } });
  return field(label, input);
};
const secret = (label, autocomplete) => typed(label, "password", { type: "password", autocomplete });

async function signIn(replace) {
  try {
    await call("sign_in", { name: start.name, password: start.password, replace });
  } catch (error) {
    if (error.kind !== "limit") throw error;
    const devices = await call("password_devices", { name: start.name, password: start.password });
    if (devices.length === 0) throw error;
    return goTo("full", { devices });
  }
  start = { step: "in" };
  return "You are signed in.";
}

/// Signing in, a new account, or a forgotten password: one at a time.
const signInCards = {
  in: () => card("Sign in",
    h("p", {}, "Use the same username or email address and password as on the website."),
    typed("Email address or username", "name", { autocomplete: "username" }),
    secret("Password", "current-password"),
    row(button("Sign in", () => signIn()),
      plain("Create an account", () => goTo("up")),
      plain("Forgot password?", () => goTo("forgot")))),
  full: () => card("Choose a device to remove",
    h("p", {}, "Your plan allows no more devices. Remove one to sign in here; files it already has stay on it."),
    start.devices.map((device) => item(device.name, null, danger("Remove", () => signIn(device.id)))),
    plain("Back", () => goTo("in"))),
  up: () => card("Create an account",
    typed("Email address", "email", { type: "email", autocomplete: "email" }),
    typed("Username", "username", { autocomplete: "username" }),
    secret("New password", "new-password"),
    note("At least 10 characters. The server never sees it."),
    row(button("Create account", async () => {
      const { email, username, password } = start;
      if (await call("send_sign_up_code", { email, username, password })) return goTo("code", { code: "" }) || "We sent a code to your email address.";
      await call("sign_up", { email, username, password });
      start = { step: "in" };
      return "Account created.";
    }), plain("I have an account", () => goTo("in")))),
  code: () => card("Confirm your email address",
    h("p", {}, `Type the 6 digits we sent to ${start.email}.`),
    typed("Code", "code", { inputMode: "numeric", autocomplete: "one-time-code" }),
    row(button("Confirm", async () => {
      const { email, username, password, code } = start;
      await call("sign_up", { email, username, password, code });
      start = { step: "in" };
      return "Account created.";
    }), plain("Back", () => goTo("up")))),
  forgot: () => card("Forgot password",
    typed("Email address or username", "name", { autocomplete: "username" }),
    row(button("Send a code", async () => {
      await call("send_reset_code", { name: start.name });
      return goTo("reset", { code: "", password: "" }) || "If there is an account with that name, a code is on its way.";
    }), plain("Back", () => goTo("in")))),
  reset: () => card("Set a new password",
    typed("Code", "code", { inputMode: "numeric", autocomplete: "one-time-code" }),
    secret("New password", "new-password"),
    row(button("Set password", async () => {
      await call("reset_password", { name: start.name, code: start.code, password: start.password });
      start = { step: "in" };
      return "Your password is changed, and you are signed in.";
    }), plain("Back", () => goTo("forgot")))),
};

async function startCards(status) {
  const user = h("input", { value: joining.user, spellcheck: false, autocomplete: "off" });
  return [
    status.left !== "none" && left[status.left] && card("This device left its account",
      h("p", {}, left[status.left]), note("Your contacts, received files and notes are still here."),
      plain("Dismiss", async () => { await call("dismiss_notice"); return ""; })),
    signInCards[start.step](),
    card("Without a password",
      h("p", {}, "Create a new account with this device only. You can add a password later."),
      button("Create without a password", async () => { await call("create_account"); return "Account created."; })),
    card("Join with another device",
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

const minutes = (ms) => (ms < 60_000 ? `${Math.max(1, Math.round(ms / 1000))} s` : `${Math.round(ms / 60_000)} min`);
const totals = (label, { files, size: bytes, ms }) => h("div", { className: "total" },
  h("strong", {}, String(files)), h("span", {}, `${files === 1 ? "file" : "files"} ${label}`), h("span", { className: "small muted" }, files ? `${size(bytes)} in ${minutes(ms)}` : "None yet"));

async function choosePicture(now) {
  const all = await loadAvatars();
  const choose = async (number) => {
    dialog.close();
    try {
      await call("set_avatar", { avatar: number });
      await refresh();
      say("Your picture is changed.");
    } catch (error) { fail(error); }
  };
  const dialog = sheet("Choose a picture", note("Friends, groups and people nearby see it."),
    h("div", { className: "avatars" }, all.map((one, number) => h("button", {
      type: "button", className: "bare", title: one.label, "aria-label": one.label, "aria-pressed": String(number === now), onclick: () => choose(number),
    }, h("img", { src: picture(one.picture), alt: "" })))),
    now != null && row(h("button", { type: "button", className: "plain", onclick: () => choose(null) }, "Use no picture")));
}

const changeEmail = () => {
  let sent = null;
  return form("Change email address", {
    text: "If the new address needs confirming, we send a code there first: press Save, then type the code and press it again.",
    fields: [{ name: "email", label: "New email address", type: "email", value: "" }, { name: "current", label: "Your password", type: "password", autocomplete: "current-password" },
      { name: "code", label: "Code from the email", optional: true, inputMode: "numeric", autocomplete: "one-time-code" }],
    yes: "Save",
  }, async ({ email, current, code }) => {
    if (sent !== email && await call("send_email_code", { email })) {
      sent = email;
      throw new Error(`We sent a code to ${email}. Type it above.`);
    }
    await call("change_email", { email, password: current, code: code || null });
    sent = "done";
  }).then(() => { if (sent === "done" || sent === null) return refresh(); return undefined; });
};

/// A password for an account that has none, or another in place of the one it has.
const setPassword = (login) => {
  let sent = null;
  return form(login ? "Change password" : "Set a password", {
    text: login ? "Use it from now on to sign in, here and on the website." : "With it you can sign in on other devices and on the website, and friends can find you by your username.",
    fields: [...(login ? [] : [{ name: "email", label: "Email address", type: "email" }, { name: "username", label: "Username" }]),
      { name: "password", label: "New password", type: "password", autocomplete: "new-password" },
      ...(login ? [] : [{ name: "code", label: "Code from the email", optional: true, inputMode: "numeric" }])],
    yes: "Save",
  }, async ({ email = login?.email, username = login?.username, password, code }) => {
    if (!login && sent !== email && await call("send_email_code", { email })) {
      sent = email;
      throw new Error(`We sent a code to ${email}. Type it above.`);
    }
    await call("set_login", { email, username, password, code: code || null });
  }).then(refresh);
};

/// Who this account is to others, what it sent and received, and how it is signed in to.
/// Shown when it arrives, so the rest of the screen works offline.
function profileCard() {
  const place = card("Profile", note("Loading…"));
  Promise.all([call("profile"), call("login")]).then(([profile, login]) => place.replaceChildren(
    h("div", { className: "profile" }, avatar(profile.avatar, profile.username),
      h("div", {}, h("h2", {}, profile.username ?? "No username yet"), profile.email && h("p", { className: "muted" }, profile.email), note(`Since ${new Date(profile.since * 1000).toLocaleDateString([], { dateStyle: "medium" })}`))),
    h("div", { className: "totals" }, totals("sent", profile.sent), totals("received", profile.received)),
    row(
      plain("Change picture", async () => { await choosePicture(profile.avatar); }),
      login && plain("Change email", async () => { await changeEmail(); }),
      plain(login ? "Change password" : "Set a password", async () => { await setPassword(login); }),
      profile.sent.files + profile.received.files > 0 && plain("Clear totals", async () => {
        if (!await ask("Clear the totals?", "The counts of what you sent and received start again, on the website too.", "Clear")) return undefined;
        await call("clear_totals");
        return "Cleared.";
      }),
      login && danger("Sign out", async () => {
        let out = false;
        await form("Sign out", {
          text: "This device leaves the account. Received files, contacts and notes stay on it, and your password brings it back.",
          fields: [{ name: "password", label: "Your password", type: "password", autocomplete: "current-password" }], yes: "Sign out",
        }, async ({ password }) => { await call("sign_out", { password }); out = true; });
        return out ? "You are signed out." : undefined;
      }))), (error) => place.replaceChildren(h("h2", {}, "Profile"), h("p", { className: "error" }, error.message)));
  return place;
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
    profileCard(),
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
