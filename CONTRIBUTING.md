# Contributing

Issues and pull requests are welcome, in English or French.

## Before a pull request

```sh
cargo clippy --all-targets -- -D warnings
cargo test
cargo build --release
tests/e2e/session.sh gnome python3 tests/e2e/actions.py
tests/e2e/session.sh x11 python3 tests/e2e/actions.py
```

Packages for the last two, on Ubuntu or Debian: `dbus-daemon python3-gi
gir1.2-gtk-3.0 at-spi2-core gnome-calculator`, plus `gnome-shell` (version 50) for
the first and `xvfb openbox xdotool x11-utils` for the second.

They use their own home, D-Bus and screen. If one fails, set `E2E_LOGS=some/folder`
to keep the logs.

## Conventions

- One file, one responsibility; no code that nothing uses.
- The server stays in Rust. The GNOME extension only holds what GNOME Shell alone can do.
- A new action comes with its check in `tests/e2e/actions.py`: verify what the app
  received, not the answer of the server.
- A new field or action is described in `PROTOCOLE.md`.
