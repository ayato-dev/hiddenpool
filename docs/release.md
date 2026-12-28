# Releasing a new version

Updates are signed with a minisign key. The public key is built into the program: without it the check for
updates is off, and a release is built without the list of versions. This repository has its key already, so
"Once" is only for forks.

## Once

1. The name of the repository is in two places: [app_id.rs](../crates/hp-domain/src/app_id.rs)
   (`GITHUB_REPO`) and [Cargo.toml](../Cargo.toml) (`repository`). A test makes sure they agree.
2. Make the signing key with one command. It needs [gh](https://cli.github.com), signed in:

   ```sh
   cargo run -p hp-core --example update-key -- ../hiddenpool-key
   ```

   It makes a [minisign](https://jedisct1.github.io/minisign/) key with a password and puts both into the folder,
   which must stay outside the repository. It makes the `release` environment, which only the `main` branch may
   use, puts both into its secrets (`MINISIGN_KEY`, `MINISIGN_PASSWORD`), and writes the public half into
   `UPDATE_KEYS` in the same `app_id.rs`. Push that change. If something goes wrong, run it again: it goes on
   with the same key.
3. Copy the key to two places outside the computer, and keep `password.txt` apart from it: whoever has both can
   sign updates. If they are lost, those who already have the program get no new versions.
4. In the settings of the repository, turn on required reviewers for the `release` environment, so that nothing is
   signed without you. There must be no secrets with these names in the repository itself: a workflow on any branch
   can read those.

## Every time

1. Raise `version` in `Cargo.toml` and describe the changes in [CHANGELOG.md](../CHANGELOG.md) under a heading
   like `## 0.2.0 - 2027-01-15`.
2. Update the list of browsers in `index/engine-index.json` and that of ready-made extensions in
   `index/extensions.json` if there are new ones: they come with the program. Take the size and the SHA-256 of
   a package from the downloaded file, and the `key` of a package for Chromium that has none from the head of the
   store's `.crx` of the same extension: another one would let sites tell our people from everybody else. Never
   change it later: the data of the extension in the profiles would be lost.
3. Bring the versions of macOS, iOS and Android up to date in [macs.rs](../crates/hp-fingerprint/src/catalogue/macs.rs)
   and [phones.rs](../crates/hp-fingerprint/src/catalogue/phones.rs): an iPhone tells its own in every request. Profiles
   that exist keep theirs until somebody changes it.
4. Check with real browsers: on GitHub, "Actions", "browsers", "Run workflow". The program installs them itself
   there and checks them on both systems without windows, and Xray and Tor too. The beginning of
   [real_browsers.rs](../crates/hp-core/tests/real_browsers.rs) tells how to do it on your computer.
5. Push everything to `main` and start the build: on GitHub, "Actions", "release", "Run workflow". It takes the
   version from `Cargo.toml`, runs the tests, builds and packs the program for Windows and the Mac, scans the files
   for Windows with Microsoft Defender and fresh definitions, then installs, starts and removes the program on clean
   machines. If there is a draft of this version already, delete it first.
6. With approval turned on, approve the `publish` step. A draft of the release appears, with one signed list of
   versions for both systems.
7. Download the installer and the `.dmg` from the draft, install them and have a look. Then publish the draft:
   GitHub puts the `v0.2.0` tag itself, and the program finds the new version within a day.
8. Change the version in the download links of [README.md](../README.md) and [README.ru.md](../README.ru.md) and run
   [draw.py](media/draw.py), which draws the version badge. Not before the release: the links would lead to files
   that do not exist yet.

## What never goes into the repository

Reports of checks made on somebody's computer: the graphics card, the monitor, the system, the address, the
place and the provider belong to that person. Say in the documents what was found, not where.

## When an antivirus takes the program for a trojan

1. Ask for the name of the threat, the name of the file and the antivirus. On Windows it is "Windows Security",
   "Virus & threat protection", "Protection history". Without the name of the threat no request is accepted.
2. Make sure the file is ours: `gh attestation verify <file> --repo ayato-dev/hiddenpool`.
3. For Microsoft Defender, send the file to
   [microsoft.com/wdsi/filesubmission](https://www.microsoft.com/en-us/wdsi/filesubmission) as a "Software developer",
   marked "Incorrectly detected as malware/malicious". The name of the threat is required, the file is up to 50 MB.
   Other antiviruses have such pages of their own.
4. A new version is a new file, and it may all happen again. Only signing the code helps for good.

## Building it yourself

On Windows:

```powershell
cargo build --release -p hp-app --bins
cargo about generate --workspace --fail -o target/licenses.txt about.hbs
pwsh installer/package.ps1 -Build target/release -Out dist -Repo owner/hiddenpool -Licenses target/licenses.txt
```

On a Mac:

```sh
cargo build --release -p hp-app --bin hiddenpool
cargo about generate --workspace --fail -o target/licenses.txt about.hbs
installer/package.sh --build target/release --out dist --repo owner/hiddenpool --licenses target/licenses.txt
installer/test.sh dist/HiddenPool-*-macos-arm64.dmg
```

Both need `cargo install cargo-about --features cli`, and Windows needs [NSIS](https://nsis.sourceforge.io) too. The
Mac gets two files: a `.dmg` for people and a `.zip`, which the program takes when it updates itself.

## Signing for the Mac

`HiddenPool.app` is signed without a name (`codesign --sign -`): with no signature at all, a Mac with an Apple
processor does not start a program. Such a signature names nobody, so macOS warns at the first start, and a person
has to press "Open Anyway" in the settings. To get rid of the warning, a paid Apple developer account is needed: a
Developer ID certificate and notarization by Apple (`notarytool`). The script cannot do that yet.

A signature without a name is new in every version, so after an update macOS may ask about the camera and the
microphone again.

## Changing the key

Add the new public key to `UPDATE_KEYS` as the second one and release a version signed with the old key. Sign the
next versions with the new key. Take the old one out of the list when nearly everybody has updated. The `publish`
step fails when the key in the secrets fits none in the list.
