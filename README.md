<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/dark.png">
  <img alt="The window of HiddenPool with a list of profiles" src="docs/images/light.png">
</picture>

# HiddenPool

[По-русски](README.ru.md)

HiddenPool opens many browsers on one computer, and to sites each of them looks like a computer of
its own: another fingerprint, another address, other cookies. It is one native program for Windows
and macOS, written in Rust. There is no account, no cloud and no limit on profiles. Everything stays
on your disk.

## What it does

- **Two browsers: Chrome and Firefox.** To be exact, AliasMode and Camoucat, which are made from
  them. HiddenPool downloads them from their authors and checks the files.
- **A fingerprint for every profile**: your computer, another one with Windows, a Mac, Linux or a
  phone with Android. When the program itself runs on a Mac, there are fewer for now: this Mac or
  another one. Change any value, paste a fingerprint you have, check the result in a real browser.
  If you like, every start shows another device.
- **A way online for every profile.** HTTP, HTTPS, SOCKS4, SOCKS5 and Shadowsocks proxies, chains
  of them, WireGuard, AmneziaWG, VLESS, VMess, Trojan, Hysteria 2 and Tor. Links, files and
  subscriptions are read as they are. When the way breaks, the browser is offline: it never goes
  around.
- **Extensions** from the Chrome Web Store, addons.mozilla.org, a file or a folder, given to
  profiles one by one or in sets.
- **Passwords for profiles.** The data of the browser are encrypted while the profile is closed.
- **One file to move.** Profiles go to another computer with their sign-ins, under a password.
  Cookies go in and out as JSON or `cookies.txt`.
- **Agents.** Claude Code, Cursor, Codex and others work with the profiles over a local MCP server.
  They ask you before anything dangerous, and everything they do is in a journal.

## Install

### Windows

Windows 10 22H2 or newer, 64-bit. Take the installer or the portable folder from
[Releases](../../releases). The installer asks for no administrator rights.

The program is not signed with a certificate for Windows yet, so SmartScreen warns about an unknown
publisher, and Smart App Control does not let it start at all. To be sure that the file is ours,
compare it with `SHA256SUMS.txt` of the release:

```powershell
Get-FileHash .\HiddenPool-0.1.0-windows-x64-setup.exe
```

### macOS

A Mac with an Apple processor (M1 or newer) and macOS 13 or newer. Take the `.dmg` file from
[Releases](../../releases), open it and drag HiddenPool to Applications.

Apple has not checked the program, so macOS does not let it in the first time. Press **Done**, open
**System Settings**, **Privacy & Security**, and press **Open Anyway** at the bottom of the page.
Once is enough. To compare the file with `SHA256SUMS.txt`:

```sh
shasum -a 256 ~/Downloads/HiddenPool-0.1.0-macos-arm64.dmg
```

The [guide](docs/guide.md) tells the rest: the first profile, proxies, passwords, agents, the
command line, and how to remove everything again.

## Build

Rust comes by itself through `rust-toolchain.toml`. Windows also needs the C++ build tools of Visual
Studio and a Windows SDK; for a Mac `xcode-select --install` is enough.

```sh
cargo run -p hp-app
cargo nextest run --workspace --all-features
```

How the code is laid out and what a change needs is in [CONTRIBUTING.md](CONTRIBUTING.md). The
design is in [docs/specs](docs/specs/2026-12-13-hiddenpool-design.md), in
Russian.

## For what

HiddenPool is for people who keep several accounts, test sites from different countries or do not
want to be followed from site to site. Rules of sites and laws of your country are yours to keep.

## License

[MIT](LICENSE-MIT) or [Apache 2.0](LICENSE-APACHE), as you like. The browsers have licenses of
their own: AliasMode is GPL-3.0, Camoucat is MPL-2.0. The rest is in [NOTICE](NOTICE).
