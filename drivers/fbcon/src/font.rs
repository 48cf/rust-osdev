/// The magic number at the start of a PSF1 font.
const PSF1_MAGIC: [u8; 2] = [0x36, 0x04];
/// The font has 512 glyphs instead of 256.
const PSF1_MODE_512: u8 = 1 << 0;
/// The glyphs are followed by a Unicode table.
const PSF1_MODE_TABLE: u8 = 1 << 1;
/// Ends the entries of a glyph in a PSF1 Unicode table.
const PSF1_END: u16 = 0xffff;
/// Starts a sequence of code points in a PSF1 Unicode table.
const PSF1_SEQUENCE: u16 = 0xfffe;

/// The magic number at the start of a PSF2 font.
const PSF2_MAGIC: [u8; 4] = [0x72, 0xb5, 0x4a, 0x86];
/// The glyphs are followed by a Unicode table.
const PSF2_FLAG_TABLE: u32 = 1 << 0;
/// Ends the entries of a glyph in a PSF2 Unicode table.
const PSF2_END: u8 = 0xff;
/// Starts a sequence of code points in a PSF2 Unicode table.
const PSF2_SEQUENCE: u8 = 0xfe;

/// Marks a character without a glyph in [`Font::latin1`].
const NO_GLYPH: u16 = u16::MAX;

/// Why a font cannot be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FontError {
    /// The data is neither a PSF1 nor a PSF2 font.
    UnknownFormat,
    /// The data ends before the glyphs do, or describes no glyphs.
    Truncated,
}

/// How the Unicode table of a font is encoded.
#[derive(Clone, Copy)]
enum Table {
    /// Glyphs are numbered by code point.
    None,
    /// Little-endian UTF-16 code units.
    Psf1(&'static [u8]),
    /// UTF-8.
    Psf2(&'static [u8]),
}

/// A bitmap font in the PC Screen Font format of the Linux console, PSF1 or
/// PSF2.
pub struct Font {
    glyphs: &'static [u8],
    count: usize,
    width: usize,
    height: usize,
    table: Table,
    /// The glyphs of the first 256 code points, or [`NO_GLYPH`], as most
    /// text is in them.
    latin1: [u16; 256],
    /// The glyph of characters without one.
    replacement: u16,
}

impl Font {
    /// Parses a PSF1 or PSF2 font.
    pub fn parse(data: &'static [u8]) -> Result<Self, FontError> {
        let (glyphs, count, width, height, table) = if data.starts_with(&PSF1_MAGIC) {
            let &[_, _, mode, height, ..] = data else {
                return Err(FontError::Truncated);
            };
            let count = if mode & PSF1_MODE_512 != 0 { 512 } else { 256 };
            let size = count * usize::from(height);
            let glyphs = data.get(4..4 + size).ok_or(FontError::Truncated)?;
            let table = if mode & PSF1_MODE_TABLE != 0 {
                Table::Psf1(&data[4 + size..])
            } else {
                Table::None
            };
            (glyphs, count, 8, usize::from(height), table)
        } else if data.starts_with(&PSF2_MAGIC) {
            let field = |index: usize| {
                data.get(index * 4..index * 4 + 4)
                    .map(|bytes| u32::from_le_bytes(bytes.try_into().unwrap()) as usize)
                    .ok_or(FontError::Truncated)
            };
            let (header_size, flags, count) = (field(2)?, field(3)?, field(4)?);
            let (glyph_size, height, width) = (field(5)?, field(6)?, field(7)?);
            if glyph_size != width.div_ceil(8) * height {
                return Err(FontError::UnknownFormat);
            }
            let end = count
                .checked_mul(glyph_size)
                .and_then(|size| size.checked_add(header_size))
                .ok_or(FontError::Truncated)?;
            let glyphs = data.get(header_size..end).ok_or(FontError::Truncated)?;
            let table = if flags as u32 & PSF2_FLAG_TABLE != 0 {
                Table::Psf2(&data[end..])
            } else {
                Table::None
            };
            (glyphs, count, width, height, table)
        } else {
            return Err(FontError::UnknownFormat);
        };
        if count == 0 || width == 0 || height == 0 {
            return Err(FontError::Truncated);
        }
        // Glyphs are numbered with 16 bits, see `NO_GLYPH`.
        if count >= usize::from(NO_GLYPH) {
            return Err(FontError::UnknownFormat);
        }

        let mut font = Self {
            glyphs,
            count,
            width,
            height,
            table,
            latin1: [NO_GLYPH; 256],
            replacement: 0,
        };
        for (glyph, character) in font.entries() {
            if let Some(entry) = font.latin1.get_mut(character as usize)
                && *entry == NO_GLYPH
            {
                *entry = glyph;
            }
        }
        font.replacement = ['\u{fffd}', '?']
            .into_iter()
            .find_map(|character| font.find(character))
            .unwrap_or(0);
        Ok(font)
    }

    /// Returns the width of the glyphs in pixels.
    pub fn width(&self) -> usize {
        self.width
    }

    /// Returns the height of the glyphs in pixels.
    pub fn height(&self) -> usize {
        self.height
    }

    /// Returns the glyph of `character`, or the replacement glyph if the
    /// font has none.
    pub fn glyph_of(&self, character: char) -> u16 {
        self.find(character).unwrap_or(self.replacement)
    }

    /// Returns the rows of `glyph`, each [`Self::width`] bits from the most
    /// significant bit of its first byte on, padded to whole bytes.
    ///
    /// # Panics
    ///
    /// Panics if the font has no such glyph.
    pub fn rows(&self, glyph: u16) -> core::slice::ChunksExact<'_, u8> {
        let row_size = self.width.div_ceil(8);
        let start = usize::from(glyph) * self.height * row_size;
        self.glyphs[start..start + self.height * row_size].chunks_exact(row_size)
    }

    /// Returns the glyph of `character`, if the font has one.
    fn find(&self, character: char) -> Option<u16> {
        match (self.latin1.get(character as usize), self.table) {
            (Some(&NO_GLYPH), _) => None,
            (Some(&glyph), _) => Some(glyph),
            (None, Table::None) => u16::try_from(character as u32)
                .ok()
                .filter(|&glyph| usize::from(glyph) < self.count),
            (None, _) => self
                .entries()
                .find(|&(_, entry)| entry == character)
                .map(|(glyph, _)| glyph),
        }
    }

    /// Returns the characters that glyphs show, by glyph, from the Unicode
    /// table, or every glyph as the character of its number if there is
    /// none. Sequences of characters are skipped.
    fn entries(&self) -> impl Iterator<Item = (u16, char)> + use<> {
        Entries {
            table: self.table,
            count: self.count,
            glyph: 0,
            position: 0,
            in_sequence: false,
        }
    }
}

/// The entries of a [`Font`]'s Unicode table, see [`Font::entries`].
struct Entries {
    table: Table,
    count: usize,
    /// The glyph whose entries come next.
    glyph: usize,
    /// The position of the next entry in the table.
    position: usize,
    /// Whether the entries until the end of the glyph's are a sequence.
    in_sequence: bool,
}

impl Iterator for Entries {
    type Item = (u16, char);

    fn next(&mut self) -> Option<(u16, char)> {
        while self.glyph < self.count {
            let glyph = self.glyph as u16;
            let character = match self.table {
                Table::None => {
                    self.glyph += 1;
                    char::from_u32(u32::from(glyph))
                }
                Table::Psf1(table) => {
                    let bytes = table.get(self.position..self.position + 2)?;
                    self.position += 2;
                    match u16::from_le_bytes([bytes[0], bytes[1]]) {
                        PSF1_END => {
                            self.glyph += 1;
                            self.in_sequence = false;
                            None
                        }
                        PSF1_SEQUENCE => {
                            self.in_sequence = true;
                            None
                        }
                        unit => char::from_u32(unit.into()),
                    }
                }
                Table::Psf2(table) => {
                    let &first = table.get(self.position)?;
                    match first {
                        PSF2_END => {
                            self.position += 1;
                            self.glyph += 1;
                            self.in_sequence = false;
                            None
                        }
                        PSF2_SEQUENCE => {
                            self.position += 1;
                            self.in_sequence = true;
                            None
                        }
                        _ => {
                            let length = match first.leading_ones() {
                                0 => 1,
                                ones => ones as usize,
                            };
                            let bytes = table.get(self.position..self.position + length)?;
                            self.position += length;
                            core::str::from_utf8(bytes)
                                .ok()
                                .and_then(|text| text.chars().next())
                        }
                    }
                }
            };
            if let Some(character) = character
                && !self.in_sequence
            {
                return Some((glyph, character));
            }
        }
        None
    }
}
