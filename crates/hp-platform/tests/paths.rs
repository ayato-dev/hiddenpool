use std::path::{Path, PathBuf};

use hp_domain::settings::FileSettings;
use hp_platform::paths::{
    AppMode, DataRoots, RootInputs, StartupProblem, resolve_data_root, startup_checks,
};

struct Inputs(RootInputs);

fn inputs() -> Inputs {
    Inputs(RootInputs {
        data_dir_arg: None,
        env_data_dir: None,
        exe_dir: PathBuf::from("Z:\\no-such-exe-dir"),
        local_app_data: PathBuf::from("C:\\Users\\Test\\AppData\\Local"),
    })
}

impl Inputs {
    fn with_env(mut self, p: &str) -> Self {
        self.0.env_data_dir = Some(p.into());
        self
    }
    fn with_exe_dir(mut self, p: &Path) -> RootInputs {
        self.0.exe_dir = p.to_path_buf();
        self.0
    }
    fn with_local_app_data(mut self, p: &str) -> RootInputs {
        self.0.local_app_data = p.into();
        self.0
    }
}

#[test]
fn data_dir_argument_wins() {
    let mut i = inputs().with_env("E:\\hp").0;
    i.data_dir_arg = Some("D:\\hp".into());
    assert_eq!(
        resolve_data_root(&i),
        (PathBuf::from("D:\\hp"), AppMode::CustomDir)
    );
}

#[test]
fn env_beats_portable_flag() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("portable.flag"), b"").unwrap();
    let mut i = inputs().with_env("E:\\hp").0;
    i.exe_dir = dir.path().to_path_buf();
    assert_eq!(
        resolve_data_root(&i),
        (PathBuf::from("E:\\hp"), AppMode::CustomDir)
    );
}

#[test]
fn portable_flag_puts_data_next_to_exe() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("portable.flag"), b"").unwrap();
    let i = inputs().with_exe_dir(dir.path());
    assert_eq!(
        resolve_data_root(&i),
        (dir.path().join("data"), AppMode::Portable)
    );
}

#[test]
fn default_is_local_app_data_with_cyrillic_user() {
    let i = inputs().with_local_app_data("C:\\Users\\Иван Петров\\AppData\\Local");
    assert_eq!(
        resolve_data_root(&i),
        (
            PathBuf::from("C:\\Users\\Иван Петров\\AppData\\Local\\HiddenPool"),
            AppMode::Installed
        )
    );
}

#[test]
fn empty_paths_keys_stay_inside_data_root() {
    let r = DataRoots::from("C:\\d".into(), AppMode::Installed, &FileSettings::default());
    assert_eq!(r.profiles, PathBuf::from("C:\\d\\profiles"));
    assert_eq!(r.components, PathBuf::from("C:\\d"));
}

#[test]
fn moved_paths_keys_are_used() {
    let mut file = FileSettings::default();
    file.paths.profiles_dir = "D:\\p".into();
    file.paths.components_dir = "D:\\c".into();
    let r = DataRoots::from("C:\\d".into(), AppMode::Installed, &file);
    assert_eq!(r.profiles, PathBuf::from("D:\\p"));
    assert_eq!(r.components, PathBuf::from("D:\\c"));
}

fn roots_in(data: &Path, mode: AppMode) -> DataRoots {
    DataRoots::from(data.to_path_buf(), mode, &FileSettings::default())
}

#[test]
fn portable_exe_inside_temp_is_rejected() {
    let temp = tempfile::tempdir().unwrap();
    let r = roots_in(temp.path(), AppMode::Portable);
    assert_eq!(
        startup_checks(&r, &temp.path().join("x"), temp.path()),
        Err(StartupProblem::PortableFromTemp)
    );
}

#[test]
fn portable_temp_check_ignores_case() {
    let temp = tempfile::tempdir().unwrap();
    let r = roots_in(temp.path(), AppMode::Portable);
    let upper = PathBuf::from(temp.path().to_string_lossy().to_uppercase());
    assert_eq!(
        startup_checks(&r, &upper.join("x"), temp.path()),
        Err(StartupProblem::PortableFromTemp)
    );
}

#[test]
fn writable_local_root_passes_and_is_created() {
    let temp = tempfile::tempdir().unwrap();
    let data = temp.path().join("new dir").join("Иван");
    let r = roots_in(&data, AppMode::Installed);
    assert_eq!(
        startup_checks(&r, Path::new("C:\\app"), Path::new("C:\\t")),
        Ok(())
    );
    assert!(data.is_dir());
}

#[test]
fn unwritable_root_is_reported() {
    let temp = tempfile::tempdir().unwrap();
    let file = temp.path().join("a-file");
    std::fs::write(&file, b"").unwrap();
    // A directory cannot be created below a regular file.
    let r = roots_in(&file.join("data"), AppMode::Installed);
    assert_eq!(
        startup_checks(&r, Path::new("C:\\app"), Path::new("C:\\t")),
        Err(StartupProblem::NotWritable(file.join("data")))
    );
}

#[test]
fn unc_root_is_a_network_drive() {
    let r = roots_in(Path::new(r"\\server\share\hp"), AppMode::CustomDir);
    assert_eq!(
        startup_checks(&r, Path::new("C:\\app"), Path::new("C:\\t")),
        Err(StartupProblem::NetworkDrive(PathBuf::from(
            r"\\server\share\hp"
        )))
    );
}
