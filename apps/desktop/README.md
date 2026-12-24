# Desktop app (macOS and Windows)

| Part | Where | What it does |
|---|---|---|
| Screens | `ui/` | Plain HTML, CSS and JavaScript, no build step. `bridge.js` is all they know of the app around them. |
| Logic | `crates/desktop` | One JSON call for everything the screens do, over the same `SharelyClient` the phone apps use. No window code, so it is tested on every system. |
| Shell | `shell/` | The Tauri window: passes calls on, and does what needs the system (file dialogs, clipboard, opening pages, showing files). |

The shell is outside the repository's Cargo workspace, with its own `Cargo.lock`, since
Tauri needs a system web view. The device's key is sealed by the macOS Keychain or
Windows DPAPI (`crates/keystore`, ADR 0003). There is no key store for Linux yet, so the
shell does not build there.

## Build

On macOS or Windows, with Rust and Node:

```sh
cd apps/desktop/shell
npx @tauri-apps/cli@2 dev     # run it
npx @tauri-apps/cli@2 build   # make the .dmg or the installer
```

`.github/workflows/desktop.yml` builds both for every pull request and keeps the results as
artifacts. They are unsigned: macOS and Windows warn before opening them.

An unsigned macOS build is a new program to the Keychain each time it is built, so macOS
asks before a rebuilt app may read the key an earlier build made.

## Test the screens

On any system with Chrome and a PostgreSQL (see `CLAUDE.md`):

```sh
cargo build -p sharely-server && cargo build -p sharely-desktop --example serve
TEST_DATABASE_URL=postgres://... node --test apps/desktop/test/screens.test.mjs
```

This runs the real logic and server behind the real screens; only `bridge.js` is replaced.
Run one at a time: only one program on a computer can wait for nearby senders.

## Things to know

- A transfer keeps its client busy until it ends, and a nearby receive while it waits, so
  `Desktop` opens the database three times: for the screens, transfers and nearby receives.
- `Desktop::start` runs the background work (`crates/desktop/src/background.rs`): nearby
  and inbox receives if the user turned them on, and the chosen directories. A nearby
  receive the user starts takes over from the background one. What happened goes out as
  news (`tell`, `wait_news`), which the screens and the shell both follow.
- While there is background work, closing the window only hides it.
- With crash reports turned on, a panic is noted in `crash-reports` in the data folder
  (`crates/desktop/src/crash.rs`) and sent by the background work. The program going down
  another way, such as a failure in the system's web view, is not noticed.
- The window may call only the app's own commands. It may show only files Sharely received,
  and open only `https` pages.
- Notes save against the text the editor started from, so an edit that arrives from another
  device while the user types is merged, not overwritten.
