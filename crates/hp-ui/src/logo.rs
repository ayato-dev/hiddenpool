//! Logos of browsers and of programs with agents, from the ready files of their owners. Never
//! drawn anew, simplified or painted in other colours: people know a logo at a glance and see at
//! once that it is not the real one. Systems have no logos here: a device is shown by an
//! icon. The names and the logos belong to their owners, see NOTICE.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use gpui_kit::{
    App, Image, ImageFormat, IntoElement, ParentElement as _, Pixels, RenderOnce, Styled as _,
    Window, div, img, px, white,
};

macro_rules! logos {
    ($($name:ident = $file:literal;)+) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum Logo {
            $($name),+
        }

        impl Logo {
            #[cfg(test)]
            const ALL: &'static [Self] = &[$(Self::$name),+];

            fn file(self) -> &'static [u8] {
                match self {
                    $(Self::$name => include_bytes!(concat!("../assets/logos/", $file))),+
                }
            }
        }
    };
}

logos! {
    Antigravity = "antigravity.png";
    Chrome = "chrome.svg";
    Claude = "claude.svg";
    Cursor = "cursor.png";
    Firefox = "firefox.svg";
    Hermes = "hermes.png";
    OpenAi = "openai.svg";
    OpenClaw = "openclaw.svg";
    OpenCode = "opencode.svg";
}

/// Logos by the pixels on their sides.
type Drawn = Mutex<HashMap<(Logo, u32), Arc<Image>>>;

impl Logo {
    /// The drawing with these `attributes`, of its size or its place. `None`: it is pixels already.
    pub(crate) fn drawing(self, attributes: &str) -> Option<String> {
        let drawing = std::str::from_utf8(self.file()).ok()?;
        Some(drawing.replacen("<svg", &format!("<svg {attributes}"), 1))
    }

    /// The logo for `side` pixels on each side. The drawings say nothing of a size, only of
    /// their proportions, and GPUI draws one as large as its file wants it to be. What is not a
    /// drawing but pixels already is scaled on the screen.
    fn image(self, side: u32) -> Arc<Image> {
        static DRAWN: LazyLock<Drawn> = LazyLock::new(Mutex::default);
        let mut drawn = DRAWN.lock().unwrap_or_else(PoisonError::into_inner);
        let image = drawn.entry((self, side)).or_insert_with(|| {
            let sized = self.drawing(&format!(r#"width="{side}" height="{side}""#));
            Arc::new(match sized {
                Some(drawing) => Image::from_bytes(ImageFormat::Svg, drawing.into_bytes()),
                None => Image::from_bytes(ImageFormat::Png, self.file().to_vec()),
            })
        });
        Arc::clone(image)
    }
}

/// A logo on screen.
#[derive(Debug, IntoElement)]
pub struct LogoPicture {
    logo: Logo,
    size: Pixels,
    has_plate: bool,
}

impl LogoPicture {
    #[must_use]
    pub fn new(logo: Logo, size: Pixels) -> Self {
        Self {
            logo,
            size,
            has_plate: false,
        }
    }

    /// On a white plate of `size`: logos of all kinds beside each other look best so, and a black
    /// one would be lost in the dark theme.
    #[must_use]
    pub fn plate(mut self) -> Self {
        self.has_plate = true;
        self
    }
}

impl RenderOnce for LogoPicture {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let scale = window.scale_factor();
        let logo = |size: Pixels| {
            // As many pixels as there are on the screen, so that nothing is blurred.
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "a logo has a few dozen pixels"
            )]
            let side = (size / px(1.) * scale).ceil().max(1.) as u32;
            img(self.logo.image(side)).flex_none().size(size)
        };
        if !self.has_plate {
            return logo(self.size).into_any_element();
        }
        div()
            .flex()
            .flex_none()
            .size(self.size)
            .items_center()
            .justify_center()
            .rounded(self.size * 0.32)
            .bg(white())
            .child(logo(self.size * 0.64))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drawings_have_proportions_and_no_size_of_their_own() {
        for logo in Logo::ALL {
            let Ok(file) = std::str::from_utf8(logo.file()) else {
                assert!(logo.file().starts_with(b"\x89PNG"), "{logo:?}");
                continue;
            };
            let start = file.find("<svg").unwrap();
            let head = &file[start..start + file[start..].find('>').unwrap()];
            assert!(head.contains("viewBox="), "{logo:?}");
            assert!(
                !head.contains(" width=") && !head.contains(" height="),
                "{logo:?}"
            );
        }
    }
}
