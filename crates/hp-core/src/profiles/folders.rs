//! The folders with the data of the browsers. All of it is blocking work with the disk.

use std::collections::HashSet;
use std::ffi::OsStr;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use hp_domain::ProfileId;
use hp_platform::files::{patiently, remove_folder};
use hp_platform::memory;
use tokio::sync::{Mutex, OwnedMutexGuard};
use uuid::Uuid;

use crate::app_env::folder_size;

/// Holds the folders on their way out and in, next to the profiles: moving there is a rename.
const PURGE: &str = ".purge";
/// The ending of the folder with the archives of a profile.
const SEALED: &str = ".sealed";
/// The ending of the folder where an archive is unpacked.
const OPENING: &str = ".opening";
/// The ending of the folder with what lay at the places of a profile when it came back in a file: its
/// database had forgotten it.
const FORGOTTEN: &str = ".old";
/// How the names of temporary folders begin. Whatever else lies beside them waits only to be
/// deleted.
const TEMPORARY: &str = "check-";

#[derive(Debug, Clone)]
pub(crate) struct ProfileFolders {
    root: PathBuf,
    moving: Arc<Mutex<()>>,
}

impl ProfileFolders {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            moving: Arc::default(),
        }
    }

    /// For whoever moves folders of profiles in or out of `.purge`: tidying must not put back what a
    /// purge has just set aside, nor delete what is about to become a profile.
    pub async fn alone(&self) -> OwnedMutexGuard<()> {
        Arc::clone(&self.moving).lock_owned().await
    }

    pub fn path(&self, id: ProfileId) -> PathBuf {
        self.root.join(id.to_string())
    }

    /// Where everything lies that is not at its place: on its way out, or on its way in until the
    /// database knows of the profile. [`Self::put_back`] ends that.
    pub fn aside(&self) -> Self {
        Self {
            root: self.root.join(PURGE),
            moving: Arc::clone(&self.moving),
        }
    }

    /// The archives of a profile with a password.
    pub fn archives(&self, id: ProfileId) -> PathBuf {
        self.root.join(format!("{id}{SEALED}"))
    }

    pub fn archive(&self, id: ProfileId, generation: u64, ending: &str) -> PathBuf {
        self.archives(id).join(format!("{generation}.{ending}"))
    }

    /// The profiles with archives, whatever the database knows of them.
    pub fn with_archives(&self) -> Vec<ProfileId> {
        let entries = std::fs::read_dir(&self.root)
            .into_iter()
            .flatten()
            .flatten();
        let id = |name: &str| name.strip_suffix(SEALED)?.parse().ok();
        entries
            .filter_map(|entry| id(entry.file_name().to_str()?))
            .collect()
    }

    /// Where an archive is unpacked: at its place a folder is always whole.
    pub fn opening(&self, id: ProfileId) -> PathBuf {
        self.root.join(format!("{id}{OPENING}"))
    }

    /// Whether something of a profile with a password is not in its archive, or is there and beside
    /// it as well.
    pub fn lies_open(&self, id: ProfileId) -> bool {
        let data = self.path(id);
        data.exists() || self.opening(id).exists() || self.thrown(&data).next().is_some()
    }

    /// Everything of the profile: its place, and where it lies when it is not there.
    fn places(&self, id: ProfileId) -> [(PathBuf, PathBuf); 4] {
        let purge = self.root.join(PURGE);
        ["", SEALED, OPENING, FORGOTTEN].map(|ending| {
            let name = format!("{id}{ending}");
            (self.root.join(&name), purge.join(name))
        })
    }

    /// An empty folder at the place of what is there.
    pub fn begin_anew(&self, folder: &Path) -> std::io::Result<()> {
        let gone = self.throw_away(folder);
        // What has left its place is in nobody's way.
        if folder.exists() {
            gone?;
        }
        std::fs::create_dir_all(folder)
    }

    /// Takes a folder away from its place at once, so nobody can mistake what is left of it for the
    /// whole, and deletes it. An error tells that something of it is still there: at its place, or
    /// on its way out, where the next call and [`Self::tidy`] try again.
    pub fn throw_away(&self, folder: &Path) -> std::io::Result<()> {
        if folder.exists() {
            memory::uncover(folder).map_err(std::io::Error::other)?;
            let purge = self.root.join(PURGE);
            let aside = purge.join(format!("{}{}", Uuid::new_v4(), ending_of(folder)));
            patiently(|| {
                std::fs::create_dir_all(&purge)?;
                std::fs::rename(folder, &aside)
            })?;
        }
        patiently(|| {
            self.thrown(folder)
                .try_for_each(|left| remove_folder(&left))
        })
    }

    /// What is left of the folder after [`Self::throw_away`].
    fn thrown(&self, folder: &Path) -> impl Iterator<Item = PathBuf> + use<> {
        let ending = ending_of(folder);
        let is_of_it = move |left: &PathBuf| left.to_string_lossy().ends_with(&ending);
        self.on_their_way_out().filter(is_of_it)
    }

    /// A folder for work whose files nobody keeps. What a crash leaves of it goes at the next
    /// start.
    pub fn temporary(&self) -> PathBuf {
        let name = format!("{TEMPORARY}{}", Uuid::new_v4().simple());
        self.root.join(PURGE).join(name)
    }

    /// The temporary folders there are now. Before anybody has asked for one, they are what a
    /// crash has left.
    pub fn all_temporary(&self) -> Vec<PathBuf> {
        let folders = self.on_their_way_out();
        folders.filter(|folder| is_temporary(folder)).collect()
    }

    fn on_their_way_out(&self) -> impl Iterator<Item = PathBuf> + use<> {
        let entries = std::fs::read_dir(self.root.join(PURGE));
        let entries = entries.into_iter().flatten().flatten();
        entries.map(|entry| entry.path())
    }

    pub fn size(&self, ids: &[ProfileId]) -> u64 {
        let folders = ids.iter().flat_map(|id| self.places(*id));
        folders.map(|(place, _)| folder_size(&place, &[])).sum()
    }

    /// Moves the folders out of the way. Answers with the profiles that have no folder at its
    /// place any more; one with a folder in use stays as it is.
    pub fn set_aside(&self, ids: Vec<ProfileId>) -> Vec<ProfileId> {
        if let Err(e) = std::fs::create_dir_all(self.root.join(PURGE)) {
            tracing::warn!(error = %e, "cannot create the folder for deleted profiles");
        }
        let is_gone = |(place, aside): (PathBuf, PathBuf)| match std::fs::rename(&place, aside) {
            Ok(()) => true,
            Err(e) if e.kind() == ErrorKind::NotFound && !place.exists() => true,
            Err(e) => {
                tracing::info!(error = %e, "the data of a profile is in use");
                false
            }
        };
        let is_set_aside = |id: &ProfileId| {
            let is_set_aside = self.places(*id).into_iter().all(is_gone);
            if !is_set_aside {
                self.put_back(&[*id]);
            }
            is_set_aside
        };
        ids.into_iter().filter(is_set_aside).collect()
    }

    /// Moves everything that lies at the places of the profile out of the way of what comes back in
    /// a file. It may be newer, so it stays as long as the profile.
    pub fn spare(&self, id: ProfileId) -> std::io::Result<()> {
        let [data, archives, opening, _] = self.places(id);
        [data, archives, opening]
            .iter()
            .try_for_each(|(place, _)| self.spare_place(id, place))
    }

    fn spare_place(&self, id: ProfileId, place: &Path) -> std::io::Result<()> {
        let Some(name) = place.file_name().filter(|_| place.exists()) else {
            return Ok(());
        };
        let forgotten = self.root.join(format!("{id}{FORGOTTEN}"));
        let forgotten = forgotten.join(Uuid::new_v4().to_string());
        std::fs::create_dir_all(&forgotten)?;
        std::fs::rename(place, forgotten.join(name))?;
        tracing::warn!(profile = %id, "data nobody knows of are put aside");
        Ok(())
    }

    /// Whether all of it is at its place now. Only a crash can have left something there: nobody
    /// has got to [`Self::spare`] it.
    pub fn put_back(&self, ids: &[ProfileId]) -> bool {
        let mut is_back = true;
        for (id, (place, aside)) in ids
            .iter()
            .flat_map(|id| self.places(*id).map(|at| (id, at)))
        {
            if aside.exists()
                && let Err(e) = self
                    .spare_place(*id, &place)
                    .and_then(|()| std::fs::rename(&aside, &place))
            {
                tracing::error!(profile = %id, error = %e, "cannot put the data of a profile back");
                is_back = false;
            }
        }
        is_back
    }

    pub fn is_aside(&self, id: ProfileId) -> bool {
        self.places(id).iter().any(|(_, aside)| aside.exists())
    }

    /// What cannot be deleted now is deleted by [`Self::tidy`] at the next start.
    pub fn delete_set_aside(&self, ids: &[ProfileId]) {
        for (_, aside) in ids.iter().flat_map(|id| self.places(*id)) {
            delete_folder(&aside);
        }
    }

    /// Gives up what [`Self::set_aside`] has moved. Answers with what is to be deleted.
    pub fn give_up(&self, ids: &[ProfileId]) -> Vec<PathBuf> {
        let aside = ids.iter().flat_map(|id| self.places(*id));
        let aside = aside.filter_map(|(_, aside)| aside.exists().then_some(aside));
        aside.map(|folder| self.nameless(folder)).collect()
    }

    /// Puts back what belongs to the `known` profiles, and answers with what is to be deleted.
    /// Somebody may be at work in the temporary folders, so they stay.
    pub fn tidy(&self, known: &HashSet<ProfileId>) -> Vec<PathBuf> {
        let mut given_up = Vec::new();
        for folder in self.on_their_way_out().filter(|it| !is_temporary(it)) {
            match profile_of(&folder) {
                Some(id) if known.contains(&id) => {
                    self.put_back(&[id]);
                }
                _ => given_up.push(self.nameless(folder)),
            }
        }
        given_up
    }

    /// Under a name nobody looks for. Gigabytes take a while to go, and meanwhile their profile may
    /// come back in a file.
    fn nameless(&self, folder: PathBuf) -> PathBuf {
        let nameless = self.root.join(PURGE).join(Uuid::new_v4().to_string());
        match std::fs::rename(&folder, &nameless) {
            Ok(()) => nameless,
            Err(_) => folder,
        }
    }
}

/// Tells whose folder it was when it lies among others under a name of its own.
fn ending_of(folder: &Path) -> String {
    let name = folder.file_name().unwrap_or_default();
    format!(".{}", name.to_string_lossy())
}

fn is_temporary(folder: &Path) -> bool {
    let name = folder.file_name().and_then(OsStr::to_str);
    name.is_some_and(|name| name.starts_with(TEMPORARY))
}

/// Whose folder it is, whatever its ending.
fn profile_of(folder: &Path) -> Option<ProfileId> {
    let name = folder.file_name()?.to_str()?;
    name.split('.').next()?.parse().ok()
}

pub(super) fn delete_folders(folders: Vec<PathBuf>) {
    for folder in folders {
        delete_folder(&folder);
    }
}

fn delete_folder(path: &Path) {
    if let Err(error) = remove_folder(path) {
        tracing::warn!(%error, "the data of a deleted profile stay for now");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make(folder: &Path) {
        std::fs::create_dir_all(folder.join("browser")).unwrap();
    }

    #[test]
    fn work_that_goes_on_is_not_tidied_away() {
        let root = tempfile::tempdir().unwrap();
        let folders = ProfileFolders::new(root.path().to_path_buf());
        let (known, gone) = (ProfileId::new(), ProfileId::new());
        for place in [folders.path(known), folders.opening(known)] {
            make(&place);
        }
        for (_, aside) in folders.places(gone) {
            make(&aside);
        }
        assert_eq!(folders.set_aside(vec![known]), [known]);
        let work = folders.temporary();
        make(&work);
        delete_folders(folders.tidy(&HashSet::from([known])));
        assert!(folders.path(known).exists() && folders.opening(known).exists());
        let left: Vec<_> = folders.on_their_way_out().collect();
        assert_eq!(left, [work]);
        assert_eq!(folders.all_temporary(), left);
    }

    /// What cannot be deleted leaves its place all the same.
    #[cfg(unix)]
    #[test]
    fn whatever_is_thrown_away_leaves_its_place_and_goes_later() {
        use std::os::unix::fs::PermissionsExt as _;
        let root = tempfile::tempdir().unwrap();
        let folders = ProfileFolders::new(root.path().to_path_buf());
        let folder = folders.path(ProfileId::new());
        folders.throw_away(&folder).unwrap();
        make(&folder);
        folders.throw_away(&folder).unwrap();
        assert_eq!(
            (folder.exists(), folders.on_their_way_out().count()),
            (false, 0)
        );

        // Nobody but the administrator of the computer can take anything out of such a folder.
        make(&folder);
        let held = folder.join("browser");
        std::fs::write(held.join("Cookies"), "").unwrap();
        let access = |mode| std::fs::Permissions::from_mode(mode);
        std::fs::set_permissions(&held, access(0o500)).unwrap();
        if std::fs::write(held.join("x"), "").is_ok() {
            return;
        }
        assert!(folders.throw_away(&folder).is_err());
        assert!(!folder.exists());
        let left: Vec<_> = folders.on_their_way_out().collect();
        std::fs::set_permissions(left[0].join("browser"), access(0o700)).unwrap();
        delete_folders(folders.tidy(&HashSet::new()));
        assert_eq!(folders.on_their_way_out().count(), 0);
    }

    /// Whoever tries again must not take it for gone, and what is left of others is not its own.
    #[test]
    fn what_is_left_of_a_thrown_away_folder_is_known_and_goes_with_the_next_try() {
        let root = tempfile::tempdir().unwrap();
        let folders = ProfileFolders::new(root.path().to_path_buf());
        let (id, other) = (ProfileId::new(), ProfileId::new());
        let left = |id| format!("{}{}", Uuid::new_v4(), ending_of(&folders.path(id)));
        for name in [left(id), left(id), left(other)] {
            make(&root.path().join(PURGE).join(name));
        }
        assert!(folders.lies_open(id) && !folders.is_aside(id));
        folders.throw_away(&folders.path(id)).unwrap();
        assert!(!folders.lies_open(id) && folders.lies_open(other));
        delete_folders(folders.tidy(&HashSet::from([id, other])));
        assert_eq!(folders.on_their_way_out().count(), 0);
    }

    /// They may take minutes to go, and a file with the same profile is opened meanwhile.
    #[test]
    fn what_is_being_deleted_is_in_nobodys_way() {
        let root = tempfile::tempdir().unwrap();
        let folders = ProfileFolders::new(root.path().to_path_buf());
        let (id, left) = (ProfileId::new(), ProfileId::new());
        make(&folders.path(id));
        make(&folders.aside().path(left));
        assert_eq!(folders.set_aside(vec![id]), [id]);
        let mut given_up = folders.give_up(&[id]);
        given_up.extend(folders.tidy(&HashSet::new()));
        for id in [id, left] {
            assert!(!folders.is_aside(id));
            make(&folders.aside().path(id));
        }
        delete_folders(given_up);
        assert!(folders.is_aside(id) && folders.is_aside(left));
        assert_eq!(folders.on_their_way_out().count(), 2);
    }

    /// Its database has forgotten a profile, and then it comes back in a file.
    #[test]
    fn whatever_lies_at_the_place_of_a_profile_is_spared() {
        let root = tempfile::tempdir().unwrap();
        let folders = ProfileFolders::new(root.path().to_path_buf());
        let id = ProfileId::new();
        for round in 1..=2 {
            make(&folders.path(id));
            make(&folders.archives(id));
            make(&folders.aside().path(id));
            // The second time a crash has come before that.
            if round == 1 {
                folders.spare(id).unwrap();
            }
            assert!(folders.put_back(&[id]));
        }
        let spared = root.path().join(format!("{id}{FORGOTTEN}"));
        assert_eq!(std::fs::read_dir(&spared).unwrap().count(), 3);
        // It goes with the profile.
        assert_eq!(folders.set_aside(vec![id]), [id]);
        assert!(!spared.exists() && !folders.path(id).exists());
    }

    #[test]
    fn a_profile_is_set_aside_as_a_whole_or_not_at_all() {
        let root = tempfile::tempdir().unwrap();
        let folders = ProfileFolders::new(root.path().to_path_buf());
        let id = ProfileId::new();
        make(&folders.path(id));
        make(&folders.archives(id));
        // Something is in the way of the second one.
        let [_, (_, in_the_way), ..] = folders.places(id);
        make(&in_the_way);
        assert_eq!(folders.set_aside(vec![id]), []);
        assert!(folders.path(id).exists() && folders.archives(id).exists());
    }
}
