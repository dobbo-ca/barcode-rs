//! Grey image to dark/light bits with a local threshold, so uneven light across a label does not
//! hide part of a symbol.
//!
//! The image is cut into 8x8 blocks. A block with enough contrast gets its mean as its level. A flat
//! block gets half its minimum (light), unless its upper and left neighbours show it sits inside a
//! dark area. Each pixel is then compared with the mean level of the 5x5 blocks around its block.
//! The method follows the idea of ZXing's HybridBinarizer (Apache-2.0).

use crate::bitmatrix::BitMatrix;
use crate::budget::{Budget, Buf};
use crate::{Error, Luma};
use std::sync::atomic::{AtomicBool, Ordering};

const BLOCK: usize = 8;
/// Below this max - min a block counts as flat.
const MIN_RANGE: u32 = 24;
/// Neighbourhood radius in blocks for the final threshold.
const RADIUS: usize = 2;

pub(crate) fn binarize<'a>(
    image: &Luma<'_>,
    budget: &'a Budget,
    cancel: &AtomicBool,
) -> Result<BitMatrix<'a>, Error> {
    let (w, h) = (image.width(), image.height());
    let (bw, bh) = (w.div_ceil(BLOCK), h.div_ceil(BLOCK));
    // bw * bh <= w * h, which Luma::new checked.
    let mut levels = Buf::filled(budget, bw * bh, 0u8)?;

    for by in 0..bh {
        check(cancel)?;
        let (y0, y1) = (by * BLOCK, (by * BLOCK + BLOCK).min(h));
        for bx in 0..bw {
            let (x0, x1) = (bx * BLOCK, (bx * BLOCK + BLOCK).min(w));
            let (mut min, mut max, mut sum) = (255u32, 0u32, 0u32);
            // A block cut by the right edge is padded with its first pixel for min and max, and
            // with 0 for the sum.
            let (mut lo, mut hi) = ([u8::MAX; BLOCK], [0u8; BLOCK]);
            for y in y0..y1 {
                let px = &image.row(y)[x0..x1];
                let (mut a, mut b) = ([px[0]; BLOCK], [0; BLOCK]);
                match <&[u8; BLOCK]>::try_from(px) {
                    Ok(px) => (a, b) = (*px, *px),
                    Err(_) => {
                        a[..px.len()].copy_from_slice(px);
                        b[..px.len()].copy_from_slice(px);
                    }
                }
                for i in 0..BLOCK {
                    lo[i] = lo[i].min(a[i]);
                    hi[i] = hi[i].max(a[i]);
                }
                sum += b.iter().map(|&v| u32::from(v)).sum::<u32>();
            }
            min = min.min(u32::from(lo.iter().fold(u8::MAX, |m, &v| m.min(v))));
            max = max.max(u32::from(hi.iter().fold(0, |m, &v| m.max(v))));
            let level = if max - min > MIN_RANGE {
                // At most 64 pixels, so the count fits in u32.
                sum / ((y1 - y0) * (x1 - x0)) as u32
            } else {
                let mut level = min / 2;
                if by > 0 && bx > 0 {
                    let up = u32::from(levels[(by - 1) * bw + bx]);
                    let left = u32::from(levels[by * bw + bx - 1]);
                    let diag = u32::from(levels[(by - 1) * bw + bx - 1]);
                    let around = (up + 2 * left + diag) / 4;
                    if min < around {
                        level = around;
                    }
                }
                level
            };
            levels[by * bw + bx] = u8::try_from(level).unwrap_or(u8::MAX);
        }
    }

    let mut out = BitMatrix::new(budget, w, h)?;
    for by in 0..bh {
        check(cancel)?;
        let (y0, y1) = (by * BLOCK, (by * BLOCK + BLOCK).min(h));
        let (ny0, ny1) = (by.saturating_sub(RADIUS), (by + RADIUS).min(bh - 1));
        for bx in 0..bw {
            let (x0, x1) = (bx * BLOCK, (bx * BLOCK + BLOCK).min(w));
            let (nx0, nx1) = (bx.saturating_sub(RADIUS), (bx + RADIUS).min(bw - 1));
            let (mut sum, mut n) = (0u32, 0u32);
            for ny in ny0..=ny1 {
                for &l in &levels[ny * bw + nx0..=ny * bw + nx1] {
                    sum += u32::from(l);
                    n += 1;
                }
            }
            let threshold = sum / n;
            // The block starts on a multiple of 8, so its bits lie in one word.
            // A mean of u8 values fits in u8.
            let limit = u8::try_from(threshold).unwrap_or(u8::MAX);
            for y in y0..y1 {
                let px = &image.row(y)[x0..x1];
                let bits = match <&[u8; BLOCK]>::try_from(px) {
                    Ok(px) => {
                        // One byte of 0 or 1 per pixel; the multiply gathers them into 8 bits.
                        let dark = u64::from_le_bytes(px.map(|v| u8::from(v <= limit)));
                        (dark.wrapping_mul(0x0102_0408_1020_4080) >> 56) as u32
                    }
                    Err(_) => px
                        .iter()
                        .enumerate()
                        .fold(0, |bits, (i, &v)| bits | (u32::from(v <= limit) << i)),
                };
                out.row_mut(y)[x0 / 32] |= bits << (x0 % 32);
            }
        }
    }
    Ok(out)
}

pub(crate) fn check(cancel: &AtomicBool) -> Result<(), Error> {
    if cancel.load(Ordering::Relaxed) {
        Err(Error::Cancelled)
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Limits;

    fn run(px: &[u8], w: usize, h: usize) -> Vec<bool> {
        let img = Luma::new(px, w, h, w, &Limits::default()).unwrap();
        let b = Budget::new(1 << 20);
        let m = binarize(&img, &b, &AtomicBool::new(false)).unwrap();
        (0..h)
            .flat_map(|y| (0..w).map(move |x| (x, y)))
            .map(|(x, y)| m.get(x, y))
            .collect()
    }

    #[test]
    fn half_dark_half_light() {
        let (w, h) = (32, 16);
        let px: Vec<u8> = (0..w * h)
            .map(|i| if i % w < 16 { 20 } else { 230 })
            .collect();
        let bits = run(&px, w, h);
        for (i, &dark) in bits.iter().enumerate() {
            assert_eq!(dark, i % w < 16, "pixel {i}");
        }
    }

    #[test]
    fn checkerboard() {
        let (w, h) = (64, 64);
        let px: Vec<u8> = (0..w * h)
            .map(|i| {
                if (i % w / 4 + i / w / 4) % 2 == 0 {
                    0
                } else {
                    255
                }
            })
            .collect();
        let bits = run(&px, w, h);
        for (i, &dark) in bits.iter().enumerate() {
            assert_eq!(dark, px[i] == 0, "pixel {i}");
        }
    }

    #[test]
    fn flat_images() {
        assert!(run(&[128; 100], 10, 10).iter().all(|&d| !d));
        assert!(run(&[255; 100], 10, 10).iter().all(|&d| !d));
        assert!(run(&[0; 100], 10, 10).iter().all(|&d| d));
    }

    #[test]
    fn memory_is_charged_and_capped() {
        let px = [7u8; 20 * 12];
        let img = Luma::new(&px, 20, 12, 20, &Limits::default()).unwrap();
        let cancel = AtomicBool::new(false);
        // Levels: 3 x 2 blocks of 1 byte; bits: 1 word x 12 rows of 4 bytes.
        let need = 3 * 2 + 12 * 4;
        let b = Budget::new(need);
        let m = binarize(&img, &b, &cancel).unwrap();
        assert_eq!(b.peak(), need);
        drop(m);
        assert_eq!(b.used(), 0);
        let b = Budget::new(need - 1);
        assert_eq!(binarize(&img, &b, &cancel).err(), Some(Error::AllocLimit));
        assert_eq!(b.used(), 0);
    }

    #[test]
    fn cancel_stops() {
        let px = [0u8; 64];
        let img = Luma::new(&px, 8, 8, 8, &Limits::default()).unwrap();
        let b = Budget::new(1 << 20);
        assert_eq!(
            binarize(&img, &b, &AtomicBool::new(true)).err(),
            Some(Error::Cancelled)
        );
    }

    #[test]
    fn odd_sizes_and_noise_do_not_panic() {
        let mut s = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = move || {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            s
        };
        for _ in 0..200 {
            let w = (next() % 40 + 1) as usize;
            let h = (next() % 40 + 1) as usize;
            let px: Vec<u8> = (0..w * h).map(|_| next() as u8).collect();
            assert_eq!(run(&px, w, h).len(), w * h);
        }
    }
}
