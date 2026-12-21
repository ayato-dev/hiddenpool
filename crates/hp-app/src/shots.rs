//! Takes pictures of the real interface on a fresh core. The window stays hidden: GPUI draws
//! it straight into memory.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::AsyncApp;
use hp_core::{AppEnv, load_file_settings};
use hp_domain::SystemClock;
use hp_domain::settings::{FileSettings, Language, Theme};
use hp_platform::paths::{AppMode, DataRoots};

use crate::app::{Running, start_core};
use crate::ui::stage::{self, Scene};
use crate::ui::{self, Start, StartupNotes};

/// Enough frames for the core to answer and for every animation to end.
const FRAMES: u8 = 6;
const FRAME: Duration = Duration::from_millis(60);

/// Writes one PNG for each scene, theme and language into `folder`. `data` is an empty folder
/// for the core.
pub fn take(folder: &Path, data: &Path, size: (u16, u16)) -> anyhow::Result<()> {
    std::fs::create_dir_all(folder)?;
    let settings_path = data.join("settings.toml");
    let env = AppEnv {
        exe: std::env::current_exe()?,
        roots: DataRoots::from(
            data.to_path_buf(),
            AppMode::Portable,
            &FileSettings::default(),
        ),
        version: env!("CARGO_PKG_VERSION"),
        commit: env!("HP_COMMIT"),
        built_at: None,
    };
    let runtime = tokio::runtime::Runtime::new()?;
    let loaded = load_file_settings(&settings_path, &SystemClock);
    let Running {
        core, activations, ..
    } = runtime
        .block_on(start_core(
            env.clone(),
            settings_path,
            loaded,
            Arc::new(SystemClock),
        ))
        .map_err(|stop| anyhow::anyhow!(stop.text))?;
    let start = Start {
        runtime: runtime.handle().clone(),
        settings: runtime.block_on(core.settings().view()),
        shutdown: core.shutdown_signal().clone(),
        core: Arc::new(core),
        activations,
        env,
        notes: StartupNotes::default(),
        background: true,
        headless: true,
    };
    let folder = folder.to_path_buf();
    ui::run_and(start, move |cx| {
        cx.spawn(async move |cx| {
            if let Err(e) = shoot_all(&folder, size, cx).await {
                crate::output::err(&format!("{e:#}"));
            }
            cx.update(ui::quit);
        })
        .detach();
    })?;
    Ok(())
}

/// Lets what has just changed play to its end.
async fn settle(cx: &mut AsyncApp) {
    for _ in 0..FRAMES {
        cx.update(stage::draw);
        cx.background_executor().timer(FRAME).await;
    }
}

async fn shoot_all(folder: &Path, size: (u16, u16), cx: &mut AsyncApp) -> anyhow::Result<()> {
    let (width, height) = size;
    cx.update(stage::open_window).await?;
    cx.update(|cx| stage::resize(width.into(), height.into(), cx));
    for (theme, theme_name) in [(Theme::Light, "light"), (Theme::Dark, "dark")] {
        for (language, language_name) in [(Language::Ru, "ru"), (Language::En, "en")] {
            cx.update(|cx| stage::choose(theme, language, cx));
            for scene in Scene::all() {
                cx.update(|cx| stage::show(scene, cx));
                settle(cx).await;
                let scene = scene.name();
                let path = folder.join(format!(
                    "{scene}-{theme_name}-{language_name}-{width}x{height}.png"
                ));
                cx.update(|cx| stage::save_picture(&path, cx))?;
                cx.update(stage::clear);
                settle(cx).await;
            }
        }
    }
    Ok(())
}
