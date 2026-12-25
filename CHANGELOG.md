# Changelog

This file follows [Keep a Changelog](https://keepachangelog.com), and versions follow
[Semantic Versioning](https://semver.org).

## Unreleased

### Added

- HiddenPool offers to download a missing browser after a profile is created and when one is opened.
  Profiles that wait for the download open by themselves.
- An animated installer for Windows that shows real progress.
- About 400 device models instead of 73, grouped by maker and searchable. The list shows those your
  computer can handle.
- Custom configurations: a device is built from its system, processor, graphics card, memory and screen.
- Presets: a device is saved under a name and given to new or existing profiles.

### Changed

- Texts of the program and of the installer are rewritten.
- Windows, Mac, Linux, Android and iPhone have pictures in one style.
- The profile list uses the full width, and the proxy of a profile looks like the button it is.
- Dialogs, forms and lists are aligned to the same edges.

### Fixed

- The list no longer offers to download a browser that is already installed.
- Lists with a search no longer jump while they are scrolled, and on a Mac they stop at their ends.

## 0.1.0 - 2026-12-25

First release, for Windows and for Macs with Apple silicon.

### Profiles

- Two browsers: AliasMode (Chromium) and Camoucat (Firefox).
- Profiles can present themselves as this computer, another Windows PC, a Mac, a Linux machine, an Android
  phone or an iPhone. The iPhone option is Chrome reporting itself as Safari.
- Ready-made device models. Any value can be edited, pasted from another app, or regenerated on every
  launch.
- Pictures, groups, stages, tags, notes, search and a trash bin.
- Password protection: data of a protected profile is encrypted while the profile is closed.
- Export and import of profiles as a single file, and of cookies as JSON or `cookies.txt`.

### Network

- HTTP, HTTPS, SOCKS4, SOCKS5 and Shadowsocks proxies, alone or in a chain.
- WireGuard, AmneziaWG, VLESS, VMess, Trojan and Hysteria 2, added by hand or from links, files and
  subscriptions. Tor.
- A separate network process for every open profile, with no fallback to a direct connection. If a proxy
  goes down or starts passing traffic straight through, its profiles are taken offline within seconds and
  HiddenPool asks what to do.

### Extensions

- Installation from the Chrome Web Store, addons.mozilla.org, files and folders, with automatic updates.

### Agents

- A local MCP server with one-click setup for Claude, Cursor, ChatGPT Codex, Antigravity, OpenCode, Hermes
  and OpenClaw.
- Separate permissions for every agent: allow, ask or deny.

### Data

- A daily backup of the database.
