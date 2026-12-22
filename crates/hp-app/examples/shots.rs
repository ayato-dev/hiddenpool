//! Pictures of every page in both themes and languages, drawn without anything on the screen:
//! `cargo run -p hp-app --example shots --features test-support -- <folder> [width height [part of the name of a scene]]`.

#[cfg(windows)]
fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let folder = args
        .next()
        .ok_or_else(|| anyhow::anyhow!("the first argument is the folder for the pictures"))?;
    let size = match (args.next(), args.next()) {
        (Some(width), Some(height)) => (width.parse()?, height.parse()?),
        _ => (1280, 800),
    };
    let wanted = args.next().unwrap_or_default();
    let data = tempfile::tempdir()?;
    hp_app::shots::take(std::path::Path::new(&folder), data.path(), size, &wanted)
}

#[cfg(not(windows))]
fn main() {}
