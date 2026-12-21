//! The icons of the interface: the Lucide set that comes with gpui-kit, drawn with a thinner
//! line than Lucide's own (07 §16.13).

use std::borrow::Cow;

use gpui_kit::assets::{Assets as KitAssets, IconName, icon_assets};
use gpui_kit::component::Icon;
use gpui_kit::{AssetSource, Hsla, Pixels, Result, SharedString, Styled as _};

/// The line Lucide draws its icons with, and ours.
const LUCIDE_LINE: &str = r#"stroke-width="2""#;
const OUR_LINE: &str = r#"stroke-width="1.5""#;

icon_assets!(
    OwnIcons,
    [
        UsersRound,
        Route,
        Puzzle,
        Globe,
        Bot,
        Settings,
        Search,
        Palette,
        Languages,
        Volume2,
        Power,
        PictureInPicture2,
        HardDrive,
        FolderOpen,
        FileText,
        Info,
        Copy,
        Keyboard,
        CircleAlert,
        TriangleAlert,
        Scale,
        GitCommitHorizontal,
    ]
);

/// Every asset the program draws; give it to the GPUI application.
#[derive(Debug, Clone, Copy, Default)]
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        let found = match OwnIcons.load(path)? {
            Some(bytes) => Some(bytes),
            None => KitAssets.load(path)?,
        };
        Ok(found.map(|bytes| thin(&bytes)))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut names = OwnIcons.list(path)?;
        names.extend(KitAssets.list(path)?);
        Ok(names)
    }
}

fn thin(svg: &[u8]) -> Cow<'static, [u8]> {
    let text = String::from_utf8_lossy(svg);
    Cow::Owned(text.replace(LUCIDE_LINE, OUR_LINE).into_bytes())
}

/// An icon of the given size and colour.
pub fn icon(name: IconName, size: Pixels, color: Hsla) -> Icon {
    Icon::new(name).size(size).text_color(color)
}
