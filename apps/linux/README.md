# Linux app

The Linux app is the desktop app in `apps/desktop`, offered as a `.deb` and an AppImage.
The command line works on Linux too:

```sh
cargo build -p sharely
cargo run -p sharely -- bench --bytes 1048576
```
