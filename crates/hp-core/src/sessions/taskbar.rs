//! The buttons of open profiles in the taskbar. By its icon the person finds the profile they want, and
//! its menu does not start the bare browser. No profile waits for a button or fails without one.

use hp_domain::ProfileId;
use hp_domain::profile::{Picture, ProfileCard, ProfileName};
use hp_platform::process::Identity;
use hp_platform::taskbar::{Button, Taskbar};
use tokio::sync::Notify;

use super::{Entry, SessionsService};

/// The taskbar, and the news that something on an icon may have changed.
#[derive(Default)]
pub struct Buttons {
    taskbar: Taskbar,
    news: Notify,
}

impl Buttons {
    pub fn look_again(&self) {
        self.news.notify_one();
    }
}

/// What the windows of a profile wear.
pub struct Worn {
    button: Button,
    /// What the icon was drawn from. `None`: it is still that of the browser.
    drawn_from: Option<(ProfileName, Option<Picture>)>,
}

impl SessionsService {
    /// Its icon is drawn a moment later, long before the first window.
    pub(super) fn put_into_taskbar(&self, id: ProfileId, browser: &Identity) {
        let buttons = &self.inner.buttons;
        match buttons.taskbar.button(browser) {
            Ok(button) => {
                if let Some(entry) = self.entries().get_mut(&id) {
                    entry.worn = Some(Worn {
                        button,
                        drawn_from: None,
                    });
                }
                buttons.look_again();
            }
            Err(error) => {
                tracing::warn!(profile = %id, %error, "a profile has no button of its own");
            }
        }
    }

    /// Draws the icons of open profiles, and draws them anew when the person has changed them. Call once
    /// at the start.
    pub fn draw_icons(&self) {
        let this = self.clone();
        tokio::spawn(async move {
            loop {
                this.inner.buttons.news.notified().await;
                let worn_by =
                    |(id, entry): (&ProfileId, &Entry)| entry.worn.is_some().then_some(*id);
                let open: Vec<_> = this.entries().iter().filter_map(worn_by).collect();
                match this.inner.parts.store.profiles().get_all(open).await {
                    Ok(cards) => {
                        for card in cards {
                            this.draw_icon(card).await;
                        }
                    }
                    // The program may be ending.
                    Err(error) => tracing::info!(%error, "icons stay as they are"),
                }
            }
        });
    }

    async fn draw_icon(&self, card: ProfileCard) {
        let id = card.id;
        let look = Some((card.name.clone(), card.picture));
        let is_drawn = |entry: &Entry| {
            let worn = entry.worn.as_ref();
            worn.is_none_or(|worn| worn.drawn_from == look)
        };
        // The picture of a locked one is not known.
        if card.is_locked() || self.entries().get(&id).is_none_or(is_drawn) {
            return;
        }
        let draw = self.inner.parts.draw_icon;
        let drawn = tokio::task::spawn_blocking(move || draw(&card)).await;
        let icon = drawn.unwrap_or_else(|error| {
            tracing::error!(profile = %id, %error, "an icon is not drawn");
            None
        });
        let mut entries = self.entries();
        if let Some(worn) = entries.get_mut(&id).and_then(|entry| entry.worn.as_mut()) {
            if let Some(icon) = icon {
                worn.button.draw(icon);
            }
            worn.drawn_from = look;
        }
    }
}
