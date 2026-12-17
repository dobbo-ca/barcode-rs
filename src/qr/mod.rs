//! QR Code (ISO/IEC 18004) detection and decoding.

mod decoder;
mod detector;
mod sjis;
mod version;

use crate::bitmatrix::BitMatrix;
use crate::budget::Budget;
use crate::{Barcode, Error, Luma, Symbology};
use detector::{Finder, Image, MAX_TRIPLES};
use std::sync::atomic::{AtomicBool, Ordering};

/// Appends every QR Code symbol found in the image to `out`. A symbol that fails to decode is
/// skipped; only resource errors (`AllocLimit`, `OutOfMemory`, `Cancelled`) are returned.
pub(crate) fn decode(
    _image: &Luma<'_>,
    bits: &BitMatrix<'_>,
    budget: &Budget,
    cancel: &AtomicBool,
    out: &mut Vec<Barcode>,
) -> Result<(), Error> {
    let Some(img) = Image::new(bits) else {
        return Ok(());
    };
    let mut finders = detector::find_finders(&img, cancel)?;
    let (triples, n) = detector::rank_triples(&mut finders, cancel)?;
    // Finder patterns of the symbols already decoded: a triple that reuses one is skipped.
    let mut used = [Finder::default(); 3 * MAX_TRIPLES];
    let mut nused = 0;
    for triple in &triples[..n] {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        let taken = triple.iter().any(|f| {
            used[..nused]
                .iter()
                .any(|u| (f.p.x - u.p.x).hypot(f.p.y - u.p.y) < 7.0 * u.size)
        });
        if taken {
            continue;
        }
        let centres = triple.map(|f| f.p);
        let Some(mut found) = detector::detect(&img, budget, centres, true)? else {
            continue;
        };
        let mut msg = decoder::decode_grid(&found.grid);
        // A wrong alignment pattern bends the grid: retry from the finders alone.
        if msg.is_none()
            && found.aligned
            && let Some(f) = detector::detect(&img, budget, centres, false)?
        {
            msg = decoder::decode_grid(&f.grid);
            found = f;
        }
        let Some(msg) = msg else {
            continue;
        };
        out.push(Barcode {
            symbology: Symbology::QrCode,
            text: msg.text,
            bytes: msg.bytes,
            corners: found.corners,
        });
        used[nused..nused + 3].copy_from_slice(triple);
        nused += 3;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::version::Version;
    use crate::{Limits, Luma, Symbology};
    use std::sync::atomic::AtomicBool;

    /// "01234567" as 1-M (ISO/IEC 18004 Annex I), data and check codewords.
    const CODEWORDS: [u8; 26] = [
        16, 32, 12, 86, 97, 128, 236, 17, 236, 17, 236, 17, 236, 17, 236, 17, 165, 36, 212, 193,
        237, 54, 199, 135, 44, 85,
    ];
    const FORMAT_M: [u32; 8] = [
        0x5412, 0x5125, 0x5E7C, 0x5B4B, 0x45F9, 0x40CE, 0x4F97, 0x4AA0,
    ];

    /// Builds the 21x21 module grid of the example with data mask `mask`.
    fn symbol(mask: u8) -> [[bool; 21]; 21] {
        let mut m = [[false; 21]; 21];
        let v = Version::get(1).unwrap();
        for (ox, oy) in [(0, 0), (14, 0), (0, 14)] {
            for y in 0..7 {
                for x in 0..7 {
                    let ring = x.min(y).min(6 - x).min(6 - y);
                    m[oy + y][ox + x] = ring != 1;
                }
            }
        }
        for i in [8, 10, 12] {
            m[6][i] = true;
            m[i][6] = true;
        }
        m[13][8] = true;
        let format = FORMAT_M[usize::from(mask)];
        let mut first: Vec<(usize, usize)> = (0..6).map(|x| (x, 8)).collect();
        first.extend([(7, 8), (8, 8), (8, 7)]);
        first.extend((0..6).rev().map(|y| (8, y)));
        let mut second: Vec<(usize, usize)> = (14..21).rev().map(|y| (8, y)).collect();
        second.extend((13..21).map(|x| (x, 8)));
        for list in [first, second] {
            for (i, (x, y)) in list.into_iter().enumerate() {
                m[y][x] = (format >> (14 - i)) & 1 == 1;
            }
        }
        let mut bit = 0;
        let mut right = 20;
        let mut up = true;
        while right > 0 {
            if right == 6 {
                right -= 1;
            }
            for c in 0..21 {
                let y = if up { 20 - c } else { c };
                for x in [right, right - 1] {
                    if v.is_function(x, y) {
                        continue;
                    }
                    let b = bit < 208 && (CODEWORDS[bit / 8] >> (7 - bit % 8)) & 1 == 1;
                    m[y][x] = b ^ super::decoder::masked(mask, y, x);
                    bit += 1;
                }
            }
            up = !up;
            right = right.saturating_sub(2);
        }
        m
    }

    /// Renders modules at `scale` pixels with a 4-module quiet zone; `rotate` turns it a
    /// quarter clockwise.
    fn render(m: &[[bool; 21]; 21], scale: usize, rotate: bool) -> (Vec<u8>, usize) {
        let size = (21 + 8) * scale;
        let mut px = vec![255u8; size * size];
        for (y, row) in m.iter().enumerate() {
            for (x, &dark) in row.iter().enumerate() {
                let (dx, dy) = if rotate { (20 - y, x) } else { (x, y) };
                if dark {
                    for py in 0..scale {
                        for qx in 0..scale {
                            px[((dy + 4) * scale + py) * size + (dx + 4) * scale + qx] = 0;
                        }
                    }
                }
            }
        }
        (px, size)
    }

    fn run(px: &[u8], w: usize, h: usize) -> Vec<crate::Barcode> {
        let limits = Limits::default();
        let image = Luma::new(px, w, h, w, &limits).unwrap();
        crate::decode(
            &image,
            &[Symbology::QrCode],
            &limits,
            &AtomicBool::new(false),
        )
        .unwrap()
    }

    #[test]
    fn decodes_a_built_symbol_every_mask_and_rotation() {
        for mask in 0..8 {
            for rotate in [false, true] {
                let (px, size) = render(&symbol(mask), 4, rotate);
                let found = run(&px, size, size);
                assert_eq!(found.len(), 1, "mask {mask} rotate {rotate}");
                assert_eq!(found[0].text, "01234567");
                assert_eq!(found[0].bytes, b"01234567");
                let (x, y) = found[0].corners[0];
                let want = if rotate {
                    (25.0 * 4.0, 16.0)
                } else {
                    (16.0, 16.0)
                };
                assert!(
                    (x - want.0).abs() < 2.0 && (y - want.1).abs() < 2.0,
                    "{x} {y}"
                );
            }
        }
    }

    #[test]
    fn noise_and_cancel() {
        let mut s = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = move || {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            s
        };
        for _ in 0..50 {
            let (w, h) = ((next() % 120 + 1) as usize, (next() % 120 + 1) as usize);
            let px: Vec<u8> = (0..w * h).map(|_| next() as u8).collect();
            run(&px, w, h);
        }
        let (px, size) = render(&symbol(3), 4, false);
        let limits = Limits::default();
        let image = Luma::new(&px, size, size, size, &limits).unwrap();
        let cancelled = crate::decode(
            &image,
            &[Symbology::QrCode],
            &limits,
            &AtomicBool::new(true),
        );
        assert_eq!(cancelled.err(), Some(crate::Error::Cancelled));
    }
}
