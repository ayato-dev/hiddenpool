# Guide

[По-русски](guide.ru.md)

The program is the same on Windows and on a Mac; where there is a difference, it is said. On a Mac press
`Cmd` instead of `Ctrl`.

## The first profile

1. Open **Browsers** and download Chrome or Firefox. Chrome is good for almost everybody and takes
   about 200 MB, Firefox takes 1.3 GB. One of them is enough to begin. These are not the usual Chrome
   and Firefox but AliasMode and Camoucat, made from them: sites see a usual browser on another computer.
2. Open **Proxies**, press **Add a proxy** and fill in the fields: the address, the port, the login and
   the password. A VPN and Tor are added there as well. A whole line, a link or a file of a VPN can be
   pasted, and the fields fill themselves. Many proxies at once and subscriptions go to **A list**.
3. On **Profiles** press **New profile**, choose the browser and the proxy and press **Create**. A new
   proxy can be added right there too.
4. Press **Open** in the row of the profile.

Without a proxy a profile opens as well, but sites see your real address, so the program asks first.

Every profile has a picture of its own, to be known at a glance. Press it in the window of the profile
to choose another drawing and colour.

## The fingerprint

A profile gets its fingerprint when it is created, and the language and the time follow the country of
the proxy. When you create a profile, choose which device sites see:

- **This PC**, or **This Mac**: the real graphics card and screen of your computer. The least conspicuous look, but such
  profiles resemble each other. To tell them apart, set "Pictures and sound" to "Different in every
  profile".
- **Windows**: another computer, a different one in every profile.
- **Mac** and **Linux**: the same with another system.
- **Android**: a phone with a narrow screen, and the mouse is a finger. Only Chrome can do it.

Your computer draws the letters on the screen, so a strict check may notice another system: a Mac, Linux
or a phone on Windows, and Windows, Linux or a phone on a Mac. Ordinary sites do not check that far. The
least conspicuous device is one with the system you have.

When the program itself runs on a Mac, take Firefox for Windows and Linux: it carries their typefaces
along, and Chrome on a Mac has none of them. One thing cannot be hidden in either: a processor of Apple
counts a little differently.

There is no iPhone in the list: only Safari runs there, while both browsers are made of Chrome and
Firefox. Sites would notice at once.

Click the profile, then the row "Fingerprint". There you can:

- change the device and any value: the User-Agent, the graphics card, the processor, the memory, the
  screen, the battery, the language, the time, a place on the map;
- paste a fingerprint: from another program, one copied here, or only a User-Agent;
- switch "New at every start" on: sites see another device each time, and you stay signed in;
- bring one of the last five back.

"Check what sites see" opens this browser aside and compares what sites really see.

Leave the fingerprint of a profile alone once you have used it: to sites it would be another device.

## A password

**Protect with a password** in the menu of a profile encrypts its cookies, history and settings.
Without the password only the name and the group can be seen. Nobody can bring a forgotten one back,
and neither can the program.

When you leave the computer, press `Ctrl+Shift+L`, on a Mac `Cmd+Shift+L`: every profile with a password is locked.

## Another computer

**Save to a file** in the menu of a profile offers two kinds of files:

- **Everything**: with the sign-ins, the history and the passwords of the proxies. Such a file needs a
  password.
- **Only settings**: without sign-ins and passwords. You can give it to somebody else.

Close the profiles first: the data of an open browser cannot be taken, and such a profile is saved
without its sign-ins.

On the other computer press **More** next to **New profile**, then **Add profiles from a file**, or
`Ctrl+O`, or drop the file onto the window. A profile that is there already does not come a second time:
two profiles with one fingerprint would tie your accounts together.

Profiles move between Windows and a Mac too, with their sign-ins. **Windows**, **Mac**, **Linux** and
**Android** stay the same device to sites. **This PC** is another computer in the new place: the program
says so at the first start and offers to fit the fingerprint.

## Cookies

**Load cookies** and **Save cookies** are in the menu of a profile. JSON from extensions and other
antidetect browsers and `cookies.txt` will do. The profile has to be closed: the program opens its
browser aside for a moment.

A file with cookies is as good as a password: anybody can sign in with it.

## Agents

On **Agents** switch the door on and press **Let an agent in**. Choose your program, and HiddenPool
shows what to paste into it. The key can be seen once.

What an agent may do:

- **Look**: it sees profiles and pages and changes nothing.
- **Work**: it works by itself and asks before anything dangerous, such as deleting or a script on a
  page.
- **All**: it asks only about what cannot be undone, and about cookies.

An agent never sees passwords of profiles and proxies. **Take over** in the window of a profile stops an
agent at once, **Stop the agents** stops all of them.

## The command line

`hiddenpool-console.exe` lies beside the program and talks to the one that is running.

```powershell
hiddenpool-console cli --list
hiddenpool-console cli profile_list
hiddenpool-console cli profile_launch --json '{"profile_ids":["…"]}'
```

Dangerous commands need `--yes`. In the old PowerShell 5 quotes inside JSON are written as `\"`.

A Mac has no second file, the program itself understands the commands:

```sh
/Applications/HiddenPool.app/Contents/MacOS/hiddenpool cli profile_list
```

## Where the data are

Usually in `%LOCALAPPDATA%\HiddenPool`, in the folder `data` beside a portable copy, and on a Mac in
`~/Library/Application Support/HiddenPool`. Another folder can be named at the start:
`hiddenpool --data-dir D:\HiddenPool`. The settings open them: **Storage**.

Once a day the program copies its database: profiles, proxies and settings, without the data of the
browsers. A copy comes back in the settings: **Storage**, **Bring back what was**. When the database is
damaged, the program offers the latest copy as it starts.

The passwords of proxies are encrypted with a key that Windows keeps, or the keychain of a Mac. When the
folder is simply copied to another computer, neither these passwords nor the cookies of profiles with
Chrome open there. Use a file with profiles for that.

## Updates

When there is a new version, a bar appears above the page. **Update** downloads it, checks the
signature and installs it as soon as all browsers are closed.

## Removing it

**Windows.** Remove HiddenPool in the settings of Windows. Your data stay on the disk unless you tick that
they go as well. A portable copy is gone together with its folder.

**Mac.** Press **Remove** in the settings, **About**. The program goes to the Trash. Your data stay unless
you tick that they are erased as well. Dragging the program to the Trash works too, but then the data and
the key to the passwords stay on the Mac.

## When something is wrong

| What you see | What to do |
|---|---|
| Windows does not let the program start | It has no certificate yet. SmartScreen: **More info**, **Run anyway**. There is no such way around Smart App Control |
| macOS does not let the program start | Apple has not checked it. Press **Done**, then **System Settings**, **Privacy & Security**, **Open Anyway** at the bottom |
| HiddenPool asks to be dragged to Applications | It was opened right from the `.dmg` file. Drag it to Applications and open it there |
| A profile does not open | Its row tells why |
| A proxy does not answer | Press **Check** on **Proxies**: the program tells at which step it stopped |
| Somebody asks for details | Settings, **Diagnostics**, **Details for support**. There are no passwords and no names of profiles in them |
