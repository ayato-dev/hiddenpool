//! What the interface needs to know about the person's Mac.

use std::cell::RefCell;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use objc2::AllocAnyThread as _;
use objc2::rc::Retained;
use objc2_app_kit::NSSound;
use objc2_foundation::{
    NSBundle, NSData, NSFileManager, NSLocale, NSString, NSURL, NSUserDefaults,
};

use crate::PlatformError;

/// The language the person has put first in the settings of the system, as a tag such as
/// `ru-RU`.
#[must_use]
pub fn ui_language() -> Option<String> {
    let first = NSLocale::preferredLanguages().firstObject()?;
    Some(first.to_string())
}

/// Plays a sound held in memory as a WAV file, without waiting for its end. A new sound cuts
/// off the previous one.
pub fn play_sound(wav: &'static [u8]) {
    thread_local! {
        /// A sound that nobody holds falls silent.
        static PLAYS: RefCell<Option<Retained<NSSound>>> = const { RefCell::new(None) };
    }
    let sound = NSSound::initWithData(NSSound::alloc(), &NSData::with_bytes(wav));
    if let Some(before) = PLAYS.replace(sound.clone()) {
        before.stop();
    }
    if !sound.is_some_and(|sound| sound.play()) {
        tracing::debug!("the sound was not played");
    }
}

/// Starts a program the way Finder does: on its own, not as a part of this process. Shows
/// nothing itself; a failure is for the caller to report.
pub fn launch(program: &Path, arguments: &[OsString]) -> Result<(), PlatformError> {
    program.metadata()?;
    let mut command = match bundle_of(program) {
        Some(bundle) => {
            // Only so does the system treat it as an application: with its name, its place in
            // the Dock and its own permissions.
            let mut open = command("/usr/bin/open".as_ref());
            open.arg("-n").arg(bundle).arg("--args");
            open
        }
        None => command(program),
    };
    let mut child = command
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    if bundle_of(program).is_some() {
        let ended = child.wait()?;
        if !ended.success() {
            return Err(PlatformError::Os {
                call: "open",
                message: ended.to_string(),
            });
        }
    }
    Ok(())
}

/// A program in a group of its own: Ctrl+C in a terminal is not for it.
#[allow(
    clippy::disallowed_methods,
    reason = "a program that is not followed has no job"
)]
fn command(program: &Path) -> Command {
    use std::os::unix::process::CommandExt as _;
    let mut command = Command::new(program);
    command.process_group(0);
    command
}

/// `X.app` for `X.app/Contents/MacOS/x`.
#[must_use]
pub fn bundle_of(program: &Path) -> Option<PathBuf> {
    let contents = program.parent()?.parent()?;
    let bundle = contents.parent()?;
    let is_bundle = contents.ends_with("Contents")
        && bundle.extension().is_some_and(|kind| kind == "app")
        && contents.join("Info.plist").is_file();
    is_bundle.then(|| bundle.to_path_buf())
}

/// A file that comes with the program: in its bundle, or beside it when there is none.
#[must_use]
pub fn beside(program: &Path, name: &str) -> PathBuf {
    match bundle_of(program) {
        Some(bundle) => bundle.join("Contents").join("Resources").join(name),
        None => program.with_file_name(name),
    }
}

/// The person can take it back from there.
pub fn to_trash(path: &Path) -> Result<(), PlatformError> {
    let place = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
    NSFileManager::defaultManager()
        .trashItemAtURL_resultingItemURL_error(&place, None)
        .map_err(|error| PlatformError::Os {
            call: "trashItemAtURL",
            message: error.localizedDescription().to_string(),
        })
}

/// Erases what the system has noted for this program in `~/Library/Preferences`. Nothing of the
/// person is there.
pub fn forget_notes() {
    if let Some(name) = NSBundle::mainBundle().bundleIdentifier() {
        NSUserDefaults::standardUserDefaults().removePersistentDomainForName(&name);
    }
}

/// Nothing to do: the system itself brings a program to the front when the person opens it a
/// second time.
pub fn hand_over_foreground() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mac_tells_its_language() {
        let language = ui_language().unwrap();
        assert!(language.len() >= 2, "{language}");
    }

    #[test]
    fn an_application_is_told_from_a_plain_program() {
        let folder = tempfile::tempdir().unwrap();
        let bundle = folder.path().join("Some.app");
        let program = bundle.join("Contents").join("MacOS").join("some");
        std::fs::create_dir_all(program.parent().unwrap()).unwrap();
        assert_eq!(bundle_of(&program), None);
        assert_eq!(
            beside(&program, "LICENSE"),
            program.with_file_name("LICENSE")
        );
        std::fs::write(bundle.join("Contents").join("Info.plist"), "").unwrap();
        let license = beside(&program, "LICENSE");
        assert_eq!(license, bundle.join("Contents/Resources/LICENSE"));
        assert_eq!(bundle_of(&program), Some(bundle));
        assert_eq!(bundle_of(Path::new("/bin/sh")), None);
    }

    #[test]
    fn a_missing_program_is_reported() {
        let missing = Path::new("/definitely/missing/hiddenpool");
        let error = launch(missing, &[]).unwrap_err();
        assert!(matches!(error, PlatformError::Io(_)), "{error}");
    }
}
