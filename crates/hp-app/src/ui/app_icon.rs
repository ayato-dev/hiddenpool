//! The icon of an open profile, by which the person finds it in the taskbar and in the Dock.

use hp_domain::profile::{ProfileCard, number_of};
use hp_ui::AppIcon;

use super::profiles::{engine_logo, picture};

/// As the core wants it for this system. `None`: the browser keeps its own icon.
pub fn draw(card: &ProfileCard) -> Option<Vec<u8>> {
    let icon = AppIcon {
        picture: picture(card),
        logo: engine_logo(&card.engine),
        number: number_of(&card.name).map(str::to_owned),
    };
    #[cfg(windows)]
    return icon.rgba(hp_platform::taskbar::SIDE);
    #[cfg(not(windows))]
    icon.icns()
}

#[cfg(test)]
mod tests {
    use hp_domain::ProfileId;
    use hp_domain::profile::{EngineId, LabelColor, Picture, ProfileName, Shape};

    use super::*;

    #[test]
    fn every_picture_can_be_drawn_with_every_browser() {
        let pictures = Shape::ALL.map(|shape| {
            Some(Picture {
                shape,
                color: LabelColor::Plum,
            })
        });
        for picture in pictures.into_iter().chain([None]) {
            for engine in [EngineId::ALIASMODE, EngineId::CAMOUCAT, EngineId::TOR] {
                let name = ProfileName::new("Shop 12").unwrap();
                let card = ProfileCard {
                    picture,
                    engine,
                    ..ProfileCard::blank(ProfileId::new(), name)
                };
                assert!(draw(&card).is_some(), "{picture:?}");
            }
        }
    }
}
