//! Pictures of pages, small enough to be sent to a model.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;

use crate::DriveError;

const QUALITY: u8 = 75;

/// What a page looks like.
#[derive(Debug)]
pub struct Picture {
    pub jpeg: Vec<u8>,
    /// How many pixels of the page go into one of the picture. The mouse is moved in those.
    pub scale: f64,
}

/// Of a page that is `width` wide, whatever the scale of the screen is. Not wider than `widest`.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "no window is that wide, and none has less than nothing"
)]
pub fn fit(taken: &str, width: f64, widest: u32) -> Result<Picture, DriveError> {
    let nonsense = DriveError::Nonsense("not a picture");
    let bytes = STANDARD.decode(taken).map_err(|_| nonsense.clone())?;
    let picture = image::load_from_memory(&bytes).map_err(|_| nonsense.clone())?;
    let wanted = (width as u32).clamp(1, widest.min(picture.width()));
    let scale = width / f64::from(wanted);
    if wanted == picture.width() {
        return Ok(Picture { jpeg: bytes, scale });
    }
    let picture = picture.resize(wanted, u32::MAX, FilterType::Triangle);
    let mut jpeg = Vec::new();
    let encoder = JpegEncoder::new_with_quality(&mut jpeg, QUALITY);
    picture
        .to_rgb8()
        .write_with_encoder(encoder)
        .map_err(|_| nonsense)?;
    Ok(Picture { jpeg, scale })
}

#[cfg(test)]
mod tests {
    use image::{DynamicImage, RgbImage};

    use super::*;

    #[test]
    fn a_picture_is_in_pixels_of_the_page_where_it_can_be() {
        let picture = DynamicImage::ImageRgb8(RgbImage::new(200, 100));
        let mut bytes = Vec::new();
        let encoder = JpegEncoder::new(&mut bytes);
        picture.to_rgb8().write_with_encoder(encoder).unwrap();
        let taken = STANDARD.encode(&bytes);
        let told = |width, widest| {
            let fitted = fit(&taken, width, widest).unwrap();
            let picture = image::load_from_memory(&fitted.jpeg).unwrap();
            (picture.width(), picture.height(), fitted.scale)
        };
        assert_eq!(told(200., 200), (200, 100, 1.));
        // The screen has two dots for each pixel of the page.
        assert_eq!(told(100., 200), (100, 50, 1.));
        assert_eq!(told(200., 50), (50, 25, 4.));
        // The page is shown smaller than it is.
        assert_eq!(told(400., 1280), (200, 100, 2.));
        assert!(fit("nonsense", 100., 50).is_err());
    }
}
