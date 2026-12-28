//! The buttons of browsers in the taskbar. By themselves all browsers of a kind share one button with
//! the icon of the browser, and its menu starts the bare browser, without a profile and without its
//! proxy. Here the windows of each browser get a button of their own, an icon, and a menu that only
//! closes them. An icon lies in the memory of this program and never on the disk.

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
    CreateIcon, DestroyIcon, DispatchMessageW, EVENT_OBJECT_SHOW, GA_PARENT, GW_OWNER, GWL_EXSTYLE,
    GetAncestor, GetDesktopWindow, GetMessageW, GetWindow, GetWindowLongPtrW,
    GetWindowThreadProcessId, HICON, ICON_BIG, ICON_SMALL, IsWindowVisible, MSG, OBJID_WINDOW,
    PM_NOREMOVE, PeekMessageW, PostThreadMessageW, SendNotifyMessageW, WINEVENT_OUTOFCONTEXT,
    WM_APP, WM_QUIT, WM_SETICON, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
};
use ::windows::core::BSTR;

use super::browsers::windows_of;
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
const SHOWN: u32 = WM_APP + 1;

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
            SHOWN if message.hwnd.is_invalid() => {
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
    icon: Option<Icon>,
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
            Order::Draw(browser, rgba) => match Icon::new(rgba) {
                Ok(icon) => self.draw(&browser, icon),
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
            icon: None,
        };
        for window in windows {
            outfit.put_on(window);
        }
        self.outfits.push(outfit);
    }

    fn draw(&mut self, browser: &Identity, icon: Icon) {
        let mut outfits = self.outfits.iter_mut();
        let Some(outfit) = outfits.find(|outfit| outfit.browser == *browser) else {
            return;
        };
        let before = outfit.icon.replace(icon);
        for window in windows_with_buttons(browser) {
            outfit.show_icon(window);
        }
        // In use until now.
        drop(before);
    }

    /// For a browser with these `windows`. They may wear a number from the last time this program ran.
    fn number_for(&self, windows: &[HWND]) -> u32 {
        let own = windows.iter().find_map(|window| number_on(*window));
        let is_free = |number: &u32| self.outfits.iter().all(|outfit| outfit.number != *number);
        let free = own.into_iter().chain(1..=u32::MAX).find(is_free);
        free.unwrap_or_default()
    }

    /// A window has opened somewhere on this computer.
    fn meet(&self, window: HWND) {
        let mut pid = 0;
        // SAFETY: a window that has gone meanwhile makes the call answer with nothing.
        unsafe { GetWindowThreadProcessId(window, Some(&raw mut pid)) };
        let is_worn_by = |one: &Identity| self.outfits.iter().find(|it| it.browser == *one);
        if let Some(outfit) = and_ancestors(pid).iter().find_map(is_worn_by) {
            outfit.put_on(window);
        }
    }
}

/// The windows of the browser the taskbar shows.
fn windows_with_buttons(browser: &Identity) -> Vec<HWND> {
    let processes = tree(browser);
    let pids: Vec<u32> = processes.iter().map(|one| one.identity().pid).collect();
    let windows = windows_of(&pids);
    windows.filter(|window| has_button(*window)).collect()
}

/// The process and those it descends from, the nearest first.
fn and_ancestors(pid: u32) -> Vec<Identity> {
    /// A window belongs to the program we have started or to a child of it.
    const MOST: usize = 8;
    let parents = parents();
    let parent_of = |child: &Identity| {
        let (_, parent) = parents.iter().find(|(pid, _)| *pid == child.pid)?;
        let parent = Process::open(*parent)?.identity().clone();
        // A younger one has only got the id of the parent.
        (parent.created <= child.created).then_some(parent)
    };
    let first = Process::open(pid).map(|process| process.identity().clone());
    let line = std::iter::successors(first, parent_of);
    line.take(MOST).collect()
}

impl Outfit {
    /// Never stops a browser: whatever does not work leaves the window as it is.
    fn put_on(&self, window: HWND) {
        if let Err(error) = self.name(window) {
            tracing::warn!(%error, "a window has no button of its own");
        }
        self.show_icon(window);
    }

    fn show_icon(&self, window: HWND) {
        let Some(icon) = &self.icon else {
            return;
        };
        for size in [ICON_BIG, ICON_SMALL] {
            let (size, icon) = (WPARAM(size as usize), LPARAM(icon.0.0 as isize));
            // SAFETY: takes plain values. A browser that is busy gets the message later, and one that
            // has gone never.
            let sent = unsafe { SendNotifyMessageW(window, WM_SETICON, size, icon) };
            if let Err(error) = sent {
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

/// Whether the taskbar shows the window, as Windows decides it.
pub(super) fn has_button(window: HWND) -> bool {
    // SAFETY: the calls only look at a window; one that has gone meanwhile is not visible.
    unsafe {
        let style = GetWindowLongPtrW(window, GWL_EXSTYLE).cast_unsigned();
        let has = |flag: u32| style & flag as usize != 0;
        let is_owned = || GetWindow(window, GW_OWNER).is_ok_and(|owner| !owner.is_invalid());
        IsWindowVisible(window).as_bool()
            && GetAncestor(window, GA_PARENT) == GetDesktopWindow()
            && (has(WS_EX_APPWINDOW.0) || !has(WS_EX_TOOLWINDOW.0) && !is_owned())
    }
}

/// An icon in the memory of this program.
struct Icon(HICON);

impl Icon {
    fn new(mut rgba: Vec<u8>) -> Result<Self, PlatformError> {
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
        // SAFETY: both pictures are as long as the size and the depth say, and Windows copies them.
        unsafe { CreateIcon(None, side, side, 1, 32, mask.as_ptr(), rgba.as_ptr()) }
            .map(Self)
            .map_err(|e| os_error("CreateIcon", &e))
    }
}

impl Drop for Icon {
    fn drop(&mut self) {
        // SAFETY: the icon was made by `new` and is destroyed once.
        let _ = unsafe { DestroyIcon(self.0) };
    }
}

/// Hears of every window that opens.
struct Hook(HWINEVENTHOOK);

impl Hook {
    fn new() -> Option<Self> {
        let (event, how) = (EVENT_OBJECT_SHOW, WINEVENT_OUTOFCONTEXT);
        // SAFETY: the callback lives as long as the program and is called by this thread only.
        let hook = unsafe { SetWinEventHook(event, event, None, Some(shown), 0, 0, how) };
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
unsafe extern "system" fn shown(
    _: HWINEVENTHOOK,
    _: u32,
    window: HWND,
    object: i32,
    child: i32,
    _: u32,
    _: u32,
) {
    if object != OBJID_WINDOW.0 || child != 0 || !has_button(window) {
        return;
    }
    let window = WPARAM(window.0 as usize);
    // SAFETY: takes plain values, and the thread that runs this has a queue.
    let _ = unsafe { PostThreadMessageW(GetCurrentThreadId(), SHOWN, window, LPARAM(0)) };
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use ::windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, PM_REMOVE, SendMessageW, WM_GETICON, WS_EX_NOACTIVATE,
        WS_POPUP, WS_VISIBLE,
    };
    use ::windows::core::w;

    use super::*;

    /// Far outside of every monitor.
    struct Window(HWND);

    impl Window {
        fn open() -> Self {
            let (style, place) = (WS_EX_NOACTIVATE | WS_EX_APPWINDOW, -32_000);
            let shown = WS_POPUP | WS_VISIBLE;
            // SAFETY: the class is one of the system; the other pointers are absent.
            let window = unsafe {
                CreateWindowExW(
                    style,
                    w!("STATIC"),
                    None,
                    shown,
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

        fn icon(&self) -> isize {
            let big = Some(WPARAM(ICON_BIG as usize));
            // SAFETY: the window belongs to this thread.
            unsafe { SendMessageW(self.0, WM_GETICON, big, None) }.0
        }

        /// Whether it comes to wear this number and such an icon within the time.
        fn wears(&self, wanted: u32, is_good: impl Fn(isize) -> bool, within: Duration) -> bool {
            let since = Instant::now();
            loop {
                let mut message = MSG::default();
                // SAFETY: `message` is writable.
                while unsafe { PeekMessageW(&raw mut message, None, 0, 0, PM_REMOVE) }.as_bool() {}
                if number_on(self.0) == Some(wanted) && is_good(self.icon()) {
                    return true;
                }
                if since.elapsed() > within {
                    return false;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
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
        const SOON: Duration = Duration::from_secs(5);
        begin_com();
        let icon = || vec![200; (SIDE * SIDE * 4) as usize];
        let taskbar = Taskbar::default();

        let first = Window::open();
        assert_eq!(number_on(first.0), None);
        let button = taskbar.button(&this_process()).unwrap();
        assert!(first.wears(1, |icon| icon == 0, SOON));
        assert!(first.is_not_pinned());
        button.draw(icon());
        assert!(first.wears(1, |icon| icon != 0, SOON));
        let second = Window::open();
        assert!(second.wears(1, |icon| icon != 0, SOON));
        assert!(second.is_not_pinned());

        let before = second.icon();
        button.draw(icon());
        assert!(second.wears(1, |icon| icon != before, SOON));

        drop(button);
        let third = Window::open();
        assert!(!third.wears(1, |_| true, SOON / 5));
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
            icon: None,
        };
        let window = Window::open();
        of(1, 3).put_on(window.0);
        let number = |outfits: Vec<Outfit>, windows: &[HWND]| {
            let dresser = Dresser {
                outfits,
                hook: None,
            };
            dresser.number_for(windows)
        };
        assert_eq!(number(vec![], &[]), 1);
        assert_eq!(number(vec![of(1, 1), of(2, 3)], &[]), 2);
        assert_eq!(number(vec![of(1, 1)], &[window.0]), 3);
        assert_eq!(number(vec![of(1, 1), of(2, 3)], &[window.0]), 2);
    }

    #[test]
    fn a_picture_of_another_size_is_no_icon() {
        assert!(Icon::new(vec![0; 12]).is_err());
        assert!(Icon::new(vec![0; (SIDE * SIDE * 4) as usize]).is_ok());
    }
}
