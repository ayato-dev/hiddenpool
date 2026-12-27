//! Where the data lives and how to find the running instance.

use std::path::{Path, PathBuf};

use hp_platform::PlatformError;
use hp_platform::instance::{current_user_id, instance_id};
use hp_platform::paths::{AppMode, RootInputs, canonical_root, resolve_data_root};
use hp_platform::pipe::pipe_name;

use crate::args::Args;

const DATA_DIR_ENV: &str = "HIDDENPOOL_DATA_DIR";

/// The data root of the application: created if needed, in its canonical spelling.
pub fn resolve_root(args: &Args) -> anyhow::Result<(PathBuf, AppMode)> {
    let (root, mode) = chosen_root(args)?;
    Ok((canonical_root(&root, true)?, mode))
}

/// The data root of the CLI client. `None` when the folder does not exist: nothing can be
/// running there, and the client must not create it.
pub fn resolve_existing_root(args: &Args) -> anyhow::Result<Option<PathBuf>> {
    let (root, _) = chosen_root(args)?;
    match canonical_root(&root, false) {
        Ok(root) => Ok(Some(root)),
        Err(PlatformError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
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
