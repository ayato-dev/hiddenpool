//! The files and folders of a disk: how they are called, what is told of them and what is in them.

use std::collections::{BTreeMap, HashMap};
use std::ops::Bound;

use hp_platform::volume::{Answer, Info, Refusal, SLASH, Security, Times, attributes, capital};

use crate::pages::{Data, Pages};

pub const ROOT: u64 = 1;

/// A name for looking it up: capitals and small letters are the same.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Key(Box<[u16]>);

impl Key {
    fn of(name: &[u16]) -> Self {
        Self(name.iter().map(|unit| capital(*unit)).collect())
    }
}

#[derive(Debug)]
struct Node {
    /// The folder it is in, and its name there. `None`: it is everything, or it has been deleted and
    /// somebody still has it open.
    place: Option<(u64, Key)>,
    /// In the letters it was made with.
    name: Box<[u16]>,
    attributes: u32,
    times: Times,
    /// Somebody has told when it was written. What Windows still brings of what was written before
    /// does not change that.
    is_dated: bool,
    security: Security,
    inside: BTreeMap<Key, u64>,
    data: Data,
    openings: usize,
}

impl Node {
    fn new(name: &[u16], attributes: u32, security: Security, now: u64) -> Self {
        Self {
            place: None,
            name: name.into(),
            attributes,
            times: Times::all(now),
            is_dated: false,
            security,
            inside: BTreeMap::new(),
            data: Data::default(),
            openings: 0,
        }
    }

    fn is_folder(&self) -> bool {
        self.attributes & attributes::FOLDER != 0
    }

    fn touch(&mut self, now: u64) {
        self.times.written = now;
        self.times.changed = now;
        self.is_dated = false;
    }
}

/// The names in `\folder\file`.
fn names_in(path: &[u16]) -> Vec<&[u16]> {
    let names = path.split(|unit| *unit == SLASH);
    names.filter(|name| !name.is_empty()).collect()
}

#[derive(Debug)]
pub struct Tree {
    nodes: HashMap<u64, Node>,
    pages: Pages,
    last: u64,
}

impl Tree {
    /// `attributes`: of the folder everything is in.
    pub fn new(pages: Pages, attributes: u32, security: Security, now: u64) -> Self {
        let root = Node::new(&[], attributes | attributes::FOLDER, security, now);
        Self {
            nodes: HashMap::from([(ROOT, root)]),
            pages,
            last: ROOT,
        }
    }

    pub fn pages(&mut self) -> &mut Pages {
        &mut self.pages
    }

    fn node(&self, id: u64) -> Answer<&Node> {
        self.nodes.get(&id).ok_or(Refusal::NotFound)
    }

    fn node_mut(&mut self, id: u64) -> Answer<&mut Node> {
        self.nodes.get_mut(&id).ok_or(Refusal::NotFound)
    }

    fn folder(&self, id: u64) -> Answer<&BTreeMap<Key, u64>> {
        let node = self.node(id)?;
        if node.is_folder() {
            Ok(&node.inside)
        } else {
            Err(Refusal::NotAFolder)
        }
    }

    fn walk(&self, names: &[&[u16]]) -> Answer<u64> {
        let mut at = ROOT;
        for (number, name) in names.iter().enumerate() {
            let is_last = number + 1 == names.len();
            let inside = self.folder(at).map_err(|_| Refusal::NoPath)?;
            at = *inside.get(&Key::of(name)).ok_or(if is_last {
                Refusal::NotFound
            } else {
                Refusal::NoPath
            })?;
        }
        Ok(at)
    }

    pub fn find(&self, path: &[u16]) -> Answer<u64> {
        self.walk(&names_in(path))
    }

    /// The folder where something with this path would be, and how it would be called there.
    fn place_for<'a>(&self, names: &[&'a [u16]]) -> Answer<(u64, &'a [u16])> {
        // The folder everything is in is always there.
        let (name, above) = names.split_last().ok_or(Refusal::Exists)?;
        let folder = self.walk(above).map_err(|_| Refusal::NoPath)?;
        self.folder(folder).map_err(|_| Refusal::NoPath)?;
        Ok((folder, name))
    }

    pub fn create(
        &mut self,
        path: &[u16],
        attributes: u32,
        security: Security,
        room: u64,
        now: u64,
    ) -> Answer<u64> {
        let names = names_in(path);
        let (folder, name) = self.place_for(&names)?;
        let place = Key::of(name);
        if self.folder(folder)?.contains_key(&place) {
            return Err(Refusal::Exists);
        }
        let is_folder = attributes & attributes::FOLDER != 0;
        let new = if is_folder { 0 } else { attributes::ARCHIVE };
        // Whatever is not to be looked into has nothing inside that is.
        let above = self.node(folder)?.attributes & attributes::NOT_INDEXED;
        let attributes = tidy(attributes, is_folder) | new | above;
        let mut node = Node::new(name, attributes, security, now);
        self.pages.count()?;
        if let Err(refusal) = node.data.set_room(&mut self.pages, room) {
            self.pages.discount();
            return Err(refusal);
        }
        self.last += 1;
        let id = self.last;
        self.nodes.insert(id, node);
        self.put(id, folder, place, now)?;
        Ok(id)
    }

    fn put(&mut self, id: u64, folder: u64, key: Key, now: u64) -> Answer<()> {
        let above = self.node_mut(folder)?;
        above.inside.insert(key.clone(), id);
        above.touch(now);
        self.node_mut(id)?.place = Some((folder, key));
        Ok(())
    }

    /// Nobody finds it any more. Whoever has it open keeps it.
    fn take_away(&mut self, id: u64, now: u64) -> Answer<()> {
        if let Some((folder, key)) = self.node_mut(id)?.place.take() {
            let folder = self.node_mut(folder)?;
            folder.inside.remove(&key);
            folder.touch(now);
        }
        Ok(())
    }

    pub fn delete(&mut self, id: u64, now: u64) -> Answer<()> {
        // A file that deletes itself when it is closed is not asked about before.
        self.may_delete(id)?;
        self.take_away(id, now)?;
        self.forget(id);
        Ok(())
    }

    /// Whatever nobody finds and nobody has open is gone.
    fn forget(&mut self, id: u64) {
        let is_gone = |node: &Node| node.place.is_none() && node.openings == 0;
        if id != ROOT
            && self.nodes.get(&id).is_some_and(is_gone)
            && let Some(mut node) = self.nodes.remove(&id)
        {
            // Less room is always there.
            let _ = node.data.set_size(&mut self.pages, 0);
            self.pages.discount();
        }
    }

    pub fn may_delete(&self, id: u64) -> Answer<()> {
        if id == ROOT {
            return Err(Refusal::Denied);
        }
        if self.node(id)?.inside.is_empty() {
            Ok(())
        } else {
            Err(Refusal::NotEmpty)
        }
    }

    pub fn open(&mut self, id: u64) -> Answer<()> {
        self.node_mut(id)?.openings += 1;
        Ok(())
    }

    pub fn close(&mut self, id: u64) {
        if let Some(node) = self.nodes.get_mut(&id) {
            node.openings -= 1;
            // Windows has brought everything as soon as nobody has it open.
            node.is_dated &= node.openings > 0;
        }
        self.forget(id);
    }

    pub fn info(&self, id: u64) -> Answer<Info> {
        let node = self.node(id)?;
        Ok(Info {
            attributes: node.attributes,
            size: node.data.size(),
            room: node.data.room(),
            times: node.times,
            number: id,
        })
    }

    /// The path in the letters its names were made with.
    pub fn path(&self, id: u64) -> Vec<u16> {
        let (mut names, mut at) = (Vec::new(), id);
        while let Some(Node {
            place: Some((folder, _)),
            name,
            ..
        }) = self.nodes.get(&at)
        {
            names.push(name);
            at = *folder;
        }
        if names.is_empty() {
            return vec![SLASH];
        }
        let names = names.into_iter().rev();
        names
            .flat_map(|name| std::iter::once(SLASH).chain(name.iter().copied()))
            .collect()
    }

    pub fn security(&self, id: u64) -> Answer<&Security> {
        Ok(&self.node(id)?.security)
    }

    pub fn set_security(&mut self, id: u64, security: Security, now: u64) -> Answer<()> {
        let node = self.node_mut(id)?;
        node.security = security;
        node.times.changed = now;
        Ok(())
    }

    /// Empties the file.
    pub fn overwrite(
        &mut self,
        id: u64,
        attributes: u32,
        replace: bool,
        room: u64,
        now: u64,
    ) -> Answer<()> {
        let node = self.nodes.get_mut(&id).ok_or(Refusal::NotFound)?;
        if node.is_folder() {
            return Err(Refusal::Exists);
        }
        node.data.set_size(&mut self.pages, 0)?;
        node.data.set_room(&mut self.pages, room)?;
        let kept = if replace { 0 } else { node.attributes };
        node.attributes = tidy(attributes | kept, false) | attributes::ARCHIVE;
        node.touch(now);
        Ok(())
    }

    /// Notes that something was written to the file. `is_late`: Windows brings what somebody has
    /// written a while ago.
    pub fn touch(&mut self, id: u64, is_late: bool, now: u64) -> Answer<()> {
        let node = self.node_mut(id)?;
        if !(is_late && node.is_dated) {
            node.touch(now);
        }
        Ok(())
    }

    /// `None` leaves the attributes as they are, and a zero a moment.
    pub fn describe(&mut self, id: u64, attributes: Option<u32>, times: Times) -> Answer<()> {
        let node = self.node_mut(id)?;
        if let Some(attributes) = attributes {
            node.attributes = tidy(attributes, node.is_folder());
        }
        node.is_dated |= times.written != 0;
        let known = &mut node.times;
        for (moment, new) in [
            (&mut known.created, times.created),
            (&mut known.read, times.read),
            (&mut known.written, times.written),
            (&mut known.changed, times.changed),
        ] {
            if new != 0 {
                *moment = new;
            }
        }
        Ok(())
    }

    /// The data of a file and the pages they lie in.
    pub fn data(&mut self, id: u64) -> Answer<(&mut Data, &mut Pages)> {
        let node = self.nodes.get_mut(&id).ok_or(Refusal::NotFound)?;
        if node.is_folder() {
            return Err(Refusal::IsAFolder);
        }
        Ok((&mut node.data, &mut self.pages))
    }

    pub fn rename(&mut self, id: u64, to: &[u16], replace: bool, now: u64) -> Answer<()> {
        let names = names_in(to);
        if self.node(id)?.place.is_none() {
            return Err(Refusal::Denied);
        }
        let (folder, name) = self.place_for(&names)?;
        if self.is_inside(folder, id) {
            return Err(Refusal::Denied);
        }
        let key = Key::of(name);
        // Only the letters of its name may change.
        let there = self.folder(folder)?.get(&key).copied();
        if let Some(there) = there.filter(|there| *there != id) {
            if !replace {
                return Err(Refusal::Exists);
            }
            if self.node(there)?.is_folder() {
                return Err(Refusal::Denied);
            }
            self.delete(there, now)?;
        }
        self.take_away(id, now)?;
        self.put(id, folder, key, now)?;
        let node = self.node_mut(id)?;
        node.name = name.into();
        node.times.changed = now;
        Ok(())
    }

    /// Whether `id` is this folder or lies somewhere in it.
    fn is_inside(&self, mut id: u64, folder: u64) -> bool {
        loop {
            if id == folder {
                return true;
            }
            match self.nodes.get(&id).map(|node| &node.place) {
                Some(Some((above, _))) => id = *above,
                _ => return false,
            }
        }
    }

    /// The names in a folder after `last` in their order, the folder itself and the one above it
    /// first.
    pub fn list(
        &self,
        id: u64,
        last: Option<&[u16]>,
        tell: &mut dyn FnMut(&[u16], &Info) -> bool,
    ) -> Answer<()> {
        const DOT: u16 = b'.' as u16;
        const ITSELF: &[u16] = &[DOT];
        const ABOVE: &[u16] = &[DOT, DOT];
        let inside = self.folder(id)?;
        let above = self.node(id)?.place.as_ref().map(|(above, _)| *above);
        let is_after = |name: &[u16]| match last {
            None => true,
            Some(last) => last == ITSELF && name == ABOVE,
        };
        for (name, id) in above
            .into_iter()
            .flat_map(|above| [(ITSELF, id), (ABOVE, above)])
        {
            if is_after(name) && !tell(name, &self.info(id)?) {
                return Ok(());
            }
        }
        let from = match last {
            Some(last) if last != ITSELF && last != ABOVE => Bound::Excluded(Key::of(last)),
            _ => Bound::Unbounded,
        };
        for id in inside.range((from, Bound::Unbounded)).map(|(_, id)| *id) {
            if !tell(&self.node(id)?.name, &self.info(id)?) {
                break;
            }
        }
        Ok(())
    }

    pub fn look_up(&self, folder: u64, name: &[u16]) -> Answer<(Vec<u16>, Info)> {
        let id = self.folder(folder)?.get(&Key::of(name));
        let id = *id.ok_or(Refusal::NotFound)?;
        Ok((self.node(id)?.name.to_vec(), self.info(id)?))
    }
}

/// Whether something is a folder never changes, and "no others" is not kept.
fn tidy(given: u32, is_folder: bool) -> u32 {
    let given = given & !(attributes::NORMAL | attributes::FOLDER);
    if is_folder {
        given | attributes::FOLDER
    } else {
        given
    }
}
