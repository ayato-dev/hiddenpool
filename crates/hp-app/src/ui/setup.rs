//! The window of the installer (08 §6). It asks one question and then shows how the pool wakes
//! up while the installer works in silence; a removal puts it to sleep. Everything is done by
//! the installer itself, which can do without this window: see `installer/hiddenpool.nsi`.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, AsyncApp, Bounds, Context, IntoElement, ParentElement as _,
    PathPromptOptions, QuitMode, Render, SharedString, Styled as _, Task, WeakEntity, Window,
    WindowBounds, WindowOptions, div, px, size,
};
use hp_platform::desktop;
use hp_platform::instance::InstanceLock;
use hp_ui::components::action::{Action, ActionLook};
use hp_ui::components::check::CheckRow;
use hp_ui::components::icon_button::IconButton;
use hp_ui::components::pool::Pool;
use hp_ui::components::window_bar::{self, drags_window};
use hp_ui::{Icon, TextRole, TextStyled as _, metrics, motion, tokens};

use super::{appearance, i18n};

/// The installer goes on with its own plain pages when it hears this.
const NO_WINDOW: u8 = 70;
pub const SIZE: (f32, f32) = (720., 600.);
/// What the program and its folders are called.
const NAME: &str = "HiddenPool";
const PROGRAM: &str = "hiddenpool.exe";
const UNINSTALLER: &str = "uninstall.exe";

/// One step of the pool.
const TICK: Duration = Duration::from_millis(50);
/// How often it looks whether the person has closed the program.
const LOOK: Duration = Duration::from_millis(500);
/// Nobody knows how far the installer is. So the pool wakes up quickly at first and never gets
/// beyond this before the work is over.
const ALMOST: f32 = 0.9;
/// The uninstaller goes on from a copy of itself and cannot be waited for.
const LONGEST_REMOVAL: Duration = Duration::from_secs(90);

#[derive(Debug, Clone)]
pub enum Work {
    Install { installer: PathBuf, folder: PathBuf },
    Remove { folder: PathBuf },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Asks,
    /// The program is open, and its files cannot be touched.
    Waits,
    Works,
    Done,
    Failed(u32),
}

/// `data`: the folder the program works with, when there is one already.
pub fn run(work: Work, data: Option<PathBuf>, is_hidden: bool) -> ExitCode {
    let failed = std::rc::Rc::new(std::cell::Cell::new(false));
    let report = std::rc::Rc::clone(&failed);
    let app = gpui_kit::application().with_assets(hp_ui::Icons);
    app.run(move |cx| {
        cx.set_quit_mode(QuitMode::LastWindowClosed);
        appearance::init_alone(cx);
        let opening = open(work, data, is_hidden, cx);
        cx.spawn(async move |cx| {
            if let Err(error) = opening.await {
                crate::output::err(&format!("HiddenPool: {error:#}"));
                report.set(true);
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
    });
    if failed.get() {
        ExitCode::from(NO_WINDOW)
    } else {
        ExitCode::SUCCESS
    }
}

fn open(
    work: Work,
    data: Option<PathBuf>,
    is_hidden: bool,
    cx: &mut App,
) -> Task<gpui_kit::Result<()>> {
    let bounds = Bounds::centered(None, size(px(SIZE.0), px(SIZE.1)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        is_resizable: false,
        is_minimizable: false,
        show: !is_hidden,
        focus: !is_hidden,
        ..window_bar::window_options()
    };
    let opening = gpui_kit::open_window(options, cx, |window, cx| {
        let setup = cx.new(|_| Setup::new(work, data));
        let asked = setup.downgrade();
        // Half an installation is no use to anybody.
        window.on_window_should_close(cx, move |_, cx| {
            asked
                .read_with(cx, |setup, _| setup.stage != Stage::Works)
                .unwrap_or(true)
        });
        setup
    });
    cx.spawn(async move |_| opening.await.map(|_| ()))
}

pub struct Setup {
    work: Work,
    data: Option<PathBuf>,
    stage: Stage,
    /// The program is in this folder already.
    is_update: bool,
    /// A removal takes the profiles and the settings too.
    with_data: bool,
    /// How far it seems to be, from 0 to 1.
    progress: f32,
    /// The code the installer has ended with.
    ended: Option<u32>,
    problem: Option<SharedString>,
    working: Task<()>,
}

impl Setup {
    fn new(work: Work, data: Option<PathBuf>) -> Self {
        let mut setup = Self {
            work,
            data,
            stage: Stage::Asks,
            is_update: false,
            with_data: false,
            progress: 0.,
            ended: None,
            problem: None,
            working: Task::ready(()),
        };
        setup.look_at_the_folder();
        setup
    }

    fn folder(&self) -> &Path {
        match &self.work {
            Work::Install { folder, .. } | Work::Remove { folder } => folder,
        }
    }

    fn look_at_the_folder(&mut self) {
        self.is_update = self.folder().join(PROGRAM).exists();
    }

    fn is_removal(&self) -> bool {
        matches!(self.work, Work::Remove { .. })
    }

    /// What to start, and with what.
    fn command(&self) -> (PathBuf, Vec<OsString>) {
        match &self.work {
            Work::Install { installer, folder } => (
                installer.clone(),
                vec!["/S".into(), "/FOLDER".into(), folder.into()],
            ),
            Work::Remove { folder } => {
                let mut arguments = vec!["/S".into()];
                arguments.extend(self.with_data.then(|| "/REMOVEDATA".into()));
                (folder.join(UNINSTALLER), arguments)
            }
        }
    }

    fn begin(&mut self, cx: &mut Context<Self>) {
        if matches!(self.stage, Stage::Waits | Stage::Works) {
            return;
        }
        self.progress = 0.;
        self.ended = None;
        self.problem = None;
        let (program, arguments) = self.command();
        let (data, is_removal) = (self.data.clone(), self.is_removal());
        self.working = cx.spawn(async move |this, cx| {
            while is_in_use(data.as_deref()) {
                if turn(&this, Stage::Waits, cx).is_err() {
                    return;
                }
                cx.background_executor().timer(LOOK).await;
            }
            if turn(&this, Stage::Works, cx).is_err() {
                return;
            }
            let timer = cx.background_executor().clone();
            let work = cx.background_spawn(async move {
                let code = match desktop::run(&program, &arguments) {
                    Ok(code) => code,
                    Err(error) => {
                        crate::output::err(&format!("HiddenPool: {error}"));
                        return 1;
                    }
                };
                let mut waited = Duration::ZERO;
                while is_removal && code == 0 && program.exists() {
                    if waited > LONGEST_REMOVAL {
                        return 1;
                    }
                    timer.timer(LOOK).await;
                    waited += LOOK;
                }
                code
            });
            let told = this.clone();
            let ending = cx.spawn(async move |cx| {
                let code = work.await;
                let _ = told.update(cx, |this, _| this.ended = Some(code));
            });
            while matches!(this.update(cx, Self::step), Ok(true)) {
                cx.background_executor().timer(TICK).await;
            }
            ending.await;
        });
        cx.notify();
    }

    /// Moves the pool on. `false`: it has come to its end.
    fn step(&mut self, cx: &mut Context<Self>) -> bool {
        cx.notify();
        match self.ended {
            None => self.progress += (ALMOST - self.progress) * 0.05,
            Some(0) if self.progress < 1. => self.progress = (self.progress + 0.05).min(1.),
            Some(0) => {
                self.stage = Stage::Done;
                return false;
            }
            Some(code) => {
                self.stage = Stage::Failed(code);
                return false;
            }
        }
        true
    }

    /// How many of the beasts are awake.
    fn awake(&self) -> f32 {
        if self.is_removal() {
            1. - self.progress
        } else {
            self.progress
        }
    }

    fn choose_folder(window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            // No answer: the person has closed the window of Windows.
            if let Ok(Ok(Some(folders))) = chosen.await
                && let Some(folder) = folders.into_iter().next()
            {
                let _ = this.update(cx, |this, cx| this.take_folder(&folder, cx));
            }
        })
        .detach();
    }

    fn take_folder(&mut self, chosen: &Path, cx: &mut Context<Self>) {
        cx.notify();
        let chosen = own_folder(chosen);
        if self.data.iter().any(|data| chosen.starts_with(data)) {
            self.problem = Some(i18n::text("setup.folder_taken", cx));
            return;
        }
        self.problem = None;
        if let Work::Install { folder, .. } = &mut self.work {
            *folder = chosen;
        }
        self.look_at_the_folder();
    }

    fn start_program(&self, window: &mut Window) {
        if let Err(error) = desktop::launch(&self.folder().join(PROGRAM), &[]) {
            crate::output::err(&format!("HiddenPool: {error}"));
        }
        window.remove_window();
    }

    /// The words of this stage: a heading and what follows from it.
    fn words(&self, cx: &App) -> (SharedString, SharedString) {
        let part = if self.is_removal() {
            "removal"
        } else {
            "setup"
        };
        let key = match self.stage {
            Stage::Asks if self.is_update && !self.is_removal() => "update",
            Stage::Asks => "asks",
            Stage::Waits => "waits",
            Stage::Works => "works",
            Stage::Done if self.is_removal() && self.data_stay_behind() => "partly",
            Stage::Done => "done",
            Stage::Failed(_) => "failed",
        };
        let title = i18n::text(&format!("{part}.{key}.title"), cx);
        let text = format!("{part}.{key}.text");
        let text = match self.stage {
            Stage::Failed(code) => i18n::text_with(&text, "code", &code.to_string(), cx),
            _ => i18n::text(&text, cx),
        };
        (title, text)
    }

    /// The person wanted them to go, and a browser that is still open holds some of them.
    fn data_stay_behind(&self) -> bool {
        self.with_data && self.data.as_ref().is_some_and(|data| data.exists())
    }

    /// The one thing to press now.
    fn press(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.stage {
            Stage::Asks | Stage::Failed(_) => self.begin(cx),
            Stage::Done if self.is_removal() => window.remove_window(),
            Stage::Done => self.start_program(window),
            Stage::Waits | Stage::Works => {}
        }
    }

    fn main_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let key = match (self.stage, self.is_removal()) {
            (Stage::Waits | Stage::Works, _) => return None,
            (Stage::Asks, false) if self.is_update => "setup.update.yes",
            (Stage::Asks, false) => "setup.asks.yes",
            (Stage::Asks, true) => "removal.asks.yes",
            (Stage::Done, false) => "setup.done.yes",
            (Stage::Done, true) => "removal.done.yes",
            (Stage::Failed(_), _) => "setup.again",
        };
        let this = cx.entity();
        let label = i18n::text(key, cx);
        let button = Action::new("setup-main", label, ActionLook::Main, move |window, cx| {
            this.update(cx, |this, cx| this.press(window, cx));
        });
        Some(
            div()
                .flex()
                .w(px(320.))
                .child(button.wide())
                .into_any_element(),
        )
    }

    /// Where the program goes, or what goes with it.
    fn choice(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.stage != Stage::Asks {
            return None;
        }
        let this = cx.entity();
        if self.is_removal() {
            let label = i18n::text("removal.with_data", cx);
            let change = move |is_on, _: &mut Window, cx: &mut App| {
                this.update(cx, |this, cx| {
                    this.with_data = is_on;
                    cx.notify();
                });
            };
            let tick = CheckRow::new("setup-with-data", label.clone(), self.with_data, change)
                .child(div().text_role(TextRole::Body).child(label));
            return Some(div().w(px(520.)).child(tick).into_any_element());
        }
        let t = tokens(cx);
        let other = Action::new(
            "setup-folder",
            i18n::text("setup.other_folder", cx),
            ActionLook::Quiet,
            move |window, cx| this.update(cx, |_, cx| Self::choose_folder(window, cx)),
        );
        let line = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_role(TextRole::Small)
                    .text_color(t.text.tertiary)
                    .child(self.folder().display().to_string()),
            )
            .child(other.small());
        let problem = self.problem.clone().map(|problem| {
            div()
                .pt(px(6.))
                .text_role(TextRole::Small)
                .text_color(t.signal.fg)
                .child(problem)
        });
        Some(
            div()
                .w(px(560.))
                .child(line)
                .children(problem)
                .into_any_element(),
        )
    }

    /// For pictures: how it looks at some moment.
    #[cfg(feature = "test-support")]
    pub fn pretend(work: Work, moment: &str) -> Self {
        let mut setup = Self::new(work, None);
        match moment {
            "works" => (setup.stage, setup.progress) = (Stage::Works, 0.55),
            "waits" => setup.stage = Stage::Waits,
            "done" => (setup.stage, setup.progress) = (Stage::Done, 1.),
            "failed" => (setup.stage, setup.progress) = (Stage::Failed(2), 0.4),
            _ => {}
        }
        setup
    }
}

/// Goes on to `stage`. An error: the window is closed.
fn turn(this: &WeakEntity<Setup>, stage: Stage, cx: &mut AsyncApp) -> gpui_kit::Result<()> {
    this.update(cx, |this, cx| {
        if this.stage != stage {
            this.stage = stage;
            cx.notify();
        }
    })
}

/// Whether the program works with these data right now.
fn is_in_use(data: Option<&Path>) -> bool {
    data.is_some_and(|data| matches!(InstanceLock::try_acquire(data), Ok(None)))
}

/// The uninstaller deletes the folder of the program, so nothing else may lie there.
fn own_folder(chosen: &Path) -> PathBuf {
    if chosen.file_name().is_some_and(|name| name == NAME) {
        chosen.to_path_buf()
    } else {
        chosen.join(NAME)
    }
}

impl Render for Setup {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let (title, text) = self.words(cx);
        let close = (self.stage != Stage::Works).then(|| {
            let name = i18n::text("window.close", cx);
            let close = IconButton::new("setup-close", Icon::Close, name, |window, _| {
                window.remove_window();
            });
            div()
                .absolute()
                .top(px(14.))
                .right(px(14.))
                .child(close.small().last())
        });
        let version = concat!("HiddenPool ", env!("CARGO_PKG_VERSION"));
        // The words change with the stage, and the new ones rise to their place.
        let stage = format!("setup-{:?}", std::mem::discriminant(&self.stage));
        let words = div()
            .flex()
            .flex_col()
            .items_center()
            .child(div().text_role(TextRole::Title).child(title))
            .child(
                div()
                    .max_w(px(500.))
                    .mt(px(8.))
                    .text_center()
                    .text_role(TextRole::Body)
                    .text_color(t.text.secondary)
                    .child(text),
            );
        let words = motion::arrive(words, SharedString::from(stage), window, cx);
        let island = div()
            .relative()
            .flex()
            .flex_1()
            .flex_col()
            .items_center()
            // Not in the middle: the pool would jump with every change of the words.
            .pt(px(76.))
            .gap(px(28.))
            .rounded(metrics::RADIUS_ISLAND)
            .bg(t.bg.island)
            .child(
                drags_window(div())
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(px(64.)),
            )
            .child(Pool::new(self.awake()))
            .child(words)
            .children(self.choice(cx))
            .children(self.main_button(cx))
            .when(self.stage == Stage::Asks, |this| {
                this.child(
                    div()
                        .absolute()
                        .bottom(px(16.))
                        .text_role(TextRole::Caption)
                        .text_color(t.text.tertiary)
                        .child(version),
                )
            })
            .children(close);
        div()
            .size_full()
            .flex()
            .p(metrics::GAP)
            .bg(t.bg.ground)
            .text_color(t.text.primary)
            .child(island)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn install(folder: &str) -> Setup {
        let work = Work::Install {
            installer: r"C:\new\setup.exe".into(),
            folder: folder.into(),
        };
        Setup::new(work, Some(r"C:\data\HiddenPool".into()))
    }

    #[test]
    fn the_installer_hears_what_the_person_has_chosen() {
        let setup = install(r"C:\my programs\HiddenPool");
        let (program, arguments) = setup.command();
        assert_eq!(program, Path::new(r"C:\new\setup.exe"));
        assert_eq!(arguments, ["/S", "/FOLDER", r"C:\my programs\HiddenPool"]);

        let work = Work::Remove {
            folder: r"C:\p".into(),
        };
        let mut removal = Setup::new(work, None);
        assert_eq!(removal.command().1, ["/S"]);
        removal.with_data = true;
        assert_eq!(removal.command().1, ["/S", "/REMOVEDATA"]);
        assert_eq!(removal.command().0, Path::new(r"C:\p\uninstall.exe"));
    }

    #[test]
    fn the_program_gets_a_folder_of_its_own() {
        let own = |folder: &str| own_folder(Path::new(folder));
        assert_eq!(own(r"D:\Games"), Path::new(r"D:\Games\HiddenPool"));
        assert_eq!(own(r"D:\HiddenPool"), Path::new(r"D:\HiddenPool"));
    }
}
