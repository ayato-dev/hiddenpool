//! Where the data lives and how to find the running instance.

use std::ffi::OsString;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use hp_platform::PlatformError;
use hp_platform::instance::{current_user_id, instance_id};
use hp_platform::paths::{AppMode, RootInputs, StartupProblem, canonical_root, resolve_data_root};
use hp_platform::pipe::pipe_name;

use crate::args::Args;
use crate::start_error::StartError;

const DATA_DIR_ENV: &str = "HIDDENPOOL_DATA_DIR";

/// The data root of the application: created if needed, in its canonical spelling.
pub fn resolve_root(args: &Args) -> Result<(PathBuf, AppMode), StartError> {
    let (root, mode) = chosen_root(args)?;
    match canonical_root(&root, true) {
        Ok(data) => Ok((data, mode)),
        // It belongs to another account, perhaps one of the computer the disk was in before.
        Err(PlatformError::Io(e)) if e.kind() == ErrorKind::PermissionDenied => {
            Err(StartupProblem::NotWritable(root).into())
        }
        Err(e) => Err(anyhow::Error::from(e).into()),
    }
}

/// The folder with the data for another start of the program, if it would not find them by itself. It
/// may begin in another folder and with another environment than this one.
pub fn folder_for_others(args: &Args) -> anyhow::Result<Option<PathBuf>> {
    let (data, mode) = resolve_root(args)?;
    Ok(mode.chosen_folder(&data).map(Path::to_path_buf))
}

/// What to start the program with so that it works with the same data.
pub fn data_arguments(args: &Args) -> anyhow::Result<Vec<OsString>> {
    let folder = folder_for_others(args)?.into_iter();
    let folder = folder.map(PathBuf::into_os_string);
    let arguments = folder.flat_map(hp_platform::paths::data_dir_arguments);
    Ok(arguments.collect())
}

/// The data root of the CLI client. `None` when the folder does not exist: nothing can be
/// running there, and the client must not create it.
pub fn resolve_existing_root(args: &Args) -> anyhow::Result<Option<PathBuf>> {
    let (root, _) = chosen_root(args)?;
    match canonical_root(&root, false) {
        Ok(root) => Ok(Some(root)),
        Err(PlatformError::Io(e)) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// Whether the data lie where the program puts them by itself. Then nothing else lies there.
pub fn is_usual_root(data: &Path) -> anyhow::Result<bool> {
    let (usual, _) = resolve_data_root(&inputs()?);
    Ok(canonical_root(&usual, false).is_ok_and(|usual| usual == data))
}

/// Where the data lie, or are going to lie after the first start.
pub fn chosen_root(args: &Args) -> anyhow::Result<(PathBuf, AppMode)> {
    Ok(resolve_data_root(&RootInputs {
        data_dir_arg: args.data_dir.clone(),
        env_data_dir: std::env::var_os(DATA_DIR_ENV).map(PathBuf::from),
        ..inputs()?
    }))
}

/// Where the program is and where its data would be, if nobody has chosen anything.
fn inputs() -> anyhow::Result<RootInputs> {
    let exe = std::env::current_exe()?;
    let exe_dir = exe.parent().map_or_else(PathBuf::new, Path::to_path_buf);
    let local_app_data = directories::BaseDirs::new()
        .map(|dirs| dirs.data_local_dir().to_path_buf())
        .ok_or_else(|| anyhow::anyhow!("cannot find the local application data folder"))?;
    Ok(RootInputs {
        data_dir_arg: None,
        env_data_dir: None,
        exe_dir,
        local_app_data,
    })
}

/// Tells two folders with data from each other, and two people of one computer.
pub fn instance_of(data_root: &Path) -> Result<String, PlatformError> {
    Ok(instance_id(&current_user_id()?, data_root))
}

/// `\\.\pipe\hiddenpool-<inst>-ctl` of the instance that owns `data_root`.
pub fn control_pipe_name(data_root: &Path) -> Result<String, PlatformError> {
    Ok(pipe_name(&instance_of(data_root)?, "ctl"))
}

/// Where agents come in through `hiddenpool mcp`.
pub fn mcp_pipe_name(data_root: &Path) -> Result<String, PlatformError> {
    Ok(pipe_name(&instance_of(data_root)?, "mcp"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn a_folder_of_somebody_else_is_told_from_other_troubles() {
        use std::os::unix::fs::PermissionsExt as _;
        let theirs = tempfile::tempdir().unwrap();
        let access = |mode| {
            let access = std::fs::Permissions::from_mode(mode);
            std::fs::set_permissions(theirs.path(), access).unwrap();
        };
        access(0o000);
        // The administrator of the computer may do everything.
        let is_closed = std::fs::read_dir(theirs.path()).is_err();
        let found = resolve_root(&Args {
            background: false,
            data_dir: Some(theirs.path().join("data")),
            command: None,
        });
        access(0o700);
        let is_told = matches!(
            found,
            Err(StartError::Folder(StartupProblem::NotWritable(_)))
        );
        assert_eq!(is_told, is_closed);
    }

    /// A Mac starts a program in the root of the disk, wherever this one was started.
    #[test]
    fn another_start_is_told_the_whole_path_of_the_data() {
        let folder = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let args = Args {
            background: false,
            data_dir: folder.path().file_name().map(PathBuf::from),
            command: None,
        };
        let whole = canonical_root(folder.path(), false).unwrap();
        assert!(whole.is_absolute());
        let wanted: [OsString; 2] = ["--data-dir".into(), whole.into()];
        assert_eq!(data_arguments(&args).unwrap(), wanted);
    }
}
