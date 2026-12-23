//! The icon next to the clock (01 §9.3, 07 §10). It lives on the thread of the interface; its
//! events arrive in callbacks of the library and are handled as ordinary work of GPUI.

use gpui_kit::{App, Global};
use hp_ui::Mark;
use tokio::sync::mpsc;
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use super::profiles::password;
use super::{Ui, agents, i18n, window};

/// Windows scales the picture to the size of the taskbar; three pixels for each pixel of the
/// beast stay crisp at every scale of the screen.
#[cfg(not(target_os = "macos"))]
const PICTURE: u32 = 32;
/// The menu bar of a Mac gives it 18 points, which are 36 pixels on its screens.
#[cfg(target_os = "macos")]
const PICTURE: u32 = 36;

/// On a Mac every icon of the menu bar opens its menu; on Windows the left button opens the
/// window, and the menu is on the right one.
const MENU_ON_LEFT: bool = cfg!(target_os = "macos");

const OPEN: &str = "open";
const QUIT: &str = "quit";
const LOCK: &str = "lock";
const STOP: &str = "stop";

struct Tray {
    /// Dropping it takes the icon away.
    _icon: TrayIcon,
    open: MenuItem,
    lock: MenuItem,
    stop: MenuItem,
    quit: MenuItem,
}

impl Global for Tray {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Wish {
    Open,
    Lock,
    Stop,
    Quit,
}

/// Puts the icon next to the clock. Without it closing the window quits the program.
pub fn init(cx: &mut App) {
    match build(cx) {
        Ok(tray) => cx.set_global(tray),
        Err(e) => {
            tracing::warn!(error = %e, "no icon next to the clock");
            return;
        }
    }
    listen(cx);
    let settings = Ui::global(cx).settings.clone();
    cx.observe(&settings, |_, cx| translate(cx)).detach();
    let agents = Ui::global(cx).agents.clone();
    cx.observe(&agents, |_, cx| translate(cx)).detach();
}

pub fn is_there(cx: &App) -> bool {
    cx.has_global::<Tray>()
}

/// Takes the icon away at once; Windows would keep a dead one until the pointer finds it.
pub fn remove(cx: &mut App) {
    if is_there(cx) {
        drop(cx.remove_global::<Tray>());
    }
}

fn build(cx: &App) -> Result<Tray, Box<dyn std::error::Error>> {
    let open = MenuItem::with_id(OPEN, i18n::text("tray.open", cx), true, None);
    let lock = MenuItem::with_id(LOCK, i18n::text("password.lock_all", cx), true, None);
    let quit = MenuItem::with_id(QUIT, i18n::text("tray.quit", cx), true, None);
    // Only while there is somebody to stop.
    let is_open = Ui::global(cx).agents.read(cx).is_open();
    let stop = MenuItem::with_id(STOP, i18n::text("agents.stop_all", cx), is_open, None);
    let menu = Menu::new();
    let line = PredefinedMenuItem::separator();
    menu.append_items(&[&open, &lock, &stop, &line, &quit])?;
    let icon = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(MENU_ON_LEFT)
        .with_tooltip("HiddenPool")
        .with_icon(Icon::from_rgba(Mark::rgba(PICTURE), PICTURE, PICTURE)?)
        .build()?;
    Ok(Tray {
        _icon: icon,
        open,
        lock,
        stop,
        quit,
    })
}

fn translate(cx: &mut App) {
    let (open, quit) = (i18n::text("tray.open", cx), i18n::text("tray.quit", cx));
    let lock = i18n::text("password.lock_all", cx);
    let stop = i18n::text("agents.stop_all", cx);
    let is_open = Ui::global(cx).agents.read(cx).is_open();
    if let Some(tray) = cx.try_global::<Tray>() {
        tray.stop.set_text(stop);
        tray.stop.set_enabled(is_open);
        tray.open.set_text(open);
        tray.lock.set_text(lock);
        tray.quit.set_text(quit);
    }
}

fn listen(cx: &mut App) {
    let (wishes, mut arrived) = mpsc::unbounded_channel();
    let from_menu = wishes.clone();
    let _ = MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |event: MenuEvent| {
        let wish = match event.id.as_ref() {
            OPEN => Wish::Open,
            LOCK => Wish::Lock,
            STOP => Wish::Stop,
            QUIT => Wish::Quit,
            _ => return,
        };
        // The interface is gone only while the program ends.
        let _ = from_menu.send(wish);
    })));
    TrayIconEvent::set_event_handler(Some(move |event| {
        if let TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        } = event
            && !MENU_ON_LEFT
        {
            let _ = wishes.send(Wish::Open);
        }
    }));
    cx.spawn(async move |cx| {
        while let Some(wish) = arrived.recv().await {
            cx.update(|cx| match wish {
                Wish::Open => window::show(cx),
                Wish::Lock => password::lock_all(cx),
                Wish::Stop => agents::stop_all(cx),
                Wish::Quit => super::quit(cx),
            });
        }
    })
    .detach();
}
