//! What the browsers of versions up to 0.2.2 have left outside the folders of their profiles.

use std::io;
use std::path::Path;

/// Deletes the menus of the taskbar that Firefox has filled with visited sites. Those of other
/// programs stay. `engines`: the folder with the browsers.
#[cfg(windows)]
pub fn sweep(engines: &Path, _profiles: &Path) -> io::Result<()> {
    let Some(data) = std::env::var_os("APPDATA") else {
        return Ok(());
    };
    let menus = Path::new(&data).join(r"Microsoft\Windows\Recent\CustomDestinations");
    sweep_menus(&menus, engines)
}

/// Such a file has links to its program, with the whole path.
#[cfg(windows)]
fn sweep_menus(menus: &Path, engines: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt as _;

    let engines: Vec<u8> = engines
        .as_os_str()
        .encode_wide()
        .flat_map(u16::to_le_bytes)
        .collect();
    let entries = match std::fs::read_dir(menus) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        entries => entries?,
    };
    for entry in entries {
        let path = entry?.path();
        let is_ours = |data: Vec<u8>| data.windows(engines.len()).any(|part| part == engines);
        if std::fs::read(&path).is_ok_and(is_ours) {
            std::fs::remove_file(path)?;
        }
    }
    Ok(())
}

/// Deletes the caches Chromium has kept apart from its data. `profiles`: the folder with the data of
/// the profiles.
#[cfg(target_os = "macos")]
pub fn sweep(_engines: &Path, profiles: &Path) -> io::Result<()> {
    let apart = crate::paths::caches_apart(profiles);
    apart.map_or(Ok(()), |caches| crate::files::remove_folder(&caches))
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn only_the_menus_of_our_browsers_go() {
        let folder = tempfile::tempdir().unwrap();
        let wide = |text: &str| -> Vec<u8> {
            let text = format!("x{text}");
            text.encode_utf16()
                .flat_map(u16::to_le_bytes)
                .skip(1)
                .collect()
        };
        let engines = Path::new(r"C:\Users\Имя\AppData\Local\HiddenPool\engines");
        let ours = folder.path().join("a.customDestinations-ms");
        let other = folder.path().join("b.customDestinations-ms");
        let program = engines.join(r"camoucat\159\camoufox.exe");
        std::fs::write(&ours, wide(program.to_str().unwrap())).unwrap();
        std::fs::write(
            &other,
            wide(r"C:\Program Files\Mozilla Firefox\firefox.exe"),
        )
        .unwrap();
        sweep_menus(folder.path(), engines).unwrap();
        assert!(!ours.exists());
        assert!(other.exists());
        sweep_menus(&folder.path().join("missing"), engines).unwrap();
    }
}
