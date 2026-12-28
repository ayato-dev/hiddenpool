# Guide

[По-русски](guide.ru.md)

HiddenPool works the same way on Windows and macOS; differences are noted where they matter. On a Mac, use `Cmd` instead of `Ctrl`.

- [Your first profile](#your-first-profile)
- [If a proxy stops working](#if-a-proxy-stops-working)
- [Going without a proxy, or through a VPN](#going-without-a-proxy-or-through-a-vpn)
- [Fingerprints](#fingerprints)
- [Disposable profiles](#disposable-profiles)
- [Profile passwords](#profile-passwords)
- [Moving to another computer](#moving-to-another-computer)
- [Extensions](#extensions)
- [Cookies](#cookies)
- [Agents](#agents)
- [Command line](#command-line)
- [Where your data is stored](#where-your-data-is-stored)
- [Updating and uninstalling](#updating-and-uninstalling)
- [Troubleshooting](#troubleshooting)

## Your first profile

1. On the **Proxies** page, click **Add proxy** and enter the address, port, login and password. You can also paste a whole line, a link or a VPN file, and the fields fill in. VPNs and Tor are added in the same window; subscriptions and long lists go under **List**.
2. On the **Profiles** page, click **New profile**, choose a browser, a device and a proxy, then click **Create**.
3. If the browser isn't on your computer yet, HiddenPool offers to download it. Chrome is about 200 MB and works for most people; Firefox is 1.3 GB.
4. Click **Open** next to the profile. If the browser is still downloading, the profile opens by itself when the download is done.

Under the names Chrome and Firefox, HiddenPool runs AliasMode and Camoucat, builds of Chromium and Firefox that can change their fingerprint. You manage them on the **Browsers** page.

The row of a profile shows its proxy with a country flag. Click it to pick another one. If the profile is open, HiddenPool offers to apply the change right away: the browser restarts and keeps its tabs.

Every profile has a picture that makes it easier to spot in the list. To change the drawing or the color, open the profile and click the picture.

An open profile has the same picture in the Windows taskbar and in the Dock, with the logo of its browser in the corner. If the name ends with a number of one or two digits, as in "Amazon 12", the number is there too; the Dock has room for three. On a Mac, a new picture or name shows the next time the profile opens, and some profiles keep the browser's icon: those with a password and disposable ones, because macOS stores the icon and the name of every program it has shown, and all profiles on macOS 13 and 14.

## If a proxy stops working

HiddenPool immediately stops the traffic of every open profile that uses the proxy and goes on trying to reach it. A window on top of everything else says why and asks what to do:

- **Wait for the connection.** The profile stays offline until the proxy is back, then pages continue loading by themselves. With **Don't remind me while the profile is open** checked, the window doesn't come back for this profile; its traffic is still stopped every time the proxy breaks off.
- **Change proxy.** The browser restarts with the same tabs. Language and time zone are adjusted to the new country.
- **Close profile.**
- **Continue without a proxy.** Sites will see the real IP address of your computer. This lasts until the browser is closed and does not change the profile's settings.

While a profile waits, its row says **Traffic is stopped** and shows a **Fix** button, which brings the window back.

### When a proxy changes its address

Many residential proxies change their IP address every few minutes. As long as the new one is in the same country, the profile goes on and HiddenPool tells you about it. If the browser still tells sites the old time zone, the window offers **Restart**: the tabs are kept, and the settings are those of the new place.

If you don't want to hear of it, tick **Ignore IP changes within the country** and choose for what: this session, this profile or this proxy. To take the last two back, open the settings of the profile or the proxy and find **IP changes**.

If the proxy comes out in another country, HiddenPool stops the traffic. **Continue with the new IP address** restarts the browser with the same tabs and the settings of the new place. The real IP address stays hidden all the time, unless the proxy is a local client that may be switched off: the window warns you of that.

In a call (WebRTC), a page sees the address the proxy has now. If the proxy carries no UDP, a page in Firefox sees none, as in any network that blocks UDP. A page in Chrome sees the address the proxy had when the profile opened. If the proxy is known to change its address, a page in Chrome sees none either. The address of your computer is never shown, not even to a page that may use the microphone.

### When a proxy passes traffic straight through

This happens when a local client (Happ, v2ray, Clash) loses its server but keeps accepting connections. The same can happen with a VPN of the whole computer.

Starting with 0.3.0, HiddenPool keeps one connection open through such a program. When the program is switched off or over, that connection breaks. New connections of the profile wait at that moment: if the address is the same, pages go on loading within a fraction of a second; if it isn't, the profile goes offline and HiddenPool asks what to do. It also compares the external IP address while you are using sites: every 5 seconds for local proxies and a VPN of the computer, once a minute for other proxies. For local proxies it compares the address of datagrams (UDP) as well. If they come out elsewhere, because the next server of the client doesn't carry them, no more are sent: pages go on, and calls work again when the profile is opened anew.

A profile doesn't open through such a program unasked while it lets everything through: HiddenPool compares the addresses it comes out at, IPv4 and IPv6, with those of your computer. Sometimes that address can't be found out, for example when the client has also made itself the proxy of the whole system. Then HiddenPool asks if the program comes out in the country of your computer, and remembers your answer for this proxy until it comes out at another provider. If you have blocked going online without a proxy in the settings, such a profile doesn't open at all.

There are three cases HiddenPool can't close:

- **Bypass rules in the client itself.** Happ and similar programs often come with a rule such as "Russian sites go direct". Those sites see your real address although all the others see the VPN. Turn the rule off.
- **The client starts passing traffic straight through without breaking a single connection.** A site may then see your real address until the next comparison, up to 5 seconds.
- **The client begins to pass only IPv6 straight through while the profile is open.** HiddenPool compares IPv6 when the profile opens, not every 5 seconds.

Through a local proxy, the names of the sites a profile opens are also asked of Cloudflare, Google or Quad9: a name that leads to your computer or your router is not opened. They are asked through the same proxy, so they see its address and not yours.

It is safer not to depend on another program: add your subscription link or your VLESS, Trojan, Shadowsocks or WireGuard server to HiddenPool itself. Then the profile has no other way out at all.

## Going without a proxy, or through a VPN

You can open a profile without a proxy. Sites will see the IP address of your computer, so HiddenPool asks for confirmation first. In the settings, under **Network**, you can turn this question off or block such profiles from opening.

If your computer is connected to a VPN, profiles without a proxy go through it. So do their DNS queries: they go to the VPN's own DNS server or, if it has none, to Cloudflare, Google or Quad9 through the VPN. Your provider doesn't see them.

## Fingerprints

A fingerprint is created together with the profile, and its language and time zone follow the country of the proxy. When you create a profile, choose a device:

| Device | What sites see | Keep in mind |
|---|---|---|
| Real | Your computer: its graphics card, processor, memory, screen and version of the system. Fonts, cameras and microphones are the usual ones, not yours | Raises the fewest questions, but such profiles look alike. To tell them apart, set **Canvas and audio** to **Noise, unique to each profile** |
| Windows | Another computer, different for every profile | |
| Mac | Another Mac: an Intel one if your computer has an Intel or AMD processor, an Apple silicon one on a Mac with Apple silicon | Sites can recognize a processor by how it computes, so you can't choose the other kind |
| Linux | Another computer running Linux | Few visitors use it |
| Android | A phone with a narrow screen; the mouse acts as touch | Chrome only |
| iPhone | Safari on an iPhone: its User-Agent, screen and graphics card | Chrome only. The engine is still Chromium, and strict checks will detect that. Avoid it for important accounts |

Fonts are rendered by your own operating system. If a profile claims to run a different one, a strict check may notice. Ordinary sites don't look that closely, but a profile with the same system as yours stands out least.

On a Mac, Firefox is the better choice for Windows and Linux profiles because it ships with the fonts of those systems; Chrome on a Mac doesn't have them. A strict check can recognize an Apple processor in both browsers.

### Changing a fingerprint

Open the profile and click the **Fingerprint** row. There you can:

- pick a ready-made model (a laptop, a desktop, a MacBook or a phone) or a preset of your own;
- change any value: User-Agent, graphics card, processor, memory, resolution, battery, language, time zone, coordinates;
- paste a fingerprint from another program, or just a User-Agent;
- turn on **New fingerprint on every launch**: sites see a different device each time, and cookies are kept;
- restore one of the last five fingerprints.

**Check fingerprint** runs the browser in the background and compares the settings with what sites really see.

Don't change the fingerprint of a profile that is already signed in somewhere. To the site it looks like a new device.

New Windows, Mac and Linux profiles get the resolution and the scale of your monitor if such a device can have them. If the resolution of a profile is smaller than your monitor, or the profile is a Mac on a Windows computer, don't maximize its window: sites would see that it doesn't fit the screen.

### Custom configurations and presets

If no model fits, build the device yourself. In the new profile window, choose the system, open the **Model** list and click **Custom configuration**. Choose the processor, graphics card, memory, resolution and scale, then click **Apply**. HiddenPool offers only parts that are sold together and that your computer can handle: change the graphics card, and the processor and memory adjust to it.

To use the device again, click **Save as preset** in the configuration or in the **⋯** menu on the fingerprint page. A preset stores the device only; every profile keeps its own language, time zone and proxy.

- For a new profile, choose the preset in the **Model** field. Your presets are at the top of the list.
- For existing profiles, open the menu of one or several and choose **More** → **Apply a preset**.
- To rename or delete a preset, click **Edit presets** in the same list of models. Profiles with that device stay as they are.

A preset works only in the browser it was made for: Chrome and Firefox name the same graphics card differently.

## Disposable profiles

A disposable profile starts from scratch on every launch: a new fingerprint and no cookies. When you close it, its cookies, history and downloaded files are gone. To create one, open **Additional settings** in the new profile window and set **Profile type** to **Disposable**.

Where its data is kept while it is open:

- **macOS**: in memory. HiddenPool does not write it to the disk.
- **Windows with WinFsp**: the same.
- **Windows without WinFsp**: on the disk, and deleted when the profile closes. A recovery program might still find some of it.

WinFsp is a free driver. HiddenPool offers to install it the first time you open a disposable profile; Windows asks for administrator rights. If you chose **Not now**, choose **Disposable** in the new profile window and click **Data**. If another program has brought an older WinFsp, HiddenPool offers to update it: disconnect the disks of that program first. When you uninstall HiddenPool, WinFsp stays; remove it in Windows Settings if nothing else uses it.

Good to know:

- A profile gets up to a quarter of the computer's memory on Windows, and up to an eighth, but no more than 4 GB, on a Mac. When that is full, the browser says that the disk is full. On Windows it says so earlier if less than a sixteenth of the computer's memory is free, but the first 128 MB are always there for a profile. Don't use a disposable profile for large downloads.
- Move a downloaded file out of the profile's folder before you close the profile if you want to keep it.
- On Windows, SmartScreen doesn't check programs downloaded in such a profile: the mark "from the internet" is lost in memory. Run only files you trust.
- Other programs keep their own traces: a downloaded file you open in one of them may stay in its list of recent files or among the temporary files.
- If HiddenPool crashes, the browser and its data stay until you close the browser.
- **Hibernation** writes the whole memory to the disk, open profiles included. Windows can also move parts of the browser's own memory and the names of open files to its page file; in Firefox, some of those names contain the addresses of sites. HiddenPool can't prevent either. So a trace of a site may stay on the disk after the profile is closed. Turn on BitLocker or device encryption, or turn hibernation off with `powercfg /hibernate off`. A Mac encrypts what it writes there.

WinFsp - Windows File System Proxy, Copyright (C) Bill Zissimopoulos: https://github.com/winfsp/winfsp

## Profile passwords

**Protect with password** in the profile menu encrypts its cookies, history and settings. Without the password only the name and the group are visible. A forgotten password can't be recovered.

`Ctrl+Shift+L` (`Cmd+Shift+L` on a Mac) locks every profile that has a password.

## Moving to another computer

1. Close the profiles. Browser data can't be read while a profile is open, so it would be saved without its sign-ins.
2. In the profile menu choose **Export to file** and turn off whatever should stay out of the file:

   | What | If you turn it off |
   | --- | --- |
   | Cookies, history and sign-ins | You have to sign in to the accounts again on the other computer |
   | Downloaded files | They stay on this computer |
   | Proxies | The profile arrives without a proxy, and the file has neither its address nor its password |
   | Extensions | The profile arrives without extensions and without what they have saved, such as the vault of a wallet |
   | Notes, tags, groups and stages | Whoever gets the file doesn't see them |

3. Choose a password. With cookies it is required. Without them you can leave it out, but then anybody can read the file, so proxy passwords are not saved in it.
4. On the other computer, press `Ctrl+O` or drop the file onto the HiddenPool window. There you choose which profiles to take, which group to put them into and what to leave in the file.

When importing, you can take the proxies from the file, take none or choose your own. If you paste several, the profiles get them in turn.

Cookies, sign-ins, saved passwords, history, bookmarks and site data come along. Browser settings, site permissions and open tabs don't: in a file from a stranger they could make the browser start programs or go around the proxy. Extensions you added inside Chrome itself, not through HiddenPool, have to be installed again: HiddenPool names them after the export.

A profile with its own password moves encrypted. Its proxy can stay behind, but notes, tags, downloaded files and the data of extensions remain inside, under the profile password. You give such a profile a proxy of your own after unlocking it.

A profile that already exists there is not added again: sites could link two profiles with the same fingerprint.

Profiles move between Windows and macOS too, and stay signed in. Only a site that tied a sign-in to the old computer, as Google could in Chrome profiles up to version 0.2.2, asks for the password again.

Windows, Mac, Linux, Android and iPhone profiles remain the same device to sites. A profile with the **Real** device shows the graphics card and screen of the new computer. HiddenPool asks about that only when the new computer has less than the old one or runs another system.

## Extensions

Extensions are kept in one library on the **Extensions** page and installed in the profiles you choose. There are three ways to add one:

- **Ready-made.** Open-source extensions such as uBlock Origin, Bitwarden, Dark Reader and Cookie-Editor, for Chrome and Firefox at once. HiddenPool downloads each from its author's page on GitHub and checks that the file is exactly the one it knows; ClearURLs for Firefox and Decentraleyes come from the stores. Click an extension to see its version, license and what sites can notice about it.
- **Add extension.** Paste a link from the Chrome Web Store or Firefox Add-ons.
- **A file or a folder.** Choose it in the same window, or drop it onto the page: `.crx`, `.xpi`, `.zip` or an unpacked extension.

**Install** next to an extension gives it to one profile, a group or all profiles. In a profile, the **Extensions** field shows what it has. An open profile gets the change the next time it opens.

**Sets** go to profiles as a whole. An extension added to a set later appears in every profile that has the set.

Deleting an extension removes it from all profiles the next time they open, together with what it has saved. Only what it kept in the storage it shares with sites stays in Chrome profiles, and in a file exported without extensions too.

Extensions update by themselves. A version that asks for new permissions waits until you allow it. Extensions from files are not updated, and new versions of ready-made ones come with new versions of HiddenPool.

Chrome profiles run older extensions too, those made for Manifest V2: the full uBlock Origin works, not only the Lite version. Extensions that can change the proxy are not added, because they could reveal your real IP address.

## Cookies

**Import cookies** and **Export cookies** are in the profile menu. HiddenPool reads `cookies.txt` and the JSON that extensions and other antidetect browsers produce. The profile has to be closed: its browser is started in the background for a moment.

A cookie file gives access to accounts without a password. Don't share it with anyone you don't trust.

## Agents

On the **Agents** page, click **Add agent**. HiddenPool can set up Claude Code, Claude Desktop, Cursor, ChatGPT Codex, Antigravity, OpenCode, Hermes and OpenClaw for you.

- **Connect.** HiddenPool adds itself to the program's settings and leaves the rest untouched. Restart the program afterwards.
- **Copy settings.** HiddenPool shows the text and where to paste it. Any other program with MCP support is connected this way. The key is shown only once.

### Permissions

Click an agent to choose its mode:

| Mode | What the agent does |
|---|---|
| Full access | Does everything without asking, including permanent deletion and cookie export |
| Always ask | Asks before every action. Answering **Always** stops the question for that action |
| No access | Is connected, but every request to HiddenPool is refused |
| Custom | Works on its own and asks before anything dangerous. Every new agent starts in this mode |

In **Custom** mode, dangerous actions are deleting, scripts, cookies, installing extensions, changing proxies and going online without a proxy. You can set a rule for each of the eleven kinds of action: **Allowed**, **Ask** or **Blocked**.

These permissions cover what an agent asks HiddenPool to do. An agent that can run commands on your computer, as coding agents do, can also use the [command line](#command-line) and read your files, whatever mode you choose: HiddenPool doesn't ask you about that and doesn't write it to the activity log. Limit the commands of such an agent in its own settings.

Through HiddenPool an agent can't see profile or proxy passwords in any mode. **Take control** in the profile window pauses agents in that profile; **Turn off agent access** stops all of them. **Disconnect** in the agent's window deletes its key and removes HiddenPool from the settings of its program.

## Command line

On Windows, `hiddenpool-console.exe` sits next to the program and sends commands to the running HiddenPool.

```powershell
hiddenpool-console cli --list
hiddenpool-console cli profile_list
hiddenpool-console cli profile_launch --json '{"profile_ids":["…"]}'
hiddenpool-console cli profile_update_browser --yes
```

Any program that runs under your account can use the command line, including agents with a terminal. Their [permissions](#permissions) don't apply here, and HiddenPool shows no questions.

Dangerous commands need the `--yes` flag. With `--wait`, `engine_install` answers when the browser is installed. In PowerShell 5, escape quotes inside JSON as `\"`.

On a Mac, the program itself takes the commands:

```sh
/Applications/HiddenPool.app/Contents/MacOS/hiddenpool cli profile_list
```

## Where your data is stored

| Installation | Folder |
|---|---|
| Windows | `%LOCALAPPDATA%\HiddenPool` |
| Portable version | `data` next to the program |
| macOS | `~/Library/Application Support/HiddenPool` |

You can open the folder from the settings, under **Storage**. To use a different one, name it at launch: `hiddenpool --data-dir D:\HiddenPool`. If the folder has other things in it, HiddenPool leaves them alone.

HiddenPool closes the folder to the other accounts on the computer. If the folder has other things in it, only the folders HiddenPool makes there are closed, and the database with your proxies and settings stays open. Everything stays open on a drive formatted as exFAT or FAT32 and on a USB drive: on the next computer you have another account and would be locked out yourself. The **Storage** page tells you when other accounts can open the folder. Give the data a folder of its own, and if you carry the drive around, protect the profiles with a password. Extract the portable version to a folder of your own, such as Documents: in the root of a disk, other accounts can replace the program.

If the disk with a closed folder ends up in another computer, or you reinstall Windows, open the folder once in Explorer and click **Continue**. This requires an administrator.

Once a day HiddenPool backs up its database: profiles, proxies and settings, but not browser data such as cookies and history. Restore a backup from the same **Storage** page. If the database is damaged, HiddenPool offers the latest backup at startup.

Proxy passwords are encrypted with a key kept by Windows or by the macOS keychain. If you simply copy the folder to another computer, they will not open there, and neither will the cookies of Chrome profiles from Windows. [Export the profiles](#moving-to-another-computer) instead.

Whoever gets the folder can open the rest: the cookies of Chrome profiles on a Mac and of Firefox profiles on both systems. Protect a profile with a password if that matters.

## Updating and uninstalling

When a new version is out, a bar with an **Update** button appears at the top of the window. HiddenPool downloads the update, verifies its signature and installs it once all browsers are closed and agents have finished their work. If you quit first, the update is installed then.

A new version may bring newer browsers. Your profiles stay on the one they have until you update them: on the **Browsers** page, click **Update to Chrome 160** next to the older version, or choose **More** in the menu of the selected profiles. Open profiles are updated after they close. A profile can't go back to an older browser. Once nobody needs the older version, you can delete it.

**Uninstalling on Windows.** Remove HiddenPool in Windows Settings. Your profiles and settings stay on the disk unless you choose to delete them. For the portable version, run `hiddenpool uninstall-cleanup --remove-data` in its folder and then delete the folder. If you only delete the folder, the key of the proxy passwords stays in Credential Manager.

**Uninstalling on macOS.** Open the settings, go to **About** and click **Remove**. The program moves to the Trash; your data stays unless you choose to delete it. If you just drag the program to the Trash, the data and the password key stay on the Mac.

## Troubleshooting

| Problem | Solution |
|---|---|
| SmartScreen blocks the program | Click **More info**, then **Run anyway**. HiddenPool has no code-signing certificate yet |
| The antivirus calls the program a trojan or deletes its files | Check where the file comes from and restore it: [how](../README.md#if-the-antivirus-calls-it-a-trojan) |
| Smart App Control blocks the program | There is no way to add an exception. HiddenPool runs only with Smart App Control turned off |
| macOS won't open the program | Click **Done**, then go to **System Settings** → **Privacy & Security** and click **Open Anyway** at the bottom |
| HiddenPool asks to be moved to Applications | It was opened from inside the `.dmg` file. Drag it to Applications and open it there |
| A profile won't open | The reason is shown in its row. If it is the proxy, HiddenPool offers to try again or to choose another one |
| WinFsp does not start | Restart the computer. If that doesn't help, remove WinFsp in Windows Settings and open a disposable profile again |
| A proxy doesn't respond | Click **Check** on the **Proxies** page to see which step failed |
| Support asks for details | Settings, **Diagnostics**, **Support information**. It contains no passwords or profile names |
