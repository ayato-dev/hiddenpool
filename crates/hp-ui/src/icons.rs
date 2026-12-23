//! The icons of the interface: smooth lines from the Lucide set, which gpui-kit carries inside
//! the program. An icon takes the colour of the text around it, so a button that changes
//! colour changes both.

use std::borrow::Cow;

use gpui_kit::assets::Assets;
use gpui_kit::{
    App, AssetSource, IntoElement, Pixels, RenderOnce, Result, SharedString, Styled as _, Window,
    svg,
};

macro_rules! icons {
    ($($name:ident = $file:literal;)+) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum Icon {
            $($name),+
        }

        impl Icon {
            pub const ALL: &'static [Icon] = &[$(Icon::$name),+];

            /// Where gpui-kit keeps the picture.
            #[must_use]
            pub fn path(self) -> &'static str {
                match self {
                    $(Self::$name => concat!("icons/", $file, ".svg")),+
                }
            }
        }
    };
}

icons! {
    Alert = "triangle-alert";
    Bin = "trash";
    Check = "check";
    Close = "x";
    Compass = "compass";
    Copy = "copy";
    Door = "door-open";
    Down = "chevron-down";
    Download = "download";
    Eye = "eye";
    EyeClosed = "eye-off";
    Folder = "folder-open";
    Funnel = "sliders-horizontal";
    Gear = "settings";
    Globe = "globe";
    Hourglass = "hourglass";
    Info = "info";
    Journal = "scroll-text";
    Keyboard = "keyboard";
    Language = "languages";
    License = "scale";
    Lock = "lock";
    LockOpen = "lock-open";
    Maximize = "square";
    Minimize = "minus";
    Moon = "moon";
    More = "ellipsis";
    Palette = "palette";
    Pin = "pin";
    Play = "play";
    Plus = "plus";
    Puzzle = "puzzle";
    Restore = "copy";
    Robot = "bot";
    Search = "search";
    Sound = "volume-2";
    Stop = "square";
    Sun = "sun";
    Undo = "undo-2";
    Up = "chevron-up";
    Users = "users";
    Windows = "app-window";
}

// Those of ours that the components of gpui-kit do not use themselves.
gpui_kit::assets::icon_assets!(
    Extra,
    [
        AppWindow,
        Compass,
        DoorOpen,
        Download,
        Hourglass,
        Keyboard,
        Languages,
        Lock,
        LockOpen,
        Pin,
        Puzzle,
        Scale,
        ScrollText,
        SlidersHorizontal,
        Trash,
        Users,
        Volume2,
        X,
    ]
);

/// Every icon of the interface: those of gpui-kit and those of ours. Give it to the
/// application.
#[derive(Debug, Clone, Copy)]
pub struct Icons;

impl AssetSource for Icons {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        match Extra.load(path)? {
            Some(icon) => Ok(Some(icon)),
            None => Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut paths = Assets.list(path)?;
        paths.extend(Extra.list(path)?);
        Ok(paths)
    }
}

/// An icon on screen.
#[derive(Debug, IntoElement)]
pub struct Glyph {
    icon: Icon,
    size: Pixels,
}

impl Glyph {
    #[must_use]
    pub fn new(icon: Icon, size: Pixels) -> Self {
        Self { icon, size }
    }
}

impl RenderOnce for Glyph {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        svg()
            .flex_none()
            .size(self.size)
            .path(self.icon.path())
            .text_color(window.text_style().color)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_has_a_picture() {
        for icon in Icon::ALL {
            let picture = Icons.load(icon.path());
            assert!(matches!(picture, Ok(Some(_))), "{icon:?} has no picture");
        }
    }
}
