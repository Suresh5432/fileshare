# Sharely web link

The page at `/l/<link_id>` downloads and decrypts a share link in the browser.

- **Keys stay in the fragment.** A link looks like
  `https://<server>/l/<link_id>#k=<key>&n=<name>`. Browsers do not send the part
  after `#`, so the server stores only ciphertext and sizes, never the key or the
  file name.
- **Same cryptography as the apps.** `crates/link-wasm` exports `crates/crypto`'s
  chunk functions and `crates/envelope`'s headers and join requests as plain WebAssembly
  functions (ADR 0006), loaded with `WebAssembly.instantiate`; no generated glue or
  JavaScript dependencies.
- **Hardened page.** Served with a strict Content-Security-Policy (`'self'` only,
  no inline script), `no-referrer`, and `no-store`.

## Home, privacy and support pages

`public/home.html`, `privacy.html` and `support.html` are served at `/`, `/privacy` and
`/support` when the server has `SHARELY_SUPPORT_EMAIL`; the server fills in `{{SUPPORT_EMAIL}}` and
`{{BACKUP_DAYS}}`.

## Account deletion page

`public/delete.html` and `delete.js` are served at `/account/delete`, the account
deletion URL for Google Play: how to delete in the app, what is deleted, and a request
form for people without the app (`POST /v1/deletion-requests`). Support handles the
requests (`docs/operations/RUNBOOK.md`). It uses `link.css` and the same headers.

## Web account dashboard

`public/dashboard.html` and `app.js` are served at `/l/dashboard`: join an account,
or start one, add and remove its devices, exchange files with them and
with contacts, and create and revoke links. The device seed is kept in IndexedDB, encrypted under a non-extractable AES key, and "Forget this device"
removes it. The page talks only to the server it came from.

- **Joining.** The browser makes its own key and a join request, to scan as a QR code or
  paste on a device already in the account, which shows the same fingerprint before it
  approves.
- **New accounts.** The browser can start an account as its first device. Its key is then
  the only one, so the page asks for a second device soon.
- **Adding and removing devices.** The page shows the name and fingerprint in a join
  request before approving it, and signs the change to the device chain itself.
  Afterwards it encrypts the stored notes and folders again for the devices left
  (`resendDocuments`), so a new device can read them even if every other one is lost.
- **Trust.** The account's device chain must match the account ID and extend the chain
  the browser verified last time. Files are accepted only from, and sent only to,
  devices on it or on a contact's.
- **Contacts.** In the order the user drags them to. Added by account ID or device key, the codes the apps show, and kept in
  this browser only. An account contact's chain is verified and extended like the
  account's own. A file from anyone else is listed but cannot be opened.
- **New links.** A new link is shown once, as text and as a QR code holding the whole
  of it, key included, with "Copy link" and, where the browser has a share sheet,
  "Share…". That is how a file gets from the browser to a device with no account.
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

## Files

- `public/index.html`: the download page; `home.html`: the home page.
- `public/link.css`: the design system for every page: colours, type and spacing as
  tokens, then components. Light and dark follow the system unless `theme.js` has a
  choice stored. The Content-Security-Policy allows no inline styles and no outside
  fonts or images, so the 3D illustration is plain elements and CSS.
- `public/motion.js`: the shared movement: rolling digits, decoding headlines, rows that
  fold away, swipe open or lift to be reordered, and the home page's carousel. It is
  off for visitors who ask for reduced motion, and no action depends on a gesture.
- `public/shell.js`: how the dashboard looks and moves (menu, dropping a file, transfer
  card, recent transfers). It holds no keys and calls no server; `app.js` does.
- `public/link.js`: page logic (DOM and fetching); `save.js` saves the file.
- `public/device.js`, `contacts.js`: what the dashboard does as a device and with its
  contacts, without the DOM; `qr.js` draws QR codes.
- `public/plan.js`: the wording of the plan section.
- `public/sharely-link-core.js`: link parsing and decryption, shared with the tests.
- `test/link.test.mjs`: runs the page module against the WebAssembly build and
  `test/vectors.json`, which a `sharely-core` test checks against the native code.

## Making links

The apps call `create_share_link` (UniFFI) and the CLI runs `sharely link create`;
both reserve the link, encrypt and upload through `sharely_core::link::upload_link`,
and return the URL. `open_share_link` and `sharely link open` download a link without
a browser. File names from links are made safe (`safe_file_name`) before they are
written, and an existing file is never overwritten.

## Build and test

```bash
scripts/build-web-link.sh
node --test apps/web-link/test/link.test.mjs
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
