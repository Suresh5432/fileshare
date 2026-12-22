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

## Account deletion page

`public/delete.html` and `delete.js` are served at `/account/delete`, the account
deletion URL for Google Play: how to delete in the app, what is deleted, and a request
form for people without the app (`POST /v1/deletion-requests`). Support handles the
requests (`docs/operations/RUNBOOK.md`). It uses `link.css` and the same headers.

## Web account dashboard

`public/dashboard.html` and `app.js` are served at `/l/dashboard`: join an account,
exchange files with its other devices and with contacts, and create and revoke links. The device seed is
kept in IndexedDB, encrypted under a non-extractable AES key, and "Forget this device"
removes it. The page talks only to the server it came from.

- **Joining.** The browser makes its own key and a join request, to scan as a QR code or
  paste on a device already in the account, which shows the same fingerprint before it approves.
- **Trust.** The account's device chain must match the account ID and extend the chain
  the browser verified last time. Files are accepted only from, and sent only to,
  devices on it or on a contact's.
- **Contacts.** Added by account ID or device key, the codes the apps show, and kept in
  this browser only. An account contact's chain is verified and extended like the
  account's own. A file from anyone else is listed but cannot be opened.
- **Receiving.** The server deletes its copy once every recipient has a file. Where the
  browser cannot confirm a download was saved, the file stays in the inbox until the
  user removes it.

## Files

- `public/index.html`, `link.css`: the page.
- `public/link.js`: page logic (DOM and fetching); `save.js` saves the file.
- `public/device.js`, `contacts.js`: what the dashboard does as a device and with its
  contacts, without the DOM; `qr.js` draws QR codes.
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
