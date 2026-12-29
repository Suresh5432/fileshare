# Desktop app (macOS, Windows and Linux)

| Part | Where | What it does |
|---|---|---|
| Screens | `ui/` | Plain HTML, CSS and JavaScript, no build step. `bridge.js` is all they know of the app around them. |
| Logic | `crates/desktop` | One JSON call for everything the screens do, over the same `SharelyClient` the phone apps use. No window code, so it is tested on every system. |
| Shell | `shell/` | The Tauri window: passes calls on, and does what needs the system (file dialogs, clipboard, opening pages, showing files). |

The shell is outside the repository's Cargo workspace, with its own `Cargo.lock`, since
Tauri needs a system web view. The device's key is sealed by the macOS Keychain,
Windows DPAPI or the Linux desktop's keyring (`crates/keystore`, ADR 0003).

## Build

With Rust and Node (on Linux also `libwebkit2gtk-4.1-dev`, `libayatana-appindicator3-dev`,
`librsvg2-dev`, `patchelf` and `xdg-utils`):

```sh
cd apps/desktop/shell
npx @tauri-apps/cli@2 dev     # run it
npx @tauri-apps/cli@2 build   # make the .dmg, the installer, or the .deb and AppImage
```

`.github/workflows/desktop.yml` builds them for every pull request and keeps the results as
artifacts. They are unsigned: macOS and Windows warn before opening them.

An unsigned macOS build is a new program to the Keychain each time it is built, so macOS
asks before a rebuilt app may read the key an earlier build made.

On Linux, build on the oldest Ubuntu to support (22.04 in CI): the result does not run on
older systems. `scripts/test-linux-keyring.sh` tests the key store with a keyring of its own.

## Release and update

`.github/workflows/desktop-release.yml`, started by hand with a version, builds the app
that looks for updates. Set up once:

1. `npx @tauri-apps/cli@2 signer generate -w sharely-update.key`. Keep the private key
   safe and backed up: without it, installed apps can never be updated again.
2. Repository secrets `TAURI_SIGNING_PRIVATE_KEY` (the file's contents) and
   `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`.
3. Repository variables `SHARELY_UPDATE_PUBLIC_KEY` (the `.pub` file's contents) and
   `SHARELY_UPDATE_URL`, the `https` address `latest.json` will have.
4. Repository variable `SHARELY_DEFAULT_SERVER`, the server a fresh install uses, as
   `https://host`. Without it the app starts with no server and the user types one.

The run's artifact holds the installers, the update packages and `latest.json`. Put all of
them in the folder of that address, `latest.json` last. Installed apps find it within a
day. An update must carry a signature for exactly the version `latest.json` names, so an
old release cannot be passed off as a new one. This key is separate from Apple's and
Microsoft's code signing, which the installers still need.

## Test the screens

On any system with Chrome and a PostgreSQL (see `CLAUDE.md`):

```sh
cargo build -p sharely-server && cargo build -p sharely-desktop --example serve
TEST_DATABASE_URL=postgres://... node --test apps/desktop/test/screens.test.mjs apps/desktop/test/chats.test.mjs
```

This runs the real logic and server behind the real screens; only `bridge.js` is replaced.
Run one at a time: only one program on a computer can wait for nearby senders.

## Things to know

- The look is the website's: colours, glass and ribbon come from
  `apps/web-link/src/styles/tokens.css`, and `ribbon.webp` and `logo.svg` are copies of its
  files. Light and dark follow the system.
- A transfer keeps its client busy until it ends, and a nearby receive while it waits, so
  `Desktop` opens the database three times: for the screens, transfers and nearby receives.
- `desktop.yml`'s builds have no update address, so they never look for updates.
- `Desktop::start` runs the background work (`crates/desktop/src/background.rs`): nearby
  and inbox receives if the user turned them on, and the chosen directories. A nearby
  receive the user starts takes over from the background one. What happened goes out as
  news (`tell`, `wait_news`), which the screens and the shell both follow.
- `crates/desktop/src/internet.rs` asks the server every ten seconds whether a device wants
  to send over the internet, and keeps the request until it is answered or five minutes
  old. One internet transfer runs at a time, since a device is found by its key.
- While there is background work, closing the window only hides it.
- With crash reports turned on, a panic is noted in `crash-reports` in the data folder
  (`crates/desktop/src/crash.rs`) and sent by the background work. The program going down
  another way, such as a failure in the system's web view, is not noticed.
- The window may call only the app's own commands. It may show only files Sharely received,
  and open only `https` pages.
- Notes save against the text the editor started from, so an edit that arrives from another
  device while the user types is merged, not overwritten.
