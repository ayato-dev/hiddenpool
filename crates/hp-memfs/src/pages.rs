//! Where the data of the files lie: pieces of memory, cut into pages.

use std::collections::BTreeSet;
use std::ops::{DerefMut, Range};

use hp_platform::volume::{Answer, Refusal};

pub const PAGE: usize = 4096;
/// Memory is taken from the computer and given back in such pieces.
pub const PIECE: usize = 1024 * 1024;
const PAGES: usize = PIECE / PAGE;

/// A piece of memory, full of zeros.
pub type Memory = Box<dyn DerefMut<Target = [u8]> + Send>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Page {
    piece: usize,
    number: usize,
}

struct Piece {
    memory: Memory,
    /// The pages from this one on have never been anybody's and are full of zeros.
    begun: usize,
    /// The pages that have been somebody's, with what was in them.
    left: Vec<usize>,
}

impl Piece {
    fn free(&self) -> usize {
        PAGES - self.begun + self.left.len()
    }

    /// A page full of zeros.
    fn take(&mut self) -> Option<usize> {
        if let Some(number) = self.left.pop() {
            self.memory[place_of(number)].fill(0);
            return Some(number);
        }
        (self.begun < PAGES).then(|| {
            self.begun += 1;
            self.begun - 1
        })
    }
}

fn place_of(number: usize) -> Range<usize> {
    number * PAGE..(number + 1) * PAGE
}

/// The computer gives memory slowly and takes it back slowly, so that is done elsewhere: see
/// [`Self::missing`], [`Self::add`] and [`Self::spare`].
pub struct Pages {
    pieces: Vec<Option<Piece>>,
    /// The pieces with used and free pages. The first one is taken from, so that the last ones
    /// empty.
    roomy: BTreeSet<usize>,
    /// The pieces with free pages alone.
    empty: Vec<usize>,
    /// How many pages all of them have free.
    free: usize,
    used: usize,
    limit: usize,
}

impl std::fmt::Debug for Pages {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pages")
            .field("used", &self.used)
            .field("limit", &self.limit)
            .finish_non_exhaustive()
    }
}

impl Pages {
    /// `limit`: how many pages there may be.
    pub fn new(limit: usize) -> Self {
        Self {
            pieces: Vec::new(),
            roomy: BTreeSet::new(),
            empty: Vec::new(),
            free: 0,
            used: 0,
            limit,
        }
    }

    /// How many pieces have to be added before so many more `pages` can be taken. None for what
    /// goes beyond the limit: it is refused anyway.
    pub fn missing(&self, pages: usize) -> usize {
        if pages > self.limit - self.used {
            return 0;
        }
        pages.saturating_sub(self.free).div_ceil(PAGES)
    }

    pub fn add(&mut self, memory: Memory) {
        let piece = Some(Piece {
            memory,
            begun: 0,
            left: Vec::new(),
        });
        let vacant = self.pieces.iter().position(Option::is_none);
        let number = vacant.unwrap_or(self.pieces.len());
        if vacant.is_some() {
            self.pieces[number] = piece;
        } else {
            self.pieces.push(piece);
        }
        self.empty.push(number);
        self.free += PAGES;
    }

    /// The memory nobody needs any more. One piece stays for what comes next.
    pub fn spare(&mut self) -> Vec<Memory> {
        let spare = self.empty.drain(1.min(self.empty.len())..);
        let spare: Vec<_> = spare
            .filter_map(|number| self.pieces[number].take())
            .map(|piece| piece.memory)
            .collect();
        self.free -= spare.len() * PAGES;
        spare
    }

    /// Counts a page that lies somewhere else: a file takes some room before anything is in it.
    pub fn count(&mut self) -> Answer<()> {
        if self.used >= self.limit {
            return Err(Refusal::Full);
        }
        self.used += 1;
        Ok(())
    }

    pub fn discount(&mut self) {
        self.used -= 1;
    }

    /// A page full of zeros.
    fn take(&mut self) -> Answer<Page> {
        let number = self.roomy.first().copied().or_else(|| self.empty.pop());
        let piece = number.and_then(|number| self.pieces[number].as_mut().map(|it| (number, it)));
        let (number, piece) = piece.ok_or(Refusal::Full)?;
        let page = piece.take().ok_or(Refusal::Full)?;
        if piece.free() == 0 {
            self.roomy.remove(&number);
        } else {
            self.roomy.insert(number);
        }
        self.free -= 1;
        self.used += 1;
        Ok(Page {
            piece: number,
            number: page,
        })
    }

    fn give_back(&mut self, page: Page) {
        let Some(piece) = self.pieces[page.piece].as_mut() else {
            return;
        };
        piece.left.push(page.number);
        self.free += 1;
        self.used -= 1;
        if piece.free() == PAGES {
            self.roomy.remove(&page.piece);
            self.empty.push(page.piece);
        } else {
            self.roomy.insert(page.piece);
        }
    }

    fn get(&self, page: Page) -> &[u8] {
        let piece = self.pieces[page.piece].as_ref();
        piece.map_or(&[], |piece| &piece.memory[place_of(page.number)])
    }

    fn get_mut(&mut self, page: Page) -> &mut [u8] {
        let piece = self.pieces[page.piece].as_mut();
        piece.map_or(&mut [], |piece| &mut piece.memory[place_of(page.number)])
    }
}

/// What is in a file. Everything behind its end is zeros.
#[derive(Debug, Default)]
pub struct Data {
    pages: Vec<Page>,
    size: u64,
}

pub fn pages_for(bytes: u64) -> usize {
    usize::try_from(bytes.div_ceil(PAGE as u64)).unwrap_or(usize::MAX)
}

/// The parts of pages that `length` bytes from `offset` on fall into: which page, from where in it,
/// and how much.
fn parts(offset: u64, length: usize) -> impl Iterator<Item = (usize, usize, usize)> {
    let start = usize::try_from(offset).unwrap_or(usize::MAX);
    let mut done = 0;
    std::iter::from_fn(move || {
        let place = start.saturating_add(done);
        let within = place % PAGE;
        let part = (PAGE - within).min(length - done);
        done += part;
        (part > 0).then_some((place / PAGE, within, part))
    })
}

impl Data {
    pub fn size(&self) -> u64 {
        self.size
    }

    pub fn room(&self) -> u64 {
        (self.pages.len() * PAGE) as u64
    }

    /// How many more pages it takes to have room for so many bytes.
    pub fn lacks(&self, bytes: u64) -> usize {
        pages_for(bytes).saturating_sub(self.pages.len())
    }

    /// All of the room, or none of it and [`Refusal::Full`]. Never cuts the file.
    fn make_room(&mut self, pages: &mut Pages, bytes: u64) -> Answer<()> {
        let (before, wanted) = (self.pages.len(), pages_for(bytes));
        // What cannot be there in the end is not begun.
        if self.lacks(bytes) > pages.limit - pages.used {
            return Err(Refusal::Full);
        }
        while self.pages.len() < wanted {
            match pages.take() {
                Ok(page) => self.pages.push(page),
                Err(refusal) => {
                    self.drop_pages(pages, before);
                    return Err(refusal);
                }
            }
        }
        Ok(())
    }

    fn drop_pages(&mut self, pages: &mut Pages, left: usize) {
        for page in self.pages.drain(left.min(self.pages.len())..) {
            pages.give_back(page);
        }
    }

    pub fn set_size(&mut self, pages: &mut Pages, size: u64) -> Answer<()> {
        if size > self.size {
            self.make_room(pages, size)?;
        } else {
            self.drop_pages(pages, pages_for(size));
            let end = usize::try_from(size).unwrap_or(usize::MAX);
            if let Some(last) = self.pages.get(end / PAGE) {
                pages.get_mut(*last)[end % PAGE..].fill(0);
            }
        }
        self.size = size;
        Ok(())
    }

    pub fn set_room(&mut self, pages: &mut Pages, bytes: u64) -> Answer<()> {
        if bytes < self.size {
            return self.set_size(pages, bytes);
        }
        self.make_room(pages, bytes)?;
        self.drop_pages(pages, pages_for(bytes));
        Ok(())
    }

    /// Gives back the room behind the end.
    pub fn trim(&mut self, pages: &mut Pages) {
        self.drop_pages(pages, pages_for(self.size));
    }

    pub fn read(&self, pages: &Pages, offset: u64, into: &mut [u8]) -> usize {
        let left = self.size.saturating_sub(offset);
        let length = into.len().min(usize::try_from(left).unwrap_or(usize::MAX));
        let mut into = &mut into[..length];
        for (page, from, part) in parts(offset, length) {
            let (here, rest) = into.split_at_mut(part);
            if let Some(page) = self.pages.get(page) {
                here.copy_from_slice(&pages.get(*page)[from..from + part]);
            }
            into = rest;
        }
        length
    }

    /// The file becomes longer where it has to, but never for nothing.
    pub fn write(&mut self, pages: &mut Pages, offset: u64, mut data: &[u8]) -> Answer<()> {
        if data.is_empty() {
            return Ok(());
        }
        let end = offset.checked_add(data.len() as u64).ok_or(Refusal::Full)?;
        if end > self.size {
            self.set_size(pages, end)?;
        }
        for (page, from, part) in parts(offset, data.len()) {
            let (here, rest) = data.split_at(part);
            if let Some(page) = self.pages.get(page) {
                pages.get_mut(*page)[from..from + part].copy_from_slice(here);
            }
            data = rest;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    /// Counts the pieces that are out.
    struct Counted(Vec<u8>, Arc<AtomicUsize>);

    impl std::ops::Deref for Counted {
        type Target = [u8];

        fn deref(&self) -> &[u8] {
            &self.0
        }
    }

    impl DerefMut for Counted {
        fn deref_mut(&mut self) -> &mut [u8] {
            &mut self.0
        }
    }

    impl Drop for Counted {
        fn drop(&mut self) {
            self.1.fetch_sub(1, Ordering::Relaxed);
        }
    }

    fn piece() -> Memory {
        Box::new(vec![0; PIECE])
    }

    /// With all the memory they may take.
    fn pages(limit: usize) -> Pages {
        let mut pages = Pages::new(limit);
        for _ in 0..pages.missing(limit) {
            pages.add(piece());
        }
        pages
    }

    fn whole(data: &Data, pages: &Pages) -> Vec<u8> {
        let mut whole = vec![9; usize::try_from(data.size()).unwrap() + 10];
        let read = data.read(pages, 0, &mut whole);
        whole.truncate(read);
        whole
    }

    #[test]
    fn a_file_is_what_was_written_and_zeros_between() {
        let mut pages = pages(1000);
        let mut data = Data::default();
        data.write(&mut pages, 5000, b"far").unwrap();
        data.write(&mut pages, 4094, b"over the edge").unwrap();
        let mut expected = vec![0; 5003];
        expected[4094..4107].copy_from_slice(b"over the edge");
        expected[5000..].copy_from_slice(b"far");
        assert_eq!(whole(&data, &pages), expected);
        assert_eq!((data.size(), data.room()), (5003, 8192));
        let mut part = [9; 4];
        assert_eq!(data.read(&pages, 5001, &mut part), 2);
        assert_eq!(part, [b'a', b'r', 9, 9]);
        assert_eq!(data.read(&pages, 5003, &mut part), 0);
        assert_eq!(data.read(&pages, u64::MAX, &mut part), 0);
    }

    #[test]
    fn what_was_cut_off_does_not_come_back() {
        let mut pages = pages(1000);
        let mut data = Data::default();
        data.write(&mut pages, 0, &[7; 9000]).unwrap();
        data.set_size(&mut pages, 4100).unwrap();
        assert_eq!(data.room(), 8192);
        data.set_size(&mut pages, 9000).unwrap();
        let file = whole(&data, &pages);
        assert!(file[..4100].iter().all(|byte| *byte == 7));
        assert!(file[4100..].iter().all(|byte| *byte == 0));
        // And neither does what another file had.
        data.set_size(&mut pages, 0).unwrap();
        let mut other = Data::default();
        other.set_size(&mut pages, 9000).unwrap();
        assert!(whole(&other, &pages).iter().all(|byte| *byte == 0));
    }

    #[test]
    fn room_is_not_size() {
        let mut pages = pages(1000);
        let mut data = Data::default();
        data.set_room(&mut pages, 10_000).unwrap();
        assert_eq!((data.size(), data.room()), (0, 12_288));
        data.write(&mut pages, 0, &[1; 5000]).unwrap();
        assert_eq!((data.size(), data.room()), (5000, 12_288));
        data.trim(&mut pages);
        assert_eq!((data.size(), data.room()), (5000, 8192));
        data.set_room(&mut pages, 4096).unwrap();
        assert_eq!((data.size(), data.room()), (4096, 4096));
    }

    #[test]
    fn a_file_that_does_not_fit_leaves_the_others_their_room() {
        let mut pages = pages(4);
        let mut data = Data::default();
        data.write(&mut pages, 0, &[1; 3 * PAGE]).unwrap();
        let mut large = Data::default();
        for size in [2 * PAGE as u64, u64::MAX] {
            assert_eq!(large.set_size(&mut pages, size), Err(Refusal::Full));
        }
        assert_eq!(large.write(&mut pages, u64::MAX, b"x"), Err(Refusal::Full));
        assert_eq!((large.size(), large.room()), (0, 0));
        large.set_size(&mut pages, 1).unwrap();
        assert_eq!(pages.count(), Err(Refusal::Full));
        // What is there may still change.
        data.write(&mut pages, 0, &[2; 3 * PAGE]).unwrap();
        data.set_size(&mut pages, 0).unwrap();
        large.set_size(&mut pages, 4 * PAGE as u64).unwrap();
    }

    #[test]
    fn whoever_wants_more_is_told_how_much_is_missing() {
        let mut pages = Pages::new(3 * PAGES);
        let mut data = Data::default();
        let more = PIECE as u64 + 1;
        assert_eq!(pages.missing(data.lacks(more)), 2);
        pages.add(piece());
        assert_eq!(pages.missing(data.lacks(more)), 1);
        assert_eq!(data.set_size(&mut pages, more), Err(Refusal::Full));
        // Nothing of it stays behind.
        assert_eq!((data.room(), pages.missing(PAGES)), (0, 0));
        pages.add(piece());
        data.set_size(&mut pages, more).unwrap();
        assert_eq!(data.lacks(more), 0);
        // What is refused in any case is not worth any memory.
        assert_eq!(pages.missing(data.lacks(4 * PIECE as u64)), 0);
    }

    #[test]
    fn memory_goes_back_to_the_computer() {
        let out = Arc::new(AtomicUsize::new(0));
        let mut pages = Pages::new(100_000);
        let mut files: Vec<_> = (0..8).map(|_| Data::default()).collect();
        let bring = |pages: &mut Pages, count| {
            for _ in 0..count {
                out.fetch_add(1, Ordering::Relaxed);
                pages.add(Box::new(Counted(vec![0; PIECE], Arc::clone(&out))));
            }
        };
        bring(&mut pages, 8);
        for file in &mut files {
            file.set_size(&mut pages, PIECE as u64).unwrap();
        }
        assert!(pages.spare().is_empty());
        for file in &mut files[1..] {
            file.set_size(&mut pages, 0).unwrap();
        }
        assert_eq!(pages.spare().len(), 6);
        assert_eq!((out.load(Ordering::Relaxed), pages.used), (2, PAGES));
        // The place of a piece that is gone is taken again.
        let missing = pages.missing(files[7].lacks(3 * PIECE as u64));
        assert_eq!(missing, 2);
        bring(&mut pages, missing);
        files[7].set_size(&mut pages, 3 * PIECE as u64).unwrap();
        assert_eq!((out.load(Ordering::Relaxed), pages.pieces.len()), (4, 8));
    }
}
