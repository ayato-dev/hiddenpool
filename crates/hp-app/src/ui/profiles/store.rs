//! Profiles, groups, stages and tags as the core has them. Lives as long as the program.

use std::sync::Arc;

use gpui_kit::{Context, EventEmitter};
use hp_domain::command::profiles::{GroupList, ProfileList, StageList, TagList, TagUse};
use hp_domain::error::CommandError;
use hp_domain::profile::{Group, ProfileCard, Stage};
use hp_domain::{GroupId, ProfileId, StageId};

use crate::ui::core_link::CoreLink;

/// Shared with the search, which runs away from the window.
#[derive(Debug, Clone, Default)]
pub struct Lists {
    pub profiles: Arc<Vec<ProfileCard>>,
    pub bin: Arc<Vec<ProfileCard>>,
    pub groups: Arc<Vec<Group>>,
    pub stages: Arc<Vec<Stage>>,
    pub tags: Vec<TagUse>,
}

impl Lists {
    pub fn group(&self, id: GroupId) -> Option<&Group> {
        self.groups.iter().find(|group| group.id == id)
    }

    pub fn stage(&self, id: StageId) -> Option<&Stage> {
        self.stages.iter().find(|stage| stage.id == id)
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

async fn read(core: &CoreLink) -> Result<Lists, CommandError> {
    let list = |in_trash| {
        core.call(ProfileList {
            query: None,
            in_trash,
        })
    };
    // All five run at once; only the waiting is one after another.
    let (profiles, bin) = (list(false), list(true));
    let groups = core.call(GroupList {});
    let stages = core.call(StageList {});
    let tags = core.call(TagList {});
    Ok(Lists {
        profiles: Arc::new(profiles.await?.items),
        bin: Arc::new(bin.await?.items),
        groups: Arc::new(groups.await?),
        stages: Arc::new(stages.await?),
        tags: tags.await?,
    })
}
