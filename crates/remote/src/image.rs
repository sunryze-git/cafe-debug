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

    /// Half the size in each direction, every pixel the average of four
    pub fn halved(&self) -> Image {
        let (width, height) = (self.width / 2, self.height / 2);
        let stride = self.width as usize * 3;
        let mut rgb = Vec::with_capacity(width as usize * height as usize * 3);
        for y in 0..height as usize {
            for x in 0..width as usize {
                for channel in 0..3 {
                    let first = y * 2 * stride + x * 6 + channel;
                    let sum: u32 = [first, first + 3, first + stride, first + stride + 3]
                        .iter()
                        .map(|&index| u32::from(self.rgb[index]))
                        .sum();
                    rgb.push((sum / 4) as u8);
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
    fn halving_averages_four_pixels_and_drops_an_odd_edge() {
        let mut rgb = vec![0; 3 * 2 * 3];
        rgb[0] = 100;
        rgb[3] = 100;
        rgb[9] = 40;
        let halved = Image {
            width: 3,
            height: 2,
            rgb,
        }
        .halved();
        assert_eq!((halved.width, halved.height), (1, 1));
        assert_eq!(halved.rgb, [60, 0, 0]);
    }

    #[test]
    fn srgb_keeps_the_ends_and_brightens_the_middle() {
        assert_eq!((srgb(0), srgb(55), srgb(255)), (0, 128, 255));
    }
}
