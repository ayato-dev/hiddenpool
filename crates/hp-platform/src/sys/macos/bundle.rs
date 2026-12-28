//! A program under another name and with another icon. The Dock shows a program as the bundle around it
//! says, and nobody can tell it anything else from outside. So a browser gets a copy of its bundle for
//! each profile. The copy shares its files with the original on the disk, and its one large file in
//! memory too.

use std::ffi::CString;
use std::io;
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};

use objc2::available;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::AnyObject;
use objc2_foundation::{
    NSError, NSMutableDictionary, NSNumber, NSString, NSURL, NSURLIsExcludedFromBackupKey,
    ns_string,
};

use crate::PlatformError;

/// What the system starts in a copy, whatever the person clicks at: a program that does nothing. Without
/// our arguments the one inside would be a browser without a proxy, under the name of a profile. A key
/// that forbids the start would do too, but the Dock crosses the icon out for it.
const NOTHING: &str = "nothing";

/// Whether programs work from copies here. Their helpers may load the large file only by the name it has
/// in the copy, and nobody has tried yet whether macOS 13 and 14 tell the names of one file apart.
#[must_use]
pub fn can_clone() -> bool {
    available!(macos = 15.0)
}

/// Makes a copy of `app` in the `folder`, which the system knows by this `name` and by the icon in
/// `icns`, and tells where it is. `heaviest`: the largest file of `app`. Fails on a disk that cannot
/// share files: a real copy would take gigabytes. What has been made until then stays.
pub fn clone_as(
    app: &Path,
    folder: &Path,
    name: &str,
    icns: &[u8],
    heaviest: &Path,
) -> Result<PathBuf, PlatformError> {
    let clone = folder.join(file_name(name));
    share(app, &clone)?;
    let contents = clone.join("Contents");
    let icon = rename(&contents.join("Info.plist"), name)?;
    std::fs::write(contents.join("Resources").join(icon), icns)?;
    std::fs::copy("/usr/bin/true", contents.join("MacOS").join(NOTHING))?;
    // As a file of its own it would lie in memory once for every copy, and be read anew by each.
    let heavy = clone.join(heaviest.strip_prefix(app).map_err(io::Error::other)?);
    std::fs::remove_file(&heavy)?;
    std::fs::hard_link(heaviest, &heavy)?;
    Ok(clone)
}

/// The same files at another place, until somebody changes them there.
fn share(from: &Path, to: &Path) -> Result<(), PlatformError> {
    let path = |path: &Path| CString::new(path.as_os_str().as_bytes());
    let (from, to) = (
        path(from).map_err(io::Error::from)?,
        path(to).map_err(io::Error::from)?,
    );
    // SAFETY: both paths end with a zero and outlive the call.
    if unsafe { libc::clonefile(from.as_ptr(), to.as_ptr(), 0) } != 0 {
        return Err(super::process::last_error("clonefile"));
    }
    Ok(())
}

/// What the Dock shows under the pointer. A colon in the name of a file stands for a slash there.
fn file_name(name: &str) -> String {
    /// The longest name of a file, without the ending.
    const MOST: usize = 255 - ".app".len();
    let mut file = name.replace(':', "\u{a789}").replace('/', ":");
    if file.starts_with('.') {
        // It would be hidden.
        file.insert(0, '_');
    }
    file.truncate(file.floor_char_boundary(MOST));
    file + ".app"
}

/// Writes the `name` into the description of a bundle and answers with the file of its icon. The menu
/// at the top of the screen goes on naming the browser.
fn rename(description: &Path, name: &str) -> Result<PathBuf, PlatformError> {
    /// The first one leads to an icon elsewhere. With the others the system would offer the copy for
    /// links and files.
    const UNWANTED: [&str; 3] = [
        "CFBundleIconName",
        "CFBundleURLTypes",
        "CFBundleDocumentTypes",
    ];
    let place = url(description);
    autoreleasepool(|_| {
        // SAFETY: the words of a description are texts, and its values are only looked at with care.
        let values: Option<Retained<NSMutableDictionary<NSString, AnyObject>>> =
            unsafe { NSMutableDictionary::dictionaryWithContentsOfURL(&place) };
        let values = values.ok_or_else(|| unreadable("it is no list of values"))?;
        let icon = values.objectForKey(ns_string!("CFBundleIconFile"));
        let icon = icon.and_then(|icon| Some(icon.downcast_ref::<NSString>()?.to_string()));
        let mut icon = PathBuf::from(icon.ok_or_else(|| unreadable("it names no icon"))?);
        if icon.extension().is_none() {
            icon.set_extension("icns");
        }
        values.insert(ns_string!("CFBundleDisplayName"), &NSString::from_str(name));
        values.insert(ns_string!("CFBundleExecutable"), ns_string!(NOTHING));
        for key in UNWANTED {
            values.removeObjectForKey(&NSString::from_str(key));
        }
        // SAFETY: everything in it has come out of such a file, but for one text.
        unsafe { values.writeToURL_error(&place) }.map_err(|e| failed("writeToURL", &e))?;
        Ok(icon)
    })
}

/// Keeps a folder out of the copies the system makes of the disk.
pub fn leave_out_of_backups(folder: &Path) -> Result<(), PlatformError> {
    let yes = NSNumber::new_bool(true);
    // SAFETY: this key takes a yes or a no.
    unsafe { url(folder).setResourceValue_forKey_error(Some(&yes), NSURLIsExcludedFromBackupKey) }
        .map_err(|e| failed("NSURLIsExcludedFromBackupKey", &e))
}

fn url(path: &Path) -> Retained<NSURL> {
    NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()))
}

fn unreadable(message: &str) -> PlatformError {
    PlatformError::Os {
        call: "Info.plist",
        message: message.to_owned(),
    }
}

fn failed(call: &'static str, error: &NSError) -> PlatformError {
    PlatformError::Os {
        call,
        message: error.localizedDescription().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::MetadataExt as _;

    use super::*;
    use crate::sys::macos::ram;

    const DESCRIPTION: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>browser</string>
<key>CFBundleName</key><string>Browser</string>
<key>CFBundleDisplayName</key><string>Browser</string>
<key>CFBundleIconFile</key><string>app</string>
<key>CFBundleIconName</key><string>AppIcon</string>
<key>CFBundleURLTypes</key><array><dict/></array>
<key>CFBundleDocumentTypes</key><array><dict/></array>
<key>LSRequiresNativeExecution</key><true/>
</dict></plist>"#;
    const HEAVY: &str = "Contents/Frameworks/Heavy";

    fn app(folder: &Path) -> PathBuf {
        let app = folder.join("Browser.app");
        for (file, content) in [
            ("Contents/Info.plist", DESCRIPTION),
            ("Contents/MacOS/browser", "program"),
            ("Contents/Resources/app.icns", "its own icon"),
            (HEAVY, "heavy"),
        ] {
            let file = app.join(file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, content).unwrap();
        }
        app
    }

    fn clone(app: &Path, name: &str) -> Result<PathBuf, PlatformError> {
        let folder = tempfile::tempdir_in(app.parent().unwrap()).unwrap().keep();
        clone_as(app, &folder, name, b"icon", &app.join(HEAVY))
    }

    fn read(app: &Path, file: &str) -> String {
        std::fs::read_to_string(app.join(file)).unwrap()
    }

    #[test]
    fn a_copy_has_another_name_and_icon_and_the_original_stays_as_it_was() {
        let folder = tempfile::tempdir().unwrap();
        let app = app(folder.path());
        let clone = clone(&app, "Магазин 12").unwrap();
        assert!(clone.ends_with("Магазин 12.app"), "{}", clone.display());
        assert_eq!(read(&clone, "Contents/MacOS/browser"), "program");
        assert_eq!(read(&clone, "Contents/Resources/app.icns"), "icon");
        let described = read(&clone, "Contents/Info.plist");
        let says = |text: &str| described.contains(text);
        assert!(says("<string>Магазин 12</string>"), "{described}");
        // The bar at the top of the screen, and what is not asked about.
        assert!(says("<string>Browser</string>") && says("LSRequiresNativeExecution"));
        assert!(!says("IconName") && !says("URLTypes") && !says("DocumentTypes"));
        assert!(says("<string>nothing</string>") && !says("<string>browser</string>"));
        let nothing = clone.join("Contents/MacOS/nothing").metadata().unwrap();
        assert_eq!(nothing.mode() & 0o111, 0o111);

        assert_eq!(read(&app, "Contents/Info.plist"), DESCRIPTION);
        assert_eq!(read(&app, "Contents/Resources/app.icns"), "its own icon");
        let number = |app: &Path| app.join(HEAVY).metadata().unwrap().ino();
        assert_eq!(number(&clone), number(&app));
        std::fs::remove_dir_all(&clone).unwrap();
        assert_eq!(read(&app, HEAVY), "heavy");
    }

    #[test]
    fn a_copy_can_have_every_name_of_a_profile() {
        let folder = tempfile::tempdir().unwrap();
        let app = app(folder.path());
        for (name, file) in [
            ("a/b", "a:b.app"),
            ("12:30", "12\u{a789}30.app"),
            (".hidden", "_.hidden.app"),
            (r#"<"x" & \y>"#, r#"<"x" & \y>.app"#),
        ] {
            assert!(clone(&app, name).unwrap().ends_with(file), "{name}");
        }
        // The longest name of a profile, and one of the widest letters.
        for name in ["Щ".repeat(100), "\u{1f98a}".repeat(100)] {
            let clone = clone(&app, &name).unwrap();
            let file = clone.file_stem().unwrap().to_str().unwrap();
            assert!(name.starts_with(file) && file.len() > 190, "{file}");
        }
    }

    #[test]
    fn a_disk_that_cannot_share_files_makes_no_copy() {
        let folder = tempfile::tempdir().unwrap();
        let disk = folder.path().join("disk");
        std::fs::create_dir(&disk).unwrap();
        ram::cover(&disk).unwrap();
        let here = clone_as(&app(&disk), &disk, "Shop", b"", &disk.join(HEAVY));
        let elsewhere = app(folder.path());
        let there = clone_as(&elsewhere, &disk, "Shop", b"", &elsewhere.join(HEAVY));
        ram::uncover(&disk).unwrap();
        assert!(here.is_err() && there.is_err());
    }

    #[test]
    fn a_folder_is_left_out_of_backups() {
        let folder = tempfile::tempdir().unwrap();
        leave_out_of_backups(folder.path()).unwrap();
        let mark = "com.apple.metadata:com_apple_backup_excludeItem";
        let name = CString::new(mark).unwrap();
        let path = CString::new(folder.path().as_os_str().as_bytes()).unwrap();
        // SAFETY: both texts end with a zero; without a buffer the call only tells the length.
        let length =
            unsafe { libc::getxattr(path.as_ptr(), name.as_ptr(), std::ptr::null_mut(), 0, 0, 0) };
        assert!(length > 0);
        assert!(leave_out_of_backups(&folder.path().join("missing")).is_err());
    }
}
