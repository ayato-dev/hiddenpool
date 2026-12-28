# Changelog

This file follows [Keep a Changelog](https://keepachangelog.com), and versions follow
[Semantic Versioning](https://semver.org).

## Unreleased

### Added

- On Windows, cookies, history and downloads of a disposable profile are kept in memory, and HiddenPool does not write them to the disk. This needs WinFsp, a free driver: HiddenPool offers to install it when you create or open such a profile. Without it, they are on the disk until the profile closes, and the new profile window says so. Windows itself can still write parts of the browser's memory and the names of open files to its page file or hibernation file; the [guide](docs/guide.md#disposable-profiles) tells how to live with that.

### Fixed

- On Windows, a browser that crashed could leave a report with a part of its memory on the disk.
- On Windows, Firefox put the names of downloaded files into the list of recent files, and notifications of sites went into the database of Windows. Both browsers show them themselves now.
- A profile whose proxy does not work did not open and only its row said why. A window tells the reason now: try again, or choose another proxy, and the profile opens with it.

## 0.3.0 - 2026-12-28

### Added

- When the traffic of a profile is stopped, you can wait for the connection and turn off reminders until the profile closes. HiddenPool goes on trying by itself.
- Ready-made extensions: thirteen open-source ones, among them uBlock Origin, Bitwarden, Dark Reader and Cookie-Editor, are added in one click for both browsers. They come from the releases of their authors, and only the exact files HiddenPool knows are taken; ClearURLs for Firefox and Decentraleyes come from the stores. Agents can add them too.
- Extensions of Manifest V2 work in AliasMode, the full uBlock Origin among them: they block requests, and their button, counter and shortcuts are in their place.
- When a proxy changes its IP address within its country, traffic goes on and a window tells you about it. Continue, change the proxy or close the profile. If the fingerprint no longer matches the address, "Restart" fixes it and keeps the tabs.
- "Ignore IP changes within the country" in that window, for this session, this profile or this proxy. "IP changes" in the windows of the profile and the proxy brings the messages back.
- A proxy that has moved to another country: "Continue with the new IP address" restarts the browser with the settings of the new place.
- On a Mac, cookies, history and downloads of a disposable profile are kept only in memory. They were never on the disk, so nothing can be recovered.
- "Downloaded files" is a choice of its own when you export or import profiles. They went along with the cookies before, and nothing said so.
- After an export, HiddenPool names the extensions you installed inside Chrome itself: they have to be installed again on the other computer.
- "Restore previous" shows the device of each fingerprint beside its time.
- When a local client such as Happ or Clash is switched off and lets traffic through directly, HiddenPool asks before it opens a profile behind it. If it cannot tell for sure, it says that the proxy may be switched off, and asks once.
- The window of a proxy shows its IPv6 address and warns when it comes out in another country. A WireGuard profile goes without IPv6 then.
- "Check fingerprint" also compares the scale, also the one in request headers, the available height of the screen, the version of the system, the battery and the language the browser itself uses.
- The fingerprint window warns you not to maximize a profile whose resolution is smaller than your monitor: sites would see that the window is larger than the screen.
- Profiles can be moved to a newer browser. When an update brings a newer Chrome or Firefox, the "Browsers" page shows "Update to Chrome …" next to the older version; the same is in the menu of the selected profiles, for agents and on the command line (`profile_update_browser`). Open profiles are updated after they close, locked ones are counted and stay, and a profile never goes back to an older browser.
- Every open profile has its own button on the Windows taskbar and its own icon in the Dock: its picture, the logo of its browser in the corner and the number its name ends with, up to two digits on Windows and three on a Mac. It is the same in Alt+Tab and Cmd+Tab. On a Mac a new picture or name shows at the next opening.
- On a Mac, profiles with a password and disposable profiles keep the icon of the browser, because macOS stores the icon and the name of every program it has shown. On macOS 13 and 14 all profiles keep it.

### Changed

- When a proxy changes its IP address inside the same country, the traffic goes on. Before, another time zone was enough to stop it. Another country and your real address still stop it.
- Importing a profile takes its cookies, sign-ins, saved passwords, history, bookmarks and site data. Browser settings, site permissions and open tabs start fresh: in a stranger's file they could start programs or go around the proxy.
- The window about a broken proxy says that the traffic is stopped, why, and that the real IP is hidden. Its buttons show at once that they were pressed.
- "Opening without a proxy: blocked" in Settings blocks profiles that were allowed to open without a question as well.
- A site in Chrome that may use the microphone sees the address of the proxy in a call, or none. Through Tor it sees none.
- A profile you opened yourself stays yours: an agent asks before it closes it or changes its proxy, even if agents are allowed in that profile.
- Only you can allow agents in a profile. Before, they could switch it on themselves.
- When Windows shuts down or you sign out, HiddenPool closes the browsers and encrypts protected profiles first, and tells Windows why it needs a moment. Whatever Windows does not wait for is done at the next start.
- For the cookies of a closed profile an agent needs the permission to open profiles, and without a proxy also the one to go online without it. You may be asked once more where you had answered "Always".
- In the command line a misspelled parameter is an error, deleting extensions or their sets needs `--yes`, and `tab_close` leaves the last tab open.
- Profiles deleted for good are removed from backups as well.
- Sites can no longer tie a sign-in of a Chrome profile to your computer, so such sign-ins survive a move. Those that are tied already go on here and ask for the password once on another computer.
- Small edits and a proxy that moves no longer push older fingerprints out of the five you can restore.
- Quitting asks first when a profile with a password could not be encrypted, and while an import or export is running.
- An update you have agreed to is installed when you quit, if it was still waiting for browsers to close. Before, it was forgotten and offered again.
- An update waits until agents have finished their work, and the bar says what it is waiting for.
- A subscription tells how many of its servers are not supported. Before, they were left out without a word, and those you used were called "no longer in the subscription".
- A new file of a VPN you have already added replaces its settings: obfuscation, DNS, MTU. Before, the answer was "already added", and nothing changed.
- HiddenPool no longer uses a proxy that is named only in the `HTTPS_PROXY` variable. It goes by the proxy of the system or the one chosen in Settings.
- In the command line, `engine_install --wait` and `engine_check --wait` answer when the browser is installed or checked. `hiddenpool mcp` ends with code 5 when HiddenPool is not running or did not start in time.
- The services that see the address of this computer are never asked about a proxy, so none of them can tell who is behind a profile.
- A proxy in a Tailscale network is watched like one at home.
- An agent needs the permission to go online without a proxy to open a profile behind a proxy that is switched off.
- Agents work only on pages of sites. The start page, the settings of the browser, pages of extensions and files of your computer are closed to them.
- A file cannot replace an extension that came from a store or from the ready-made list. Adding an extension again asks about its new permissions, as an update does.
- Questions of agents say what they are about: the site that will be opened, the extension, the proxy, the browser version or the tag, and whose servers or cookies are in a list.
- An agent asks before it removes extensions you installed in a profile yourself and before it stops an export of yours, and needs the permission to edit profiles to adjust a fingerprint when it opens one. About going without a proxy you are asked only for profiles that have none.
- A question you have denied comes back without a sound or a notification for ten minutes.
- One agent can no longer close a profile another agent is working in, or change its proxy.
- The window of an agent and the guide say what its permissions do not cover: an agent that runs commands on your computer can use the command line.
- In the command line, the file for `cookie_export` and `cookie_import` needs its full path.
- In the command line an error is told in words. Before, it showed the internal name of a text.
- A new "Real" profile in Chrome shows your computer as it is: graphics card, processor, memory, screen, scale and version of the system. Fonts, voices, cameras, microphones and the battery are the usual ones, not yours. Profiles you have already opened stay the same device.
- New Windows, Mac and Linux profiles get the resolution and the scale of your monitor if such a device can have them.
- In a new profile sites ask for the location as in every browser, and with your permission they get the place of the proxy. Before, they were refused without a question.
- The language list is the one Chrome or Firefox itself comes with in that language.
- Macs, iPhones and Pixels in the list have the systems of December 2026. Existing profiles keep theirs until you change it.
- The data folder is closed to the other accounts of the computer wherever it is. If it has other things in it, only the folders of HiddenPool are closed, and the database stays open. On USB drives and on drives with exFAT or FAT32 everything stays open. The Storage page tells you when other accounts can open the folder.
- Restoring a backup leaves agents as they are now. Before, an agent you had disconnected could come back with its old key.
- A copy of a profile starts with the newest version of its browser.
- An update waits until every HiddenPool running from the same folder is closed, also one with its data in another place, and says so.
- `Ctrl+O` and dropping a file with profiles work on every page, not only on Profiles.

### Fixed

Kill switch:

- On Windows, the buttons of the window "Traffic is stopped" did not answer to the mouse: Windows took every press for the beginning of a drag.
- A local client such as Happ, or a VPN of the whole computer, could let a few requests past its server when it was switched off. New connections of the profile wait now until the address has been checked.
- A profile makes sure itself that it goes out at the address that was checked, before its first page and after every restart of its network. A VPN that broke off in between went unnoticed.
- A client that was switched off could be taken for its server when both were in the same city.
- The address behind a VPN of the whole computer, or behind a system proxy, is compared every 5 seconds instead of once a minute.
- With a VPN that was on but silent, names of sites could be asked of the network beside it.
- A profile that was open when its proxy was edited could switch to the new server without a check.
- A profile found with its traffic stopped after a restart of HiddenPool stayed offline for good.
- A proxy that failed for a moment cost all open connections at once. It gets two more tries now, and pages go on meanwhile.
- A chain through a local client and a rotating proxy was stopped every ten seconds.
- A profile without a proxy stayed offline after the VPN of the computer had dropped and come back, or after its client had moved to another port. When such a VPN is switched on later, the profile goes over to it and asks first.
- When the local client was also the proxy of the whole computer, a change of its server was taken for a client that is switched off.
- After a crash of HiddenPool, open browsers whose proxy had been edited meanwhile were closed, and new profiles without a proxy could pass by a system proxy switched on since.
- A profile in Camoucat used an HTTP proxy that was typed into the settings of Firefox or came with imported data, instead of its own.
- "Continue with the new IP address" and a change of the proxy could lead an open profile through a local client that was switched off. HiddenPool checks it first and says what sites would see.
- Calls of an open profile could go past a local client after it had changed its server. They stop now.
- A local client that came out at another address of your own provider was taken for its server, and one that let only IPv6 past its server went unnoticed.
- Where one of the services that tell an IP address is blocked, HiddenPool noticed a change of the address late. It asks the next one after two seconds now.
- On Windows, the menu of a browser's button on the taskbar could start the browser without the profile and its proxy, with your real address. While HiddenPool runs, it only closes windows, and the button cannot be pinned.

Traces outside the profile:

- On a Mac, Chrome profiles kept their caches in `~/Library/Caches`. They stayed there when the profile was deleted, and its password did not cover them. They are inside the profile now, and the old ones are deleted at the first start.
- On Windows, Firefox kept visited sites in the menu of its button on the taskbar. It no longer does, and the old menu is deleted at the first start.
- On a Mac, the system wrote down the window titles of Firefox profiles.
- What a crash or a power failure had left of a disposable profile stayed on the disk. It is erased at the next start. Temporary files go with the profile, except those of Chrome on a Mac, and neither its earlier fingerprints nor what agents did there is kept.
- On a Mac, Chrome made a copy of itself outside the folders of HiddenPool at every start, and it could stay there after a forced end.

Extensions:

- An extension inside an imported Firefox profile could change the proxy in its first session. HiddenPool asks about it before the first start now.
- After "Remove and open", the proxy that an extension had set in Chrome could stay in effect.
- A crafted Firefox package could show HiddenPool other permissions than the browser gave it.
- The icon of an extension could make HiddenPool connect to another computer from the real IP address.
- Old extensions of the Chrome Web Store were refused with the message that the file had been modified.
- Extensions stopped working after a backup was restored. If files of an extension are missing, the profile says which one.
- Updates from the Chrome Web Store are taken only with the signature of the store, and an extension from any store has to be the version the store has promised.
- Deleting an extension left its data in the profiles. They go the next time a profile opens.
- The Extensions page waited for the stores before it added or deleted anything.
- On Windows, a Chrome profile with an extension did not open when an antivirus was looking at the files of the extension.
- On the Extensions page the arrows and Enter did nothing after a search that found nothing and "Show all".
- Older extensions such as uBlock Origin kept the button and the pages of the HiddenPool version that had installed them. They are renewed with the program now.
- When you give an extension away, a number typed in the search finds the profile with that number. Before, "5" could choose another profile and "30" all thirty of them.

Fingerprints:

- Checkers reported a WebRTC leak when a proxy had changed its address: a page saw the previous address of the proxy.
- Profiles that pass for another device showed traces of this computer: a second monitor, a touchscreen, the delay of the sound or the keyboard layout.
- A pasted phone fingerprint could become a mix of two phones. The model, screen, scale, memory and User-Agent match now, and what does not fit is listed. The check notices a User-Agent that names another phone.
- Windows 11 was chosen for processors that cannot run it, and in Chrome on a computer with Windows 10. Devices with Windows 10 had the taskbar height of Windows 11.
- The charge of a new laptop or phone stood still at an odd value. New ones are plugged in with a full battery.
- A copy of a profile lost its WebRTC mode, language, time zone and geolocation, and a Chrome copy of a Firefox profile had the same canvas and audio noise.
- On a Mac, iPhone profiles named the graphics card differently than Safari does.
- Voices in Firefox had other addresses than in an ordinary Firefox.
- A profile from a newer HiddenPool was opened in an older browser. The program asks you to update now.
- The result of a fingerprint check stayed after the version of the browser had changed.
- A "Real" profile in Chrome told pages a scale that was not the one of the monitor.
- After changing only the User-Agent of a "Real" profile in Chrome, sites could see your own fonts, voices, devices and battery.
- When a proxy changed only its time zone, the profile got another language as well. In some countries it got a language its browser does not have.
- Europe/Kyiv and Europe/Kiev, and other renamed time zones, counted as different.
- The window of a Firefox profile was higher than the free screen its pages saw, and that of a Mac profile opened under its menu bar.
- Mac profiles in Chrome have the menu bar of their system, a Dock, and the bright screen of a MacBook Pro.
- Graphics details of Linux profiles with an NVIDIA card, of phones, and of WebGPU in Chrome agree with such devices.
- Phone profiles in Chrome had a colour picker for pages, which no phone has.
- The speed of the network, the accuracy of the location and the names of cameras were the same in every Chrome profile with another device.

Network:

- One name that no server answers about made all others slow for a minute.
- Connections abandoned by a page, or to a site that takes nothing, could use up all connections of the profile.
- A proxy that accepts connections and says nothing is told of. Before, pages waited and the profile looked healthy.
- After a short break in the connection, profiles without a proxy found no sites for a minute.
- Behind Clash, mihomo and other clients with made-up addresses (fake-ip) profiles without a proxy opened no site on Windows.
- "Check all" with thousands of proxies started hundreds of processes.
- A proxy whose UDP leaves from another address made every saved proxy unreadable after a check. They are back, and the address sites see is shown correctly.
- Through a local client such as Happ or Clash, a page could reach programs on this computer and the router by the name of a site that leads there.
- Xray or Tor that an antivirus has taken away or changed is downloaded again by itself, and so is a damaged GeoIP database. Old versions are deleted.
- A download of an update, an extension or a subscription stayed with the old proxy when you chose another one.
- On a Mac, HiddenPool ran out of open files at about forty profiles and could take a working browser for a closed one.
- Problems with Tor and with the GeoIP database were explained with Xray and GitHub.
- A page could tell by the time of the answer that addresses of the home network are closed. It waits now as it does without a proxy.
- A SOCKS5 proxy that is silent about UDP held up the start of a profile. It takes three seconds at most now.

Proxies and subscriptions:

- Clash files that write the settings of several proxies once, with `<<`, are read completely.
- A broken or hostile answer of a subscription could use up the memory and close the program at every start.
- The address of a subscription was shown to other servers when its server redirected.
- A proxy pasted into the window "Traffic is stopped" did nothing while the main window was closed, and could go to the profiles of another proxy when the first one came back at that moment.
- The window "Traffic is stopped" stayed busy when a second profile of the same proxy was cut while the first one was reopening.
- The list shows the proxy an open profile really uses, also when it has been given another one for the next start.
- The question about changing the proxy of an open profile spoke of an old proxy even when there was none. It says now that sites see the real IP address.
- Checking and editing proxies, searching among them and the traffic of open profiles no longer slow down the window with thousands of proxies.
- With a system proxy of the SOCKS kind, HiddenPool downloaded browsers, updates and subscriptions from the real IP address. With separate HTTP and HTTPS entries nothing could be downloaded.
- A server that a Clash, sing-box or Xray file reaches through another server was added as an ordinary one and would have seen your real IP address. It is refused now, and the message names the other server.
- The login and password of an HTTPS proxy from an Xray file were sent unencrypted.
- An HTTPS proxy that a file knows by the fingerprint of its certificate was added without it, and nobody checked the certificate. It is refused now.
- A whole line pasted into the address of a saved proxy changed only the address, and the old password went to the new server.
- Links lost the name to check in the certificate, several certificate fingerprints, the port range of Hysteria 2 and masks, so correct links did not connect.
- Clash, sing-box and Xray files lost ECH, the post-quantum check of Reality and most XHTTP settings. WireGuard and Hysteria 2 are read from Xray files too.
- VLESS without TLS or Reality was accepted and never worked. HiddenPool says so when you add it.
- VMess and Trojan servers behind a CDN that were typed in by hand needed the SNI field. It is taken from Host now.
- The form did not take links with spaces in the name, AmneziaVPN keys and files with one server. What is wrong with a text stands right under it now.
- Lines with an @ in the login or password and SOCKS links from v2rayN were read wrongly.
- Several proxies given to open profiles changed nothing until the profiles were closed, and nobody said so. HiddenPool asks whether to change them now and says when a proxy does not work.
- A new profile whose chosen proxy had been deleted was created without any proxy. It is not created now, and the window says why.
- After an update with a newer Xray or Tor, VPN and Tor profiles did not open until the download was finished, and never if HiddenPool itself went online through such a proxy. The version before now works until the new one is there.
- When an antivirus took away the program Tor bridges need, the profile waited four minutes and advised to use bridges. Now it names the missing file at once and downloads it again.

Passwords and data:

- A new profile could be created without the password chosen for it, when the password was too close to the name of the profile or when the window was closed at that moment. It is created with its password now or not at all.
- Data of a protected profile left unencrypted by a crash looked encrypted. They are shown as they are, and encrypted as soon as the password is given.
- A wrong password kept a profile unlocked that was about to be locked.
- If changing a password fails, the program says that the old one is still valid.
- Restoring a backup emptied the bin of profiles in use and asked for a password that had been removed. If a backup cannot be restored, you are told.
- An export could take older data of protected profiles. It takes the newest and tells you when some went without sign-ins.
- Importing a profile deleted data of the same profile that were already on the disk.
- The settings were reset when another program held their file at the start.
- On a Mac, saved changes could be lost with a sudden loss of power.
- What you were typing about a profile or a proxy was lost when an update, an agent or Windows ended the program.
- If the system does not give the key to the proxy passwords, HiddenPool offers to try again instead of deleting them.
- After a restart, HiddenPool did not find its data if the folder was given as a relative path.
- If you had chosen a folder with other things in it for the data, HiddenPool deleted files of yours at the start, such as old ones in its "downloads" folder, and the uninstaller took folders such as "tools\tor". Both delete only what HiddenPool has made itself.
- With "Extensions" off, an exported file still had everything the extensions had saved, such as the vault of a wallet.
- Clearing or replacing the cookies of one site damaged cookies of other sites that belong to frames such as chats and payment forms.
- Saved IBANs and security codes of cards were lost between Windows and macOS.
- A profile could go into a file without its data and be called exported.
- Closing a profile that could not be encrypted hid the warning about it.
- An import asked for room for the whole file, even for a single small profile.
- On Windows, importing profiles failed as a whole when an antivirus was looking at the files just written. HiddenPool waits for it now.
- After a protected profile was closed, its key stayed in a file of the database until HiddenPool quit. Whoever sat at your account could open the profile without its password.
- With the data in a folder such as `D:\HiddenPool`, or beside the portable version, other accounts of the computer could read cookies and put files among the browsers.
- Proxy passwords no longer get lost when the data folder is moved or its drive gets another letter.
- Older browser data put aside at an import stayed unencrypted when the profile had a password.
- An imported profile showed the fingerprint check of another computer as its own, and kept a place mismatch somebody else had accepted.
- Extensions that do not come along with an export or an import are named. They were left out without a word.
- When the database and its latest backup are both damaged, HiddenPool offers the latest backup that is whole.
- If two errors come within a second, the crash report keeps both.

Open profiles:

- On Windows, a Chrome profile opened again with only its last window. It opens with all of them.
- Reading or changing the cookies of a closed profile replaced its tabs with an empty one.
- A profile can be closed at any moment of its opening, and a browser found again after a crash closes with all its processes.
- A profile whose browser refused to close was not watched any more.
- Many open profiles take less of the processor on a Mac.
- On Windows, closing a profile also closed the programs with documents opened from its browser, and ended them ten seconds later even if they asked whether to save. They stay open now.
- On a Mac, "Relaunch" inside Chrome was taken for the end of the browser. For a profile with a password this could cost its cookies and sign-ins at the next closing.
- After "Relaunch" in Chrome or a restart of Firefox the profile opens again with its tabs and its network. On Windows, the browser was ended after ten seconds.
- If a document or a folder from a protected or disposable profile is still open in another program, the profile says so and is encrypted or erased by itself as soon as it is closed there.
- On a Mac, a disposable profile made persistent by an agent or the command line while it was open lost everything after a restart of the computer. An open profile is no longer changed that way.
- On a Mac, a profile stayed "Closing" for good when you chose to stay on a page and closed the last window later.
- On a Mac, every fingerprint check of a disposable profile kept up to 4 GB of memory until the computer was restarted.
- A proxy chosen while a profile was still opening was ignored, and a profile that had none could show your real IP address. It opens with the new proxy now.
- A few profiles with a silent proxy, or with Tor still connecting, no longer keep the others waiting.
- An antivirus that looks at a file of a profile for a moment no longer keeps it from opening, and a file that stays in use is named as the reason instead of the free disk space.
- "Repair" for a browser that is running says at once that its profiles have to be closed, instead of downloading everything first.

Agents:

- A permission is only for what you saw. If the tab has moved to another site, or you have taken the profile over since, the agent has to ask again.
- An agent you disconnect or restrict still received the result of what it was doing, cookies included.
- An agent could send a saved proxy password through a proxy of its own.
- An agent could paste what you had copied into a page.
- Requests and the activity log name proxies, extensions and groups instead of showing their identifiers, and a request about an extension lists its new permissions.
- "Always" let an agent accept new permissions of every extension, whatever a later version asked for. Each is asked about now.
- A request nobody answered stayed in the window after it had expired.
- Pages with form fields called "name" or "title" broke the list of page elements, and a page could add made-up elements to it.
- Clicks by coordinates from a screenshot missed on scaled screens and in wide windows.
- After HiddenPool was moved to another folder, Claude Desktop and Codex went on starting it from the old one. HiddenPool corrects their settings at its next start.
- "Disconnect" said nothing when HiddenPool stayed in the settings of the program, for example in a file with comments. It names the file now.
- "New key" and "Copy settings" named only one of the two settings files of Claude Desktop when both the usual version and the one from the Microsoft Store were there.
- Uninstalling with all data left HiddenPool in the settings of the programs with agents.
- From the start page of Chrome an agent could open files of your computer, the settings of the browser and servers past the proxy.
- A site in Chrome could tell the clicks of an agent from those of a mouse. In a phone profile it could tell the taps of an agent from yours, and after them your own clicks were those of a mouse.
- Notifications of the system named protected and disposable profiles and their sites, and Windows kept them for days.
- Allowing an agent to empty the Trash also deleted what you had put there after the question.
- An agent could end your browser while a page was still asking whether to leave.
- When an agent opened a profile in spite of another country, you were not asked about that country any more.
- In Firefox an agent could close the last tab, and the browser with it.
- In the command line, `profile_list` failed with about 2,000 profiles or more.

Window and installer:

- A mistake in the settings of a new profile could lie out of sight, and a second mistake hid the first one.
- Space on a button under the list left the profile under the cursor out of the action, and Enter opened its window.
- Screen readers read out the row or the menu line the keyboard is on.
- On a new computer the installer could put the program into the folder of its own data, and a removal with the data then stopped halfway.
- The switch for starting with the system did not know when you had turned HiddenPool off in the Task Manager or in the login items.
- The window opens on the monitor it was on, and a start in the background no longer brings the window of the running program forward.
- An update that was cut off by a shutdown or a power failure could leave no working program. The new version is written to the disk first now, and the old one stays in its place until then.
- When an update could not be installed, the message said that HiddenPool could not start.
- On a Mac that sleeps a lot, updates of HiddenPool and of extensions were looked for only every few days. After a failed attempt the next one comes in an hour.
- On Windows, the uninstaller said that all data were deleted although a folder given with `--data-dir` was still there. It deletes such folders too and names every folder.
- Many profiles created with the suggested name were called "Profile 1 1", "Profile 1 2". They are numbered on from the suggested one now.
- Ctrl+Z after a new fingerprint, a preset, a copy, a new profile or another proxy for a broken one took back the change before it.
- When one of many profiles stops a change, the message names it. Agents and the command line get its identifier.
- What goes wrong while the window is closed is shown when it opens again.
- A group or a stage was deleted without a question when only profiles in the Trash or locked profiles had it.
- On a busy disk a change could be reported as failed although it was made, and trying again made it twice.
- Emptying the Trash failed while the data of deleted profiles were still being erased.
- The search found extensions by one of their names only, minded capitals in values such as `state:Running`, and missed profiles created around midnight in the other half of the year. Removing one filter took every condition about the same field away.
- The list of profiles could fail to load at the moment a profile was being locked.
- The import window tells when a profile from the file is in the Trash.
- An update of HiddenPool goes on from where its download broke off. Before, every break began it again from the start.
- If an update could not be installed because another HiddenPool was open, the program did not start again. After an update it did not start either when its data were in the root of a disk.
- Screen readers are given the questions in windows, the texts below them, what is wrong with a field, and whether a profile is open, pinned or protected. Before, only buttons and names were read out.
- "Enter password" for several profiles asks only for the locked ones and no longer calls the right password wrong. Locking an open profile tells you that it is locked when it closes.
- A new profile no longer lands in the group of a tab you opened the window in before.
- A device you are putting together stays when you press Escape or close the window.
- The picture of a profile and the headings that sort the list can be reached with the keyboard, and Escape clears the selection from the buttons on the Proxies page as well.
- If adding an extension or a proxy fails after you have closed its window, you are told.
- "Show earlier" in the log of agents works while an agent is busy.
- Commands and data are in a monospaced font on a Mac and on every Windows.

## 0.2.2 - 2026-12-27

### Added

- When exporting profiles, you choose what goes into the file: cookies and sign-ins, proxies, extensions, notes with tags and groups.
- When importing profiles, you choose what to take from the file, which proxies to use instead of those in it, and the group to put the profiles into.

### Changed

- A release goes out only after Microsoft Defender has found nothing in it, and GitHub confirms where its files come from.
- The disk image for the Mac is alive: a beast hops from HiddenPool to Applications. The image has its own icon on the desktop.

### Fixed

- A profile whose browser version is no longer offered could never be opened. It moves to the current version now.

## 0.2.1 - 2026-12-26

### Changed

- Windows have more room. The name and the value of a setting share one line, settings stand in groups, and rare actions are in the ⋯ menu. That menu no longer repeats what the window shows.
- Devices have line icons in the style of the menu on the left.
- The columns of the profile list are evenly spaced. The compact list has one line per profile.
- A long list opens down from its field and scrolls.
- An agent needs the permission for proxies to give a profile another proxy.
- Up to 16 proxies are checked at once instead of 8.

### Fixed

Windows and lists:

- A list opened in a window on top of another window appeared behind it.
- "Save as preset" did not fit into the fingerprint window.
- Ctrl+Q with an open profile opened a second window.
- The buttons of the main window did not work while a dialog was open.
- In a low window, the buttons of a long dialog were out of sight.
- "Undo" in a message took back the latest change instead of its own.
- Two quick changes of rights, a proxy or a fingerprint could cancel each other.
- Tor bridges typed into the window of a proxy were lost when it closed.
- After "Choose proxy" in the question about opening without a proxy, the profile did not open.
- The password of a new profile could not be removed before creating it.
- Of several extension files dropped on the page, only one was added.

Profiles and data:

- Cases in which the data of a password-protected profile could be lost or stay unencrypted.
- One damaged password entry kept all other password-protected profiles locked.
- "Undo" after deleting a group, stage or proxy brought back only the tags.
- Quitting in the middle of an import left it half done.
- Deleting a proxy that a profile or the program still uses.

Network:

- A lost DNS answer stopped a site from loading until the next try.
- A VPN connection was cut after 30 seconds without traffic.
- Connections whose other end was gone hung forever.
- One slow name held up all UDP traffic of a profile.
- Tor did not start from a folder with letters outside the system language.

Browsers and extensions:

- Extensions with folders did not work on a Mac. Update or add them again.
- An unpacked extension that may change the proxy went unnoticed.
- A fingerprint moved to a weaker computer could mix parts that are never sold together.

Installing on Windows:

- A failed update left no working program. Now the previous version stays.
- Installing into another folder left two copies.
- Uninstalling waits for open browsers and AI agents, and names the folders it could not delete.
- The program crashed when its data folder began with a non-Latin letter.

## 0.2.0 - 2026-12-25

### Added

- HiddenPool offers to download a missing browser when you create or open a profile.
- About 400 device models instead of 73, grouped by maker, with a search.
- Custom configurations: build a device from its system, processor, graphics card, memory and screen.
- Presets: save a device under a name and give it to new or existing profiles.
- An animated installer for Windows that shows real progress.

### Changed

- The texts of the program and of the installer are rewritten.
- Windows, Mac, Linux, Android and iPhone have icons in one style.
- The profile list uses the full width, and the proxy in a row looks like the button it is.
- Dialogs, forms and lists are aligned to the same edges.

### Fixed

- The list no longer offers to download a browser that is already installed.
- Lists with a search no longer jump while scrolling, and on a Mac they stop at their ends.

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
