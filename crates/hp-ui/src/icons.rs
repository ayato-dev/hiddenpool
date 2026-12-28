//! The icons of the interface: smooth lines from the Lucide set, which gpui-kit carries inside
//! the program. An icon takes the colour of the text around it, so a button that changes
//! colour changes both.

use std::borrow::Cow;
use std::time::Duration;

use gpui_kit::assets::Assets;
use gpui_kit::{
    Animation, AnimationExt as _, App, AssetSource, IntoElement, Pixels, RenderOnce, Result,
    SharedString, Styled as _, Transformation, Window, percentage, svg,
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
    Back = "chevron-left";
    Bin = "trash";
    Bookmark = "bookmark";
    Check = "check";
    Chip = "cpu";
    Close = "x";
    Compass = "compass";
    Cookie = "cookie";
    Copy = "copy";
    Door = "door-open";
    Down = "chevron-down";
    Download = "download";
    Eye = "eye";
    EyeClosed = "eye-off";
    Fingerprint = "fingerprint-pattern";
    Flag = "flag";
    Folder = "folder-open";
    Funnel = "sliders-horizontal";
    Gear = "settings";
    Globe = "globe";
    Grid = "grid-2x2";
    Hourglass = "hourglass";
    Id = "hash";
    Info = "info";
    Journal = "scroll-text";
    Key = "key-round";
    Keyboard = "keyboard";
    Laptop = "laptop";
    Language = "languages";
    License = "scale";
    Link = "link";
    Lock = "lock";
    LockOpen = "lock-open";
    Maximize = "square";
    Minimize = "minus";
    Monitor = "monitor";
    Moon = "moon";
    More = "ellipsis";
    Next = "chevron-right";
    Order = "arrow-down-up";
    Paste = "clipboard-paste";
    Palette = "palette";
    Pencil = "pencil";
    Phone = "smartphone";
    Pin = "pin";
    Play = "play";
    Plus = "plus";
    Puzzle = "puzzle";
    Refresh = "refresh-cw";
    Restore = "copy";
    Robot = "bot";
    Rows = "rows-3";
    Save = "file-down";
    Search = "search";
    Shield = "shield-ban";
    Site = "external-link";
    Sound = "volume-2";
    Spinner = "loader-circle";
    Stop = "square";
    Sun = "sun";
    Tag = "tag";
    Terminal = "square-terminal";
    Undo = "undo-2";
    Up = "chevron-up";
    Upgrade = "circle-arrow-up";
    Users = "users";
    Windows = "app-window";
    Wrench = "wrench";
}

// Those of ours that the components of gpui-kit do not use themselves.
gpui_kit::assets::icon_assets!(
    Extra,
    [
        AppWindow,
        ArrowDownUp,
        Bookmark,
        ChevronLeft,
        ChevronRight,
        CircleArrowUp,
        ClipboardPaste,
        Compass,
        Cookie,
        Cpu,
        DoorOpen,
        Download,
        ExternalLink,
        FileDown,
        FingerprintPattern,
        Flag,
        Grid2x2,
        Hash,
        Hourglass,
        KeyRound,
        Keyboard,
        Languages,
        Laptop,
        Link,
        Lock,
        LockOpen,
        Monitor,
        Palette,
        Pencil,
        Pin,
        Puzzle,
        RefreshCw,
        Rows3,
        Scale,
        ScrollText,
        ShieldBan,
        SlidersHorizontal,
        Smartphone,
        SquareTerminal,
        Tag,
        Trash,
        Users,
        Volume2,
        Wrench,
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

/// A ring that turns while something is being done and nobody can tell how long it takes.
#[derive(Debug, IntoElement)]
pub struct Spinner {
    size: Pixels,
}

impl Spinner {
    const TURN: Duration = Duration::from_millis(900);

    #[must_use]
    pub fn new(size: Pixels) -> Self {
        Self { size }
    }
}

impl RenderOnce for Spinner {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        svg()
            .flex_none()
            .size(self.size)
            .path(Icon::Spinner.path())
            .text_color(window.text_style().color)
            .with_animation(
                "turns",
                Animation::new(Self::TURN).repeat(),
                |ring, passed| ring.with_transformation(Transformation::rotate(percentage(passed))),
            )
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
