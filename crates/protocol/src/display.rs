//! What a display controller shows: where its buffer is, and how the GPU lays pixels out in it
use crate::error::Error;

/// u32 enable, control, swap control, primary surface address, pitch, X end and Y end
pub(crate) const HEAD_SIZE: usize = 28;
const MAX_SIDE: u32 = 0x1000;

/// Macro tiles of the 2D layout: 4 banks by 2 pipes of 8x8 pixel tiles
const MACRO_WIDTH: u32 = 32;
const MACRO_HEIGHT: u32 = 16;

/// The registers of one display controller, an R6xx one as in the Radeon R6xx register reference
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplayHead {
    pub enabled: bool,
    pub control: u32,
    pub swap: u32,
    pub surface: u32,
    pub pitch: u32,
    pub width: u32,
    pub height: u32,
}

/// Red, green and blue of each pixel, from the top left
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tiling {
    Linear,
    Macro,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Format {
    Argb8888,
    Argb2101010,
}

/// The memory a head shows, and how to read it
pub(crate) struct Buffer {
    pub address: u32,
    pub length: u32,
    tiling: Tiling,
    format: Format,
    /// The bank and pipe the surface starts at, which the GPU keeps in the address's bits 8 to 10
    swizzle: u32,
    head: DisplayHead,
}

fn word(bytes: &[u8], index: usize) -> u32 {
    u32::from_be_bytes(bytes[4 * index..4 * index + 4].try_into().unwrap())
}

impl DisplayHead {
    /// `bytes` holds `HEAD_SIZE` bytes
    pub(crate) fn from_bytes(bytes: &[u8]) -> DisplayHead {
        DisplayHead {
            enabled: word(bytes, 0) & 1 != 0,
            control: word(bytes, 1),
            swap: word(bytes, 2),
            surface: word(bytes, 3),
            pitch: word(bytes, 4),
            width: word(bytes, 5),
            height: word(bytes, 6),
        }
    }

    pub(crate) fn to_bytes(self: &DisplayHead) -> Vec<u8> {
        [
            u32::from(self.enabled),
            self.control,
            self.swap,
            self.surface,
            self.pitch,
            self.width,
            self.height,
        ]
        .iter()
        .flat_map(|value| value.to_be_bytes())
        .collect()
    }

    pub(crate) fn buffer(&self) -> Result<Buffer, Error> {
        if !self.enabled {
            return Err(Error::DisplayOff);
        }
        let unknown = Error::UnknownPicture {
            control: self.control,
            pitch: self.pitch,
            width: self.width,
            height: self.height,
        };
        let sides = 1..=MAX_SIDE;
        if !sides.contains(&self.width)
            || !sides.contains(&self.height)
            || !(self.width..=MAX_SIDE).contains(&self.pitch)
        {
            return Err(unknown);
        }
        // GRPH_DEPTH 2 is 32 bits per pixel
        let format = match (self.control & 3, self.control >> 8 & 7) {
            (2, 0) => Format::Argb8888,
            (2, 1) => Format::Argb2101010,
            _ => return Err(unknown),
        };
        let (tiling, rows) = match self.control >> 20 & 0xf {
            0 | 1 => (Tiling::Linear, self.height),
            4 if self.pitch.is_multiple_of(MACRO_WIDTH) => {
                (Tiling::Macro, self.height.next_multiple_of(MACRO_HEIGHT))
            }
            _ => return Err(unknown),
        };
        let (address, swizzle) = match tiling {
            Tiling::Linear => (self.surface & !0xff, 0),
            Tiling::Macro => (self.surface & !0x7ff, self.surface >> 8 & 7),
        };
        Ok(Buffer {
            address,
            length: self.pitch * rows * 4,
            tiling,
            format,
            swizzle,
            head: *self,
        })
    }
}

impl Buffer {
    fn offset(&self, x: u32, y: u32) -> u32 {
        match self.tiling {
            Tiling::Linear => 4 * (y * self.head.pitch + x),
            Tiling::Macro => macro_tiled_offset(x, y, self.head.pitch, self.swizzle),
        }
    }

    /// `bytes` holds the buffer's `length` bytes
    pub fn decode(&self, bytes: &[u8]) -> Picture {
        let (width, height) = (self.head.width, self.head.height);
        let mut rgb = Vec::with_capacity((width * height * 3) as usize);
        for y in 0..height {
            for x in 0..width {
                let offset = self.offset(x, y) as usize;
                let pixel = bytes[offset..offset + 4].try_into().unwrap();
                rgb.extend(self.color(pixel));
            }
        }
        Picture { width, height, rgb }
    }

    /// GRPH_SWAP_CONTROL gives the byte order in bits 0 and 1, then which channel each of red, green and
    /// blue is taken from, counted from the channel itself
    fn color(&self, mut pixel: [u8; 4]) -> [u8; 3] {
        let swap = self.head.swap;
        match swap & 3 {
            0 => {}
            1 => pixel = [pixel[1], pixel[0], pixel[3], pixel[2]],
            2 => pixel.reverse(),
            _ => pixel = [pixel[2], pixel[3], pixel[0], pixel[1]],
        }
        let value = u32::from_le_bytes(pixel);
        // Red, green, blue, alpha
        let channels = match self.format {
            Format::Argb8888 => [16, 8, 0, 24].map(|shift| (value >> shift) as u8),
            Format::Argb2101010 => {
                let [red, green, blue] = [22, 12, 2].map(|shift| (value >> shift) as u8);
                [red, green, blue, (value >> 30) as u8 * 0x55]
            }
        };
        [0, 1, 2].map(|channel| {
            let from = swap >> (4 + 2 * channel) & 3;
            channels[(channel + from) as usize % 4]
        })
    }
}

/// The GPU's ARRAY_2D_TILED_THIN1 layout for 32-bit pixels: 8x8 tiles, spread over 2 pipes and 4 banks in
/// interleaved groups of 256 bytes, which is one tile
fn macro_tiled_offset(x: u32, y: u32, pitch: u32, swizzle: u32) -> u32 {
    let bit = |value: u32, index: u32| value >> index & 1;
    let pixel = bit(x, 0)
        | bit(x, 1) << 1
        | bit(y, 0) << 2
        | bit(x, 2) << 3
        | bit(y, 1) << 4
        | bit(y, 2) << 5;
    let pipe = bit(x, 3) ^ bit(y, 3);
    let bank = (bit(x, 3) ^ bit(y, 5)) | (bit(x, 4) ^ bit(y, 4)) << 1;
    let macro_tile = y / MACRO_HEIGHT * (pitch / MACRO_WIDTH) + x / MACRO_WIDTH;
    macro_tile << 11 | ((bank << 1 | pipe) ^ swizzle) << 8 | pixel << 2
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINEAR: u32 = 0x0010_0002;
    const TILED: u32 = 0x0040_0002;

    fn head(control: u32, swap: u32, pitch: u32, width: u32, height: u32) -> DisplayHead {
        DisplayHead {
            enabled: true,
            control,
            swap,
            surface: 0x5000_0000,
            pitch,
            width,
            height,
        }
    }

    #[test]
    fn every_tiled_pixel_has_its_own_place_inside_the_buffer() {
        for swizzle in 0..8 {
            let mut used = vec![false; 96 * 64];
            for y in 0..64 {
                for x in 0..96 {
                    let offset = macro_tiled_offset(x, y, 96, swizzle) as usize;
                    assert_eq!(offset % 4, 0);
                    assert!(!std::mem::replace(&mut used[offset / 4], true));
                }
            }
        }
    }

    /// Worked out by hand from the register reference's bank and pipe equations
    #[test]
    fn tiles_go_to_the_gpus_banks_and_pipes() {
        for (x, y, offset) in [
            (0, 0, 0),
            (1, 0, 4),
            (0, 1, 16),
            (4, 0, 32),
            (7, 7, 252),
            (8, 0, 0x300),
            (0, 8, 0x100),
            (16, 0, 0x400),
            (0, 16, 0x800 * 2 + 0x400),
            (32, 0, 0x800),
        ] {
            assert_eq!(macro_tiled_offset(x, y, 64, 0), offset, "{x},{y}");
        }
        assert_eq!(macro_tiled_offset(8, 0, 64, 5), 0x600);
    }

    #[test]
    fn a_tiled_surface_starts_below_its_swizzle() {
        let mut tiled = head(TILED, 0, 1280, 1280, 720);
        tiled.surface = 0x5000_0500;
        let buffer = tiled.buffer().unwrap();
        assert_eq!((buffer.address, buffer.swizzle), (0x5000_0000, 5));
        assert_eq!(buffer.length, 1280 * 720 * 4);
        assert_eq!(
            head(TILED, 0, 1920, 1920, 1080).buffer().unwrap().length,
            1920 * 1088 * 4
        );
    }

    #[test]
    fn linear_pixels_are_read_by_row_without_the_padding() {
        let bytes: Vec<u8> = (0..4 * 4 * 2).collect();
        let picture = head(LINEAR, 0, 4, 1, 2).buffer().unwrap().decode(&bytes);
        assert_eq!((picture.width, picture.height), (1, 2));
        assert_eq!(picture.rgb, [2, 1, 0, 18, 17, 16]);
    }

    #[test]
    fn the_swap_control_orders_the_channels() {
        let color =
            |control, swap, pixel| head(control, swap, 1, 1, 1).buffer().unwrap().color(pixel);
        assert_eq!(color(LINEAR, 2, [9, 1, 2, 3]), [1, 2, 3]);
        // Bytes in the order red, green, blue, alpha, read little-endian: red and blue change places
        assert_eq!(color(LINEAR, 2 << 4 | 2 << 8, [1, 2, 3, 9]), [1, 2, 3]);
        let ten_bits = (3 << 30 | 0x3fc << 20 | 0x200 << 10 | 4u32).to_be_bytes();
        assert_eq!(color(LINEAR | 1 << 8, 2, ten_bits), [255, 128, 1]);
    }

    #[test]
    fn unusable_heads_are_refused() {
        let mut off = head(LINEAR, 0, 8, 8, 8);
        off.enabled = false;
        assert!(matches!(off.buffer(), Err(Error::DisplayOff)));
        for bad in [
            head(LINEAR, 0, 7, 8, 8),
            head(LINEAR, 0, 8, 0, 8),
            head(LINEAR, 0, 8, 8, 0x1001),
            head(0x0010_0001, 0, 8, 8, 8),
            head(0x0020_0002, 0, 8, 8, 8),
            head(TILED, 0, 40, 8, 8),
        ] {
            assert!(
                matches!(bad.buffer(), Err(Error::UnknownPicture { .. })),
                "{bad:?}"
            );
        }
    }
}
