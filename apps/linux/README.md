# Linux app

Linux can use the native CLI immediately or bind the UniFFI facade into a GTK4
desktop shell:

```sh
cargo build -p sharely
cargo build -p sharely-ffi
cargo run -p sharely -- bench --bytes 1048576
```
