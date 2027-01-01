//! The data codewords of a symbol to message bytes and text: ISO/IEC 16022 5.2 (ASCII, C40,
//! Text, X12, EDIFACT, Base 256), 5.4 (ECI), FNC1 and the 05/06 macros. Follows ZXing's
//! `DecodedBitStreamParser`, so the text matches what ZXing gives, except that FNC1 and the macro
//! header and trailer do not take part in UTF-16BE units.

use super::Decoded;
use crate::charset::push_utf16be;

struct Bits<'a> {
    data: &'a [u8],
    /// Position in bits.
    pos: usize,
}

impl Bits<'_> {
    fn available(&self) -> usize {
        self.data.len() * 8 - self.pos
    }

    fn byte_offset(&self) -> usize {
        self.pos / 8
    }

    /// `n <= 8` bits, most significant first; `None` past the end.
    fn read(&mut self, n: usize) -> Option<u8> {
        if n > self.available() {
            return None;
        }
        let mut v = 0u8;
        for _ in 0..n {
            let bit = (self.data[self.pos / 8] >> (7 - self.pos % 8)) & 1;
            v = (v << 1) | bit;
            self.pos += 1;
        }
        Some(v)
    }
}

/// Message bytes, with the text built segment by segment as ECIs switch the character set.
struct Out {
    bytes: Vec<u8>,
    text: String,
    /// Start of the bytes not yet in `text`, and their ECI.
    segment: usize,
    eci: u32,
}

impl Out {
    fn push(&mut self, b: u8) {
        self.bytes.push(b);
    }

    fn extend(&mut self, b: &[u8]) {
        self.bytes.extend_from_slice(b);
    }

    /// Appends characters that stand for a function codeword (FNC1, a macro header or trailer): they
    /// are ASCII under every ECI.
    fn function(&mut self, b: &[u8]) {
        self.flush();
        self.bytes.extend_from_slice(b);
        self.text.extend(b.iter().map(|&b| char::from(b)));
        self.segment = self.bytes.len();
    }

    fn flush(&mut self) {
        let seg = &self.bytes[self.segment..];
        // ponytail: UTF-8 (ECI 26), UTF-16BE (ECI 25) and ISO-8859-1 only; other ECIs read as
        // ISO-8859-1. Add a table per character set when a caller needs one.
        match self.eci {
            26 => self.text.push_str(&String::from_utf8_lossy(seg)),
            25 => push_utf16be(&mut self.text, seg),
            _ => self.text.extend(seg.iter().map(|&b| char::from(b))),
        }
        self.segment = self.bytes.len();
    }
}

const FNC1: u8 = 29;

/// `None` if the codewords are not a valid message.
pub(super) fn decode(data: &[u8]) -> Option<Decoded> {
    let mut bits = Bits { data, pos: 0 };
    let mut out = Out {
        bytes: Vec::new(),
        text: String::new(),
        segment: 0,
        eci: 3,
    };
    let mut trailer = false;
    let mut upper = false;
    while bits.available() >= 8 {
        let c = bits.read(8)?;
        match c {
            0 => return None,
            1..=128 => out.push((c - 1) | if upper { 128 } else { 0 }),
            129 => break,
            130..=229 => {
                let v = c - 130;
                out.extend(&[b'0' + v / 10, b'0' + v % 10]);
            }
            230 => c40_text(&mut bits, &mut out, false)?,
            231 => base256(&mut bits, &mut out)?,
            232 => out.function(&[FNC1]),
            // Structured append: the next three codewords are sequence and file ids.
            233 => {
                for _ in 0..3 {
                    bits.read(8)?;
                }
            }
            // Reader programming.
            234 => {}
            235 => {
                upper = true;
                continue;
            }
            236 | 237 => {
                out.function(if c == 236 {
                    b"[)>\x1e05\x1d"
                } else {
                    b"[)>\x1e06\x1d"
                });
                trailer = true;
            }
            238 => x12(&mut bits, &mut out)?,
            239 => c40_text(&mut bits, &mut out, true)?,
            240 => edifact(&mut bits, &mut out)?,
            241 => {
                let eci = eci(&mut bits)?;
                out.flush();
                out.eci = eci;
            }
            // Some encoders end with an unlatch in ASCII.
            254 if bits.available() == 0 => {}
            _ => return None,
        }
        upper = false;
    }
    if trailer {
        out.function(b"\x1e\x04");
    }
    out.flush();
    Some(Decoded {
        bytes: out.bytes,
        text: out.text,
    })
}

/// ISO/IEC 16022 5.4.2, Table 6.
fn eci(bits: &mut Bits<'_>) -> Option<u32> {
    let c1 = u32::from(bits.read(8)?);
    match c1 {
        1..=127 => Some(c1 - 1),
        128..=191 => {
            let c2 = u32::from(bits.read(8)?);
            if !(1..255).contains(&c2) {
                return None;
            }
            Some((c1 - 128) * 254 + 127 + c2 - 1)
        }
        192..=207 => {
            let c2 = u32::from(bits.read(8)?);
            let c3 = u32::from(bits.read(8)?);
            if !(1..255).contains(&c2) || !(1..255).contains(&c3) {
                return None;
            }
            let eci = (c1 - 192) * 64516 + 16383 + (c2 - 1) * 254 + c3 - 1;
            (eci <= 999_999).then_some(eci)
        }
        _ => None,
    }
}

/// The three values of the next C40, Text or X12 codeword pair; `None` at the end of the segment
/// (an unlatch or fewer than two codewords left).
fn triple(bits: &mut Bits<'_>) -> Option<[u8; 3]> {
    if bits.available() < 16 {
        return None;
    }
    let c1 = bits.read(8)?;
    if c1 == 254 {
        return None;
    }
    let v = ((u16::from(c1) << 8) | u16::from(bits.read(8)?)).wrapping_sub(1);
    // v < 65535, so each value fits a byte (v / 1600 <= 40).
    Some([(v / 1600) as u8, (v / 40 % 40) as u8, (v % 40) as u8])
}

const C40_BASIC: &[u8; 40] = b"*** 0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ";
const TEXT_BASIC: &[u8; 40] = b"*** 0123456789abcdefghijklmnopqrstuvwxyz";
const SHIFT2: &[u8; 27] = b"!\"#$%&'()*+,-./:;<=>?@[\\]^_";
const TEXT_SHIFT3: &[u8; 32] = b"`ABCDEFGHIJKLMNOPQRSTUVWXYZ{|}~\x7f";

/// C40 (5.2.5) or Text (5.2.6) until the unlatch or the end of the data.
fn c40_text(bits: &mut Bits<'_>, out: &mut Out, text: bool) -> Option<()> {
    let basic = if text { TEXT_BASIC } else { C40_BASIC };
    let (mut shift, mut upper) = (0u8, false);
    while let Some(t) = triple(bits) {
        for v in t {
            let ch = match std::mem::take(&mut shift) {
                0 if v < 3 => {
                    shift = v + 1;
                    continue;
                }
                0 => *basic.get(usize::from(v))?,
                1 => v,
                2 if v == 27 && !upper => {
                    out.function(&[FNC1]);
                    continue;
                }
                // After an upper shift it is a plain high byte.                 2 if v == 27 => FNC1,
                2 if v == 30 => {
                    upper = true;
                    continue;
                }
                2 => *SHIFT2.get(usize::from(v))?,
                _ if text => *TEXT_SHIFT3.get(usize::from(v))?,
                _ => v + 96,
            };
            out.push(ch | if std::mem::take(&mut upper) { 128 } else { 0 });
        }
    }
    Some(())
}

/// ANSI X12 (5.2.7) until the unlatch or the end of the data.
fn x12(bits: &mut Bits<'_>, out: &mut Out) -> Option<()> {
    while let Some(t) = triple(bits) {
        for v in t {
            out.push(match v {
                0 => b'\r',
                1 => b'*',
                2 => b'>',
                3 => b' ',
                4..=13 => v + 44,
                14..=39 => v + 51,
                _ => return None,
            });
        }
    }
    Some(())
}

/// EDIFACT (5.2.8): four 6-bit values per three codewords, until the unlatch value or fewer than
/// three codewords left.
fn edifact(bits: &mut Bits<'_>, out: &mut Out) -> Option<()> {
    while bits.available() >= 24 {
        for _ in 0..4 {
            let v = bits.read(6)?;
            if v == 0x1f {
                // The rest of the codeword is padding.
                let rest = (8 - bits.pos % 8) % 8;
                bits.read(rest)?;
                return Some(());
            }
            out.push(if v & 0x20 == 0 { v | 0x40 } else { v });
        }
    }
    Some(())
}

/// Annex B.2: undoes the 255-state randomising of the codeword at 1-based `position`.
fn unrandomize(c: u8, position: usize) -> u8 {
    // The result of % 255 + 1 is at most 255.
    let r = ((149 * position) % 255 + 1) as u8;
    c.wrapping_sub(r)
}

/// Base 256 (5.2.9): a randomised length, then that many randomised bytes.
fn base256(bits: &mut Bits<'_>, out: &mut Out) -> Option<()> {
    let mut position = bits.byte_offset() + 1;
    let mut next = |bits: &mut Bits<'_>| {
        let c = unrandomize(bits.read(8)?, position);
        position += 1;
        Some(c)
    };
    let d1 = usize::from(next(bits)?);
    let count = match d1 {
        0 => bits.available() / 8,
        1..=249 => d1,
        _ => 250 * (d1 - 249) + usize::from(next(bits)?),
    };
    for _ in 0..count {
        let b = next(bits)?;
        out.push(b);
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(cw: &[u8]) -> String {
        decode(cw).unwrap().text
    }

    #[test]
    fn ascii_digits_and_upper_shift() {
        // ISO/IEC 16022: "123456" in a 10x10 symbol.
        assert_eq!(text(&[142, 164, 186]), "123456");
        assert_eq!(text(&[66, 131, 129, 66]), "A01");
        // Upper shift: 0xE9 is é in ISO-8859-1.
        assert_eq!(text(&[235, 0x69 + 1]), "é");
        assert_eq!(decode(&[235, 0x69 + 1]).unwrap().bytes, [0xe9]);
        assert!(decode(&[0]).is_none());
        assert!(decode(&[66, 250]).is_none());
        assert_eq!(text(&[66, 254]), "A");
    }

    // "AIM" in C40: 1600 * 14 + 40 * 22 + 26 + 1 = 23307 = [91, 11].
    #[test]
    fn c40() {
        assert_eq!(text(&[230, 91, 11, 254, 66]), "AIMA");
        // Shift 2 value 15 is ':', then '0' (value 4) and shift 1 value 1.
        let v = 1600 + 40 * 15 + 4 + 1;
        let w = 40 + 1 + 1;
        assert_eq!(
            text(&[230, (v >> 8) as u8, v as u8, (w >> 8) as u8, w as u8]),
            ":0\x01"
        );
    }

    #[test]
    fn text_mode() {
        assert_eq!(text(&[239, 91, 11]), "aim");
        // Shift 3 value 1 is 'A'.
        let v = 2 * 1600 + 40 + 3 + 1;
        assert_eq!(text(&[239, (v >> 8) as u8, v as u8]), "A ");
    }

    #[test]
    fn x12() {
        assert_eq!(text(&[238, 91, 11]), "AIM");
        // CR, '*', '0'.
        let v = 40 + 4 + 1;
        assert_eq!(text(&[238, (v >> 8) as u8, v as u8]), "\r*0");
    }

    #[test]
    fn edifact() {
        // 'A' 'B' 'C' unlatch: 000001 000010 000011 011111.
        assert_eq!(text(&[240, 0x04, 0x20, 0xdf, 66]), "ABCA");
    }

    #[test]
    fn base256() {
        fn r(v: u8, pos: usize) -> u8 {
            v.wrapping_add(((149 * pos) % 255 + 1) as u8)
        }
        assert_eq!(text(&[231, r(2, 2), r(b'a', 3), r(0xff, 4), 66]), "aÿA");
        // Length 0: to the end of the data.
        assert_eq!(text(&[66, 231, r(0, 3), r(b'x', 4)]), "Ax");
        assert!(decode(&[231, r(5, 2), 1]).is_none());
    }

    #[test]
    fn eci_fnc1_and_macros() {
        // ECI 26 (UTF-8), then é as two upper-shifted bytes.
        assert_eq!(text(&[241, 27, 235, 0x43 + 1, 235, 0x29 + 1]), "é");
        assert_eq!(text(&[232, 131, 66, 232, 66]), "\x1d01A\x1dA");
        assert_eq!(text(&[236, 66]), "[)>\x1e05\x1dA\x1e\x04");
        assert_eq!(text(&[237, 66, 129, 66]), "[)>\x1e06\x1dA\x1e\x04");
        assert!(decode(&[241, 0]).is_none());
    }

    #[test]
    fn eci_25_reads_as_utf16be() {
        // ECI 25, then 0 'H' 0 'i' as ASCII codewords (value + 1).
        assert_eq!(text(&[241, 26, 1, b'H' + 1, 1, b'i' + 1]), "Hi");
        // A macro trailer stays two characters.
        let macro_05 = [236, 241, 26, 1, b'H' + 1];
        assert_eq!(text(&macro_05), "[)>\x1e05\x1dH\x1e\x04");
    }

    /// FNC1 and the macro header are one character each, whatever the character set, and do not shift
    /// the UTF-16BE units after them.
    #[test]
    fn fnc1_and_macro_header_stay_ascii_under_eci_25() {
        let fnc1 = decode(&[241, 26, 1, b'H' + 1, 232, 1, b'i' + 1]).unwrap();
        assert_eq!(fnc1.text, "H\x1di");
        assert_eq!(fnc1.bytes, [0, b'H', 0x1d, 0, b'i']);
        let macro_05 = [241, 26, 236, 1, b'H' + 1];
        assert_eq!(text(&macro_05), "[)>\x1e05\x1dH\x1e\x04");
        // C40: shift 2 value 27 is FNC1, then shift 1 value 0 and 'H' (value 21).
        let v = 1600 + 40 * 27 + 1;
        let w = 40 * 21 + 1;
        let c40 = [
            241,
            26,
            230,
            (v >> 8) as u8,
            v as u8,
            (w >> 8) as u8,
            w as u8,
        ];
        assert_eq!(text(&c40), "\x1dH");
    }
}
