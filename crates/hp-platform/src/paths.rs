//! Data root selection (08 §1.3) and the checks that run before the database is opened.

use std::path::{Path, PathBuf};

use hp_domain::settings::FileSettings;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppMode {
    Installed,
    Portable,
    CustomDir,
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

impl DataRoots {
    /// Empty `paths.*` keys of `settings.toml` mean "inside the data root".
    #[must_use]
    pub fn from(data: PathBuf, mode: AppMode, file: &FileSettings) -> Self {
        let profiles = if file.paths.profiles_dir.is_empty() {
            data.join("profiles")
        } else {
            PathBuf::from(&file.paths.profiles_dir)
        };
        let components = if file.paths.components_dir.is_empty() {
            data.clone()
        } else {
            PathBuf::from(&file.paths.components_dir)
        };
        Self {
            data,
            profiles,
            components,
            mode,
        }
    }
}

/// A reason to refuse to start; the text is shown in a message box (08 §1.3).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StartupProblem {
    #[error(
        "Нет доступа на запись в папку {}. Проверьте права или запустите HiddenPool из другой папки.",
        .0.display()
    )]
    NotWritable(PathBuf),
    #[error(
        "База не может лежать на сетевом диске {}: SQLite в режиме WAL там работает ненадёжно. Укажите локальную папку.",
        .0.display()
    )]
    NetworkDrive(PathBuf),
    #[error(
        "Похоже, HiddenPool запущен прямо из zip-архива. Распакуйте архив целиком в постоянную папку и запустите оттуда, иначе данные пропадут."
    )]
    PortableFromTemp,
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
    if is_remote(&roots.data) {
        return Err(StartupProblem::NetworkDrive(roots.data.clone()));
    }
    if !is_writable(&roots.data) {
        return Err(StartupProblem::NotWritable(roots.data.clone()));
    }
    Ok(())
}

/// Windows paths are case-insensitive and `Path::starts_with` is not.
fn starts_with_ignore_case(path: &Path, base: &Path) -> bool {
    let lower = |p: &Path| PathBuf::from(p.to_string_lossy().to_lowercase());
    lower(path).starts_with(lower(base))
}

fn is_writable(dir: &Path) -> bool {
    if std::fs::create_dir_all(dir).is_err() {
        return false;
    }
    let probe = dir.join(format!(".write-test-{}", std::process::id()));
    let ok = std::fs::write(&probe, b"").is_ok();
    // A leftover probe is harmless, so a failed removal does not change the verdict.
    let _ = std::fs::remove_file(&probe);
    ok
}

fn is_remote(path: &Path) -> bool {
    if is_unc(path) {
        return true;
    }
    #[cfg(windows)]
    {
        crate::sys::windows::drive_is_remote(path)
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// `\\server\share` paths; `\\?\C:\` and `\\.\` device prefixes are local.
fn is_unc(path: &Path) -> bool {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\") {
        return rest.len() >= 4 && rest[..4].eq_ignore_ascii_case("unc\\");
    }
    text.starts_with(r"\\") && !text.starts_with(r"\\.\")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unc_detection() {
        assert!(is_unc(Path::new(r"\\server\share\x")));
        assert!(is_unc(Path::new(r"\\?\UNC\server\share")));
        assert!(!is_unc(Path::new(r"\\?\C:\x")));
        assert!(!is_unc(Path::new(r"C:\x")));
    }
}
