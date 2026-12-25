//! Takes pictures of the real interface on a fresh core. The window stays hidden: GPUI draws
//! it straight into memory.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::AsyncApp;
use hp_core::{AppEnv, Core, load_file_settings};
use hp_domain::command::{Caller, Command, CommandBus as _, Envelope, Reply};
use hp_domain::identity::DeviceKind;
use hp_domain::profile::EngineId;
use hp_domain::settings::{FileSettings, Language, Theme};
use hp_domain::{ProfileId, RequestId, SystemClock};
use hp_platform::paths::{AppMode, DataRoots};
use hp_store::Store;
use serde_json::{Value, json};

use crate::app::{Running, start_core};
use crate::ui::stage::{self, Scene};
use crate::ui::{self, Start, StartupNotes};

/// Enough frames for the core to answer and for every animation to end.
const FRAMES: u8 = 7;
const FRAME: Duration = Duration::from_millis(60);
/// The same for the windows without the core: a wave has to go through the whole pool.
const FRAMES_BESIDE: u8 = 25;

/// Writes one PNG for each scene, theme and language into `folder`; only those with `wanted` in
/// their names, such as `profiles-light-ru`. `data` is an empty folder for the core.
pub fn take(folder: &Path, data: &Path, size: (u16, u16), wanted: &str) -> anyhow::Result<()> {
    let wanted = wanted.to_owned();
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
    } = runtime.block_on(start_core(
        env.clone(),
        settings_path,
        loaded,
        Arc::new(SystemClock),
    ))?;
    let checked = runtime.block_on(fill(&core))?;
    // Some of the programs with agents are on this computer.
    for program in [
        ".claude",
        ".cursor",
        ".codex",
        ".gemini/antigravity",
        ".config/opencode",
    ] {
        std::fs::create_dir_all(data.join("home").join(program))?;
    }
    runtime.block_on(pretend_check(data, checked))?;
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
            if let Err(e) = shoot_all(&folder, size, &wanted, cx).await {
                crate::output::err(&format!("{e:#}"));
            }
            cx.update(ui::quit);
        })
        .detach();
    })?;
    Ok(())
}

/// A page has seen something else than it should, and could not find out everything.
async fn pretend_check(data: &Path, profile: Value) -> anyhow::Result<()> {
    let profile: ProfileId = serde_json::from_value(profile)?;
    let check = json!({ "checked_at": 0, "findings": [
        { "aspect": "browser", "outcome": "fine" },
        { "aspect": "time_zone", "outcome": "wrong", "expected": "Europe/Berlin", "actual": "Asia/Tokyo" },
        { "aspect": "calls", "outcome": "wrong", "expected": "198.51.100.7", "actual": "192.168.1.20" },
        { "aspect": "worker", "outcome": "unknown" },
    ] });
    let identities = Store::open(data, Arc::new(SystemClock)).await?.identities();
    let (identity, _) = identities.get(profile).await?;
    let check = serde_json::from_value(check)?;
    Ok(identities.note_check(profile, identity, check).await?)
}

/// Something to look at: a few groups with profiles in them. Answers with the one to pretend a check for.
async fn fill(core: &Core) -> anyhow::Result<Value> {
    let ask = async |name: &str, params: Value| -> anyhow::Result<Value> {
        let envelope = Envelope {
            request_id: RequestId::new(),
            command: Command::from_json(name, params, &Caller::Ui)?,
            caller: Caller::Ui,
            confirmed: true,
        };
        match core.dispatch(envelope).await? {
            Reply::Done(value) => Ok(value),
            Reply::Started(_) => Ok(Value::Null),
        }
    };
    // Without passwords: those would need a key in the credentials of Windows.
    let list = "198.51.100.4:8000\nsocks5://198.51.100.5:1080#Берлин 1\n\
        socks5://198.51.100.6:1080#Берлин 2\nhttp://198.51.100.7:80#Варшава\n\
        https://198.51.100.8:443#Лондон\nsocks5://198.51.100.9:1080#Нью-Йорк\n\
        socks4://198.51.100.10:1080#Старый\nhttp://198.51.100.11:80#Токио\n";
    let imported = ask("route_import", json!({ "text": list })).await?;
    let routes: Vec<Value> = (0..8)
        .map(|ix| imported["lines"][ix]["route_id"].clone())
        .collect();
    ask(
        "route_create",
        json!({ "name": "Цепочка", "kind": "chain", "hops": [routes[1], routes[3]] }),
    )
    .await?;
    let stages = ask("stage_list", json!({})).await?;
    let mut checked = Value::Null;
    for (ix, (group, color, name, count, shape)) in [
        ("Реклама", "orange", "ads-us", 5, None),
        ("Магазин", "blue", "shop-de", 12, Some("cart")),
        ("Почта", "green", "mail", 3, Some("mail")),
    ]
    .into_iter()
    .enumerate()
    {
        let group = ask("group_create", json!({ "name": group, "color": color })).await?;
        let picture = shape.map(|shape| json!({ "shape": shape, "color": color }));
        let engine = [EngineId::CAMOUCAT, EngineId::ALIASMODE, EngineId::ALIASMODE][ix].clone();
        let device = [DeviceKind::Mac, DeviceKind::Android, DeviceKind::Windows][ix];
        let device = device.nearest(&engine);
        let created = ask(
            "profile_create",
            json!({
                "name": name, "count": count, "engine": engine, "device": device,
                "group_id": group["id"],
                "stage_id": stages[ix]["id"], "tags": ["прогрев", "2026"], "pinned": ix == 2,
                "picture": picture, "note": "Вход по паролю, код приходит на почту.",
                "route_ids": if ix == 2 { &routes[..0] } else { &routes[1..6] },
            }),
        )
        .await?;
        if ix == 2 {
            checked = created["profiles"][0]["id"].clone();
        }
    }
    let loose = ask(
        "profile_create",
        json!({ "name": "Почта Иван", "engine": "aliasmode" }),
    )
    .await?;
    let extra = ask(
        "profile_create",
        json!({ "name": "old-shop", "engine": "aliasmode" }),
    )
    .await?;
    let ids = [&loose, &extra].map(|answer| answer["profiles"][0]["id"].clone());
    ask("profile_trash", json!({ "profile_ids": [ids[1]] })).await?;
    Ok(checked)
}

/// Lets what has just changed play to its end.
async fn settle(cx: &mut AsyncApp) {
    for _ in 0..FRAMES {
        cx.update(stage::draw);
        cx.background_executor().timer(FRAME).await;
    }
}

/// The windows that live without the core: that of the installer, and the ground of the disk image
/// for a Mac, which is the same in every language and has one theme.
async fn shoot_beside(
    folder: &Path,
    wanted: &str,
    (theme, language): (&str, &str),
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    let mut windows = Vec::new();
    #[cfg(windows)]
    for (is_removal, name) in [(false, "setup"), (true, "removal")] {
        for moment in ["asks", "waits", "works-30", "works-70", "done", "failed"] {
            let name = format!("{name}-{moment}-{theme}-{language}");
            if name.contains(wanted) {
                let opening = cx.update(|cx| stage::open_setup(moment, is_removal, cx));
                windows.push((name, opening.await?));
            }
        }
    }
    for (picks, name) in [(false, "broken-asks"), (true, "broken-picks")] {
        let name = format!("{name}-{theme}-{language}");
        if name.contains(wanted)
            && let Some(opening) = cx.update(|cx| stage::open_broken(picks, cx))
        {
            windows.push((name, opening.await?));
        }
    }
    for (scale, name) in [(1., "disk-picture"), (2., "disk-picture@2x")] {
        if (theme, language) == ("light", "en") && !wanted.is_empty() && name.contains(wanted) {
            let opening = cx.update(|cx| stage::open_disk_picture(scale, cx));
            windows.push((name.to_owned(), opening.await?));
        }
    }
    for (name, window) in windows {
        for _ in 0..FRAMES_BESIDE {
            cx.update(|cx| stage::draw_beside(window, cx));
            cx.background_executor().timer(FRAME).await;
        }
        let path = folder.join(format!("{name}.png"));
        cx.update(|cx| stage::save_beside(window, &path, cx))?;
    }
    Ok(())
}

async fn shoot_all(
    folder: &Path,
    size: (u16, u16),
    wanted: &str,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    let (width, height) = size;
    cx.update(stage::open_window).await?;
    cx.update(|cx| stage::resize(width.into(), height.into(), cx));
    for (theme, theme_name) in [(Theme::Light, "light"), (Theme::Dark, "dark")] {
        for (language, language_name) in [(Language::Ru, "ru"), (Language::En, "en")] {
            cx.update(|cx| stage::choose(theme, language, cx));
            // The lists come from the core; keys pressed before that find no rows.
            settle(cx).await;
            shoot_beside(folder, wanted, (theme_name, language_name), cx).await?;
            for scene in Scene::all() {
                let name = format!("{}-{theme_name}-{language_name}", scene.name());
                if !name.contains(wanted) {
                    continue;
                }
                cx.update(|cx| stage::show(scene, cx));
                settle(cx).await;
                let path = folder.join(format!("{name}-{width}x{height}.png"));
                cx.update(|cx| stage::save_picture(&path, cx))?;
                cx.update(stage::clear);
                settle(cx).await;
            }
        }
    }
    Ok(())
}
