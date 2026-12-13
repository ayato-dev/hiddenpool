//! Where the data lives and how to find the running instance.

use std::path::{Path, PathBuf};

use hp_platform::PlatformError;
use hp_platform::instance::{current_user_sid, instance_id};
use hp_platform::paths::{AppMode, RootInputs, resolve_data_root};
use hp_platform::pipe::pipe_name;

use crate::args::Args;

const DATA_DIR_ENV: &str = "HIDDENPOOL_DATA_DIR";

pub fn resolve_root(args: &Args) -> anyhow::Result<(PathBuf, AppMode)> {
    let exe = std::env::current_exe()?;
    let exe_dir = exe.parent().map_or_else(PathBuf::new, Path::to_path_buf);
    let local_app_data = directories::BaseDirs::new()
        .map(|dirs| dirs.data_local_dir().to_path_buf())
        .ok_or_else(|| anyhow::anyhow!("cannot find the local application data folder"))?;
    Ok(resolve_data_root(&RootInputs {
        data_dir_arg: args.data_dir.clone(),
        env_data_dir: std::env::var_os(DATA_DIR_ENV).map(PathBuf::from),
        exe_dir,
        local_app_data,
    }))
}

/// `\\.\pipe\hiddenpool-<inst>-ctl` of the instance that owns `data_root`.
pub fn control_pipe_name(data_root: &Path) -> Result<String, PlatformError> {
    let inst = instance_id(&current_user_sid()?, data_root);
    Ok(pipe_name(&inst, "ctl"))
}
