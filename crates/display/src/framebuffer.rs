/// Where a color channel is in a pixel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Channel {
    /// The position of its lowest bit.
    pub shift: u8,
    /// Its number of bits, at most 8.
    pub size: u8,
}

/// How a pixel is stored, as a little-endian value with a channel for each
/// color.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PixelFormat {
    /// The size of a pixel, 16, 24 or 32 bits.
    pub bits_per_pixel: u16,
    pub red: Channel,
    pub green: Channel,
    pub blue: Channel,
}

impl PixelFormat {
    /// Returns the value of the pixel with the color `rgb`, as `0xRRGGBB`.
    pub fn encode(&self, rgb: u32) -> u32 {
        [(self.red, 16), (self.green, 8), (self.blue, 0)]
            .into_iter()
            .map(|(channel, position)| {
                let value = (rgb >> position) & 0xff;
                (value >> (8 - channel.size.min(8))) << channel.shift
            })
            .fold(0, |pixel, channel| pixel | channel)
    }
}

/// Memory that is shown on a screen, as rows of pixels.
pub struct Framebuffer {
    address: *mut u8,
    width: usize,
    height: usize,
    pitch: usize,
    format: PixelFormat,
}

// SAFETY: The memory is only accessed through `&mut self`.
unsafe impl Send for Framebuffer {}

/// Why a [`Framebuffer`] cannot be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FramebufferError {
    /// Pixels are not 16, 24 or 32 bits, or a channel is wider than 8.
    UnsupportedFormat,
    /// The rows are shorter than the pixels in them.
    PitchTooSmall,
}

impl Framebuffer {
    /// Returns the framebuffer of `width` by `height` pixels at `address`,
    /// whose rows start `pitch` bytes apart.
    ///
    /// # Safety
    ///
    /// The caller ensures that the `pitch * height` bytes at `address` are
    /// writable, stay so, and are not accessed otherwise while this exists.
    pub unsafe fn new(
        address: *mut u8,
        width: usize,
        height: usize,
        pitch: usize,
        format: PixelFormat,
    ) -> Result<Self, FramebufferError> {
        if !matches!(format.bits_per_pixel, 16 | 24 | 32)
            || [format.red, format.green, format.blue]
                .iter()
                .any(|channel| {
                    channel.size > 8 || u32::from(channel.shift) + u32::from(channel.size) > 32
                })
        {
            return Err(FramebufferError::UnsupportedFormat);
        }
        if pitch < width * usize::from(format.bits_per_pixel / 8) {
            return Err(FramebufferError::PitchTooSmall);
        }
        Ok(Self {
            address,
            width,
            height,
            pitch,
            format,
        })
    }

    /// Returns the width in pixels.
    pub fn width(&self) -> usize {
        self.width
    }

    /// Returns the height in pixels.
    pub fn height(&self) -> usize {
        self.height
    }

    /// Returns how pixels are stored.
    pub fn format(&self) -> PixelFormat {
        self.format
    }

    /// Sets the pixels from `x` on in row `y` to `pixels`, values from
    /// [`PixelFormat::encode`].
    ///
    /// # Panics
    ///
    /// Panics if the pixels do not fit into the row.
    pub fn set_row(&mut self, x: usize, y: usize, pixels: &[u32]) {
        assert!(
            y < self.height && x <= self.width && pixels.len() <= self.width - x,
            "{} pixels at {x}, {y} are outside of the framebuffer",
            pixels.len()
        );
        let bytes = usize::from(self.format.bits_per_pixel / 8);
        // SAFETY: The pixels are inside, so their bytes are writable, see
        // `new`. Copying bytes needs no alignment.
        unsafe {
            let start = self.address.add(y * self.pitch + x * bytes);
            if bytes == 4 && cfg!(target_endian = "little") {
                core::ptr::copy_nonoverlapping(pixels.as_ptr().cast(), start, pixels.len() * 4);
            } else {
                for (index, pixel) in pixels.iter().enumerate() {
                    let pixel = pixel.to_le_bytes();
                    core::ptr::copy_nonoverlapping(pixel.as_ptr(), start.add(index * bytes), bytes);
                }
            }
        }
    }

    /// Sets all pixels to `pixel`, a value from [`PixelFormat::encode`].
    pub fn fill(&mut self, pixel: u32) {
        let pixels = [pixel; 64];
        for y in 0..self.height {
            for x in (0..self.width).step_by(pixels.len()) {
                let count = pixels.len().min(self.width - x);
                self.set_row(x, y, &pixels[..count]);
            }
        }
    }
}
