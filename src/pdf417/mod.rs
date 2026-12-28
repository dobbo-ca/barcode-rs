//! PDF417 (ISO/IEC 15438) detection and decoding.
//!
//! The detector and the scanning decoder follow ZXing's pdf417 package: start and stop patterns
//! give the symbol's corners, the row indicator columns its size, and each data column is read
//! along every image row; codewords are then voted per cell, corrected over GF(929) and turned
//! into bytes. A symbol turned by 180, 90 or 270 degrees is read from a rotated copy of the bits.

mod bitstream;
mod codeword;
mod detector;
mod ec;
mod scan;
mod tables;

use crate::binarize::check;
use crate::bitmatrix::BitMatrix;
use crate::budget::Budget;
use crate::{Barcode, Error, Luma, Symbology};
use std::sync::atomic::AtomicBool;

/// A pixel position (x, y).
type Pt = (i32, i32);

/// Appends every PDF417 symbol found in the image to `out`. A symbol that fails to decode is
/// skipped; only resource errors (`AllocLimit`, `OutOfMemory`, `Cancelled`) are returned.
pub(crate) fn decode(
    _image: &Luma<'_>,
    bits: &BitMatrix<'_>,
    budget: &Budget,
    cancel: &AtomicBool,
    out: &mut Vec<Barcode>,
) -> Result<(), Error> {
    let (w, h) = (bits.width(), bits.height());
    // Coordinates are i32; widths of a few codewords are summed and scaled.
    if w > (i32::MAX / 64) as usize || h > (i32::MAX / 64) as usize {
        return Ok(());
    }
    for turn in [0, 2, 3, 1] {
        check(cancel)?;
        let rotated;
        let m = if turn == 0 {
            bits
        } else {
            rotated = rotate(bits, turn, budget, cancel)?;
            &rotated
        };
        let before = out.len();
        for v in detector::detect(m, cancel)? {
            check(cancel)?;
            let Some(d) = scan::decode(m, &v, budget, cancel)? else {
                continue;
            };
            let text = d.message.text();
            let bytes = d.message.bytes;
            if out[before..].iter().any(|b| b.bytes == bytes) {
                continue;
            }
            // Corners of the symbol: outer pattern edges, or the box the scan used.
            let b = d.bbox;
            let corners = [
                v[0].unwrap_or(b.tl),
                v[2].unwrap_or(b.tr),
                v[3].unwrap_or(b.br),
                v[1].unwrap_or(b.bl),
            ]
            .map(|p| unrotate(p, turn, w, h));
            out.push(Barcode {
                symbology: Symbology::Pdf417,
                text,
                bytes,
                corners,
            });
        }
        if out.len() > before {
            break;
        }
    }
    Ok(())
}

/// The source pixel of (x, y) in `bits` turned clockwise by `turn` quarter turns.
fn source(x: usize, y: usize, turn: u8, w: usize, h: usize) -> (usize, usize) {
    match turn {
        1 => (y, h - 1 - x),
        2 => (w - 1 - x, h - 1 - y),
        _ => (w - 1 - y, x),
    }
}

fn rotate<'a>(
    bits: &BitMatrix<'_>,
    turn: u8,
    budget: &'a Budget,
    cancel: &AtomicBool,
) -> Result<BitMatrix<'a>, Error> {
    let (w, h) = (bits.width(), bits.height());
    let (rw, rh) = if turn == 2 { (w, h) } else { (h, w) };
    let mut out = BitMatrix::new(budget, rw, rh)?;
    // Only the dark pixels: a label is mostly light, and this reads the source row by row.
    for sy in 0..h {
        check(cancel)?;
        for (i, &word) in bits.row(sy).iter().enumerate() {
            let mut word = word;
            while word != 0 {
                let sx = i * 32 + word.trailing_zeros() as usize;
                word &= word - 1;
                // The inverse of `source`.
                let (x, y) = match turn {
                    1 => (h - 1 - sy, sx),
                    2 => (w - 1 - sx, h - 1 - sy),
                    _ => (sy, w - 1 - sx),
                };
                out.set(x, y);
            }
        }
    }
    Ok(out)
}

/// A point of the rotated matrix in the original image.
fn unrotate(p: Pt, turn: u8, w: usize, h: usize) -> (f32, f32) {
    let x = usize::try_from(p.0).unwrap_or(0);
    let y = usize::try_from(p.1).unwrap_or(0);
    let (sx, sy) = if turn == 0 {
        (x, y)
    } else {
        let (rw, rh) = if turn == 2 { (w, h) } else { (h, w) };
        source(x.min(rw - 1), y.min(rh - 1), turn, w, h)
    };
    (sx as f32, sy as f32)
}

/// Dark pixel; anything outside the matrix is light.
fn px(m: &BitMatrix<'_>, x: i32, y: i32) -> bool {
    x >= 0 && y >= 0 && m.get(x as usize, y as usize)
}

/// The first dark pixel at or after `x` on row `y`, or the width.
fn next_set(m: &BitMatrix<'_>, x: i32, y: i32) -> i32 {
    let w = m.width() as i32;
    let mut x = x.max(0);
    while x < w && !px(m, x, y) {
        x += 1;
    }
    x.min(w)
}

/// The first light pixel at or after `x` on row `y`, or the width.
fn next_unset(m: &BitMatrix<'_>, x: i32, y: i32) -> i32 {
    let w = m.width() as i32;
    let mut x = x.max(0);
    while x < w && px(m, x, y) {
        x += 1;
    }
    x.min(w)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Limits;

    #[test]
    fn rotation_round_trip() {
        let b = Budget::new(1 << 20);
        let mut m = BitMatrix::new(&b, 5, 3).unwrap();
        m.set(1, 0);
        m.set(4, 2);
        let cancel = AtomicBool::new(false);
        for turn in 1..4 {
            let r = rotate(&m, turn, &b, &cancel).unwrap();
            let (rw, rh) = (r.width(), r.height());
            let mut set = Vec::new();
            for y in 0..rh {
                for x in 0..rw {
                    if r.get(x, y) {
                        set.push(unrotate((x as i32, y as i32), turn, 5, 3));
                    }
                }
            }
            set.sort_by(|a, b| a.partial_cmp(b).unwrap());
            assert_eq!(set, [(1.0, 0.0), (4.0, 2.0)], "turn {turn}");
        }
    }

    /// Every turn of a noisy matrix, against `source` pixel by pixel.
    #[test]
    fn rotation_matches_source() {
        let b = Budget::new(1 << 20);
        let cancel = AtomicBool::new(false);
        let (w, h) = (71, 37);
        let mut m = BitMatrix::new(&b, w, h).unwrap();
        let mut s = 0x9e37_79b9_7f4a_7c15u64;
        for y in 0..h {
            for x in 0..w {
                s ^= s << 13;
                s ^= s >> 7;
                s ^= s << 17;
                if s & 1 != 0 {
                    m.set(x, y);
                }
            }
        }
        for turn in 1..4 {
            let r = rotate(&m, turn, &b, &cancel).unwrap();
            for y in 0..r.height() {
                for x in 0..r.width() {
                    let (sx, sy) = source(x, y, turn, w, h);
                    assert_eq!(r.get(x, y), m.get(sx, sy), "turn {turn} ({x}, {y})");
                }
            }
        }
    }

    #[test]
    fn blank_and_noise_find_nothing() {
        let limits = Limits::default();
        let cancel = AtomicBool::new(false);
        let mut s = 0x1234_5678_9abc_def0u64;
        for (w, h) in [(1, 1), (40, 3), (200, 120)] {
            let px: Vec<u8> = (0..w * h)
                .map(|_| {
                    s ^= s << 13;
                    s ^= s >> 7;
                    s ^= s << 17;
                    s as u8
                })
                .collect();
            let img = Luma::new(&px, w, h, w, &limits).unwrap();
            let found = crate::decode(&img, &[Symbology::Pdf417], &limits, &cancel).unwrap();
            assert!(found.is_empty());
        }
        let px = vec![255u8; 64 * 64];
        let img = Luma::new(&px, 64, 64, 64, &limits).unwrap();
        assert_eq!(
            crate::decode(&img, &[Symbology::Pdf417], &limits, &AtomicBool::new(true)).err(),
            Some(Error::Cancelled)
        );
    }
}
