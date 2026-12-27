use std::io;

/// Rows of 8-bit RGB pixels without padding
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
}

impl Image {
    pub fn png(&self) -> io::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, self.width, self.height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(&self.rgb)?;
        writer.finish()?;
        Ok(bytes)
    }

    /// Another size, where every pixel is the average of the pixels it covers, and at least one
    pub fn resized(&self, width: u32, height: u32) -> Image {
        let covered = |index: u32, from: u32, to: u32| {
            let at = |index| (u64::from(index) * u64::from(from) / u64::from(to)) as usize;
            at(index)..at(index + 1).max(at(index) + 1)
        };
        let mut rgb = Vec::with_capacity(width as usize * height as usize * 3);
        for y in 0..height {
            let rows = covered(y, self.height, height);
            for x in 0..width {
                let columns = covered(x, self.width, width);
                let count = (rows.len() * columns.len()) as u32;
                for channel in 0..3 {
                    let sum: u32 = rows
                        .clone()
                        .flat_map(|row| {
                            let start = row * self.width as usize;
                            columns
                                .clone()
                                .map(move |column| (start + column) * 3 + channel)
                        })
                        .map(|index| u32::from(self.rgb[index]))
                        .sum();
                    rgb.push((sum / count) as u8);
                }
            }
        }
        Image { width, height, rgb }
    }

    /// Turns linear light into sRGB, as the display controller does for an sRGB scan buffer
    pub(crate) fn encode_srgb(&mut self) {
        let table: Vec<u8> = (0..=255u8).map(srgb).collect();
        for value in &mut self.rgb {
            *value = table[usize::from(*value)];
        }
    }
}

fn srgb(linear: u8) -> u8 {
    let linear = f32::from(linear) / 255.0;
    let encoded = if linear <= 0.003_130_8 {
        linear * 12.92
    } else {
        1.055 * linear.powf(1.0 / 2.4) - 0.055
    };
    (encoded * 255.0).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_png_decodes_to_the_same_pixels() {
        let image = Image {
            width: 2,
            height: 2,
            rgb: (0..12).collect(),
        };
        let bytes = image.png().unwrap();
        let mut reader = png::Decoder::new(io::Cursor::new(bytes))
            .read_info()
            .unwrap();
        let mut decoded = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut decoded).unwrap();
        assert_eq!((info.width, info.height), (2, 2));
        assert_eq!(decoded, image.rgb);
    }

    #[test]
    fn resizing_averages_the_covered_pixels() {
        let row = |values: &[u8]| values.iter().flat_map(|value| [*value, 0, 9]).collect();
        let image = |width, height, rgb: Vec<u8>| Image { width, height, rgb };

        let square = image(2, 2, row(&[100, 100, 0, 40]));
        assert_eq!(square.resized(1, 1), image(1, 1, row(&[60])));
        assert_eq!(square.resized(2, 2), square);
        let line = image(5, 1, row(&[1, 2, 4, 6, 8]));
        assert_eq!(line.resized(2, 1), image(2, 1, row(&[1, 6])));
        let dot = image(1, 1, row(&[7]));
        assert_eq!(dot.resized(3, 1), image(3, 1, row(&[7, 7, 7])));
    }

    #[test]
    fn srgb_keeps_the_ends_and_brightens_the_middle() {
        assert_eq!((srgb(0), srgb(55), srgb(255)), (0, 128, 255));
    }
}
