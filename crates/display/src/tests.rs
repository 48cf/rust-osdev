use std::vec;

use crate::{Channel, Framebuffer, FramebufferError, PixelFormat};

/// 32-bit pixels as `0x00RRGGBB`.
const XRGB: PixelFormat = PixelFormat {
    bits_per_pixel: 32,
    red: Channel { shift: 16, size: 8 },
    green: Channel { shift: 8, size: 8 },
    blue: Channel { shift: 0, size: 8 },
};

#[test]
fn pixels_are_encoded_by_their_channels() {
    assert_eq!(XRGB.encode(0x123456), 0x123456);
    let rgb565 = PixelFormat {
        bits_per_pixel: 16,
        red: Channel { shift: 11, size: 5 },
        green: Channel { shift: 5, size: 6 },
        blue: Channel { shift: 0, size: 5 },
    };
    assert_eq!(rgb565.encode(0xffffff), 0xffff);
    assert_eq!(rgb565.encode(0xff0000), 0xf800);
}

#[test]
fn unsupported_framebuffers_are_rejected() {
    let mut pixels = vec![0u32; 16];
    let format = PixelFormat {
        bits_per_pixel: 8,
        ..XRGB
    };
    // SAFETY: The pixels are big enough, but not used.
    let result = unsafe { Framebuffer::new(pixels.as_mut_ptr().cast(), 4, 4, 16, format) };
    assert_eq!(result.err(), Some(FramebufferError::UnsupportedFormat));
    // SAFETY: See above.
    let result = unsafe { Framebuffer::new(pixels.as_mut_ptr().cast(), 4, 4, 8, XRGB) };
    assert_eq!(result.err(), Some(FramebufferError::PitchTooSmall));
}

#[test]
fn rows_are_written_in_the_pixel_format() {
    let rgb888 = PixelFormat {
        bits_per_pixel: 24,
        ..XRGB
    };
    let mut bytes = vec![0u8; 2 * 8];
    // SAFETY: The bytes are 2 rows of 8, and only read after writing.
    let mut framebuffer = unsafe { Framebuffer::new(bytes.as_mut_ptr(), 2, 2, 8, rgb888) }.unwrap();
    framebuffer.set_row(1, 1, &[0x123456]);
    framebuffer.set_row(0, 0, &[0xabcdef, 0x010203]);
    assert_eq!(
        bytes,
        [
            0xef, 0xcd, 0xab, 0x03, 0x02, 0x01, 0, 0, 0, 0, 0, 0x56, 0x34, 0x12, 0, 0
        ]
    );

    let mut pixels = vec![0u32; 3 * 2];
    // SAFETY: The pixels are 2 rows of 3, and only read after writing.
    let mut framebuffer =
        unsafe { Framebuffer::new(pixels.as_mut_ptr().cast(), 3, 2, 12, XRGB) }.unwrap();
    framebuffer.fill(7);
    framebuffer.set_row(1, 0, &[1, 2]);
    assert_eq!(pixels, [7, 1, 2, 7, 7, 7]);
}

#[test]
#[should_panic = "outside of the framebuffer"]
fn rows_must_fit() {
    let mut pixels = vec![0u32; 4];
    // SAFETY: The pixels are 2 rows of 2.
    let mut framebuffer =
        unsafe { Framebuffer::new(pixels.as_mut_ptr().cast(), 2, 2, 8, XRGB) }.unwrap();
    framebuffer.set_row(1, 0, &[0, 0]);
}
