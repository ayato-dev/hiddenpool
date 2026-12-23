//! What only a program for the Mac has: a menu at the top of the screen and a place in the Dock.

use gpui_kit::component::input::{Copy, Cut, Paste, Redo, SelectAll, Undo};
use gpui_kit::{
    Action, App, Application, GraphicalEnvironment, Menu, MenuItem, OsAction, SharedString,
    WindowingRequest,
};
use hp_platform::event_loop::{self, QuitRequest};

use super::actions::{
    CloseWindow, HideOthers, HideProgram, MinimizeWindow, OpenAbout, OpenSettings, Quit,
};
use super::section::Section;
use super::settings_screen::{Part, show_part};
use super::{Ui, i18n, window};

/// Before the program starts. One that shows no window yet stays out of the Dock.
pub fn prepare(app: Application, has_window: bool) -> Application {
    // The person presses the icon in the Dock while there is no window.
    app.on_reopen(window::show);
    if has_window {
        app
    } else {
        app.with_windowing(WindowingRequest::Headless)
    }
}

/// Call once the event loop runs.
pub fn follow_the_system(cx: &App) {
    let app = cx.to_async();
    event_loop::on_quit_request(move |request| {
        app.update(|cx| match request {
            QuitRequest::Person => super::quit(cx),
            // The browsers are asked to close as well; a question would only keep the Mac on.
            QuitRequest::System => Ui::global(cx).core.quit(),
        });
    });
}

/// The menu, in the language of the program.
pub fn init(cx: &mut App) {
    listen(cx);
    write_menu(cx);
    let settings = Ui::global(cx).settings.clone();
    cx.observe(&settings, |_, cx| write_menu(cx)).detach();
}

/// Puts the program into the Dock, if it is not there, and in front of the others.
pub fn come_forward(cx: &mut App) {
    if Ui::global(cx).headless {
        return;
    }
    // Refuses when it is there already.
    drop(cx.request_windowing(WindowingRequest::Windowed(GraphicalEnvironment::detect())));
    cx.activate(true);
}

/// These work without a window too. With one, its own handlers come first.
fn listen(cx: &mut App) {
    cx.on_action(|_: &Quit, cx| super::quit(cx));
    cx.on_action(|_: &OpenSettings, cx| open(Section::Settings, cx));
    cx.on_action(|_: &OpenAbout, cx| {
        show_part(Part::About, cx);
        open(Section::Settings, cx);
    });
    cx.on_action(|_: &HideProgram, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    // The window itself is busy with the keys that have led here.
    cx.on_action(|_: &CloseWindow, cx| cx.defer(window::close));
    cx.on_action(|_: &MinimizeWindow, cx| {
        cx.defer(|cx| {
            window::with_window(cx, |window, _| window.minimize_window());
        });
    });
}

fn open(section: Section, cx: &mut App) {
    Ui::global(cx).section.clone().update(cx, |open, cx| {
        *open = section;
        cx.notify();
    });
    cx.defer(window::show);
}

fn write_menu(cx: &mut App) {
    let menus = menus(cx);
    cx.set_menus(menus);
}

fn menus(cx: &App) -> Vec<Menu> {
    let text = |key: &str| -> SharedString { i18n::text(key, cx) };
    let edit = |key: &str, action: Box<dyn Action>, meaning: OsAction| MenuItem::Action {
        name: text(key),
        action,
        os_action: Some(meaning),
        checked: false,
        disabled: false,
    };
    vec![
        Menu::new("HiddenPool").items([
            MenuItem::action(text("menu.about"), OpenAbout),
            MenuItem::separator(),
            MenuItem::action(text("menu.settings"), OpenSettings),
            MenuItem::separator(),
            MenuItem::action(text("menu.hide"), HideProgram),
            MenuItem::action(text("menu.hide_others"), HideOthers),
            MenuItem::separator(),
            MenuItem::action(text("shortcuts.quit"), Quit),
        ]),
        Menu::new(text("menu.edit")).items([
            edit("menu.undo", Box::new(Undo), OsAction::Undo),
            edit("menu.redo", Box::new(Redo), OsAction::Redo),
            MenuItem::separator(),
            edit("menu.cut", Box::new(Cut), OsAction::Cut),
            edit("menu.copy", Box::new(Copy), OsAction::Copy),
            edit("menu.paste", Box::new(Paste), OsAction::Paste),
            edit("menu.select_all", Box::new(SelectAll), OsAction::SelectAll),
        ]),
        Menu::new(text("menu.window")).items([
            MenuItem::action(text("window.minimize"), MinimizeWindow),
            MenuItem::action(text("window.close"), CloseWindow),
        ]),
    ]
}
