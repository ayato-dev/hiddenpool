# Contributing

## The code

| Crate | What is in it |
|---|---|
| `hp-domain` | Types and rules without any work: profiles, proxies, commands, events |
| `hp-core` | What the program does: one command bus for the window, the command line and agents |
| `hp-app` | The program itself: the window (GPUI), the tray, `hiddenpool cli` and `hiddenpool mcp` |
| `hp-ui` | Colours, type and components of the window |
| `hp-net` | The process that is the network of one profile |
| `hp-engines` | Downloads of the browsers and how they are started |
| `hp-fingerprint` | Fingerprints: made, changed and checked |
| `hp-automation` | Pages of open browsers: CDP and Juggler |
| `hp-mcp` | The door for agents |
| `hp-extensions` | Packages of extensions |
| `hp-store` | The database |
| `hp-crypto` | Encryption of secrets, profiles and files |
| `hp-ipc` | The channel between the program and its helpers |
| `hp-platform` | What Windows and macOS do each in its own way; the only crate with `unsafe` |

A command is a struct in `hp-domain::command`. The window, the command line and agents call the same
one, and the comments on its fields are what agents read.

## A change

```powershell
cargo fmt --all
cargo clippy --workspace --all-features --all-targets -- -D warnings
cargo nextest run --workspace --all-features
cargo deny --all-features check
```

- Tests never go to the internet. Those that open a real browser are marked `ignored` and tell how to
  run them.
- Every text of the window is in both files of `crates/hp-app/locales`. A test compares them.
- `cargo run -p hp-app --example shots --all-features -- <folder> 1000 800` draws every page into
  pictures without opening a window. Look at both themes after a change of the window.
- An error of a person is told in plain words and says what to do next.
- Do not look into the code of Donut Browser or of other programs under the AGPL while you work on
  this one: ideas are free, code is not.

By sending a change you offer it under the same two licenses as the project.
