use std::{alloc::Global, string::String, vec, vec::Vec};

use display::{Channel, Framebuffer, PixelFormat};

use crate::{LARGE_FONT, SMALL_FONT, console::Console, font::Font};

/// 32-bit pixels as `0x00RRGGBB`.
const XRGB: PixelFormat = PixelFormat {
    bits_per_pixel: 32,
    red: Channel { shift: 16, size: 8 },
    green: Channel { shift: 8, size: 8 },
    blue: Channel { shift: 0, size: 8 },
};

#[test]
fn both_fonts_parse() {
    let small = Font::parse(SMALL_FONT).unwrap();
    assert_eq!((small.width(), small.height()), (8, 16));
    let large = Font::parse(LARGE_FONT).unwrap();
    assert_eq!((large.width(), large.height()), (16, 32));
}

#[test]
fn characters_map_to_glyphs() {
    for data in [SMALL_FONT, LARGE_FONT] {
        let font = Font::parse(data).unwrap();
        let replacement = font.glyph_of('\u{fffd}');
        assert_ne!(font.glyph_of('A'), font.glyph_of('B'));
        assert_ne!(font.glyph_of('é'), replacement);
        assert_ne!(font.glyph_of('─'), replacement);
        assert_eq!(font.glyph_of('\u{4e00}'), replacement);
        let (a, space) = (font.glyph_of('A'), font.glyph_of(' '));
        assert!(font.rows(a).flatten().any(|&bits| bits != 0));
        assert!(font.rows(space).flatten().all(|&bits| bits == 0));
    }
}

#[test]
fn unknown_fonts_are_rejected() {
    assert!(Font::parse(b"not a font").is_err());
    assert!(Font::parse(&SMALL_FONT[..100]).is_err());
    assert!(Font::parse(&LARGE_FONT[..100]).is_err());
}

/// A console of `columns` by `rows` 8x16 characters, drawn into pixels
/// that are leaked.
fn console(columns: usize, rows: usize) -> (Console<Global>, &'static [u32]) {
    let (width, height) = (columns * 8, rows * 16);
    let pixels = Vec::leak(vec![0xdead_beef_u32; width * height]);
    // SAFETY: The pixels are leaked, and only read after drawing.
    let framebuffer =
        unsafe { Framebuffer::new(pixels.as_mut_ptr().cast(), width, height, width * 4, XRGB) }
            .unwrap();
    let font = Font::parse(SMALL_FONT).unwrap();
    let console = Console::new(framebuffer, font, Global).unwrap();
    (console, pixels)
}

/// Returns the cell at `column` and `row` of a console from [`console`], as
/// a picture with one character per pixel: `#` for `foreground`, `.` for
/// black, and `?` otherwise.
fn picture(pixels: &[u32], columns: usize, column: usize, row: usize, foreground: u32) -> String {
    let mut picture = String::new();
    for y in row * 16..row * 16 + 16 {
        for x in column * 8..column * 8 + 8 {
            picture.push(match pixels[y * columns * 8 + x] {
                pixel if pixel == foreground => '#',
                0 => '.',
                _ => '?',
            });
        }
        picture.push('\n');
    }
    picture
}

/// Returns the picture of `character` in the 8x16 font, see [`picture`].
fn glyph(character: char) -> String {
    let font = Font::parse(SMALL_FONT).unwrap();
    let mut picture = String::new();
    for row in font.rows(font.glyph_of(character)) {
        for x in 0..8 {
            picture.push(if row[0] & (0x80 >> x) != 0 { '#' } else { '.' });
        }
        picture.push('\n');
    }
    picture
}

#[test]
fn new_consoles_are_cleared() {
    let (_, pixels) = console(2, 2);
    assert!(pixels.iter().all(|&pixel| pixel == 0));
}

#[test]
fn text_is_drawn_once_flushed() {
    let (mut console, pixels) = console(4, 2);
    console.write_str("AB");
    assert!(pixels.iter().all(|&pixel| pixel == 0));
    console.draw();
    assert_eq!(picture(pixels, 4, 0, 0, 0xcccccc), glyph('A'));
    assert_eq!(picture(pixels, 4, 1, 0, 0xcccccc), glyph('B'));
    assert_eq!(picture(pixels, 4, 2, 0, 0xcccccc), glyph(' '));
}

#[test]
fn colors_are_selected_by_escape_sequences() {
    let (mut console, pixels) = console(4, 1);
    console.write_str("\x1b[31mA\x1b[0mB\x1b[1;34mC\x1b[2JD");
    console.draw();
    assert_eq!(picture(pixels, 4, 0, 0, 0xcd3131), glyph('A'));
    assert_eq!(picture(pixels, 4, 1, 0, 0xcccccc), glyph('B'));
    assert_eq!(picture(pixels, 4, 2, 0, 0x3b8eea), glyph('C'));
    assert_eq!(picture(pixels, 4, 3, 0, 0x3b8eea), glyph('D'));
}

#[test]
fn long_lines_wrap_and_the_screen_scrolls() {
    let (mut console, pixels) = console(2, 2);
    console.write_str("ABC\nD");
    console.draw();
    assert_eq!(picture(pixels, 2, 0, 0, 0xcccccc), glyph('C'));
    assert_eq!(picture(pixels, 2, 1, 0, 0xcccccc), glyph(' '));
    assert_eq!(picture(pixels, 2, 0, 1, 0xcccccc), glyph('D'));
}

#[test]
fn control_characters_move_the_cursor() {
    let (mut console, pixels) = console(10, 1);
    console.write_str("AB\rC\tD\x08E");
    console.draw();
    assert_eq!(picture(pixels, 10, 0, 0, 0xcccccc), glyph('C'));
    assert_eq!(picture(pixels, 10, 1, 0, 0xcccccc), glyph('B'));
    assert_eq!(picture(pixels, 10, 8, 0, 0xcccccc), glyph('E'));
}

#[test]
fn scrolling_redraws_what_changed() {
    let (mut console, pixels) = console(2, 2);
    console.write_str("AB\nC");
    console.draw();
    console.write_str("\n");
    console.draw();
    assert_eq!(picture(pixels, 2, 0, 0, 0xcccccc), glyph('C'));
    assert_eq!(picture(pixels, 2, 1, 0, 0xcccccc), glyph(' '));
    assert_eq!(picture(pixels, 2, 0, 1, 0xcccccc), glyph(' '));
}
