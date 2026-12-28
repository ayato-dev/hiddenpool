<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/pool-dark.svg">
  <img alt="HiddenPool" src="docs/media/pool-light.svg" width="880">
</picture>

<h3>Browser profile manager for Windows and macOS</h3>

Every profile has its own fingerprint, proxy and cookies.<br>
You don't need an account, your data stays on your disk, and there is no profile limit.

<a href="https://github.com/ayato-dev/hiddenpool/releases/latest"><img alt="Version" src="docs/media/badge-version.svg" height="28"></a>
<a href="#windows"><img alt="Windows 10, 11" src="docs/media/badge-windows.svg" height="28"></a>
<a href="#macos"><img alt="macOS 13+" src="docs/media/badge-macos.svg" height="28"></a>
<a href="#building-from-source"><img alt="Rust, GPUI" src="docs/media/badge-rust.svg" height="28"></a>
<a href="#agents"><img alt="MCP: Claude, Cursor, Codex" src="docs/media/badge-mcp.svg" height="28"></a>
<a href="#license"><img alt="License: MIT, Apache 2.0" src="docs/media/badge-license.svg" height="28"></a>

<a href="https://github.com/ayato-dev/hiddenpool/releases/download/v0.3.0/HiddenPool-0.3.0-windows-x64-setup.exe"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/media/windows-en-dark.svg"><img alt="Download for Windows" src="docs/media/windows-en-light.svg" height="64"></picture></a>
&nbsp;
<a href="https://github.com/ayato-dev/hiddenpool/releases/download/v0.3.0/HiddenPool-0.3.0-macos-arm64.dmg"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/media/macos-en-dark.svg"><img alt="Download for macOS" src="docs/media/macos-en-light.svg" height="64"></picture></a>

[Portable version](https://github.com/ayato-dev/hiddenpool/releases/download/v0.3.0/HiddenPool-0.3.0-windows-x64-portable.zip) &nbsp;•&nbsp;
[All files and versions](https://github.com/ayato-dev/hiddenpool/releases) &nbsp;•&nbsp;
[Guide](docs/guide.md) &nbsp;•&nbsp;
[По-русски](README.ru.md)

</div>

<br>

<a href="docs/media/demo.mp4"><img alt="Video: creating a profile, opening it, looking at its fingerprint and proxy" src="docs/media/demo.webp" width="100%"></a>

<div align="center"><sub>Click the picture to open the full-size video.</sub></div>

## Features

<table>
<tr>
<td width="50%" valign="top">

### <img src="docs/media/tile-fingerprint.svg" width="32" align="top" alt=""> Fingerprints

Windows, Mac, Linux, Android or iPhone. Pick one of hundreds of ready-made models, build a device from its parts and save it as a preset, paste a fingerprint from another app, or get a new one on every launch.

</td>
<td width="50%" valign="top">

### <img src="docs/media/tile-proxy.svg" width="32" align="top" alt=""> Proxies and VPN

HTTP, HTTPS, SOCKS4, SOCKS5, Shadowsocks, and chains of them. WireGuard, AmneziaWG, VLESS, VMess, Trojan, Hysteria 2 and Tor. Paste a link, a `.conf` file or a subscription and the fields fill in.

</td>
</tr>
<tr>
<td valign="top">

### <img src="docs/media/tile-extensions.svg" width="32" align="top" alt=""> Extensions

uBlock Origin, Bitwarden, Dark Reader and other open-source ones in one click. The rest from the Chrome Web Store, addons.mozilla.org, a file or a folder. Assign them one by one or in sets; updates are automatic.

</td>
<td valign="top">

### <img src="docs/media/tile-password.svg" width="32" align="top" alt=""> Profile passwords

Cookies, history and settings are encrypted while the profile is closed. `Ctrl+Shift+L` locks every protected profile.

</td>
</tr>
<tr>
<td valign="top">

### <img src="docs/media/tile-agents.svg" width="32" align="top" alt=""> Agents

Claude, Cursor, Codex and other apps can drive profiles through a local MCP server. Each agent has its own permissions, and everything it does is logged.

</td>
<td valign="top">

### <img src="docs/media/tile-transfer.svg" width="32" align="top" alt=""> Moving profiles

Take profiles to another computer in one password-protected file, still signed in. Leave out the proxies, the cookies or the notes if you like. Import and export cookies as JSON or `cookies.txt`.

</td>
</tr>
</table>

## When a proxy goes down

Each proxy has its own network process, each profile has its own way into it, and the browser has no other way online. If the proxy stops responding, pages stop loading and a window on top of everything asks what to do next.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/broken-dark.webp">
  <img alt="A window asking what to do: the proxy is down and the profiles are offline" src="docs/media/broken-light.webp" width="560">
</picture>

```mermaid
flowchart LR
  A[Profile 1] --> N1[Network process 1] --> P1[Proxy, Berlin] --> S((Sites))
  B[Profile 2] --> N2[Network process 2] --> P2[WireGuard, Warsaw] --> S
  C[Profile 3] --> N3[Network process 3] -. proxy is down .-x S
```

There is one catch. When a local client such as Happ, v2ray or Clash disconnects, it may start passing traffic straight through. Starting with 0.3.0, HiddenPool always keeps one connection open through such a client: when the client is switched off, that connection breaks, and new connections of the profile wait until the address has been checked. It also compares the external IP every 5 seconds. Rules of the client itself, such as "local sites go direct", are beyond its reach: those sites see your real address. The [guide](docs/guide.md#if-a-proxy-stops-working) has the details.

## Fingerprints

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/fingerprint-dark.webp">
  <img alt="Fingerprint window: device, model, graphics card, screen, language" src="docs/media/fingerprint-light.webp" width="100%">
</picture>

HiddenPool runs two browsers: [AliasMode](https://github.com/aliasmode/aliasmode-chromium), built from Chromium, and [Camoucat](https://github.com/daijro/camoufox), built from Firefox. Both change the fingerprint inside the engine instead of injecting a script into the page. HiddenPool downloads them from their authors' GitHub and verifies the checksums.

What public checkers say about both browsers:

| Checker | AliasMode 159 | Camoucat 159 |
|---|---|---|
| CreepJS | headless 0%, stealth 0% | headless 0%, stealth 0% |
| BrowserScan | 100%, no bot detected | 100%, no bot detected |
| IPHey | Trustworthy | Trustworthy |
| Pixelscan | no masking found | no masking found |
| BrowserLeaks, WebRTC and DNS | exit address only | exit address only |

Whether a checker recognizes a proxy by its address depends on the proxy, not on the browser.

## Installation

### Windows

Windows 10 22H2 or newer, 64-bit. No administrator rights needed.

1. Download the [installer](https://github.com/ayato-dev/hiddenpool/releases/download/v0.3.0/HiddenPool-0.3.0-windows-x64-setup.exe) or the [portable archive](https://github.com/ayato-dev/hiddenpool/releases/download/v0.3.0/HiddenPool-0.3.0-windows-x64-portable.zip).
2. HiddenPool has no code-signing certificate yet, so SmartScreen shows a warning. Click **More info**, then **Run anyway**.

If Smart App Control is on, Windows will block HiddenPool, and there is no way to add an exception.

### If the antivirus calls it a trojan

If you got the file from our [releases page](https://github.com/ayato-dev/hiddenpool/releases), this is a false alarm. HiddenPool has no code-signing certificate, few people have downloaded it so far, and it starts browsers and proxies. Antivirus programs distrust that combination without having found anything harmful.

Starting with 0.2.2, a release goes out only after Microsoft Defender, with that day's signatures, has found nothing in the files for Windows.

You don't have to take our word for it. Check where the file comes from before you allow it:

- Everything HiddenPool does is in this repository, and GitHub builds the releases from it. Browsers, Xray and Tor come from their authors, and their hashes are checked. Starting with 0.2.2, GitHub confirms that a file was built here ([gh](https://cli.github.com) is needed):

  ```powershell
  gh attestation verify .\HiddenPool-0.3.0-windows-x64-setup.exe --repo ayato-dev/hiddenpool
  ```

- Compare the hash as described in [Verifying the download](#macos).
- Or [build it yourself](#building-from-source).

If the file is genuine, bring it back: **Windows Security** → **Virus & threat protection** → **Protection history** → **Actions** → **Restore**. Please also [tell us](https://github.com/ayato-dev/hiddenpool/issues) the name of the threat and the file from that page, so that we can report it to the maker of the antivirus.

The word "Trojan" in the list of connections is the name of a VPN protocol, not of malware.

### macOS

A Mac with Apple silicon (M1 or newer) and macOS 13 or newer.

1. Download the [`.dmg`](https://github.com/ayato-dev/hiddenpool/releases/download/v0.3.0/HiddenPool-0.3.0-macos-arm64.dmg), open it and drag HiddenPool to Applications.
2. The app is not notarized by Apple, so macOS blocks the first launch. Click **Done**, open **System Settings** → **Privacy & Security**, scroll down and click **Open Anyway**. You only need to do this once.

<details>
<summary><b>Verifying the download</b></summary>

<br>

Compare the hash of the file with its line in [`SHA256SUMS.txt`](https://github.com/ayato-dev/hiddenpool/releases/download/v0.3.0/SHA256SUMS.txt):

```powershell
Get-FileHash .\HiddenPool-0.3.0-windows-x64-setup.exe
```

```sh
shasum -a 256 ~/Downloads/HiddenPool-0.3.0-macos-arm64.dmg
```

`SHA256SUMS.txt` itself is signed with [minisign](https://jedisct1.github.io/minisign/). Put [`SHA256SUMS.txt.minisig`](https://github.com/ayato-dev/hiddenpool/releases/download/v0.3.0/SHA256SUMS.txt.minisig) next to it and run:

```sh
minisign -V -P RWQuJ9w7oPwNTZjlAvXqL5IXtH37Ik7WTrMoaRUd3HVdGl86CkAm1n92 -m SHA256SUMS.txt
```

HiddenPool checks its own updates with the same key and won't install one without a valid signature.

</details>

## Your first profile

1. **Proxies.** Click **Add proxy** and paste the whole line, for example `socks5://login:password@198.51.100.5:1080`. The fields fill in from it.
2. **Profiles.** Click **New profile** and choose a browser, a device and a proxy. Language and time zone follow the proxy's country.
3. If the browser isn't there yet, HiddenPool offers to download it: about 200 MB for Chrome, 1.3 GB for Firefox.
4. Click **Open** next to the profile.

The [guide](docs/guide.md) covers fingerprints, passwords, moving profiles, cookies and uninstalling.

## Agents

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/agent-dark.webp">
  <img alt="Claude Code asking for permission to run a script on a page" src="docs/media/agent-light.webp" width="100%">
</picture>

HiddenPool adds itself to the settings of Claude Code, Claude Desktop, Cursor, ChatGPT Codex, Antigravity, OpenCode, Hermes and OpenClaw. For any other MCP client it shows the address and the key to paste.

After that you can write to the agent in plain language:

> Open the "Berlin store" profile, look at the new orders and put them in a table.

By default an agent opens profiles and works on pages by itself, but asks you before it deletes anything, runs a script, exports cookies or changes a proxy. You can change these rules for each agent. No setting lets an agent see profile or proxy passwords.

## Command line

```powershell
hiddenpool-console cli --list
hiddenpool-console cli profile_list
hiddenpool-console cli profile_launch --json '{"profile_ids":["…"]}'
```

On a Mac the app itself takes the same commands: `/Applications/HiddenPool.app/Contents/MacOS/hiddenpool cli profile_list`.

## Privacy

HiddenPool has no telemetry and no accounts. By itself it goes online only to:

- GitHub for its updates, the browsers, Xray, ready-made extensions and, on Windows, WinFsp, and the Tor Project for Tor;
- DB-IP for the list of countries and cities;
- Chrome Web Store and Firefox Add-ons for the extensions you add, and twice a day for their new versions;
- the servers of the subscriptions you add;
- public services that tell an IP address, and the STUN servers of Google, Cloudflare, Twilio and Nextcloud: when it checks a proxy, and while a profile is in use, to notice at once that the address has changed. Those that see your real address are never asked about a proxy;
- the name servers of Cloudflare, Google or Quad9, when your network has none of its own, and Cloudflare when a VPN server from an imported file needs an ECH key that the file does not have. For a profile behind a proxy on this computer or in your home network they are asked about every site it opens, through that proxy.

You can turn off the check for new versions of HiddenPool in the settings.

## Limitations

- There are no builds for Linux or Intel Macs.
- iPhone is Chrome presenting itself as Safari. A strict check will tell them apart, so pick another device for accounts that matter.
- Your own system renders the fonts, so a strict check may notice a profile that claims a different OS. A profile with the same OS as yours stands out least.
- There is no cloud sync and no team access. Profiles move as files.
- A forgotten profile password can't be recovered.

## Building from source

`rustup` picks the right Rust version from `rust-toolchain.toml`. On Windows you also need the Visual Studio C++ Build Tools and a Windows SDK; on a Mac, `xcode-select --install`.

```sh
git clone https://github.com/ayato-dev/hiddenpool
cd hiddenpool
cargo run -p hp-app
```

The interface is built with [GPUI](https://www.gpui.rs) and has no Electron or web view inside. [CONTRIBUTING.md](CONTRIBUTING.md) explains the code layout and how to send a change. The [design spec](docs/specs/2026-12-13-hiddenpool-design.md) is in Russian.

Please report vulnerabilities privately, as described in [SECURITY.md](SECURITY.md).

## License

[MIT](LICENSE-MIT) or [Apache 2.0](LICENSE-APACHE), at your choice. The browsers come under their own licenses: AliasMode under GPL-3.0, Camoucat under MPL-2.0. The other components are listed in [NOTICE](NOTICE).

On Windows, [disposable profiles](docs/guide.md#disposable-profiles) are kept in memory by an optional driver: WinFsp - Windows File System Proxy, Copyright (C) Bill Zissimopoulos, https://github.com/winfsp/winfsp. Its license lets free software use it; a closed-source program made from HiddenPool needs a license of its own.

You are responsible for following the rules of the sites you use and the laws of your country.
