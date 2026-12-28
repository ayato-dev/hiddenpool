//! The buttons of browsers in the taskbar. By themselves all browsers of a kind share one button with
//! the icon of the browser, and its menu starts the bare browser, without a profile and without its
//! proxy. Here the windows of each browser get a button of their own, an icon, and a menu that only
//! closes them. An icon lies in the memory of this program and never on the disk.

use std::collections::HashSet;
use std::io;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};

use ::windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use ::windows::Win32::Storage::EnhancedStorage::{
    PKEY_AppUserModel_ID, PKEY_AppUserModel_PreventPinning,
};
use ::windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use ::windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use ::windows::Win32::System::Threading::GetCurrentThreadId;
use ::windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use ::windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use ::windows::Win32::UI::WindowsAndMessaging::{
    CreateIcon, DestroyIcon, DispatchMessageW, EVENT_OBJECT_CREATE, EVENT_OBJECT_SHOW, GA_PARENT,
    GW_OWNER, GWL_EXSTYLE, GetAncestor, GetDesktopWindow, GetMessageW, GetWindow,
    GetWindowLongPtrW, GetWindowThreadProcessId, HICON, ICON_BIG, ICON_SMALL, IsWindowVisible, MSG,
    OBJID_WINDOW, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, SendNotifyMessageW,
    WINEVENT_OUTOFCONTEXT, WM_APP, WM_QUIT, WM_SETICON, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
};
use ::windows::core::BSTR;

use super::browsers::{all_windows, windows_of};
use super::os_error;
use super::process::parents;
use crate::PlatformError;
use crate::process::{Identity, Process, tree};
use crate::sync::lock;

/// The side of an icon in pixels. Windows makes it smaller for the scale of each screen.
pub const SIDE: u32 = 96;

/// What Windows calls a button, with a number after it. It keeps the names it has seen, so there are
/// never more of them than profiles were open at once, and they say nothing of a profile.
const NAME: &str = "HiddenPool.Profile.";

/// What the thread of the taskbar hears from the others, and from its own hook.
const ORDERED: u32 = WM_APP;
const SEEN: u32 = WM_APP + 1;

enum Order {
    Dress(Identity),
    /// The rows of an icon.
    Draw(Identity, Vec<u8>),
    Forget(Identity),
}

/// The buttons of all browsers. Works from the first one on.
#[derive(Debug, Default)]
pub struct Taskbar {
    thread: Mutex<Option<Arc<Thread>>>,
}

impl Taskbar {
    /// Gives the browser a button for the windows it has and for those it is going to open. They keep
    /// the icon of the browser until another one is drawn.
    pub fn button(&self, browser: &Identity) -> Result<Button, PlatformError> {
        let thread = {
            let mut thread = lock(&self.thread);
            match &*thread {
                Some(thread) => Arc::clone(thread),
                None => Arc::clone(thread.insert(Arc::new(Thread::start()?))),
            }
        };
        thread.tell(Order::Dress(browser.clone()));
        Ok(Button {
            browser: browser.clone(),
            thread,
        })
    }
}

/// The button of one browser until this is dropped.
#[derive(Debug)]
pub struct Button {
    browser: Identity,
    thread: Arc<Thread>,
}

impl Button {
    /// Puts an icon in the place of the present one: [`SIDE`] rows of as many pixels, red first.
    pub fn draw(&self, rgba: Vec<u8>) {
        self.thread.tell(Order::Draw(self.browser.clone(), rgba));
    }
}

impl Drop for Button {
    fn drop(&mut self) {
        self.thread.tell(Order::Forget(self.browser.clone()));
    }
}

/// Windows tells of new windows only to a thread that listens to its messages.
#[derive(Debug)]
struct Thread {
    id: u32,
    orders: Sender<Order>,
}

impl Thread {
    fn start() -> Result<Self, PlatformError> {
        let (orders, ordered) = mpsc::channel();
        let (tell, told) = mpsc::channel();
        let work = move || {
            let mut none = MSG::default();
            // SAFETY: the message is writable. The first look gives the thread its queue, and before
            // that nobody could reach it.
            let _ = unsafe { PeekMessageW(&raw mut none, None, 0, 0, PM_NOREMOVE) };
            // SAFETY: takes nothing and only answers.
            let _ = tell.send(unsafe { GetCurrentThreadId() });
            listen(&ordered);
        };
        let thread = std::thread::Builder::new().name("taskbar".to_owned());
        thread.spawn(work)?;
        let id = told.recv().map_err(io::Error::other)?;
        Ok(Self { id, orders })
    }

    fn tell(&self, order: Order) {
        if self.orders.send(order).is_ok() {
            self.wake(ORDERED);
        }
    }

    fn wake(&self, message: u32) {
        // SAFETY: takes plain values; a thread that has ended only makes the call fail.
        let woken = unsafe { PostThreadMessageW(self.id, message, WPARAM(0), LPARAM(0)) };
        if let Err(error) = woken {
            tracing::warn!(%error, "the taskbar does not hear");
        }
    }
}

impl Drop for Thread {
    fn drop(&mut self) {
        self.wake(WM_QUIT);
    }
}

fn listen(orders: &Receiver<Order>) {
    // SAFETY: the thread is new, so nobody has chosen anything else for it.
    let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let mut dresser = Dresser::default();
    let mut message = MSG::default();
    // SAFETY: `message` is writable.
    while unsafe { GetMessageW(&raw mut message, None, 0, 0) }.0 > 0 {
        match message.message {
            ORDERED if message.hwnd.is_invalid() => {
                for order in orders.try_iter() {
                    dresser.follow(order);
                }
            }
            SEEN if message.hwnd.is_invalid() => {
                dresser.meet(HWND(message.wParam.0 as *mut _));
            }
            _ => {
                // SAFETY: the message is the one just received.
                unsafe { DispatchMessageW(&raw const message) };
            }
        }
    }
    drop(dresser);
    if com.is_ok() {
        // SAFETY: belongs to the call at the beginning; nothing of COM is held any more.
        unsafe { CoUninitialize() };
    }
}

/// What the windows of one browser wear.
struct Outfit {
    browser: Identity,
    number: u32,
    /// The same one twice: for windows nobody sees yet, and for those that are shown. When the taskbar
    /// asks a busy window for its icon, it takes that of the browser instead, and it asks again only if
    /// the window gets another one.
    icons: Option<[Icon; 2]>,
}

#[derive(Default)]
struct Dresser {
    outfits: Vec<Outfit>,
    /// Only while there is somebody to dress.
    hook: Option<Hook>,
}

impl Dresser {
    fn follow(&mut self, order: Order) {
        match order {
            Order::Dress(browser) => self.dress(browser),
            Order::Draw(browser, rgba) => match Icon::twice(rgba) {
                Ok(icons) => self.draw(&browser, icons),
                Err(error) => tracing::warn!(%error, "a browser keeps its icon"),
            },
            Order::Forget(browser) => {
                self.outfits.retain(|outfit| outfit.browser != browser);
                if self.outfits.is_empty() {
                    self.hook = None;
                }
            }
        }
    }

    fn dress(&mut self, browser: Identity) {
        if self.hook.is_none() {
            // Before the look at the windows, or one could open in between.
            self.hook = Hook::new();
        }
        let windows = windows_with_buttons(&browser);
        let outfit = Outfit {
            number: self.number_for(&windows),
            browser,
            icons: None,
        };
        for window in windows {
            outfit.put_on(window);
        }
        self.outfits.push(outfit);
    }

    fn draw(&mut self, browser: &Identity, icons: [Icon; 2]) {
        let mut outfits = self.outfits.iter_mut();
        let Some(outfit) = outfits.find(|outfit| outfit.browser == *browser) else {
            return;
        };
        let before = outfit.icons.replace(icons);
        for window in windows_with_buttons(browser) {
            outfit.show_icon(window);
        }
        // In use until now.
        drop(before);
    }

    /// For a browser with these `windows`. They may wear a number from the last time this program ran,
    /// and others may have one from a second HiddenPool with other data.
    fn number_for(&self, windows: &[HWND]) -> u32 {
        let own = windows.iter().find_map(|window| number_on(*window));
        let others = all_windows().into_iter().map(|(_, window)| window);
        let others = others.filter(|window| has_button(*window) && !windows.contains(window));
        let mut taken: HashSet<_> = others.filter_map(number_on).collect();
        taken.extend(self.outfits.iter().map(|outfit| outfit.number));
        let mut wanted = own.into_iter().chain(1..=u32::MAX);
        let free = wanted.find(|number| !taken.contains(number));
        free.unwrap_or_default()
    }

    /// Somebody on this computer makes or shows a window.
    fn meet(&self, window: HWND) {
        let mut pid = 0;
        // SAFETY: a window that has gone meanwhile makes the call answer with nothing.
        unsafe { GetWindowThreadProcessId(window, Some(&raw mut pid)) };
        if let Some(outfit) = self.outfit_of(pid) {
            outfit.put_on(window);
        }
    }

    /// Of the browser whose window the process shows. Firefox does that in a child of the one we have
    /// started.
    fn outfit_of(&self, pid: u32) -> Option<&Outfit> {
        let one = Process::open(pid)?.identity().clone();
        // Most windows are of somebody else, and nobody has to look at every process for them.
        let is_of_browser = |outfit: &Outfit| one.is_part_of(&outfit.browser);
        if !self.outfits.iter().any(is_of_browser) {
            return None;
        }
        let worn_by = |one: &Identity| self.outfits.iter().find(|it| it.browser == *one);
        worn_by(&one).or_else(|| worn_by(&parent(&one)?))
    }
}

/// The windows of the browser the taskbar shows. A program the person has opened from it keeps its own
/// button.
fn windows_with_buttons(browser: &Identity) -> Vec<HWND> {
    let processes = tree(browser);
    let parts = processes.iter().map(Process::identity);
    let parts = parts.filter(|one| one.is_part_of(browser));
    let pids: Vec<u32> = parts.map(|one| one.pid).collect();
    let windows = windows_of(&pids);
    windows.filter(|window| has_button(*window)).collect()
}

/// Who has started the process, if it still runs.
fn parent(of: &Identity) -> Option<Identity> {
    let (_, parent) = parents().into_iter().find(|(pid, _)| *pid == of.pid)?;
    let parent = Process::open(parent)?.identity().clone();
    // A younger one has only got the id of the parent.
    (parent.created <= of.created).then_some(parent)
}

impl Outfit {
    /// Never stops a browser: whatever does not work leaves the window as it is, and one that has gone
    /// meanwhile needs nothing.
    fn put_on(&self, window: HWND) {
        if let Err(error) = self.name(window)
            && gets_button(window)
        {
            tracing::warn!(%error, "a window has no button of its own");
        }
        self.show_icon(window);
    }

    fn show_icon(&self, window: HWND) {
        let Some(icons) = &self.icons else {
            return;
        };
        let icon = &icons[usize::from(has_button(window))];
        for size in [ICON_BIG, ICON_SMALL] {
            let (size, icon) = (WPARAM(size as usize), LPARAM(icon.0.0 as isize));
            // SAFETY: takes plain values. A browser that is busy gets the message later, and one that
            // has gone never.
            let sent = unsafe { SendNotifyMessageW(window, WM_SETICON, size, icon) };
            if let Err(error) = sent
                && gets_button(window)
            {
                tracing::warn!(%error, "a window keeps its icon");
            }
        }
    }

    fn name(&self, window: HWND) -> Result<(), PlatformError> {
        let name = format!("{NAME}{}", self.number);
        // SAFETY: a window that has gone meanwhile only makes the calls fail, and the values live
        // until they return.
        unsafe {
            let store: IPropertyStore = SHGetPropertyStoreForWindow(window)
                .map_err(|e| os_error("SHGetPropertyStoreForWindow", &e))?;
            // Windows heeds the first one only if it is there before the name.
            store
                .SetValue(&PKEY_AppUserModel_PreventPinning, &PROPVARIANT::from(true))
                .and_then(|()| {
                    store.SetValue(&PKEY_AppUserModel_ID, &PROPVARIANT::from(name.as_str()))
                })
                .and_then(|()| store.Commit())
                .map_err(|e| os_error("IPropertyStore", &e))
        }
    }
}

/// The number a window has from an [`Outfit`].
pub(super) fn number_on(window: HWND) -> Option<u32> {
    // SAFETY: a window that has gone meanwhile only makes the calls fail.
    let name = unsafe {
        let store: IPropertyStore = SHGetPropertyStoreForWindow(window).ok()?;
        store.GetValue(&PKEY_AppUserModel_ID).ok()?
    };
    let name = String::from_utf16_lossy(&BSTR::try_from(&name).ok()?);
    name.strip_prefix(NAME)?.parse().ok()
}

/// Whether the taskbar shows the window.
pub(super) fn has_button(window: HWND) -> bool {
    // SAFETY: a window that has gone meanwhile is not visible.
    unsafe { IsWindowVisible(window) }.as_bool() && gets_button(window)
}

/// Whether the taskbar shows the window as soon as it is visible, as Windows decides it.
fn gets_button(window: HWND) -> bool {
    // SAFETY: the calls only look at a window; one that has gone meanwhile has no parent.
    unsafe {
        let style = GetWindowLongPtrW(window, GWL_EXSTYLE).cast_unsigned();
        let has = |flag: u32| style & flag as usize != 0;
        let is_owned = || GetWindow(window, GW_OWNER).is_ok_and(|owner| !owner.is_invalid());
        GetAncestor(window, GA_PARENT) == GetDesktopWindow()
            && (has(WS_EX_APPWINDOW.0) || !has(WS_EX_TOOLWINDOW.0) && !is_owned())
    }
}

/// An icon in the memory of this program.
struct Icon(HICON);

impl Icon {
    fn twice(mut rgba: Vec<u8>) -> Result<[Self; 2], PlatformError> {
        const SIDE: usize = self::SIDE as usize;
        if rgba.len() != SIDE * SIDE * 4 {
            let problem = io::Error::new(io::ErrorKind::InvalidInput, "an icon of another size");
            return Err(problem.into());
        }
        // Windows wants blue first.
        for pixel in rgba.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        // What is hidden is told by the pixels themselves. The rows of a mask are whole words.
        let mask = [0u8; SIDE.div_ceil(16) * 2 * SIDE];
        let side = i32::try_from(SIDE).unwrap_or_default();
        let make = || {
            // SAFETY: both pictures are as long as the size and the depth say, and Windows copies them.
            unsafe { CreateIcon(None, side, side, 1, 32, mask.as_ptr(), rgba.as_ptr()) }
                .map(Self)
                .map_err(|e| os_error("CreateIcon", &e))
        };
        Ok([make()?, make()?])
    }
}

impl Drop for Icon {
    fn drop(&mut self) {
        // SAFETY: the icon was made by `twice` and is destroyed once.
        let _ = unsafe { DestroyIcon(self.0) };
    }
}

/// Hears of every window twice. When it is made it has to get its button, or the taskbar would show it
/// under another one for a moment. When it is shown Chromium has given it a button and an icon itself.
struct Hook(HWINEVENTHOOK);

impl Hook {
    fn new() -> Option<Self> {
        // Between these two lies only the end of a window.
        let (made, shown) = (EVENT_OBJECT_CREATE, EVENT_OBJECT_SHOW);
        let how = WINEVENT_OUTOFCONTEXT;
        // SAFETY: the callback lives as long as the program and is called by this thread only.
        let hook = unsafe { SetWinEventHook(made, shown, None, Some(seen), 0, 0, how) };
        if hook.is_invalid() {
            tracing::warn!("nobody tells of new windows");
        }
        (!hook.is_invalid()).then_some(Self(hook))
    }
}

impl Drop for Hook {
    fn drop(&mut self) {
        // SAFETY: the hook was set by this thread and is taken away once.
        let _ = unsafe { UnhookWinEvent(self.0) };
    }
}

/// Windows calls this in the middle of other work of the thread, so it only passes the window on.
unsafe extern "system" fn seen(
    _: HWINEVENTHOOK,
    _: u32,
    window: HWND,
    object: i32,
    child: i32,
    _: u32,
    _: u32,
) {
    if object != OBJID_WINDOW.0 || child != 0 || !gets_button(window) {
        return;
    }
    let window = WPARAM(window.0 as usize);
    // SAFETY: takes plain values, and the thread that runs this has a queue.
    let _ = unsafe { PostThreadMessageW(GetCurrentThreadId(), SEEN, window, LPARAM(0)) };
}

#[cfg(test)]
#[cfg(feature = "test-support")]
mod tests {
    use std::path::Path;
    use std::time::{Duration, Instant};

    use ::windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, PM_REMOVE, SW_SHOWNA, ShowWindow, WINDOW_STYLE,
        WS_EX_NOACTIVATE, WS_POPUP, WS_VISIBLE,
    };
    use ::windows::core::w;

    use super::*;
    use crate::sys::windows::fake_window::icon_on;
    use crate::test_support::spawn;

    const SOON: Duration = Duration::from_secs(5);

    /// Far outside of every monitor.
    struct Window(HWND);

    impl Window {
        fn open() -> Self {
            Self::make(WS_VISIBLE)
        }

        fn make(shown: WINDOW_STYLE) -> Self {
            let (style, place) = (WS_EX_NOACTIVATE | WS_EX_APPWINDOW, -32_000);
            // SAFETY: the class is one of the system; the other pointers are absent.
            let window = unsafe {
                CreateWindowExW(
                    style,
                    w!("STATIC"),
                    None,
                    WS_POPUP | shown,
                    place,
                    place,
                    10,
                    10,
                    None,
                    None,
                    None,
                    None,
                )
            };
            Self(window.unwrap())
        }

        fn is_not_pinned(&self) -> bool {
            // SAFETY: the window is open.
            let value = unsafe {
                let store: IPropertyStore = SHGetPropertyStoreForWindow(self.0).unwrap();
                store.GetValue(&PKEY_AppUserModel_PreventPinning).unwrap()
            };
            bool::try_from(&value).unwrap_or(false)
        }

        /// Its number, as soon as it wears one with such an icon.
        fn number(&self, is_good: impl Fn(isize) -> bool, within: Duration) -> Option<u32> {
            within_reason(within, || {
                number_on(self.0).filter(|_| is_good(icon_on(self.0)))
            })
        }
    }

    /// Asks until there is an answer. The windows of this thread hear of what happens meanwhile.
    fn within_reason<T>(within: Duration, ask: impl Fn() -> Option<T>) -> Option<T> {
        let since = Instant::now();
        loop {
            let mut message = MSG::default();
            // SAFETY: `message` is writable.
            while unsafe { PeekMessageW(&raw mut message, None, 0, 0, PM_REMOVE) }.as_bool() {}
            let answer = ask();
            if answer.is_some() || since.elapsed() > within {
                return answer;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    impl Drop for Window {
        fn drop(&mut self) {
            // SAFETY: the window belongs to this thread and is destroyed once.
            let _ = unsafe { DestroyWindow(self.0) };
        }
    }

    fn begin_com() {
        // SAFETY: the thread of a test has nothing of COM yet.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.unwrap();
    }

    fn this_process() -> Identity {
        let this = Process::open(std::process::id()).unwrap();
        this.identity().clone()
    }

    #[test]
    fn every_window_of_a_browser_wears_its_button_and_its_icon() {
        begin_com();
        let icon = || vec![200; (SIDE * SIDE * 4) as usize];
        let taskbar = Taskbar::default();

        let first = Window::open();
        assert_eq!(number_on(first.0), None);
        let button = taskbar.button(&this_process()).unwrap();
        let number = first.number(|icon| icon == 0, SOON);
        assert!(number.is_some() && first.is_not_pinned());
        button.draw(icon());
        assert_eq!(first.number(|icon| icon != 0, SOON), number);
        let second = Window::open();
        assert_eq!(second.number(|icon| icon != 0, SOON), number);
        assert!(second.is_not_pinned());

        let before = icon_on(second.0);
        button.draw(icon());
        assert_eq!(second.number(|icon| icon != before, SOON), number);

        drop(button);
        let third = Window::open();
        assert_eq!(third.number(|_| true, SOON / 5), None);
    }

    /// The taskbar would show it under the button of the browser first.
    #[test]
    fn a_window_has_its_button_before_anybody_sees_it() {
        begin_com();
        let taskbar = Taskbar::default();
        let first = Window::open();
        let button = taskbar.button(&this_process()).unwrap();
        button.draw(vec![200; (SIDE * SIDE * 4) as usize]);
        let number = first.number(|icon| icon != 0, SOON);
        assert!(number.is_some());
        let hidden = Window::make(WINDOW_STYLE::default());
        assert_eq!(hidden.number(|icon| icon != 0, SOON), number);
        let before = icon_on(hidden.0);
        // As Chromium does it.
        let other = Outfit {
            browser: this_process(),
            number: u32::MAX,
            icons: None,
        };
        other.name(hidden.0).unwrap();
        // SAFETY: the window belongs to this thread.
        let _ = unsafe { ShowWindow(hidden.0, SW_SHOWNA) };
        let is_back = || (number_on(hidden.0) == number).then_some(());
        assert!(within_reason(SOON, is_back).is_some());
        // Of the same one the taskbar would not hear.
        assert_eq!(
            hidden.number(|icon| ![0, before].contains(&icon), SOON),
            number
        );
    }

    /// The part of the test below that runs as a program of its own.
    #[test]
    #[ignore = "started by the test below"]
    fn shows_a_window() {
        let _window = Window::open();
        within_reason(Duration::from_secs(30), || None::<()>);
    }

    #[test]
    fn a_program_opened_from_a_browser_keeps_its_own_button() {
        begin_com();
        let own = std::env::current_exe().unwrap();
        let folder = tempfile::tempdir().unwrap();
        let other = folder.path().join("viewer.exe");
        std::fs::copy(&own, &other).unwrap();
        let taskbar = Taskbar::default();
        let button = taskbar.button(&this_process()).unwrap();
        let name = "sys::windows::taskbar::tests::shows_a_window";
        let start = |program: &Path| {
            let child = spawn(program, &["--ignored", "--exact", name], &[]).unwrap();
            let window = || windows_of(&[child.id()]).find(|window| has_button(*window));
            let window = within_reason(SOON, window).unwrap();
            (child, window)
        };
        let (_viewer, of_viewer) = start(&other);
        let (_part, of_part) = start(&own);
        assert!(within_reason(SOON, || number_on(of_part)).is_some());
        // Those that are there already are dressed too.
        button.draw(vec![200; (SIDE * SIDE * 4) as usize]);
        let icon = |window| Some(icon_on(window)).filter(|icon| *icon != 0);
        assert!(within_reason(SOON, || icon(of_part)).is_some());
        assert_eq!((number_on(of_viewer), icon_on(of_viewer)), (None, 0));
    }

    #[test]
    fn a_browser_finds_its_number_again_and_takes_nobody_elses() {
        begin_com();
        let of = |pid, number| Outfit {
            browser: Identity {
                pid,
                ..this_process()
            },
            number,
            icons: None,
        };
        // Those of other tests are lower.
        let (first, second) = (1000, 1001);
        let window = Window::open();
        of(1, first).put_on(window.0);
        let number = |outfits: Vec<Outfit>, windows: &[HWND]| {
            let dresser = Dresser {
                outfits,
                hook: None,
            };
            dresser.number_for(windows)
        };
        let own = [window.0];
        assert_eq!(number(vec![], &own), first);
        assert_eq!(number(vec![of(1, second)], &own), first);
        assert!(number(vec![of(1, first)], &own) < first);
        let all_below = || (1..first).map(|number| of(number, number)).collect();
        // A second HiddenPool has given it.
        assert_eq!(number(all_below(), &[]), second);
        assert_eq!(number(all_below(), &own), first);
    }

    #[test]
    fn a_picture_of_another_size_is_no_icon() {
        assert!(Icon::twice(vec![0; 12]).is_err());
        assert!(Icon::twice(vec![0; (SIDE * SIDE * 4) as usize]).is_ok());
    }
}
