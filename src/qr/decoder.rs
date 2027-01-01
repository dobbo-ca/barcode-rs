//! From a sampled module grid to the message: format and version information, unmasking,
//! codeword placement, block de-interleaving, Reed-Solomon correction and the data modes.
//! Follows ZXing's `BitMatrixParser`, `DataBlock`, `Decoder` and `DecodedBitStreamParser`.

use super::sjis;
use super::version::{self, Version};
use crate::bitmatrix::BitMatrix;
use crate::charset::push_utf16be;
use crate::reed_solomon::QR;

/// The most codewords a symbol holds (version 40).
const MAX_CODEWORDS: usize = 3706;

pub(super) struct Message {
    pub text: String,
    pub bytes: Vec<u8>,
}

/// Decodes a `dim` x `dim` module grid, as read and then mirrored (transposed).
pub(super) fn decode_grid(grid: &BitMatrix<'_>) -> Option<Message> {
    decode_modules(grid, false).or_else(|| decode_modules(grid, true))
}

fn decode_modules(grid: &BitMatrix<'_>, mirror: bool) -> Option<Message> {
    let dim = grid.height();
    if grid.width() != dim || !(21..=177).contains(&dim) || dim % 4 != 1 {
        return None;
    }
    let bit = |x: usize, y: usize| {
        if mirror {
            grid.get(y, x)
        } else {
            grid.get(x, y)
        }
    };
    let push = |acc: u32, x: usize, y: usize| (acc << 1) | u32::from(bit(x, y));

    // Format information: around the top-left finder, and split between the other two.
    let mut f1 = 0;
    for x in 0..6 {
        f1 = push(f1, x, 8);
    }
    f1 = push(f1, 7, 8);
    f1 = push(f1, 8, 8);
    f1 = push(f1, 8, 7);
    for y in (0..6).rev() {
        f1 = push(f1, 8, y);
    }
    let mut f2 = 0;
    for y in (dim - 7..dim).rev() {
        f2 = push(f2, 8, y);
    }
    for x in dim - 8..dim {
        f2 = push(f2, x, 8);
    }
    let (level, mask) = version::decode_format(f1, f2)?;

    let number = (dim - 17) / 4;
    let version = if number <= 6 {
        Version::get(number)?
    } else {
        let (mut v1, mut v2) = (0, 0);
        for a in (0..6).rev() {
            for b in (dim - 11..dim - 8).rev() {
                v1 = push(v1, b, a);
                v2 = push(v2, a, b);
            }
        }
        [v1, v2]
            .into_iter()
            .filter_map(version::decode_version)
            .find(|&v| v == number)
            .and_then(Version::get)?
    };

    // Codewords: two-module columns from the right, alternately upwards and downwards.
    let total = version.total_codewords();
    let mut codewords = [0u8; MAX_CODEWORDS];
    let (mut n, mut byte, mut nbits) = (0usize, 0u8, 0);
    let mut up = true;
    let mut right = dim - 1;
    while right > 0 {
        if right == 6 {
            right -= 1;
        }
        for count in 0..dim {
            let y = if up { dim - 1 - count } else { count };
            for x in [right, right - 1] {
                if version.is_function(x, y) {
                    continue;
                }
                byte = (byte << 1) | u8::from(bit(x, y) ^ masked(mask, y, x));
                nbits += 1;
                if nbits == 8 {
                    if n < total {
                        codewords[n] = byte;
                    }
                    n += 1;
                    (byte, nbits) = (0, 0);
                }
            }
        }
        up = !up;
        right = right.saturating_sub(2);
    }
    if n != total {
        return None;
    }

    let data = correct(&codewords[..total], &version, level)?;
    parse(&data.0[..data.1], version.number)
}

/// Data mask condition for row `i`, column `j`.
pub(super) fn masked(mask: u8, i: usize, j: usize) -> bool {
    match mask {
        0 => (i + j).is_multiple_of(2),
        1 => i.is_multiple_of(2),
        2 => j.is_multiple_of(3),
        3 => (i + j).is_multiple_of(3),
        4 => (i / 2 + j / 3).is_multiple_of(2),
        5 => (i * j).is_multiple_of(6),
        6 => (i * j) % 6 < 3,
        _ => (i + j + (i * j) % 3).is_multiple_of(2),
    }
}

/// De-interleaves the blocks, corrects each and returns the data codewords and their count.
fn correct(
    codewords: &[u8],
    version: &Version,
    level: usize,
) -> Option<([u8; MAX_CODEWORDS], usize)> {
    let b = version.blocks[level];
    let (ec, count1, data1) = (
        usize::from(b.ec),
        usize::from(b.count1),
        usize::from(b.data1),
    );
    let nblocks = count1 + usize::from(b.count2);
    let data_len = |k: usize| if k < count1 { data1 } else { data1 + 1 };
    // ZXing's misdecode protection: small symbols must keep some check codewords unused.
    let protect = match (version.number, level) {
        (1, 0) => 3,
        (1, 1) | (2, 0) => 2,
        (1, _) | (3, 0) => 1,
        _ => 0,
    };

    let mut out = [0u8; MAX_CODEWORDS];
    let mut n = 0;
    for k in 0..nblocks {
        let d = data_len(k);
        let mut block = [0u8; 256];
        // Data codeword i of block k sits at i * nblocks + k, except that the longer blocks'
        // last data codeword comes after all the shorter rows.
        for (i, slot) in block[..d].iter_mut().enumerate() {
            let at = if i < data1 {
                i * nblocks + k
            } else {
                data1 * nblocks + (k - count1)
            };
            *slot = *codewords.get(at)?;
        }
        let ec_start = data1 * nblocks + (nblocks - count1);
        for (i, slot) in block[d..d + ec].iter_mut().enumerate() {
            *slot = *codewords.get(ec_start + i * nblocks + k)?;
        }
        let fixed = QR.correct(&mut block[..d + ec], ec).ok()?;
        if 2 * fixed + protect > ec {
            return None;
        }
        out.get_mut(n..n + d)?.copy_from_slice(&block[..d]);
        n += d;
    }
    Some((out, n))
}

struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
}

impl Bits<'_> {
    fn available(&self) -> usize {
        8 * self.data.len() - self.pos
    }

    fn read(&mut self, n: usize) -> Option<u32> {
        if n > 32 || n > self.available() {
            return None;
        }
        let mut v = 0u32;
        for _ in 0..n {
            let bit = (self.data[self.pos / 8] >> (7 - self.pos % 8)) & 1;
            v = (v << 1) | u32::from(bit);
            self.pos += 1;
        }
        Some(v)
    }
}

const ALPHANUMERIC: &[u8; 45] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ $%*+-./:";

#[derive(Clone, Copy, PartialEq)]
enum Charset {
    Guess,
    Latin1,
    Utf8,
    Utf16Be,
    ShiftJis,
}

/// Parses the data codewords into the message (ISO/IEC 18004 7.4).
fn parse(data: &[u8], version: u8) -> Option<Message> {
    let mut bits = Bits { data, pos: 0 };
    let mut text = String::new();
    let mut bytes = Vec::new();
    let mut charset = Charset::Guess;
    let (mut fnc1, mut seen_data, mut seen_append) = (false, false, false);
    let size = match version {
        1..=9 => 0,
        10..=26 => 1,
        _ => 2,
    };
    loop {
        let mode = if bits.available() < 4 {
            0
        } else {
            bits.read(4)?
        };
        match mode {
            0 => break,
            // FNC1 in first position (GS1) or second position (AIM application indicator).
            5 | 9 => {
                if fnc1 || seen_data {
                    return None;
                }
                fnc1 = true;
                if mode == 9 {
                    let ai = bits.read(8)?;
                    let start = text.len();
                    if ai < 100 {
                        text.push(char::from(b'0' + (ai / 10) as u8));
                        text.push(char::from(b'0' + (ai % 10) as u8));
                    } else {
                        let c = char::from_u32(ai - 100).filter(char::is_ascii_alphabetic)?;
                        text.push(c);
                    }
                    bytes.extend_from_slice(&text.as_bytes()[start..]);
                }
            }
            // Structured append header: sequence and parity, not needed for one symbol.
            3 => {
                if seen_append || bits.available() < 16 {
                    return None;
                }
                seen_append = true;
                let seq = bits.read(8)?;
                if seq >> 4 > seq & 15 {
                    return None;
                }
                bits.read(8)?;
            }
            7 => {
                charset = match eci(&mut bits)? {
                    25 => Charset::Utf16Be,
                    26 => Charset::Utf8,
                    20 => Charset::ShiftJis,
                    // ponytail: the other character sets read as ISO-8859-1; add a table per set when a
                    // caller needs one.
                    0..=19 | 21..=24 | 27..=30 | 170 => Charset::Latin1,
                    _ => return None,
                }
            }
            1 | 2 | 4 | 8 => {
                const COUNT_BITS: [[usize; 3]; 9] = [
                    [0; 3],
                    [10, 12, 14],
                    [9, 11, 13],
                    [0; 3],
                    [8, 16, 16],
                    [0; 3],
                    [0; 3],
                    [0; 3],
                    [8, 10, 12],
                ];
                let count = bits.read(COUNT_BITS[mode as usize][size])? as usize;
                let start = text.len();
                match mode {
                    1 => numeric(&mut bits, &mut text, count)?,
                    2 => alphanumeric(&mut bits, &mut text, count, fnc1)?,
                    4 => {
                        let from = bytes.len();
                        if 8 * count > bits.available() {
                            return None;
                        }
                        for _ in 0..count {
                            bytes.push(bits.read(8)? as u8);
                        }
                        append_bytes(&mut text, &bytes[from..], charset);
                    }
                    _ => kanji(&mut bits, &mut text, &mut bytes, count)?,
                }
                if mode != 4 && mode != 8 {
                    bytes.extend_from_slice(&text.as_bytes()[start..]);
                }
                seen_data = true;
            }
            _ => return None,
        }
    }
    Some(Message { text, bytes })
}

fn eci(bits: &mut Bits<'_>) -> Option<u32> {
    let first = bits.read(8)?;
    if first & 0x80 == 0 {
        Some(first)
    } else if first & 0xC0 == 0x80 {
        let v = ((first & 0x3F) << 8) | bits.read(8)?;
        (v >= 128).then_some(v)
    } else if first & 0xE0 == 0xC0 {
        let v = ((first & 0x1F) << 16) | bits.read(16)?;
        (16384..=999_999).contains(&v).then_some(v)
    } else {
        None
    }
}

fn digit(v: u32) -> char {
    char::from(b'0' + (v % 10) as u8)
}

fn numeric(bits: &mut Bits<'_>, text: &mut String, mut count: usize) -> Option<()> {
    while count >= 3 {
        let v = bits.read(10)?;
        if v >= 1000 {
            return None;
        }
        text.extend([digit(v / 100), digit(v / 10), digit(v)]);
        count -= 3;
    }
    match count {
        2 => {
            let v = bits.read(7)?;
            if v >= 100 {
                return None;
            }
            text.extend([digit(v / 10), digit(v)]);
        }
        1 => {
            let v = bits.read(4)?;
            if v >= 10 {
                return None;
            }
            text.push(digit(v));
        }
        _ => {}
    }
    Some(())
}

fn alphanumeric(
    bits: &mut Bits<'_>,
    text: &mut String,
    mut count: usize,
    fnc1: bool,
) -> Option<()> {
    let ch = |v: u32| ALPHANUMERIC.get(v as usize).map(|&c| char::from(c));
    let start = text.len();
    while count >= 2 {
        let v = bits.read(11)?;
        text.push(ch(v / 45)?);
        text.push(ch(v % 45)?);
        count -= 2;
    }
    if count == 1 {
        text.push(ch(bits.read(6)?)?);
    }
    if fnc1 {
        // In GS1 mode "%" is FNC1 (GS, 0x1D) and "%%" a literal "%".
        let seg = text.split_off(start);
        let mut chars = seg.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '%' {
                if chars.peek() == Some(&'%') {
                    chars.next();
                    text.push('%');
                } else {
                    text.push('\u{1d}');
                }
            } else {
                text.push(c);
            }
        }
    }
    Some(())
}

/// Kanji mode: 13-bit values to Shift JIS byte pairs.
fn kanji(bits: &mut Bits<'_>, text: &mut String, bytes: &mut Vec<u8>, count: usize) -> Option<()> {
    if count * 13 > bits.available() {
        return None;
    }
    let from = bytes.len();
    for _ in 0..count {
        let v = bits.read(13)?;
        let high = v / 0xC0;
        let low = v % 0xC0 + 0x40;
        if low == 0x7F || low > 0xFC {
            return None;
        }
        let lead = high + if high < 0x1F { 0x81 } else { 0xC1 };
        bytes.extend([lead as u8, low as u8]);
    }
    sjis::decode(&bytes[from..], text);
    Some(())
}

/// Byte mode text in the ECI's character set, or with no ECI in the one ZXing's
/// `StringUtils.guessCharset` picks.
fn append_bytes(text: &mut String, b: &[u8], charset: Charset) {
    match charset {
        Charset::Guess => append_bytes(text, b, guess(b)),
        Charset::Utf8 => text.push_str(&String::from_utf8_lossy(b)),
        Charset::Utf16Be => push_utf16be(text, b),
        Charset::ShiftJis => sjis::decode(b, text),
        Charset::Latin1 => text.extend(b.iter().map(|&c| char::from(c))),
    }
}

/// UTF-8 if the bytes are valid UTF-8 with a multi-byte sequence, Shift JIS if they look like
/// Japanese text, else ISO-8859-1. A port of ZXing's `StringUtils.guessCharset`.
fn guess(b: &[u8]) -> Charset {
    let (mut utf8, mut latin1, mut sjis) = (true, true, true);
    let (mut utf8_left, mut utf8_multi) = (0, 0);
    let (mut sjis_left, mut kana, mut kana_run, mut kana_max, mut dbl_run, mut dbl_max) =
        (0, 0, 0, 0, 0, 0);
    let mut iso_high_other = 0;
    for &v in b {
        if utf8 {
            if utf8_left > 0 {
                if v & 0xC0 == 0x80 {
                    utf8_left -= 1;
                } else {
                    utf8 = false;
                }
            } else if v & 0x80 != 0 {
                match v.leading_ones() {
                    2..=4 => {
                        utf8_left = v.leading_ones() - 1;
                        utf8_multi += 1;
                    }
                    _ => utf8 = false,
                }
            }
        }
        if latin1 {
            if (0x80..0xA0).contains(&v) {
                latin1 = false;
            } else if v > 0x9F && (v < 0xC0 || v == 0xD7 || v == 0xF7) {
                iso_high_other += 1;
            }
        }
        if sjis {
            if sjis_left > 0 {
                if !(0x40..=0xFC).contains(&v) || v == 0x7F {
                    sjis = false;
                } else {
                    sjis_left -= 1;
                }
            } else if v == 0x80 || v == 0xA0 || v > 0xEF {
                sjis = false;
            } else if (0xA1..0xE0).contains(&v) {
                kana += 1;
                dbl_run = 0;
                kana_run += 1;
                kana_max = kana_max.max(kana_run);
            } else if v > 0x7F {
                sjis_left += 1;
                kana_run = 0;
                dbl_run += 1;
                dbl_max = dbl_max.max(dbl_run);
            } else {
                kana_run = 0;
                dbl_run = 0;
            }
        }
    }
    utf8 &= utf8_left == 0;
    sjis &= sjis_left == 0;
    let bom = b.starts_with(&[0xEF, 0xBB, 0xBF]) && b.len() > 3;
    if utf8 && (bom || utf8_multi > 0) {
        Charset::Utf8
    } else if sjis && (kana_max >= 3 || dbl_max >= 3) {
        Charset::ShiftJis
    } else if latin1 && sjis {
        if (kana_max == 2 && kana == 2) || iso_high_other * 10 >= b.len() {
            Charset::ShiftJis
        } else {
            Charset::Latin1
        }
    } else if latin1 {
        Charset::Latin1
    } else if sjis {
        Charset::ShiftJis
    } else {
        Charset::Utf8
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Packs (value, bit count) pairs into bytes, padded with zero bits.
    fn pack(fields: &[(u32, usize)]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut n = 0usize;
        for &(v, len) in fields {
            for i in (0..len).rev() {
                if n.is_multiple_of(8) {
                    out.push(0);
                }
                let last = out.len() - 1;
                out[last] |= (((v >> i) & 1) as u8) << (7 - n % 8);
                n += 1;
            }
        }
        out
    }

    fn text(fields: &[(u32, usize)], version: u8) -> Option<String> {
        parse(&pack(fields), version).map(|m| m.text)
    }

    #[test]
    fn iso_numeric_example() {
        // ISO/IEC 18004 Annex I: "01234567", data codewords of 1-M.
        let data = [
            16, 32, 12, 86, 97, 128, 236, 17, 236, 17, 236, 17, 236, 17, 236, 17,
        ];
        let m = parse(&data, 1).unwrap();
        assert_eq!(m.text, "01234567");
        assert_eq!(m.bytes, b"01234567");
    }

    #[test]
    fn modes() {
        // Alphanumeric "AC-42": 5 chars, pairs (A,C) (-,4) and the single 2.
        let alnum = [
            (2, 4),
            (5, 9),
            (10 * 45 + 12, 11),
            (41 * 45 + 4, 11),
            (2, 6),
            (0, 4),
        ];
        assert_eq!(text(&alnum, 1).as_deref(), Some("AC-42"));
        // Byte mode with a Latin-1 byte, then numeric "7".
        let byte = [
            (4, 4),
            (2, 8),
            (b'a' as u32, 8),
            (0xE9, 8),
            (1, 4),
            (1, 10),
            (7, 4),
        ];
        assert_eq!(text(&byte, 1).as_deref(), Some("a\u{e9}7"));
        // Valid UTF-8 without an ECI is read as UTF-8.
        let utf8 = [(4, 4), (2, 8), (0xC3, 8), (0xA9, 8)];
        assert_eq!(text(&utf8, 1).as_deref(), Some("\u{e9}"));
        // ECI 3 (ISO-8859-1) forces Latin-1 for the same bytes.
        let eci3 = [(7, 4), (3, 8), (4, 4), (2, 8), (0xC3, 8), (0xA9, 8)];
        assert_eq!(text(&eci3, 1).as_deref(), Some("\u{c3}\u{a9}"));
        // Version 10 and up use 16 count bits in byte mode.
        let long = [(4, 4), (1, 16), (b'x' as u32, 8)];
        assert_eq!(text(&long, 10).as_deref(), Some("x"));
        // Half-width katakana bytes without an ECI read as Shift JIS.
        let mut kana = vec![(4, 4), (6, 8)];
        kana.extend([0xC3, 0xDE, 0xBB, 0xDE, 0xB2, 0xDD].map(|b| (b, 8)));
        assert_eq!(text(&kana, 1).as_deref(), Some("ﾃﾞｻﾞｲﾝ"));
        // GS1: FNC1 first, "%" becomes GS.
        let gs1 = [(5, 4), (2, 4), (3, 9), (45 + 38, 11), (2, 6)];
        assert_eq!(text(&gs1, 1).as_deref(), Some("1\u{1d}2"));
        // Kanji keeps the Shift JIS bytes: 0x935F -> (0x935F - 0x8140) = 0x121F -> 0x12 * 0xC0 + 0x1F.
        let k = parse(&pack(&[(8, 4), (1, 8), (0x12 * 0xC0 + 0x1F, 13)]), 1).unwrap();
        assert_eq!(k.text, "\u{70b9}");
        assert_eq!(k.bytes, [0x93, 0x5F]);
    }

    #[test]
    fn malformed_streams_fail() {
        // Count larger than the data.
        assert!(text(&[(4, 4), (200, 8), (0, 8)], 1).is_none());
        // Numeric triple above 999.
        assert!(text(&[(1, 4), (3, 10), (1000, 10)], 1).is_none());
        // Unknown mode 6.
        assert!(text(&[(6, 4), (0, 12)], 1).is_none());
        // Alphanumeric value 45 and up.
        assert!(text(&[(2, 4), (1, 9), (45, 6)], 1).is_none());
    }

    #[test]
    fn eci_25_reads_as_utf16be() {
        // ECI 25 (UTF-16BE): "Hi".
        let mut utf16 = vec![(7, 4), (25, 8), (4, 4), (4, 8)];
        utf16.extend([0, b'H', 0, b'i'].map(|b| (u32::from(b), 8)));
        assert_eq!(text(&utf16, 1).as_deref(), Some("Hi"));
    }

    #[test]
    fn unmapped_eci_reads_as_latin1() {
        // ECI 7 (ISO-8859-5) has no table: ISO-8859-1, never Shift JIS katakana.
        let mut cyrillic = vec![(7, 4), (7, 8), (4, 4), (3, 8)];
        cyrillic.extend([0xB4, 0xB5, 0xB6].map(|b| (b, 8)));
        assert_eq!(text(&cyrillic, 1).as_deref(), Some("\u{b4}\u{b5}\u{b6}"));
    }
}
