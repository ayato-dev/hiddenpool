//! Data root selection (08 §1.3) and the checks that run before the database is opened.

use std::path::{Path, PathBuf};

use crate::PlatformError;

/// Windows takes the rest of such a path as it is written.
const VERBATIM: &str = r"\\?\";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppMode {
    Installed,
    Portable,
    CustomDir,
}

impl AppMode {
    /// The folder with the `data`, if another start of the program has to be told of it: by itself
    /// it would look for them elsewhere.
    #[must_use]
    pub fn chosen_folder(self, data: &Path) -> Option<&Path> {
        (self == Self::CustomDir).then_some(data)
    }
}

/// What tells another start of the program that its data are in this folder.
pub fn data_dir_arguments<T: From<&'static str>>(folder: T) -> [T; 2] {
    ["--data-dir".into(), folder]
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataRoots {
    pub data: PathBuf,
    pub profiles: PathBuf,
    pub components: PathBuf,
    pub mode: AppMode,
}

/// Everything the root choice depends on, so the rules can be tested without touching the
/// environment.
#[derive(Debug, Clone)]
pub struct RootInputs {
    pub data_dir_arg: Option<PathBuf>,
    pub env_data_dir: Option<PathBuf>,
    pub exe_dir: PathBuf,
    pub local_app_data: PathBuf,
}

/// First matching rule wins: `--data-dir`, `HIDDENPOOL_DATA_DIR`, `portable.flag`, default.
#[must_use]
pub fn resolve_data_root(inputs: &RootInputs) -> (PathBuf, AppMode) {
    if let Some(dir) = &inputs.data_dir_arg {
        return (dir.clone(), AppMode::CustomDir);
    }
    if let Some(dir) = &inputs.env_data_dir {
        return (dir.clone(), AppMode::CustomDir);
    }
    if inputs.exe_dir.join("portable.flag").is_file() {
        return (inputs.exe_dir.join("data"), AppMode::Portable);
    }
    (inputs.local_app_data.join("HiddenPool"), AppMode::Installed)
}

/// The one spelling of a data root that the lock, the pipe names and the roots are built from
/// (08 §1.5): absolute, symlinks and 8.3 names resolved, without the `\\?\` verbatim prefix.
/// `create` makes the folder first (the application); without it a missing folder is a
/// `NotFound` error (the CLI client must not touch the disk).
pub fn canonical_root(path: &Path, create: bool) -> Result<PathBuf, PlatformError> {
    if create {
        std::fs::create_dir_all(path)?;
    }
    Ok(strip_verbatim(&std::fs::canonicalize(path)?))
}

/// The server and what is on it, when the `rest` of a verbatim path begins with `UNC\`.
fn verbatim_share(rest: &str) -> Option<&str> {
    let (kind, share) = rest.split_at_checked(4)?;
    kind.eq_ignore_ascii_case(r"UNC\").then_some(share)
}

/// `\\?\C:\x` becomes `C:\x` and `\\?\UNC\s\x` becomes `\\s\x`; anything else is kept.
pub(crate) fn strip_verbatim(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(VERBATIM) {
        if let Some(share) = verbatim_share(rest) {
            return PathBuf::from(format!(r"\\{share}"));
        }
        let mut chars = rest.chars();
        if let (Some(drive), Some(':')) = (chars.next(), chars.next())
            && drive.is_ascii_alphabetic()
        {
            return PathBuf::from(rest);
        }
    }
    path.to_path_buf()
}

impl DataRoots {
    #[must_use]
    pub fn new(data: PathBuf, mode: AppMode) -> Self {
        Self {
            profiles: data.join("profiles"),
            components: data.clone(),
            data,
            mode,
        }
    }

    #[must_use]
    pub fn logs(&self) -> PathBuf {
        self.data.join("logs")
    }

    /// Of the network processes, the name of the route first.
    #[must_use]
    pub fn worker_logs(&self) -> PathBuf {
        self.logs().join("workers")
    }

    #[must_use]
    pub fn crash_reports(&self) -> PathBuf {
        self.logs().join("crash")
    }
}

/// Where Chromium keeps the caches of data in `~/Library/Application Support` on a Mac: apart from
/// them, in `~/Library/Caches`. There they outlive the profile, and no password covers them.
/// `None`: it keeps them with the data.
#[cfg(target_os = "macos")]
#[must_use]
pub fn caches_apart(data: &Path) -> Option<PathBuf> {
    let library = std::env::home_dir()?.join("Library");
    let inside = data.strip_prefix(library.join("Application Support"));
    Some(library.join("Caches").join(inside.ok()?))
}

/// The same folder by another name, for which Chromium keeps the caches with the data.
#[cfg(target_os = "macos")]
#[must_use]
pub fn with_its_caches(data: &Path) -> PathBuf {
    /// Everything that is not of the system itself lies on this volume, and shows through at `/`.
    const VOLUME: &str = "/System/Volumes/Data";
    let Ok(rest) = data.strip_prefix("/") else {
        return data.to_path_buf();
    };
    let same = Path::new(VOLUME).join(rest);
    if caches_apart(data).is_some() && same.exists() {
        same
    } else {
        data.to_path_buf()
    }
}

/// A reason to refuse to start; the text is shown in a message box (08 §1.3).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StartupProblem {
    #[error(
        "the folder {} is not writable",
        .0.display()
    )]
    NotWritable(PathBuf),
    #[error(
        "{} is on a network drive, where SQLite in WAL mode is not reliable",
        .0.display()
    )]
    NetworkDrive(PathBuf),
    #[error("a portable copy runs from the temporary folder")]
    PortableFromTemp,
    /// On a Mac: straight from the image it was downloaded in, or from the hidden place the
    /// system runs a downloaded program from until the person has moved it.
    #[error("the program has not been moved to a folder of its own")]
    NotMoved,
}

/// Checks that must pass before the database is opened.
pub fn startup_checks(
    roots: &DataRoots,
    exe_dir: &Path,
    temp_dir: &Path,
) -> Result<(), StartupProblem> {
    if roots.mode == AppMode::Portable && starts_with_ignore_case(exe_dir, temp_dir) {
        return Err(StartupProblem::PortableFromTemp);
    }
    if crate::sys::system::is_not_moved(exe_dir) {
        return Err(StartupProblem::NotMoved);
    }
    if is_remote(&roots.data) {
        return Err(StartupProblem::NetworkDrive(roots.data.clone()));
    }
    if !is_writable(&roots.data) {
        return Err(StartupProblem::NotWritable(roots.data.clone()));
    }
    Ok(())
}

/// Windows paths are case-insensitive and `Path::starts_with` is not.
#[must_use]
pub fn starts_with_ignore_case(path: &Path, base: &Path) -> bool {
    let lower = |p: &Path| PathBuf::from(p.to_string_lossy().to_lowercase());
    lower(path).starts_with(lower(base))
}

/// How the name of the file begins that [`is_writable`] writes. A crash may leave it behind.
pub const WRITE_TEST: &str = ".write-test-";

/// Whether files can be put there. Creates the folder.
#[must_use]
pub fn is_writable(dir: &Path) -> bool {
    if std::fs::create_dir_all(dir).is_err() {
        return false;
    }
    let probe = dir.join(format!("{WRITE_TEST}{}", std::process::id()));
    let ok = std::fs::write(&probe, b"").is_ok();
    // A leftover probe is harmless, so a failed removal does not change the verdict.
    let _ = std::fs::remove_file(&probe);
    ok
}

fn is_remote(path: &Path) -> bool {
    is_unc(path) || crate::sys::system::drive_is_remote(path)
}

/// `\\server\share` paths; `\\?\C:\` and `\\.\` device prefixes are local.
fn is_unc(path: &Path) -> bool {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(VERBATIM) {
        return verbatim_share(rest).is_some();
    }
    text.starts_with(r"\\") && !text.starts_with(r"\\.\")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verbatim_prefix_is_stripped_only_where_it_is_safe() {
        assert_eq!(
            strip_verbatim(Path::new(r"\\?\C:\x\y")),
            Path::new(r"C:\x\y")
        );
        assert_eq!(
            strip_verbatim(Path::new(r"\\?\UNC\srv\share")),
            Path::new(r"\\srv\share")
        );
        assert_eq!(
            strip_verbatim(Path::new(r"\\?\Volume{1}\x")),
            Path::new(r"\\?\Volume{1}\x")
        );
        assert_eq!(strip_verbatim(Path::new(r"C:\x")), Path::new(r"C:\x"));
        assert_eq!(
            strip_verbatim(Path::new(r"\\?\D:\Данные")),
            Path::new(r"D:\Данные")
        );
    }

    #[test]
    fn different_spellings_of_one_folder_give_one_root() {
        let dir = tempfile::tempdir().unwrap();
        let plain = canonical_root(dir.path(), true).unwrap();
        let trailing = canonical_root(&dir.path().join(""), true).unwrap();
        let dotted = canonical_root(&dir.path().join("."), false).unwrap();
        let forward = canonical_root(
            Path::new(&dir.path().to_string_lossy().replace('\\', "/")),
            true,
        )
        .unwrap();
        assert_eq!(plain, trailing);
        assert_eq!(plain, forward);
        assert_eq!(plain, dotted);
        assert!(!plain.to_string_lossy().starts_with(r"\\?\"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn caches_stay_with_the_data_of_the_browser() {
        use std::os::unix::fs::MetadataExt as _;

        let library = std::env::home_dir().unwrap().join("Library");
        let folder = tempfile::tempdir_in(library.join("Application Support")).unwrap();
        let data = folder.path().join("a profile");
        std::fs::create_dir(&data).unwrap();
        let name = folder.path().file_name().unwrap();
        let apart = library.join("Caches").join(name).join("a profile");
        assert_eq!(caches_apart(&data), Some(apart));
        let same = with_its_caches(&data);
        assert_eq!(caches_apart(&same), None);
        let number = |path: &Path| std::fs::metadata(path).unwrap().ino();
        assert_eq!(number(&same), number(&data));
        // Elsewhere nobody parts them.
        let elsewhere = Path::new("/Volumes/Work/HiddenPool");
        assert_eq!(caches_apart(elsewhere), None);
        assert_eq!(with_its_caches(elsewhere), elsewhere);
    }

    #[test]
    fn a_missing_folder_is_not_created_without_asking() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("nope");
        let err = canonical_root(&missing, false).unwrap_err();
        assert!(matches!(&err, PlatformError::Io(e) if e.kind() == std::io::ErrorKind::NotFound));
        assert!(!missing.exists());
        assert!(canonical_root(&missing, true).is_ok());
        assert!(missing.is_dir());
    }

    #[test]
    fn unc_detection() {
        assert!(is_unc(Path::new(r"\\server\share\x")));
        assert!(is_unc(Path::new(r"\\?\UNC\server\share")));
        assert!(!is_unc(Path::new(r"\\?\C:\x")));
        assert!(!is_unc(Path::new(r"\\?\D:\Данные")));
        assert!(!is_unc(Path::new(r"C:\x")));
    }
}
