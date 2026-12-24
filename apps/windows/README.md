# Windows app

The Windows app is the shared desktop app in `apps/desktop`.

The device's key is sealed with the Windows Data Protection API (`crates/keystore`,
ADR 0003), in the app and in the CLI: a database then opens only for the Windows user who
made it, normally only on the same PC. A database an earlier CLI made is sealed the first
time it is opened, and older builds can no longer open it.
