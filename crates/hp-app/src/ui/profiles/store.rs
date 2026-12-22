//! Profiles, groups, stages and tags as the core has them. Lives as long as the program.

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::{App, Context, EventEmitter};
use hp_domain::command::profiles::{GroupList, ProfileList, StageList, TagList, TagUse};
use hp_domain::command::sessions::SessionList;
use hp_domain::error::CommandError;
use hp_domain::profile::{Group, ProfileCard, Stage};
use hp_domain::session::{Session, SessionState};
use hp_domain::{GroupId, ProfileId, StageId};

use crate::ui::core_link::CoreLink;
use crate::ui::sounds::{self, Sound};

/// Shared with the search, which runs away from the window.
#[derive(Debug, Clone, Default)]
pub struct Lists {
    pub profiles: Arc<Vec<ProfileCard>>,
    pub bin: Arc<Vec<ProfileCard>>,
    pub groups: Arc<Vec<Group>>,
    pub stages: Arc<Vec<Stage>>,
    pub tags: Vec<TagUse>,
    /// Profiles that are not simply closed.
    pub sessions: Arc<HashMap<ProfileId, SessionState>>,
}

impl Lists {
    pub fn group(&self, id: GroupId) -> Option<&Group> {
        self.groups.iter().find(|group| group.id == id)
    }

    pub fn stage(&self, id: StageId) -> Option<&Stage> {
        self.stages.iter().find(|stage| stage.id == id)
    }

    /// What the profile is doing; nothing when it is simply closed.
    pub fn session(&self, id: ProfileId) -> Option<&SessionState> {
        self.sessions.get(&id)
    }

    /// Browsers that run or are about to.
    pub fn open_count(&self) -> usize {
        let active = self.sessions.values().filter(|state| state.is_active());
        active.count()
    }

    /// Outside the bin.
    pub fn profile(&self, id: ProfileId) -> Option<&ProfileCard> {
        self.profiles.iter().find(|card| card.id == id)
    }
}

/// Whether [`ProfilesStore::lists`] can be shown.
pub enum Reading {
    First,
    Done,
    Failed(CommandError),
}

pub struct ProfilesStore {
    core: CoreLink,
    lists: Lists,
    reading: Reading,
    /// A read is on its way.
    busy: bool,
    /// Something changed after the read on its way had begun.
    again: bool,
}

/// The lists have changed.
pub struct Changed;

impl EventEmitter<Changed> for ProfilesStore {}

impl ProfilesStore {
    pub fn new(core: CoreLink, cx: &mut Context<Self>) -> Self {
        let mut store = Self {
            core,
            lists: Lists::default(),
            reading: Reading::First,
            busy: false,
            again: false,
        };
        store.refresh(cx);
        store
    }

    pub fn lists(&self) -> &Lists {
        &self.lists
    }

    pub fn reading(&self) -> &Reading {
        &self.reading
    }

    /// Reads everything again. While one read is on its way, any number of further calls
    /// become one more read after it.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            self.again = true;
            return;
        }
        self.busy = true;
        let core = self.core.clone();
        cx.spawn(async move |this, cx| {
            let lists = read(&core).await;
            // The store lives as long as the program; there is nobody to tell after its end.
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                match lists {
                    Ok(lists) => {
                        this.hear(&lists.sessions, cx);
                        this.lists = lists;
                        this.reading = Reading::Done;
                    }
                    Err(error) => {
                        tracing::error!(%error, "cannot read the profiles");
                        this.reading = Reading::Failed(error);
                    }
                }
                cx.emit(Changed);
                cx.notify();
                if std::mem::take(&mut this.again) {
                    this.refresh(cx);
                }
            });
        })
        .detach();
    }
}

impl ProfilesStore {
    /// Shows every state of a profile there is, for pictures.
    #[cfg(feature = "test-support")]
    pub fn pretend_sessions(&mut self, cx: &mut Context<Self>) {
        use hp_domain::session::LaunchProblem;
        let states = [
            SessionState::Running { since: 0 },
            SessionState::Failed(LaunchProblem::NotInstalled),
            SessionState::Starting,
            SessionState::Queued,
            SessionState::Closing { stuck: true },
            SessionState::Failed(LaunchProblem::Crashed { code: 0xC000_0005 }),
            SessionState::Failed(LaunchProblem::Blocked),
        ];
        let mut cards: Vec<&ProfileCard> = self.lists.profiles.iter().collect();
        cards.sort_by_key(|card| (!card.pinned, card.name.to_string()));
        let sessions = cards.iter().map(|card| card.id).zip(states);
        self.lists.sessions = Arc::new(sessions.collect());
        cx.emit(Changed);
        cx.notify();
    }

    /// Reads only what the profiles are doing: that changes much more often than the rest.
    pub fn refresh_sessions(&mut self, cx: &mut Context<Self>) {
        let answer = self.core.call(SessionList {});
        cx.spawn(async move |this, cx| {
            let sessions = match answer.await {
                Ok(sessions) => by_profile(sessions),
                Err(error) => {
                    tracing::error!(%error, "cannot read which profiles are open");
                    return;
                }
            };
            let _ = this.update(cx, |this, cx| {
                this.hear(&sessions, cx);
                this.lists.sessions = sessions;
                cx.emit(Changed);
                cx.notify();
            });
        })
        .detach();
    }

    /// Whoever waits for a profile may look elsewhere.
    fn hear(&self, new: &HashMap<ProfileId, SessionState>, cx: &mut App) {
        let waited = |id: &ProfileId| {
            let old = self.lists.sessions.get(id);
            matches!(old, Some(SessionState::Starting | SessionState::Queued))
        };
        let mut ended = new.iter().filter(|(id, _)| waited(id));
        let sound = ended.find_map(|(_, state)| match state {
            SessionState::Running { .. } => Some(Sound::Done),
            SessionState::Failed(_) => Some(Sound::Failed),
            _ => None,
        });
        if let Some(sound) = sound {
            sounds::play(sound, cx);
        }
    }
}

fn by_profile(sessions: Vec<Session>) -> Arc<HashMap<ProfileId, SessionState>> {
    let sessions = sessions.into_iter();
    Arc::new(
        sessions
            .map(|session| (session.profile_id, session.state))
            .collect(),
    )
}

async fn read(core: &CoreLink) -> Result<Lists, CommandError> {
    let list = |in_trash| {
        core.call(ProfileList {
            query: None,
            in_trash,
        })
    };
    // All six run at once; only the waiting is one after another.
    let (profiles, bin) = (list(false), list(true));
    let groups = core.call(GroupList {});
    let stages = core.call(StageList {});
    let tags = core.call(TagList {});
    let sessions = core.call(SessionList {});
    Ok(Lists {
        profiles: Arc::new(profiles.await?.items),
        bin: Arc::new(bin.await?.items),
        groups: Arc::new(groups.await?),
        stages: Arc::new(stages.await?),
        tags: tags.await?,
        sessions: by_profile(sessions.await?),
    })
}
