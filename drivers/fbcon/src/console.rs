extern crate alloc;

use alloc::vec::Vec;
use core::{
    alloc::{AllocError, Allocator},
    ops::Range,
};

use display::Framebuffer;

use crate::font::Font;

/// The colors of the 16 ANSI colors, as `0xRRGGBB`: the 8 normal ones, then
/// the 8 bright ones.
const PALETTE: [u32; 16] = [
    0x000000, 0xcd3131, 0x0dbc79, 0xe5e510, 0x2472c8, 0xbc3fbc, 0x11a8cd, 0xcccccc, //
    0x666666, 0xf14c4c, 0x23d18b, 0xf5f543, 0x3b8eea, 0xd670d6, 0x29b8db, 0xffffff,
];
/// The color of text, by its index in [`PALETTE`].
const DEFAULT_FOREGROUND: u8 = 7;
/// The color behind text, by its index in [`PALETTE`].
const DEFAULT_BACKGROUND: u8 = 0;

/// The masks of the pixels of a byte of a glyph, by its value: all ones for
/// set bits, from the most significant one on.
static MASKS: [[u32; 8]; 256] = {
    let mut masks = [[0; 8]; 256];
    let mut byte = 0;
    while byte < 256 {
        let mut bit = 0;
        while bit < 8 {
            if byte & (0x80 >> bit) != 0 {
                masks[byte][bit] = u32::MAX;
            }
            bit += 1;
        }
        byte += 1;
    }
    masks
};

/// The distance between tab stops, in columns.
const TAB_SIZE: usize = 8;
/// The most parameters of an escape sequence that are kept.
const MAX_PARAMETERS: usize = 8;

/// A character on the screen.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Cell {
    glyph: u16,
    /// The color of the glyph, by its index in [`PALETTE`].
    foreground: u8,
    /// The color behind the glyph, by its index in [`PALETTE`].
    background: u8,
}

/// Where an escape sequence is, see [`Console::write_str`].
enum Escape {
    /// Not in one.
    None,
    /// After `ESC`.
    Started,
    /// In a control sequence, after `ESC [`, with the parameters so far.
    Control {
        parameters: [u16; MAX_PARAMETERS],
        count: usize,
    },
}

/// A grid of text drawn on a framebuffer with a font, which scrolls up as
/// lines are added at its bottom.
///
/// Understands the control sequences that select colors, `ESC [ ... m`, and
/// ignores other ones.
pub struct Console<A: Allocator> {
    framebuffer: Framebuffer,
    font: Font,
    columns: usize,
    rows: usize,
    /// The cells, row by row from the top.
    cells: Vec<Cell, A>,
    /// The cells as they are drawn, so that only cells that changed are
    /// drawn again, which is most of the time after scrolling.
    shown: Vec<Cell, A>,
    /// The rows that changed since they were drawn.
    dirty: Vec<bool, A>,
    /// The pixels of cells in a row, row by row, which are drawn at once.
    block: Vec<u32, A>,
    /// The palette, as pixels.
    pixels: [u32; 16],
    column: usize,
    row: usize,
    /// The colors of new characters.
    foreground: u8,
    background: u8,
    /// Whether normal foreground colors are shown bright.
    bold: bool,
    escape: Escape,
}

impl<A: Allocator + Clone> Console<A> {
    /// Returns a console on `framebuffer` with `font`, which fills the
    /// framebuffer with the background color, and whose grid is allocated
    /// from `allocator`.
    ///
    /// # Panics
    ///
    /// Panics if the framebuffer is smaller than a glyph.
    pub fn new(mut framebuffer: Framebuffer, font: Font, allocator: A) -> Result<Self, AllocError> {
        let columns = framebuffer.width() / font.width();
        let rows = framebuffer.height() / font.height();
        assert!(
            columns > 0 && rows > 0,
            "the framebuffer is smaller than a glyph"
        );
        let blank = Cell {
            glyph: font.glyph_of(' '),
            foreground: DEFAULT_FOREGROUND,
            background: DEFAULT_BACKGROUND,
        };
        let mut cells = Vec::new_in(allocator.clone());
        cells
            .try_reserve_exact(columns * rows)
            .map_err(|_| AllocError)?;
        cells.resize(columns * rows, blank);
        let mut shown = Vec::new_in(allocator.clone());
        shown
            .try_reserve_exact(columns * rows)
            .map_err(|_| AllocError)?;
        shown.resize(columns * rows, blank);
        let mut dirty = Vec::new_in(allocator.clone());
        dirty.try_reserve_exact(rows).map_err(|_| AllocError)?;
        dirty.resize(rows, false);
        let pixels = columns * font.width() * font.height();
        let mut block = Vec::new_in(allocator);
        block.try_reserve_exact(pixels).map_err(|_| AllocError)?;
        block.resize(pixels, 0);

        let pixels = PALETTE.map(|rgb| framebuffer.format().encode(rgb));
        framebuffer.fill(pixels[usize::from(DEFAULT_BACKGROUND)]);
        Ok(Self {
            framebuffer,
            font,
            columns,
            rows,
            cells,
            shown,
            dirty,
            block,
            pixels,
            column: 0,
            row: 0,
            foreground: DEFAULT_FOREGROUND,
            background: DEFAULT_BACKGROUND,
            bold: false,
            escape: Escape::None,
        })
    }
}

impl<A: Allocator> Console<A> {
    /// Returns the number of columns.
    pub fn columns(&self) -> usize {
        self.columns
    }

    /// Returns the number of rows.
    pub fn rows(&self) -> usize {
        self.rows
    }

    /// Adds `s` after the text so far, without drawing it, see
    /// [`Self::draw`].
    pub fn write_str(&mut self, s: &str) {
        for character in s.chars() {
            self.write_char(character);
        }
    }

    /// Draws the cells that changed since they were last drawn.
    pub fn draw(&mut self) {
        for row in 0..self.rows {
            if !core::mem::take(&mut self.dirty[row]) {
                continue;
            }
            let cells = row * self.columns..(row + 1) * self.columns;
            let mut column = 0;
            while column < self.columns {
                let start = column;
                while column < self.columns
                    && self.cells[cells.start + column] != self.shown[cells.start + column]
                {
                    column += 1;
                }
                if column > start {
                    self.draw_cells(row, start..column);
                } else {
                    column += 1;
                }
            }
        }
    }

    /// Draws `columns` of `row`: all of their pixels first, then one row
    /// of pixels at a time.
    fn draw_cells(&mut self, row: usize, columns: Range<usize>) {
        let (width, height) = (self.font.width(), self.font.height());
        let stride = columns.len() * width;
        let cells = row * self.columns + columns.start..row * self.columns + columns.end;
        for (index, cell) in self.cells[cells.clone()].iter().enumerate() {
            let background = self.pixels[usize::from(cell.background)];
            // The bits that differ between the colors, which a set bit of
            // the glyph flips.
            let difference = self.pixels[usize::from(cell.foreground)] ^ background;
            for (y, bits) in self.font.rows(cell.glyph).enumerate() {
                let start = y * stride + index * width;
                let pixels = self.block[start..start + width].chunks_mut(8);
                for (&byte, pixels) in bits.iter().zip(pixels) {
                    for (pixel, &mask) in pixels.iter_mut().zip(&MASKS[usize::from(byte)]) {
                        *pixel = background ^ (difference & mask);
                    }
                }
            }
        }
        for y in 0..height {
            self.framebuffer.set_row(
                columns.start * width,
                row * height + y,
                &self.block[y * stride..(y + 1) * stride],
            );
        }
        self.shown[cells.clone()].copy_from_slice(&self.cells[cells]);
    }

    /// Adds `character`, or handles it as part of a control sequence.
    fn write_char(&mut self, character: char) {
        match (&mut self.escape, character) {
            (Escape::None, '\x1b') => self.escape = Escape::Started,
            (Escape::None, _) => self.print(character),
            (Escape::Started, '[') => {
                self.escape = Escape::Control {
                    parameters: [0; MAX_PARAMETERS],
                    count: 1,
                };
            }
            // Other sequences are a single character after `ESC`.
            (Escape::Started, _) => self.escape = Escape::None,
            (Escape::Control { parameters, count }, '0'..='9') => {
                if let Some(parameter) = parameters.get_mut(*count - 1) {
                    let digit = character as u16 - u16::from(b'0');
                    *parameter = parameter.saturating_mul(10).saturating_add(digit);
                }
            }
            (Escape::Control { count, .. }, ';') => *count += 1,
            (Escape::Control { parameters, count }, '\x40'..='\x7e') => {
                let (parameters, count) = (*parameters, (*count).min(MAX_PARAMETERS));
                self.escape = Escape::None;
                if character == 'm' {
                    for &parameter in &parameters[..count] {
                        self.select_graphic_rendition(parameter);
                    }
                }
            }
            (Escape::Control { .. }, _) => {}
        }
    }

    /// Applies a parameter of `ESC [ ... m`, e.g. a color.
    fn select_graphic_rendition(&mut self, parameter: u16) {
        match parameter {
            0 => {
                self.foreground = DEFAULT_FOREGROUND;
                self.background = DEFAULT_BACKGROUND;
                self.bold = false;
            }
            1 => self.bold = true,
            22 => self.bold = false,
            30..=37 => self.foreground = (parameter - 30) as u8,
            39 => self.foreground = DEFAULT_FOREGROUND,
            40..=47 => self.background = (parameter - 40) as u8,
            49 => self.background = DEFAULT_BACKGROUND,
            90..=97 => self.foreground = (parameter - 90 + 8) as u8,
            100..=107 => self.background = (parameter - 100 + 8) as u8,
            _ => {}
        }
    }

    /// Adds a character that is not part of a control sequence.
    fn print(&mut self, character: char) {
        match character {
            '\n' => self.new_line(),
            '\r' => self.column = 0,
            '\t' => self.column = ((self.column / TAB_SIZE + 1) * TAB_SIZE).min(self.columns),
            '\x08' => self.column = self.column.saturating_sub(1),
            _ if character.is_control() => {}
            _ => {
                if self.column == self.columns {
                    self.new_line();
                }
                let foreground = if self.bold && self.foreground < 8 {
                    self.foreground + 8
                } else {
                    self.foreground
                };
                self.cells[self.row * self.columns + self.column] = Cell {
                    glyph: self.font.glyph_of(character),
                    foreground,
                    background: self.background,
                };
                self.dirty[self.row] = true;
                self.column += 1;
            }
        }
    }

    /// Moves to the start of the next row, scrolling up at the last one.
    fn new_line(&mut self) {
        self.column = 0;
        if self.row + 1 < self.rows {
            self.row += 1;
            return;
        }
        self.cells.copy_within(self.columns.., 0);
        let blank = Cell {
            glyph: self.font.glyph_of(' '),
            foreground: DEFAULT_FOREGROUND,
            background: self.background,
        };
        let start = (self.rows - 1) * self.columns;
        self.cells[start..].fill(blank);
        self.dirty.fill(true);
    }
}
