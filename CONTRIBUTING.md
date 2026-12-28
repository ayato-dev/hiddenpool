# Contributing

## Code layout

| Crate | Contents |
|---|---|
| `hp-domain` | Types and rules with no I/O: profiles, proxies, commands, events |
| `hp-core` | Application logic behind a single command bus, shared by the window, the command line and agents |
| `hp-app` | The app itself: the GPUI window, the tray icon, `hiddenpool cli` and `hiddenpool mcp` |
| `hp-ui` | Design tokens, typography and UI components |
| `hp-net` | The network process of a proxy, with an entrance for each open profile |
| `hp-engines` | Downloading and launching the browsers |
| `hp-fingerprint` | Generating, editing and checking fingerprints |
| `hp-automation` | Controlling pages in open browsers over CDP and Juggler |
| `hp-mcp` | The MCP server for agents |
| `hp-extensions` | Extension packages |
| `hp-store` | The SQLite database |
| `hp-crypto` | Encryption of secrets, profiles and files |
| `hp-memfs` | The process that keeps the files of a disposable profile in memory on Windows |
| `hp-ipc` | The channel between the app and its helper processes |
| `hp-platform` | Everything specific to Windows or macOS. The only crate that may use `unsafe` |

Every command is a struct in `hp-domain::command`. The window, the command line and agents all call the
same ones. The doc comments on the fields double as the descriptions agents see.

## Before you send a change

```sh
cargo fmt --all
cargo clippy --workspace --all-features --all-targets -- -D warnings
cargo nextest run --workspace --all-features
cargo deny --all-features check
```

- Tests never use the internet. Tests that launch a real browser are marked `ignored`; the comment at the
  top of the file explains how to run them.
- On Windows, the tests of folders in memory need [WinFsp](https://github.com/winfsp/winfsp), which
  `.github/winfsp.sh` installs from an administrator's Git Bash. Without it they pass and check nothing.
  Don't read the source of its `memfs` sample or of `memfs-winfsp-rs`: both are under the GPL.
- Interface texts live in `crates/hp-app/locales`, in both `en.yml` and `ru.yml`. A test checks that the
  two files have the same keys. Write them the way a system dialog would: short, neutral, no jokes.
- An error message says what happened and what to do about it.
- After changing the interface, render every page to PNG and look at both themes:

  ```sh
  cargo run -p hp-app --example shots --all-features -- target/shots 1000 800
  ```

- The pictures in the README come from `docs/media/draw.py`. Run it again if you change the logo, the
  colors or the buttons.
- Don't read the source of Donut Browser or other AGPL projects while working on HiddenPool. Ideas are
  fine, code is not.

By contributing you agree to license your work under both licenses of the project, MIT and Apache 2.0.
