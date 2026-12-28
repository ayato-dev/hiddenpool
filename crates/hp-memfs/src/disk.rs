//! Answers what Windows asks about the files, and knows whether anybody still uses them.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use hp_platform::sync::lock;
use hp_platform::volume::{
    Answer, At, Done, Files, Info, Opened, Refusal, Security, Space, Times, attributes, now,
};

use crate::pages::{Memory, Pages, pages_for};
use crate::tree::Tree;

pub struct Disk {
    state: Mutex<State>,
    /// Tells of the first one who uses the files and of the last one who does not any more.
    changed: Condvar,
    /// Gives a piece of memory at a time, until the computer has nothing to spare.
    source: Box<dyn Fn() -> Option<Memory> + Send + Sync>,
    space: Box<dyn Fn() -> Space + Send + Sync>,
}

struct State {
    tree: Tree,
    /// Openings somebody holds, as far as Windows has told.
    held: usize,
    is_abandoned: bool,
}

impl std::fmt::Debug for Disk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Disk").finish_non_exhaustive()
    }
}

/// One opening of a file.
#[derive(Debug)]
pub struct Opening {
    file: u64,
    is_held: AtomicBool,
}

impl Disk {
    /// `limit`: how many pages the files may take. `source`: gives a [`PIECE`](crate::PIECE) of
    /// memory at a time, until the computer has nothing to spare. `space`: how large the disk says
    /// it is.
    pub fn new(
        limit: usize,
        source: impl Fn() -> Option<Memory> + Send + Sync + 'static,
        security: Security,
        space: impl Fn() -> Space + Send + Sync + 'static,
    ) -> Self {
        // The search of Windows would write what it finds on a real disk.
        let tree = Tree::new(Pages::new(limit), attributes::NOT_INDEXED, security, now());
        Self {
            state: Mutex::new(State {
                tree,
                held: 0,
                is_abandoned: false,
            }),
            changed: Condvar::new(),
            source: Box::new(source),
            space: Box::new(space),
        }
    }

    /// Waits until nobody has used the files for so long.
    pub fn until_left(&self, patience: Duration) {
        let mut state = self.state();
        while !state.is_abandoned {
            if state.held > 0 {
                let changed = self.changed.wait(state);
                state = changed.unwrap_or_else(PoisonError::into_inner);
                continue;
            }
            let is_empty = |state: &mut State| state.held == 0 && !state.is_abandoned;
            let waited = self.changed.wait_timeout_while(state, patience, is_empty);
            let (after, waited) = waited.unwrap_or_else(PoisonError::into_inner);
            if waited.timed_out() {
                return;
            }
            state = after;
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }

    /// Does the `work` that may leave memory over.
    fn change<T>(&self, work: impl FnOnce(&mut State) -> T) -> T {
        Self::settle(self.state(), work)
    }

    /// The computer gets its memory back when nobody waits for the files any more: with gigabytes
    /// that takes a second.
    fn settle<T>(mut state: MutexGuard<'_, State>, work: impl FnOnce(&mut State) -> T) -> T {
        let done = work(&mut state);
        let spare = state.tree.pages().spare();
        drop(state);
        drop(spare);
        done
    }

    /// Does the `work` that needs so many more `pages`. They come from the computer while nobody
    /// waits for the files, for the same reason. Where it has none, the work finds that out.
    fn with_room<T>(
        &self,
        pages: impl Fn(&mut Tree) -> usize,
        work: impl FnOnce(&mut State) -> T,
    ) -> T {
        let (mut new, mut is_all) = (Vec::new(), false);
        loop {
            let mut state = self.state();
            for memory in new.drain(..) {
                state.tree.pages().add(memory);
            }
            let wanted = pages(&mut state.tree);
            let missing = state.tree.pages().missing(wanted);
            if missing == 0 || is_all {
                return Self::settle(state, work);
            }
            drop(state);
            new.extend((0..missing).map_while(|_| (self.source)()));
            is_all = new.len() < missing;
        }
    }

    fn opened(&self, state: &mut State, file: u64) -> Answer<Opened<Opening>> {
        state.tree.open(file)?;
        state.held += 1;
        if state.held == 1 {
            self.changed.notify_all();
        }
        Ok(Opened {
            opening: Opening {
                file,
                is_held: AtomicBool::new(true),
            },
            info: state.tree.info(file)?,
            path: state.tree.path(file),
        })
    }

    /// Whoever could not open a file after all closes it without having held it.
    fn unhold(&self, state: &mut State, opening: &Opening) {
        if opening.is_held.swap(false, Ordering::Relaxed) {
            state.held -= 1;
            if state.held == 0 {
                self.changed.notify_all();
            }
        }
    }
}

impl Files for Disk {
    type Opening = Opening;

    fn space(&self) -> Space {
        (self.space)()
    }

    fn about(&self, path: &[u16]) -> Answer<(u32, Security)> {
        let tree = &self.state().tree;
        let file = tree.find(path)?;
        let attributes = tree.info(file)?.attributes;
        Ok((attributes, tree.security(file)?.clone()))
    }

    fn create(
        &self,
        path: &[u16],
        attributes: u32,
        security: Security,
        room: u64,
    ) -> Answer<Opened<Opening>> {
        self.with_room(
            |_| pages_for(room),
            |state| {
                let file = state.tree.create(path, attributes, security, room, now())?;
                self.opened(state, file)
            },
        )
    }

    fn open(&self, path: &[u16]) -> Answer<Opened<Opening>> {
        let state = &mut *self.state();
        let file = state.tree.find(path)?;
        self.opened(state, file)
    }

    fn overwrite(
        &self,
        opening: &Opening,
        attributes: u32,
        replace: bool,
        room: u64,
    ) -> Answer<Info> {
        let file = opening.file;
        self.with_room(
            |tree| lacks(tree, file, |_| room),
            |State { tree, .. }| {
                tree.overwrite(file, attributes, replace, room, now())?;
                tree.info(file)
            },
        )
    }

    fn let_go(&self, opening: &Opening, done: Done) {
        let left = self.change(|state| {
            self.unhold(state, opening);
            state.finish(opening.file, done)
        });
        if let Err(refusal) = left {
            tracing::warn!(?refusal, "a file is not left as it should be");
        }
    }

    fn close(&self, opening: Opening) {
        self.change(|state| {
            state.tree.close(opening.file);
            self.unhold(state, &opening);
        });
    }

    fn read(&self, opening: &Opening, offset: u64, into: &mut [u8]) -> Answer<usize> {
        let tree = &mut self.state().tree;
        let (data, pages) = tree.data(opening.file)?;
        if offset >= data.size() {
            return Err(Refusal::EndOfFile);
        }
        Ok(data.read(pages, offset, into))
    }

    fn write(&self, opening: &Opening, at: At, given: &[u8]) -> Answer<(usize, Info)> {
        let file = opening.file;
        let length = given.len() as u64;
        let end = |size: u64| match at {
            At::Offset(offset) => offset.saturating_add(length),
            At::Within(_) => size,
            At::End => size.saturating_add(length),
        };
        self.with_room(
            |tree| lacks(tree, file, end),
            |State { tree, .. }| {
                let (data, pages) = tree.data(file)?;
                let (offset, most) = match at {
                    At::Offset(offset) => (offset, u64::MAX),
                    At::Within(offset) => (offset, data.size().saturating_sub(offset)),
                    At::End => (data.size(), u64::MAX),
                };
                let length = given.len().min(usize::try_from(most).unwrap_or(usize::MAX));
                data.write(pages, offset, &given[..length])?;
                if length > 0 {
                    tree.touch(file, matches!(at, At::Within(_)), now())?;
                }
                Ok((length, tree.info(file)?))
            },
        )
    }

    fn info(&self, opening: &Opening) -> Answer<Info> {
        self.state().tree.info(opening.file)
    }

    fn describe(&self, opening: &Opening, attributes: Option<u32>, times: Times) -> Answer<Info> {
        let tree = &mut self.state().tree;
        tree.describe(opening.file, attributes, times)?;
        tree.info(opening.file)
    }

    fn set_size(&self, opening: &Opening, size: u64) -> Answer<Info> {
        let file = opening.file;
        self.with_room(
            |tree| lacks(tree, file, |_| size),
            |State { tree, .. }| {
                let (data, pages) = tree.data(file)?;
                data.set_size(pages, size)?;
                tree.touch(file, false, now())?;
                tree.info(file)
            },
        )
    }

    fn set_room(&self, opening: &Opening, room: u64) -> Answer<Info> {
        let file = opening.file;
        self.with_room(
            |tree| lacks(tree, file, |_| room),
            |State { tree, .. }| {
                let (data, pages) = tree.data(file)?;
                data.set_room(pages, room)?;
                tree.info(file)
            },
        )
    }

    fn may_delete(&self, opening: &Opening) -> Answer<()> {
        self.state().tree.may_delete(opening.file)
    }

    fn rename(&self, opening: &Opening, to: &[u16], replace: bool) -> Answer<()> {
        self.change(|state| state.tree.rename(opening.file, to, replace, now()))
    }

    fn security(&self, opening: &Opening) -> Answer<Security> {
        self.state().tree.security(opening.file).cloned()
    }

    fn set_security(
        &self,
        opening: &Opening,
        change: &dyn Fn(&Security) -> Answer<Security>,
    ) -> Answer<()> {
        let tree = &mut self.state().tree;
        let security = change(tree.security(opening.file)?)?;
        tree.set_security(opening.file, security, now())
    }

    fn list(
        &self,
        opening: &Opening,
        last: Option<&[u16]>,
        tell: &mut dyn FnMut(&[u16], &Info) -> bool,
    ) -> Answer<()> {
        self.state().tree.list(opening.file, last, tell)
    }

    fn look_up(&self, opening: &Opening, name: &[u16]) -> Answer<(Vec<u16>, Info)> {
        self.state().tree.look_up(opening.file, name)
    }

    fn abandoned(&self) {
        self.state().is_abandoned = true;
        self.changed.notify_all();
    }
}

/// How many more pages a file takes to become as long as `end` tells from its size now.
fn lacks(tree: &mut Tree, file: u64, end: impl FnOnce(u64) -> u64) -> usize {
    let data = tree.data(file);
    data.map_or(0, |(data, _)| data.lacks(end(data.size())))
}

impl State {
    fn finish(&mut self, file: u64, done: Done) -> Answer<()> {
        let now = now();
        if done.trim
            && let Ok((data, pages)) = self.tree.data(file)
        {
            data.trim(pages);
        }
        let when = |is_done: bool| if is_done { now } else { 0 };
        let times = Times {
            created: 0,
            read: when(done.read),
            written: 0,
            changed: when(done.changed),
        };
        let archive = done.archive.then(|| self.tree.info(file)).transpose()?;
        let attributes = archive.map(|info| info.attributes | attributes::ARCHIVE);
        self.tree.describe(file, attributes, times)?;
        if done.written {
            self.tree.touch(file, false, now)?;
        }
        if done.delete {
            self.tree.delete(file, now)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::AtomicUsize;
    use std::time::Instant;

    use super::*;
    use crate::pages::{PAGE, PIECE};

    fn disk(pages: usize) -> Disk {
        disk_with(pages, || Some(Box::new(vec![0_u8; PIECE])))
    }

    fn disk_with(
        pages: usize,
        source: impl Fn() -> Option<Memory> + Send + Sync + 'static,
    ) -> Disk {
        Disk::new(pages, source, Security::of_bytes(b"mine"), Space::default)
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    fn text(wide: &[u16]) -> String {
        String::from_utf16(wide).unwrap()
    }

    impl Disk {
        fn make(&self, path: &str) -> Opened<Opening> {
            self.make_as(path, 0).unwrap()
        }

        fn make_as(&self, path: &str, attributes: u32) -> Answer<Opened<Opening>> {
            let security = Security::of_bytes(path.as_bytes());
            self.create(&wide(path), attributes, security, 0)
        }

        fn folder(&self, path: &str) -> Opened<Opening> {
            self.make_as(path, attributes::FOLDER).unwrap()
        }

        /// Somebody opens it and lets it go again.
        fn done(&self, opened: Opened<Opening>, done: Done) {
            self.let_go(&opened.opening, done);
            self.close(opened.opening);
        }

        fn delete(&self, path: &str) {
            let delete = Done {
                delete: true,
                ..Done::default()
            };
            self.done(self.open(&wide(path)).unwrap(), delete);
        }

        fn is_there(&self, path: &str) -> bool {
            self.about(&wide(path)).is_ok()
        }

        fn move_to(&self, from: &str, to: &str, replace: bool) -> Answer<()> {
            let file = self.open(&wide(from))?;
            let moved = self.rename(&file.opening, &wide(to), replace);
            self.done(file, Done::default());
            moved
        }

        fn names(&self, path: &str, last: Option<&str>, most: usize) -> Vec<String> {
            let folder = self.open(&wide(path)).unwrap();
            let mut names = Vec::new();
            let mut tell = |name: &[u16], _: &Info| {
                names.push(text(name));
                names.len() < most
            };
            let last = last.map(wide);
            self.list(&folder.opening, last.as_deref(), &mut tell)
                .unwrap();
            self.done(folder, Done::default());
            names
        }

        fn whole(&self, file: &Opening) -> Vec<u8> {
            let mut whole = vec![0; usize::try_from(self.info(file).unwrap().size).unwrap()];
            match self.read(file, 0, &mut whole) {
                Ok(read) => assert_eq!(read, whole.len()),
                Err(refusal) => assert_eq!((refusal, whole.len()), (Refusal::EndOfFile, 0)),
            }
            whole
        }
    }

    #[test]
    fn a_file_is_found_by_any_letters_and_keeps_its_own() {
        let disk = disk(100);
        disk.folder(r"\Browser");
        let file = disk.make(r"\browser\Куки");
        assert_eq!(text(&file.path), r"\Browser\Куки");
        let found = disk.open(&wide(r"\BROWSER\кУКИ")).unwrap();
        assert_eq!(found.info, file.info);
        assert_eq!(text(&found.path), r"\Browser\Куки");
        assert_eq!(
            disk.make_as(r"\Browser\КУКИ", 0).unwrap_err(),
            Refusal::Exists
        );
        for (path, refusal) in [
            (r"\Browser\x", Refusal::NotFound),
            (r"\x\y", Refusal::NoPath),
            (r"\Browser\Куки\x", Refusal::NoPath),
        ] {
            assert_eq!(disk.open(&wide(path)).unwrap_err(), refusal, "{path}");
        }
        for path in [r"\x\y", r"\Browser\Куки\x"] {
            assert_eq!(disk.make_as(path, 0).unwrap_err(), Refusal::NoPath);
        }
        assert_eq!(disk.make_as(r"\", 0).unwrap_err(), Refusal::Exists);
    }

    #[test]
    fn what_is_written_is_read() {
        let disk = disk(100);
        let file = disk.make(r"\a").opening;
        assert_eq!(
            disk.read(&file, 0, &mut [0]).unwrap_err(),
            Refusal::EndOfFile
        );
        assert_eq!(disk.write(&file, At::Offset(3), b"abc").unwrap().0, 3);
        assert_eq!(disk.write(&file, At::End, b"de").unwrap().1.size, 8);
        // What Windows writes later does not make the file longer.
        assert_eq!(disk.write(&file, At::Within(7), b"ef").unwrap().0, 1);
        assert_eq!(disk.write(&file, At::Within(9), b"gh").unwrap().0, 0);
        assert_eq!(disk.whole(&file), b"\0\0\0abcde");
        let folder = disk.folder(r"\b").opening;
        for refusal in [
            disk.write(&folder, At::End, b"x").unwrap_err(),
            disk.set_size(&folder, 1).unwrap_err(),
            disk.read(&folder, 0, &mut [0]).unwrap_err(),
        ] {
            assert_eq!(refusal, Refusal::IsAFolder);
        }
    }

    #[test]
    fn a_deleted_file_frees_its_name_and_stays_for_whoever_has_it() {
        let disk = disk(4);
        let kept = disk.make(r"\a").opening;
        disk.write(&kept, At::End, b"secret").unwrap();
        disk.delete(r"\A");
        assert!(!disk.is_there(r"\a"));
        disk.write(&kept, At::End, b" more").unwrap();
        assert_eq!(disk.whole(&kept), b"secret more");
        disk.done(disk.make(r"\a"), Done::default());
        // One page of the four is that of the new file, and two are those of the old one.
        let full = |pages: u64| {
            let file = disk.open(&wide(r"\a")).unwrap();
            let grown = disk.set_size(&file.opening, pages * PAGE as u64);
            disk.done(file, Done::default());
            grown.is_err()
        };
        assert!(full(2) && !full(1));
        disk.close(kept);
        assert!(full(4) && !full(3));
    }

    #[test]
    fn a_folder_goes_only_when_it_is_empty() {
        let disk = disk(100);
        let folder = disk.folder(r"\a").opening;
        disk.make(r"\a\b");
        assert_eq!(disk.may_delete(&folder), Err(Refusal::NotEmpty));
        // Whoever wants it deleted at the end has not asked.
        disk.delete(r"\a");
        assert!(disk.is_there(r"\a\b"));
        disk.delete(r"\a\b");
        assert_eq!(disk.may_delete(&folder), Ok(()));
        disk.delete(r"\a");
        assert!(!disk.is_there(r"\a"));
        let root = disk.open(&wide(r"\")).unwrap().opening;
        assert_eq!(disk.may_delete(&root), Err(Refusal::Denied));
        assert_eq!(
            disk.rename(&root, &wide(r"\b"), false),
            Err(Refusal::Denied)
        );
    }

    #[test]
    fn a_folder_is_not_written_anew() {
        let disk = disk(100);
        let folder = disk.folder(r"\a").opening;
        disk.make(r"\a\b");
        let refused = disk.overwrite(&folder, attributes::NORMAL, true, 0);
        assert_eq!(refused, Err(Refusal::Exists));
        assert_ne!(
            disk.info(&folder).unwrap().attributes & attributes::FOLDER,
            0
        );
        assert!(disk.is_there(r"\a\b"));
    }

    #[test]
    fn a_file_takes_the_place_of_another_one_only_when_it_may() {
        let disk = disk(100);
        disk.folder(r"\a");
        disk.folder(r"\a\inner");
        let new = disk.make(r"\a\new").opening;
        disk.write(&new, At::End, b"new").unwrap();
        let old = disk.make(r"\old").opening;
        disk.write(&old, At::End, b"old").unwrap();
        assert_eq!(
            disk.move_to(r"\a\new", r"\OLD", false),
            Err(Refusal::Exists)
        );
        assert_eq!(
            disk.move_to(r"\a\new", r"\a\inner", true),
            Err(Refusal::Denied)
        );
        assert_eq!(
            disk.move_to(r"\a\new", r"\x\new", true),
            Err(Refusal::NoPath)
        );
        disk.move_to(r"\a\new", r"\Old", true).unwrap();
        assert!(!disk.is_there(r"\a\new"));
        let found = disk.open(&wide(r"\old")).unwrap();
        assert_eq!(text(&found.path), r"\Old");
        assert_eq!(disk.whole(&found.opening), b"new");
        assert_eq!(disk.whole(&old), b"old");
        // Only the letters change.
        disk.move_to(r"\old", r"\OLD", false).unwrap();
        assert_eq!(disk.names(r"\", None, 9), ["a", "OLD"]);
        // A folder does not go into itself, and takes what is in it along.
        for to in [r"\a\b", r"\a\inner\a"] {
            assert_eq!(disk.move_to(r"\a", to, true), Err(Refusal::Denied));
        }
        disk.move_to(r"\a", r"\b", false).unwrap();
        assert!(disk.is_there(r"\b\inner") && !disk.is_there(r"\a"));
    }

    #[test]
    fn a_folder_is_read_in_parts() {
        let disk = disk(100);
        disk.folder(r"\f");
        for name in ["b", "C", "a", "Я", "д"] {
            disk.make(&format!(r"\f\{name}"));
        }
        assert_eq!(disk.names(r"\", None, 9), ["f"]);
        assert_eq!(
            disk.names(r"\f", None, 9),
            [".", "..", "a", "b", "C", "д", "Я"]
        );
        assert_eq!(disk.names(r"\f", None, 1), ["."]);
        assert_eq!(disk.names(r"\f", Some("."), 2), ["..", "a"]);
        assert_eq!(disk.names(r"\f", Some(".."), 2), ["a", "b"]);
        // The last one may have gone since.
        disk.delete(r"\f\b");
        assert_eq!(disk.names(r"\f", Some("b"), 9), ["C", "д", "Я"]);
        let folder = disk.open(&wide(r"\f")).unwrap().opening;
        let (name, info) = disk.look_up(&folder, &wide("я")).unwrap();
        assert_eq!(text(&name), "Я");
        assert_eq!(info, disk.open(&wide(r"\f\Я")).unwrap().info);
        assert_eq!(
            disk.look_up(&folder, &wide("b")).unwrap_err(),
            Refusal::NotFound
        );
    }

    #[test]
    fn attributes_and_times_are_kept() {
        let disk = disk(100);
        let folder = disk.folder(r"\f").opening;
        // The search of Windows looks nowhere here.
        let inherited = attributes::NOT_INDEXED;
        assert_eq!(
            disk.info(&folder).unwrap().attributes,
            attributes::FOLDER | inherited
        );
        let file = disk.make_as(r"\f\a", attributes::NORMAL).unwrap();
        assert_eq!(file.info.attributes, attributes::ARCHIVE | inherited);
        let file = file.opening;
        let times = Times {
            created: 5,
            written: 7,
            ..Times::default()
        };
        let before = disk.info(&file).unwrap().times;
        let told = disk.describe(&file, Some(attributes::READ_ONLY), times);
        let told = told.unwrap();
        assert_eq!(told.attributes, attributes::READ_ONLY);
        assert_eq!(
            told.times,
            Times {
                created: 5,
                written: 7,
                ..before
            }
        );
        let done = Done {
            archive: true,
            written: true,
            ..Done::default()
        };
        disk.let_go(&file, done);
        let after = disk.info(&file).unwrap();
        let both = attributes::READ_ONLY | attributes::ARCHIVE;
        assert_eq!(after.attributes, both);
        assert!(after.times.written > 7 && after.times.created == 5);
        // A folder stays one.
        let told = disk.describe(&folder, Some(attributes::NORMAL), Times::default());
        assert_eq!(told.unwrap().attributes, attributes::FOLDER);
        let joined = disk.overwrite(&file, attributes::NORMAL, false, 0);
        assert_eq!(joined.unwrap().attributes, both);
    }

    #[test]
    fn a_file_tells_when_it_was_written() {
        let disk = disk(100);
        let file = disk.make(r"\a").opening;
        let long_ago = Times::all(5);
        let written = |work: &dyn Fn()| {
            disk.describe(&file, None, long_ago).unwrap();
            work();
            disk.info(&file).unwrap().times.written > long_ago.written
        };
        for at in [At::Offset(0), At::End] {
            assert!(written(&|| {
                disk.write(&file, at, b"abc").unwrap();
            }));
        }
        assert!(written(&|| {
            disk.set_size(&file, 2).unwrap();
        }));
        assert!(!written(&|| {
            disk.set_room(&file, 9).unwrap();
        }));
        assert!(!written(&|| {
            disk.write(&file, At::End, b"").unwrap();
        }));
        // Windows brings later what was written before somebody has told another time.
        let late = || {
            disk.write(&file, At::Within(0), b"x").unwrap();
        };
        assert!(!written(&late));
        // Whatever comes after everybody has closed the file was written since.
        let reopened = disk.open(&wide(r"\a")).unwrap().opening;
        disk.close(file);
        disk.close(reopened);
        let file = disk.open(&wide(r"\a")).unwrap().opening;
        disk.write(&file, At::Within(0), b"y").unwrap();
        assert!(disk.info(&file).unwrap().times.written > long_ago.written);
    }

    #[test]
    fn security_changes_only_as_windows_says() {
        let disk = disk(100);
        let file = disk.make(r"\a").opening;
        let change = |present: &Security| {
            Ok(Security::of_bytes(
                &[present.bytes(), b" and more"].concat(),
            ))
        };
        disk.set_security(&file, &change).unwrap();
        let (_, security) = disk.about(&wide(r"\A")).unwrap();
        assert_eq!(security.bytes(), br"\a and more");
        let refuse = |_: &Security| Err(Refusal::Other(-1));
        assert_eq!(disk.set_security(&file, &refuse), Err(Refusal::Other(-1)));
        assert_eq!(disk.security(&file).unwrap(), security);
    }

    #[test]
    fn a_full_disk_takes_no_new_files_either() {
        let disk = disk(2);
        disk.make(r"\a");
        disk.make(r"\b");
        assert_eq!(disk.make_as(r"\c", 0).unwrap_err(), Refusal::Full);
        disk.delete(r"\b");
        assert!(disk.make_as(r"\c", 0).is_err(), "somebody has it open");
    }

    #[test]
    fn a_computer_without_memory_is_a_full_disk() {
        let left = AtomicUsize::new(2);
        let source = move || {
            let taken = left.try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1));
            taken.ok().map(|_| Box::new(vec![0_u8; PIECE]) as Memory)
        };
        let disk = disk_with(usize::MAX, source);
        let file = disk.make(r"\a").opening;
        let two = 2 * PIECE as u64;
        assert_eq!(disk.set_size(&file, two + 1).unwrap_err(), Refusal::Full);
        assert_eq!(disk.info(&file).unwrap().room, 0);
        // What was brought for it in vain has gone back, all but a piece.
        assert_eq!(disk.set_size(&file, two).unwrap_err(), Refusal::Full);
        disk.set_size(&file, PIECE as u64).unwrap();
    }

    /// Whoever wants another file does not wait until the computer has found gigabytes.
    #[test]
    fn nobody_waits_for_memory_somebody_else_needs() {
        let (asks, asked) = std::sync::mpsc::sync_channel(0);
        let source = move || {
            // Until the test has done its own.
            asks.send(()).ok()?;
            Some(Box::new(vec![0_u8; PIECE]) as Memory)
        };
        let disk = Arc::new(disk_with(usize::MAX, source));
        let file = disk.make(r"\a").opening;
        let growing = {
            let disk = Arc::clone(&disk);
            std::thread::spawn(move || disk.set_size(&file, 3 * PIECE as u64).map(|_| ()))
        };
        for number in 0..3 {
            disk.make(&format!(r"\{number}"));
            asked.recv().unwrap();
        }
        growing.join().unwrap().unwrap();
        assert_eq!(disk.names(r"\", None, 9), ["0", "1", "2", "a"]);
    }

    #[test]
    fn it_is_left_when_the_last_one_lets_go() {
        const MOMENT: Duration = Duration::from_millis(50);
        let disk = Arc::new(disk(100));
        let begun = Instant::now();
        disk.until_left(MOMENT);
        assert!(begun.elapsed() >= MOMENT);

        let first = disk.make(r"\a");
        let second = disk.open(&wide(r"\a")).unwrap();
        // It could not be opened after all, and is only closed.
        disk.close(disk.open(&wide(r"\a")).unwrap().opening);
        let waiting = {
            let disk = Arc::clone(&disk);
            std::thread::spawn(move || disk.until_left(MOMENT))
        };
        std::thread::sleep(MOMENT * 4);
        assert!(!waiting.is_finished());
        disk.done(second, Done::default());
        std::thread::sleep(MOMENT * 4);
        assert!(!waiting.is_finished());
        // Windows closes some files much later than the last one has let them go.
        disk.let_go(&first.opening, Done::default());
        waiting.join().unwrap();

        disk.make(r"\b");
        disk.abandoned();
        disk.until_left(Duration::MAX);
    }
}
