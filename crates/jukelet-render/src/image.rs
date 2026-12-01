use alloc::vec::Vec;

/// A colour, eight bits per channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rgb(pub u8, pub u8, pub u8);

/// A rendered tile: rows of pixels from the top, three bytes per pixel (red, green, blue).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Image {
    width: u16,
    height: u16,
    pixels: Vec<u8>,
}

impl Image {
    pub(crate) fn filled(width: u16, height: u16, colour: Rgb) -> Self {
        let count = usize::from(width) * usize::from(height);
        let mut pixels = Vec::with_capacity(count * 3);
        for _ in 0..count {
            pixels.extend_from_slice(&[colour.0, colour.1, colour.2]);
        }
        Self {
            width,
            height,
            pixels,
        }
    }

    /// An image of `width` × `height` pixels from its rows from the top, three bytes per pixel (red, green, blue),
    /// or nothing if there are not exactly that many bytes.
    pub fn from_rgb(width: u16, height: u16, pixels: Vec<u8>) -> Option<Self> {
        (pixels.len() == usize::from(width) * usize::from(height) * 3).then_some(Self {
            width,
            height,
            pixels,
        })
    }

    /// This image moved `right` and `down` pixels (negative: left and up) within its own bounds: what moves out of
    /// it is cut, and the strip that opens on the other side is `fill`. A host uses it for a device whose image
    /// sits off-centre against its key windows; it is not part of rendering a tile, so a rendered tile and its
    /// hash stay those of the centred tile.
    pub fn shifted(&self, right: i16, down: i16, fill: Rgb) -> Self {
        if right == 0 && down == 0 {
            return self.clone();
        }
        let mut moved = Self::filled(self.width, self.height, fill);
        moved.paste(self, i32::from(right), i32::from(down));
        moved
    }

    pub fn width(&self) -> u16 {
        self.width
    }

    pub fn height(&self) -> u16 {
        self.height
    }

    /// The pixels, row by row from the top, as red, green and blue bytes.
    pub fn as_rgb(&self) -> &[u8] {
        &self.pixels
    }

    /// The colour at column `x` of row `y`, or nothing outside the image.
    pub fn pixel(&self, x: u16, y: u16) -> Option<Rgb> {
        let at = self.offset(x, y)?;
        Some(Rgb(
            self.pixels[at],
            self.pixels[at + 1],
            self.pixels[at + 2],
        ))
    }

    /// Lays `colour` over the pixel with the given coverage (0 for none, 255 for full).
    pub(crate) fn blend(&mut self, x: u16, y: u16, colour: Rgb, coverage: u8) {
        let Some(at) = self.offset(x, y) else { return };
        let over = u32::from(coverage);
        for (channel, value) in [colour.0, colour.1, colour.2].into_iter().enumerate() {
            let under = u32::from(self.pixels[at + channel]);
            let mixed = (u32::from(value) * over + under * (255 - over) + 127) / 255;
            self.pixels[at + channel] = mixed as u8;
        }
    }

    /// Lays a colour that is already multiplied by its alpha over the pixel. Colours and alpha are from 0 to 255.
    pub(crate) fn over(&mut self, x: u16, y: u16, premultiplied: [f32; 3], alpha: f32) {
        let Some(at) = self.offset(x, y) else { return };
        let rest = 1.0 - alpha.clamp(0.0, 255.0) / 255.0;
        for (channel, value) in premultiplied.into_iter().enumerate() {
            let under = f32::from(self.pixels[at + channel]);
            self.pixels[at + channel] = ((value + under * rest).clamp(0.0, 255.0) + 0.5) as u8;
        }
    }

    /// Copies `other` into this image with its top left at (`left`, `top`), which may be outside it; what falls
    /// outside is left out.
    pub(crate) fn paste(&mut self, other: &Image, left: i32, top: i32) {
        for y in 0..other.height {
            let Ok(to_y) = u16::try_from(top + i32::from(y)) else {
                continue;
            };
            for x in 0..other.width {
                let Ok(to_x) = u16::try_from(left + i32::from(x)) else {
                    continue;
                };
                let (Some(to), Some(from)) = (self.offset(to_x, to_y), other.offset(x, y)) else {
                    continue;
                };
                self.pixels[to..to + 3].copy_from_slice(&other.pixels[from..from + 3]);
            }
        }
    }

    fn offset(&self, x: u16, y: u16) -> Option<usize> {
        (x < self.width && y < self.height)
            .then(|| (usize::from(y) * usize::from(self.width) + usize::from(x)) * 3)
    }
}
