//! What the window of the installer says at each moment.

use gpui_kit::{App, SharedString};

use super::{Setup, Stage, Work};
use crate::ui::i18n;
use crate::uninstall;

/// What a text is, which tells how it looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Plain,
    /// The person is about to lose something, or something went wrong.
    Warning,
    /// It runs while the work goes on.
    Percent,
}

/// What stands under the heading.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Text {
    pub(super) words: SharedString,
    pub(super) kind: Kind,
}

/// Everything the window says at one moment.
pub(super) struct Words {
    pub(super) title: SharedString,
    pub(super) text: Option<Text>,
    /// What stands on the one thing to press. `None`: there is a line in its place.
    pub(super) label: Option<SharedString>,
}

/// Where the texts of each kind of work lie.
fn part(work: &Work, is_update: bool) -> &'static str {
    match work {
        Work::Remove { .. } => "removal",
        Work::Install { .. } if is_update => "setup.update",
        Work::Install { .. } => "setup.install",
    }
}

impl Setup {
    /// The words for how things are now.
    pub(super) fn tell(&self, cx: &App) -> Words {
        let (moment, text) = match self.stage {
            Stage::Asks if self.with_data => ("asks", Some(("text_with_data", Kind::Warning))),
            Stage::Asks => ("asks", Some(("text", Kind::Plain))),
            Stage::Waits => ("waits", Some(("text", Kind::Plain))),
            Stage::Works => ("works", None),
            Stage::Done if !self.left().is_empty() => ("partly", Some(("text", Kind::Warning))),
            Stage::Done if self.with_data => ("done", Some(("text_with_data", Kind::Plain))),
            Stage::Done => ("done", Some(("text", Kind::Plain))),
            Stage::Failed(_) => ("failed", Some(("text", Kind::Warning))),
        };
        let code = match self.stage {
            Stage::Failed(code) => code.to_string(),
            _ => String::new(),
        };
        // What has stayed, or what goes.
        let folders = match self.left() {
            [] => self.data.present.as_slice(),
            left => left,
        };
        let folders = uninstall::told(folders);
        let values = [
            ("version", env!("CARGO_PKG_VERSION")),
            ("code", &*code),
            ("folder", &*folders),
        ];
        let part = part(&self.work, self.is_update);
        let fill = |key: &str| -> SharedString {
            let key = format!("{part}.{moment}.{key}");
            i18n::locale(cx).fill(&key, &values).into()
        };
        let label = match self.stage {
            Stage::Waits | Stage::Works => None,
            Stage::Asks => Some(fill("yes")),
            Stage::Done if self.is_removal() => Some(i18n::text("removal.close", cx)),
            Stage::Done => Some(i18n::text("setup.start", cx)),
            Stage::Failed(_) => Some(i18n::text("setup.again", cx)),
        };
        let text = match text {
            Some((key, kind)) => Some(Text {
                words: fill(key),
                kind,
            }),
            None => self.percent(cx),
        };
        Words {
            title: fill("title"),
            text,
            label,
        }
    }

    /// The number above the line, when there is an honest one.
    pub(super) fn percent(&self, cx: &App) -> Option<Text> {
        let share = self.share()?;
        let percent = (share * 100.).floor().to_string();
        Some(Text {
            words: i18n::text_with("setup.percent", "count", &percent, cx),
            kind: Kind::Percent,
        })
    }
}
