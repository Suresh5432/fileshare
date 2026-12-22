# Sharely web link

The page at `/l/<link_id>` downloads and decrypts a share link in the browser.

- **Keys stay in the fragment.** A link looks like
  `https://<server>/l/<link_id>#k=<key>&n=<name>`. Browsers do not send the part
  after `#`, so the server stores only ciphertext and sizes, never the key or the
  file name.
- **Same cryptography as the apps.** `crates/link-wasm` exports `crates/crypto`'s
  chunk functions and `crates/envelope`'s header sealing as plain WebAssembly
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

`public/dashboard.html` and `app.js` are served at `/l/dashboard`: sign in as a device
of the account, see usage and the inbox, and create and revoke links. The device seed
is kept in IndexedDB, encrypted under a non-extractable AES key, and "Forget this
device" removes it. A browser cannot join an account by itself yet, so the first
sign-in needs the seed of a device already in it. The page talks only to the server
it came from.

## Files

- `public/index.html`, `link.css`: the page.
- `public/link.js`: page logic (DOM, fetching, saving).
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
cargo build -p sharely -p sharely-server
TEST_DATABASE_URL=postgres://... node --test apps/web-link/test/e2e.test.mjs
```

`e2e.test.mjs` runs the real server and CLI, and opens links in Chrome and Firefox;
`CHROME_BIN` and `FIREFOX_BIN` pick other binaries (Ubuntu's Firefox snap cannot use a
profile in `/tmp`; set `SHARELY_BROWSER_TMP` to a folder it can read).

The build writes `apps/web-link/dist/`, which the server serves when
`SHARELY_WEB_LINK_DIR` points there (its default when the directory exists).

To try a link locally against a running server:

```bash
DATABASE_URL=postgres://... cargo run -p sharely-server --example demo_link -- <file> http://127.0.0.1:8080
```

Large files stream to disk where the browser supports `showSaveFilePicker`
(Chromium); elsewhere they are assembled in memory, so link sizes are capped by the
plan (2 GB on the free plan).
