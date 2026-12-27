# Sharely web pages

A React project built with Vite: the home page, the web account, the page that downloads
a share link, and the privacy, support and account-deletion pages.

The page at `/l/<link_id>` downloads and decrypts a share link in the browser.

- **Keys stay in the fragment.** A link looks like
  `https://<server>/l/<link_id>#k=<key>&n=<name>`. Browsers do not send the part
  after `#`, so the server stores only ciphertext and sizes, never the key or the
  file name.
- **Same cryptography as the apps.** `crates/link-wasm` exports `crates/crypto`'s
  chunk functions and `crates/envelope`'s headers and join requests as plain WebAssembly
  functions (ADR 0006), loaded with `WebAssembly.instantiate`; no generated glue.
- **Few dependencies.** The pages contain React and nothing else from npm. Vite and its
  React plugin run only in the build. `package-lock.json` pins every version.
- **Hardened pages.** Served with a strict Content-Security-Policy (`'self'` only, no
  inline script or style), `no-referrer`, and `no-store`. Scripts and styles are named
  after their content, so browsers keep those.

## Home, privacy and support pages

`home.html`, `privacy.html` and `support.html` are served at `/`, `/privacy` and
`/support` when the server has `SHARELY_SUPPORT_EMAIL`; the server fills in `{{SUPPORT_EMAIL}}` and
`{{BACKUP_DAYS}}`, in the text and in `<meta>` tags that `src/lib/site.js` reads.

## Account deletion page

`delete.html` is served at `/account/delete`, the account
deletion URL for Google Play: how to delete in the app, what is deleted, and a request
form for people without the app (`POST /v1/deletion-requests`). Support handles the
requests (`docs/operations/RUNBOOK.md`). It has the same headers.

## Web account dashboard

`dashboard.html` is served at `/l/dashboard`: share a file by link without an
account, or sign in or create an account, add and remove its devices, exchange files with them and
with contacts, and create and revoke links. The device seed is kept in IndexedDB, encrypted under a non-extractable AES key, and signing out
removes it. The page talks only to the server it came from.

- **Sharing without an account.** `#send-view` opens the page on it. The link can be deleted
  while the page stays open (ADR 0013).
- **Signing in.** With an email address or username. The password unlocks, in the browser, a sealed key with which the browser
  adds itself to the account under a name it picks itself ("Chrome on Windows") (ADR 0013). Once in, the browser opens the account by itself.
  Signing out takes it off the account's devices. A forgotten password is
  replaced with a code sent by email. To try that locally, run `node test/mailbox.mjs` and
  start the server with `SHARELY_SMTP_URL=smtp://127.0.0.1:18025`, `SHARELY_MAIL_FROM` and
  `SHARELY_RECOVERY_KEY`; the emails show at http://127.0.0.1:18026. When the plan's device limit is reached, the visitor picks one to remove.
- **Joining from an app.** For an account made in an app, which has no password. The browser makes its own key and a join request, to scan as a QR code or
  paste on a device already in the account, which shows the same fingerprint before it
  approves.
- **Setting a password.** Under "Sign-in", for an account that has none, or to change it.
- **Removing devices.** The page signs the change to the device chain itself.
  Afterwards it encrypts the stored notes and folders again for the devices left
  (`resendDocuments`), so they can be read even if every other one is lost. A browser adds
  itself by signing in; an app is let in from another app, not from here.
- **Trust.** The account's device chain must match the account ID and extend the chain
  the browser verified last time. Files are accepted only from, and sent only to,
  devices on it or on a contact's.
- **Contacts.** In the order the user drags them to, favourites first where a file is sent. Added by account ID or device key, the codes the apps show, and kept in
  this browser only. An account contact's chain is verified and extended like the
  account's own. A file from anyone else is listed but cannot be opened.
- **New links.** A new link is shown once, as text and as a QR code holding the whole
  of it, key included, with "Copy link" and, where the browser has a share sheet,
  "Share…". That is how a file gets from the browser to a device with no account.
- **Link options.** How many days a new link lasts, up to the plan's limit, and whether it
  works for one download only (`expires_days` and `max_downloads` of `POST /v1/links`).
- **What cannot be undone.** Removing a device and signing out take holding the
  button down, or pressing it twice, which also works from a keyboard.
- **Transfers.** The page shows a transfer's progress, speed and time left, and can
  pause or cancel it between chunks. A cancelled upload is deleted from the server. The
  list of recent transfers lives in the open page only, so no file names are kept.
- **Receiving.** The server deletes its copy once every recipient has a file. Where the
  browser cannot confirm a download was saved, the file stays in the inbox until the
  user removes it.

- **Plan.** The page shows the plan and what is used of it. Where the server has Stripe
  configured, "Upgrade" and "Manage billing" open Stripe's own pages, which return to
  `/l/dashboard?billing=done` or `?billing=cancelled` (`docs/operations/RUNBOOK.md`).
  The parameter only changes the wording: the server decides the plan.
- **Same origin only.** The server that answers the API also serves the page, and chunks
  go through it even when they are stored in S3, so there is no CORS to configure, and
  the Content-Security-Policy lets the page connect nowhere else.

## People and groups

`src/lib/people.js` adds people by username or email address and sends to groups (ADR 0015).
Each person becomes a contact in this browser. Tests: `test/people.test.mjs`.

## Chat

`src/lib/chat.js` seals and opens messages, and `src/lib/chat-direct.js` connects two friends
who both have their chat open (ADR 0017). `src/lib/notify.js` and `public/sw.js` show the
system's notifications. Tests: `test/people.test.mjs`.

## Profile

The profile screen (`src/components/account/Profile.jsx`, ADR 0016) has the account's picture, totals and
history. Tests: `test/profile.test.mjs`.

## Nearby

`/l/nearby` sends files to other browsers (ADR 0014). `src/lib/nearby.js` finds them and
handles offers, and `src/lib/direct.js` moves a file over WebRTC. Tests:
`test/nearby.test.mjs`, with the same needs as `test/e2e.test.mjs`.

## Files

- `*.html`: one small file for each page. The build renders the page's first view into it
  (`prerender.js`), so its text is there before any script runs; React then takes over.
- `src/pages/`: the pages. `src/entries/` starts each of them.
- `src/components/`: what they are made of; `account/` holds the web account's sections.
- `src/hooks/useAccount.js`: the web account's state and actions. The device's key stays
  in a ref here, never in what React draws; a typed password is read from its field once.
- `src/lib/login.js`: what a password locks and unlocks.
- `src/lib/`: everything that works without React, which is what `test/link.test.mjs`
  runs in Node. `sharely-link-core.js` parses links and decrypts, `device.js` and
  `contacts.js` do what a device does, `account.js` talks to the server, `keys.js` stores
  the key, `save.js` saves files, `transfers.js` pauses and cancels.
- `src/lib/gestures.js`: rows that fold away, swipe open or lift to be reordered.
  Movement is off for visitors who ask for reduced motion, and no action depends on a
  gesture.
- `src/styles/micro.css`: the small interactions: toggle, slider, menu, search, hold to
  confirm, gliding tabs, placeholders. Each has its component in `src/components/`.
- `src/styles/`: the design system. Colours, type and spacing are in `tokens.css`. Light
  and dark follow the system unless `theme.js` has a choice stored. The
  Content-Security-Policy allows no `style` attributes in the HTML and no outside fonts or
  images, so the example on the home page is plain elements and CSS.
- Glass: `.panel`, `.card` and `.glass` are panes over a ribbon in the shape of Sharely's
  arrow. How they are filled, frosted and edged are the `--glass…` and `--frost` tokens. Phones
  get less blur and a fainter ribbon; without `backdrop-filter`, or for visitors who ask for
  reduced transparency, panes are solid. `src/ribbon.webp` is `src/ribbon.svg` drawn once,
  because browsers blur an SVG again while the page scrolls. After changing one, make the other.
- `src/components/CodeFold.jsx`: the six digits of an emailed code, which fold into a tick.
- `public/`: made by the build; holds the WebAssembly.

## Working on the pages

```bash
scripts/build-web-link.sh          # once: installs the packages and builds the WebAssembly
cd apps/web-link
SHARELY_SERVER=http://127.0.0.1:8080 npm run dev
```

The pages are then at `http://localhost:5173/`, `/l/dashboard` and the server's other
addresses, and change as the files are saved. Calls to the API go to `SHARELY_SERVER`.
The development pages are not under the Content-Security-Policy, so run
`browser.test.mjs` on a build before relying on a change: it uses the server's policy.

## Making links

The apps call `create_share_link` (UniFFI) and the CLI runs `sharely link create`;
both reserve the link, encrypt and upload through `sharely_core::link::upload_link`,
and return the URL. `open_share_link` and `sharely link open` download a link without
a browser. File names from links are made safe (`safe_file_name`) before they are
written, and an existing file is never overwritten.

## Build and test

```bash
scripts/build-web-link.sh
node --test apps/web-link/test/link.test.mjs apps/web-link/test/pages.test.mjs
node --test apps/web-link/test/browser.test.mjs   # needs Chrome
node --test apps/web-link/test/large.test.mjs     # saves a 2 GB file in each browser
cargo build -p sharely -p sharely-server
TEST_DATABASE_URL=postgres://... node --test apps/web-link/test/e2e.test.mjs
```

`e2e.test.mjs` runs the real server and CLI, and uses links and the dashboard in Chrome,
Firefox and WebKitGTK, the engine Safari is built on (`test/webkit.py`; needs
`gir1.2-webkit2-4.1` and a display or `xvfb-run`).
`CHROME_BIN` and `FIREFOX_BIN` pick other binaries (Ubuntu's Firefox snap cannot use a
profile in `/tmp`; set `SHARELY_BROWSER_TMP` to a folder it can read).

The build writes `apps/web-link/dist/`, which the server serves when
`SHARELY_WEB_LINK_DIR` points there (its default when the directory exists).

To try a link locally against a running server:

```bash
DATABASE_URL=postgres://... cargo run -p sharely-server --example demo_link -- <file> http://127.0.0.1:8080
```

Large files stream to disk where the browser supports `showSaveFilePicker`
(Chromium); elsewhere the browser gathers them before the download starts. Measured with
a 2 GB file, Chrome and Firefox move it to disk as it grows and peak below 1 GB of
memory; WebKit keeps it in memory and peaks at about 3.5 GB.
