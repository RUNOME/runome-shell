//! Pictures that programs send over the bus.

use rtk::{Color, Pixmap};
use zbus::{OwnedVariant, Variant};

/// A picture as programs send it.
#[derive(Variant, OwnedVariant)]
pub struct ImageData {
    pub width_px: i32,
    pub height_px: i32,
    pub row_bytes: i32,
    pub has_alpha: bool,
    pub bits_per_sample: i32,
    pub channels: i32,
    pub data: Vec<u8>,
}

impl ImageData {
    /// Returns nothing when the numbers do not fit the data.
    pub fn picture(&self) -> Option<Pixmap> {
        const MAX_SIDE_PX: u32 = 2048;
        const SUPPORTED_BITS: i32 = 8;
        let width_px = u32::try_from(self.width_px).ok().filter(|side| *side <= MAX_SIDE_PX)?;
        let height_px = u32::try_from(self.height_px).ok().filter(|side| *side <= MAX_SIDE_PX)?;
        let row_bytes = usize::try_from(self.row_bytes).ok().filter(|bytes| *bytes > 0)?;
        let channels: usize = if self.has_alpha { 4 } else { 3 };
        if self.bits_per_sample != SUPPORTED_BITS || usize::try_from(self.channels) != Ok(channels) {
            return None;
        }
        let used_bytes = width_px as usize * channels;
        let mut picture = Pixmap::new(width_px, height_px)?;
        let rows = picture.pixels_mut().chunks_mut(width_px as usize);
        for (row, pixels) in rows.enumerate() {
            let start = row * row_bytes;
            let colors = self.data.get(start..start + used_bytes)?.chunks(channels);
            for (pixel, color) in pixels.iter_mut().zip(colors) {
                let alpha = color.get(3).copied().unwrap_or(u8::MAX);
                *pixel = Color::from_channels(color[0], color[1], color[2], alpha).premultiplied();
            }
        }
        Some(picture)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(row_bytes: i32, data: Vec<u8>) -> ImageData {
        ImageData {
            width_px: 1,
            height_px: 2,
            row_bytes,
            has_alpha: false,
            bits_per_sample: 8,
            channels: 3,
            data,
        }
    }

    #[test]
    fn rows_of_pictures_may_have_unused_bytes() {
        let picture = image(4, vec![255, 0, 0, 9, 0, 255, 0])
            .picture()
            .expect("the picture is valid");
        assert_eq!(picture.data(), &[255, 0, 0, 255, 0, 255, 0, 255]);
    }

    #[test]
    fn pictures_with_wrong_sizes_are_refused() {
        assert!(image(4, vec![255, 0, 0]).picture().is_none());
        assert!(image(-4, vec![0; 8]).picture().is_none());
        let huge = ImageData {
            width_px: i32::MAX,
            ..image(4, Vec::new())
        };
        assert!(huge.picture().is_none());
    }
}
