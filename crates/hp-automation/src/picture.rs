//! Pictures of pages, small enough to be sent to a model.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;

use crate::DriveError;

const QUALITY: u8 = 75;

/// Not wider than `widest`, and in nothing but pixels as large as they were.
pub fn fit(taken: &str, widest: u32) -> Result<Vec<u8>, DriveError> {
    let nonsense = DriveError::Nonsense("not a picture");
    let bytes = STANDARD.decode(taken).map_err(|_| nonsense.clone())?;
    let picture = image::load_from_memory(&bytes).map_err(|_| nonsense.clone())?;
    if picture.width() <= widest {
        return Ok(bytes);
    }
    let picture = picture.resize(widest, u32::MAX, FilterType::Triangle);
    let mut made = Vec::new();
    let encoder = JpegEncoder::new_with_quality(&mut made, QUALITY);
    picture
        .to_rgb8()
        .write_with_encoder(encoder)
        .map_err(|_| nonsense)?;
    Ok(made)
}

#[cfg(test)]
mod tests {
    use image::{DynamicImage, RgbImage};

    use super::*;

    #[test]
    fn a_wide_picture_gets_smaller_and_a_small_one_stays() {
        let picture = DynamicImage::ImageRgb8(RgbImage::new(200, 100));
        let mut bytes = Vec::new();
        let encoder = JpegEncoder::new(&mut bytes);
        picture.to_rgb8().write_with_encoder(encoder).unwrap();
        let taken = STANDARD.encode(&bytes);
        assert_eq!(fit(&taken, 200).unwrap(), bytes);
        let smaller = image::load_from_memory(&fit(&taken, 50).unwrap()).unwrap();
        assert_eq!((smaller.width(), smaller.height()), (50, 25));
        assert!(fit("nonsense", 50).is_err());
    }
}
