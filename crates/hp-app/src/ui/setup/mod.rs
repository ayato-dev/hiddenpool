//! The window of the installer (08 §6). It asks one question and then shows how far the work is;
//! the beasts of the pool wake up meanwhile, and a removal puts them to sleep. Everything is done
//! by the installer itself, in silence. It can do without this window: see
//! `installer/hiddenpool.nsi`.

mod unpacked;
mod view;
mod words;

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use gpui_kit::{
    App, AppContext as _, AsyncApp, BackgroundExecutor, Bounds, Context, PathPromptOptions,
    QuitMode, SharedString, Task, WeakEntity, Window, WindowBounds, WindowOptions, px, size,
};
use hp_platform::desktop;
use hp_platform::instance::InstanceLock;
use hp_platform::paths::starts_with_ignore_case;
use hp_ui::components::pool::Mood;
use hp_ui::components::swap::Swap;
use hp_ui::components::window_bar;

use self::unpacked::Unpacked;
use self::words::{Text, Words};
use super::{appearance, i18n};
use crate::uninstall::{self, UNINSTALLER};

/// The installer goes on with its own plain pages when it hears this.
const NO_WINDOW: u8 = 70;
pub const SIZE: (f32, f32) = (720., 600.);
/// What the program and its folders are called.
const NAME: &str = "HiddenPool";
const PROGRAM: &str = "hiddenpool.exe";

/// How often the window looks how far the work is.
const TICK: Duration = Duration::from_millis(50);
/// The progress goes no further than this in one tick, so that a quick computer shows it too:
/// the whole way takes less than a second.
const STEP: f32 = 1. / 16.;
/// Nobody knows how far a removal is. So the beasts fall asleep quickly at first, and the last
/// of them wait until the work is over.
const ALMOST: f32 = 0.9;
const CREEP: f32 = 0.05;
/// How often it looks whether the person has closed the program.
const LOOK: Duration = Duration::from_millis(500);
/// The uninstaller goes on from a copy of itself and cannot be waited for.
const LONGEST_REMOVAL: Duration = Duration::from_secs(90);

#[derive(Debug, Clone)]
pub enum Work {
    Install {
        installer: PathBuf,
        folder: PathBuf,
        /// How many bytes the installer is going to write, if it has told.
        size: Option<u64>,
    },
    Remove {
        folder: PathBuf,
    },
}

/// Where the program keeps its data.
#[derive(Debug, Clone)]
pub struct DataFolder {
    pub path: PathBuf,
    /// Otherwise the first start is going to make it.
    pub is_there: bool,
}

impl Work {
    fn folder(&self) -> &Path {
        match self {
            Self::Install { folder, .. } | Self::Remove { folder } => folder,
        }
    }

    /// What to start, and with what. `with_data`: a removal takes them too.
    fn command(&self, with_data: bool) -> (PathBuf, Vec<OsString>) {
        match self {
            Self::Install {
                installer, folder, ..
            } => (
                installer.clone(),
                vec!["/S".into(), "/FOLDER".into(), folder.into()],
            ),
            Self::Remove { folder } => {
                let mut arguments = vec!["/S".into()];
                arguments.extend(with_data.then(|| "/REMOVEDATA".into()));
                (folder.join(UNINSTALLER), arguments)
            }
        }
    }

    /// Whether the program is open or its files are needed for something else. `data`: the folder it
    /// works with.
    fn has_to_wait(&self, data: Option<&Path>) -> bool {
        let is_open = data.is_some_and(|data| matches!(InstanceLock::try_acquire(data), Ok(None)));
        // An installation can do with files that somebody uses: it puts them aside.
        is_open || matches!(self, Self::Remove { folder } if uninstall::is_at_work(folder))
    }

    /// The files of an installation as they grow. A removal has nothing to measure.
    fn measured(&self) -> Option<Unpacked> {
        match self {
            Self::Install { folder, size, .. } => size.map(|size| Unpacked::new(folder, size)),
            Self::Remove { .. } => None,
        }
    }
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

/// How the work has ended.
#[derive(Debug)]
struct Ended {
    /// What the installer has answered.
    code: u32,
    /// Of the data the person wanted to go: a browser that is still open holds some of them.
    left: Vec<PathBuf>,
}

pub fn run(work: Work, data: DataFolder, is_hidden: bool) -> ExitCode {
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

fn open(work: Work, data: DataFolder, is_hidden: bool, cx: &mut App) -> Task<gpui_kit::Result<()>> {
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
        let setup = cx.new(|cx| Setup::new(work, data, cx));
        window.set_window_title(setup.read(cx).title.now());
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
    data: DataFolder,
    stage: Stage,
    /// The program is in this folder already.
    is_update: bool,
    /// A removal takes the profiles and the settings too.
    with_data: bool,
    /// How far the window shows it to be, from 0 to 1. Never further than it is.
    progress: f32,
    ended: Option<Ended>,
    problem: Option<SharedString>,
    title: Swap<SharedString>,
    text: Swap<Option<Text>>,
    /// While the button is a line, the words that were on it before.
    label: SharedString,
    working: Task<()>,
}

impl Setup {
    fn new(work: Work, data: DataFolder, cx: &App) -> Self {
        let mut setup = Self {
            work,
            data,
            stage: Stage::Asks,
            is_update: false,
            with_data: false,
            progress: 0.,
            ended: None,
            problem: None,
            title: Swap::new(SharedString::default()),
            text: Swap::new(None),
            label: SharedString::default(),
            working: Task::ready(()),
        };
        setup.look_at_the_folder();
        setup.begin_to_tell(cx);
        setup
    }

    /// The first words, which take nobody's place.
    fn begin_to_tell(&mut self, cx: &App) {
        let Words { title, text, label } = self.tell(cx);
        (self.title, self.text) = (Swap::new(title), Swap::new(text));
        self.label = label.unwrap_or_default();
    }

    fn folder(&self) -> &Path {
        self.work.folder()
    }

    fn look_at_the_folder(&mut self) {
        self.is_update = self.folder().join(PROGRAM).exists();
    }

    fn is_removal(&self) -> bool {
        matches!(self.work, Work::Remove { .. })
    }

    /// Changes something the person is told about. The new words take the place of the old ones.
    fn change(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Self)) {
        change(self);
        let Words { title, text, label } = self.tell(cx);
        self.title.give_way(title);
        self.text.give_way(text);
        if let Some(label) = label {
            self.label = label;
        }
        cx.notify();
    }

    fn begin(&mut self, cx: &mut Context<Self>) {
        self.progress = 0.;
        self.ended = None;
        self.problem = None;
        let (work, with_data) = (self.work.clone(), self.with_data);
        let data = self.data.is_there.then(|| self.data.path.clone());
        self.working = cx.spawn(async move |this, cx| {
            loop {
                let (asked, data) = (work.clone(), data.clone());
                let looking =
                    cx.background_spawn(async move { asked.has_to_wait(data.as_deref()) });
                if !looking.await {
                    break;
                }
                if turn(&this, Stage::Waits, cx).is_err() {
                    return;
                }
                cx.background_executor().timer(LOOK).await;
            }
            if turn(&this, Stage::Works, cx).is_err() {
                return;
            }
            let mut unpacked = {
                let work = work.clone();
                cx.background_spawn(async move { work.measured() }).await
            };
            let timer = cx.background_executor().clone();
            let data = data.filter(|_| with_data);
            let doing = cx.background_spawn(carry_out(work, data, timer));
            let told = this.clone();
            let ending = cx.spawn(async move |cx| {
                let ended = doing.await;
                let _ = told.update(cx, |this, _| this.ended = Some(ended));
            });
            loop {
                let looking = cx.background_spawn(async move {
                    let share = unpacked.as_mut().map(Unpacked::share);
                    (unpacked, share)
                });
                let share;
                (unpacked, share) = looking.await;
                if !matches!(this.update(cx, |this, cx| this.step(share, cx)), Ok(true)) {
                    break;
                }
                cx.background_executor().timer(TICK).await;
            }
            ending.await;
        });
    }

    /// Moves the progress on by one tick. `share`: how much is done, when somebody knows.
    /// `false`: the work is over.
    fn step(&mut self, share: Option<f32>, cx: &mut Context<Self>) -> bool {
        let aim = match self.ended.as_ref().map(|ended| ended.code) {
            Some(0) if self.progress >= 1. => {
                self.change(cx, |this| this.stage = Stage::Done);
                return false;
            }
            Some(0) => 1.,
            Some(code) => {
                self.change(cx, |this| this.stage = Stage::Failed(code));
                return false;
            }
            None => share.unwrap_or(self.progress + (ALMOST - self.progress) * CREEP),
        };
        let progress = nearer(self.progress, aim);
        if progress > self.progress {
            self.progress = progress;
            *self.text.now_mut() = self.percent(cx);
            cx.notify();
        }
        true
    }

    /// How much of the work is done, when somebody knows.
    fn share(&self) -> Option<f32> {
        let is_known = match self.stage {
            Stage::Waits => false,
            Stage::Works => matches!(self.work, Work::Install { size: Some(_), .. }),
            Stage::Asks | Stage::Done | Stage::Failed(_) => true,
        };
        is_known.then_some(self.progress)
    }

    /// How many of the beasts are awake. They tell what is on the computer: after a failure
    /// everything is as it was before.
    fn awake(&self) -> f32 {
        let done = match self.stage {
            Stage::Failed(_) => 0.,
            _ => self.progress,
        };
        if self.is_removal() { 1. - done } else { done }
    }

    fn mood(&self) -> Mood {
        match self.stage {
            Stage::Waits => Mood::Waits,
            Stage::Done if self.is_removal() => Mood::Asleep,
            Stage::Done => Mood::Glad,
            Stage::Asks | Stage::Works | Stage::Failed(_) => Mood::Calm,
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
        // The answer may come when the work already goes on in the folder before.
        if self.stage != Stage::Asks {
            return;
        }
        let chosen = own_folder(chosen);
        // A removal together with the data deletes their folder as a whole.
        if starts_with_ignore_case(&chosen, &self.data.path) {
            self.problem = Some(i18n::text("setup.folder_taken", cx));
            cx.notify();
            return;
        }
        self.change(cx, |this| {
            this.problem = None;
            if let Work::Install { folder, .. } = &mut this.work {
                *folder = chosen;
            }
            this.look_at_the_folder();
        });
    }

    fn take_data_too(&mut self, with_data: bool, cx: &mut Context<Self>) {
        if self.stage == Stage::Asks {
            self.change(cx, |this| this.with_data = with_data);
        }
    }

    fn start_program(&self, window: &mut Window) {
        if let Err(error) = desktop::launch(&self.folder().join(PROGRAM), &[]) {
            crate::output::err(&format!("HiddenPool: {error}"));
        }
        window.remove_window();
    }

    /// The data the person wanted to go and that are still there.
    fn left(&self) -> &[PathBuf] {
        self.ended.as_ref().map_or(&[], |ended| &ended.left)
    }

    /// The one thing to press now.
    fn press(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.stage {
            Stage::Asks | Stage::Failed(_) => self.begin(cx),
            Stage::Waits | Stage::Works => {}
            Stage::Done if self.is_removal() => self.close(window),
            Stage::Done => self.start_program(window),
        }
    }

    /// Half an installation is no use to anybody, so the window stays while it goes on.
    fn close(&self, window: &mut Window) {
        if self.stage != Stage::Works {
            window.remove_window();
        }
    }

    /// For pictures: how it looks at some moment. `works-70` is 70 % of the way.
    #[cfg(feature = "test-support")]
    pub fn pretend(work: Work, moment: &str, cx: &App) -> Self {
        let data = DataFolder {
            path: r"C:\Users\Alice\AppData\Local\HiddenPool".into(),
            is_there: false,
        };
        let mut setup = Self::new(work, data, cx);
        let (moment, percent) = moment.split_once('-').unwrap_or((moment, "55"));
        (setup.stage, setup.progress) = match moment {
            "works" => (Stage::Works, percent.parse().unwrap_or(0.) / 100.),
            "waits" => (Stage::Waits, 0.),
            "done" => (Stage::Done, 1.),
            "failed" => (Stage::Failed(2), 0.4),
            _ => (Stage::Asks, 0.),
        };
        setup.begin_to_tell(cx);
        setup
    }
}

/// Goes on to `stage`. An error: the window is closed.
fn turn(this: &WeakEntity<Setup>, stage: Stage, cx: &mut AsyncApp) -> gpui_kit::Result<()> {
    this.update(cx, |this, cx| {
        if this.stage != stage {
            this.change(cx, |this| this.stage = stage);
        }
    })
}

/// From `progress` one step towards `aim`, and never back.
fn nearer(progress: f32, aim: f32) -> f32 {
    aim.clamp(progress, (progress + STEP).min(1.))
}

/// Does the work and tells how it has ended. `data`: what is to go together with the program.
async fn carry_out(work: Work, data: Option<PathBuf>, timer: BackgroundExecutor) -> Ended {
    // Nobody can tell afterwards where they were.
    let mut left = data.as_deref().map_or_default(uninstall::places);
    let code = finish(&work, data.is_some(), timer).await;
    left.retain(|place| place.exists());
    Ended { code, left }
}

/// Runs the installer to its end and tells its code.
async fn finish(work: &Work, with_data: bool, timer: BackgroundExecutor) -> u32 {
    let (program, arguments) = work.command(with_data);
    let code = match desktop::run(&program, &arguments) {
        Ok(code) => code,
        Err(error) => {
            crate::output::err(&format!("HiddenPool: {error}"));
            return 1;
        }
    };
    if let (Work::Remove { .. }, 0) = (work, code) {
        let mut waited = Duration::ZERO;
        while program.exists() {
            if waited > LONGEST_REMOVAL {
                return 1;
            }
            timer.timer(LOOK).await;
            waited += LOOK;
        }
    }
    code
}

/// The uninstaller deletes the folder of the program, so nothing else may lie there.
fn own_folder(chosen: &Path) -> PathBuf {
    if chosen.file_name().is_some_and(|name| name == NAME) {
        chosen.to_path_buf()
    } else {
        chosen.join(NAME)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_installer_hears_what_the_person_has_chosen() {
        let install = Work::Install {
            installer: r"C:\new\setup.exe".into(),
            folder: r"C:\my programs\HiddenPool".into(),
            size: None,
        };
        let (program, arguments) = install.command(false);
        assert_eq!(program, Path::new(r"C:\new\setup.exe"));
        assert_eq!(arguments, ["/S", "/FOLDER", r"C:\my programs\HiddenPool"]);

        let folder = Path::new("p");
        let removal = Work::Remove {
            folder: folder.into(),
        };
        assert_eq!(removal.command(false).1, ["/S"]);
        let (program, arguments) = removal.command(true);
        assert_eq!(arguments, ["/S", "/REMOVEDATA"]);
        assert_eq!(program, folder.join("uninstall.exe"));
    }

    #[test]
    fn the_progress_is_never_ahead_of_the_files_and_never_goes_back() {
        assert!((nearer(0.2, 0.21) - 0.21).abs() < 0.001);
        assert!((nearer(0.2, 0.9) - (0.2 + STEP)).abs() < 0.001);
        assert!((nearer(0.5, 0.1) - 0.5).abs() < 0.001);
        assert!((nearer(0.99, 1.) - 1.).abs() < 0.001);
    }

    /// On a new computer the folder of the data is not there yet.
    #[cfg(feature = "test-support")]
    #[gpui_kit::test]
    fn the_program_does_not_lie_among_its_data(cx: &mut gpui_kit::TestAppContext) {
        cx.update(appearance::init_alone);
        let (local, games) = (Path::new("Local"), Path::new("Games"));
        let work = Work::Install {
            installer: PathBuf::new(),
            folder: games.join(NAME),
            size: None,
        };
        let data = DataFolder {
            path: local.join("hiddenpool"),
            is_there: false,
        };
        let setup = cx.new(|cx| Setup::new(work, data, cx));
        setup.update(cx, |setup, cx| {
            setup.take_folder(local, cx);
            assert!(setup.problem.is_some() && setup.folder() == games.join(NAME));
            setup.take_folder(Path::new("Tools"), cx);
            assert!(setup.problem.is_none());
        });
    }

    #[test]
    fn the_program_gets_a_folder_of_its_own() {
        let games = Path::new("Games");
        assert_eq!(own_folder(games), games.join("HiddenPool"));
        assert_eq!(
            own_folder(&games.join("HiddenPool")),
            games.join("HiddenPool")
        );
    }
}
