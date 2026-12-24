//! Makes the key updates are signed with, once in the life of the program: `update-key <folder>`.
//!
//! The key and its password go into the folder and into the secrets of the repository, by `gh`
//! of whoever runs this. The public half goes into `app_id.rs`: from then on the program looks
//! for newer versions and takes only those with this signature. Run again after a failure, it
//! goes on with the key from the folder.
#![allow(
    clippy::disallowed_methods,
    clippy::print_stdout,
    reason = "a tool for a terminal, not a part of the program"
)]

use std::fs;
use std::io::{Cursor, Error, Result, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use hp_domain::app_id::GITHUB_REPO;
use minisign::{KeyPair, PublicKey, SecretKeyBox};

const NO_KEYS: &str = "UPDATE_KEYS: &[&str] = &[];";

struct Keys {
    secret: String,
    public: String,
    password: String,
}

fn main() -> Result<()> {
    let folder = std::env::args_os().nth(1).map(PathBuf::from);
    let folder = folder.ok_or_else(|| Error::other("назовите папку, где хранить ключ"))?;
    let known = Path::new(env!("CARGO_MANIFEST_DIR")).join("../hp-domain/src/app_id.rs");
    let source = fs::read_to_string(&known)?;
    if !source.contains(NO_KEYS) {
        return Err(Error::other("в программе уже есть ключ обновлений"));
    }
    let keys = if folder.join("hiddenpool.key").exists() {
        read(&folder)?
    } else {
        let keys = make()?;
        write(&folder, &keys)?;
        keys
    };
    try_out(&keys)?;
    tell_github("MINISIGN_KEY", &keys.secret)?;
    tell_github("MINISIGN_PASSWORD", &keys.password)?;
    let new = format!("UPDATE_KEYS: &[&str] = &[\"{}\"];", keys.public);
    fs::write(&known, source.replace(NO_KEYS, &new))?;
    println!(
        "Готово. Ключ лежит в {}. Скопируйте эту папку в два места вне компьютера: если её \
         потерять, обновления перестанут приходить всем, у кого программа уже стоит.",
        folder.display()
    );
    Ok(())
}

fn make() -> Result<Keys> {
    let mut chance = [0_u8; 24];
    getrandom::fill(&mut chance).map_err(Error::other)?;
    let password = STANDARD.encode(chance);
    let pair = KeyPair::generate_encrypted_keypair(Some(password.clone()));
    let pair = pair.map_err(Error::other)?;
    let secret = pair.sk.to_box(Some("HiddenPool")).map_err(Error::other)?;
    Ok(Keys {
        secret: secret.into_string(),
        public: pair.pk.to_base64(),
        password,
    })
}

fn write(folder: &Path, keys: &Keys) -> Result<()> {
    fs::create_dir_all(folder)?;
    fs::write(folder.join("password.txt"), &keys.password)?;
    fs::write(folder.join("hiddenpool.pub"), &keys.public)?;
    fs::write(folder.join("hiddenpool.key"), &keys.secret)
}

fn read(folder: &Path) -> Result<Keys> {
    Ok(Keys {
        secret: fs::read_to_string(folder.join("hiddenpool.key"))?,
        public: fs::read_to_string(folder.join("hiddenpool.pub"))?,
        password: fs::read_to_string(folder.join("password.txt"))?,
    })
}

/// Signs something as it is written down: a key that does not fit would show only at a release.
fn try_out(keys: &Keys) -> Result<()> {
    let secret = SecretKeyBox::from_string(&keys.secret).map_err(Error::other)?;
    let secret = secret.into_secret_key(Some(keys.password.clone()));
    let secret = secret.map_err(Error::other)?;
    let public = PublicKey::from_base64(&keys.public).map_err(Error::other)?;
    let text = "HiddenPool";
    let signed = minisign::sign(Some(&public), &secret, Cursor::new(text), None, None);
    let signed = signed.map_err(Error::other)?;
    minisign::verify(&public, &signed, Cursor::new(text), true, false, false).map_err(Error::other)
}

/// Through the standard input: arguments can be seen in the list of processes.
fn tell_github(name: &str, value: &str) -> Result<()> {
    let mut gh = Command::new("gh")
        .args(["secret", "set", name, "--repo", GITHUB_REPO])
        .stdin(Stdio::piped())
        .spawn()?;
    if let Some(mut input) = gh.stdin.take() {
        input.write_all(value.as_bytes())?;
    }
    let done = gh.wait()?;
    let refused = || Error::other(format!("GitHub не принял {name}"));
    done.success().then_some(()).ok_or_else(refused)
}
