//! Linear symbologies: Code 128 (ISO/IEC 15417) and Interleaved 2 of 5 (ISO/IEC 16390).
//!
//! Each scan line is thresholded on its own (histogram valley, as ZXing's global histogram
//! binarizer does per row) into run lengths: light, dark, light, ..., light. A row decoder reads
//! the runs left to right; when that reads nothing the line is taken from the shared binarizer
//! instead. The scanner feeds each line in both directions, rows first and columns when the rows
//! read nothing.

mod code128;
mod itf;

use crate::bitmatrix::BitMatrix;
use crate::budget::{Budget, Buf};
use crate::{Barcode, Error, Luma, Symbology};
use std::sync::atomic::{AtomicBool, Ordering};

/// Reads one symbol from the runs of a line (light first and last). Gives the message bytes and
/// the range of runs `[first, end)` the symbol covers.
type RowDecoder = fn(&[u32]) -> Option<(Vec<u8>, usize, usize)>;

/// Lines scanned per direction, about.
const LINES: usize = 128;

/// Appends every Code 128 symbol found in the image to `out`. A symbol that fails to decode is
/// skipped; only resource errors (`AllocLimit`, `OutOfMemory`, `Cancelled`) are returned.
pub(crate) fn decode_code128(
    image: &Luma<'_>,
    bits: &BitMatrix<'_>,
    budget: &Budget,
    cancel: &AtomicBool,
    out: &mut Vec<Barcode>,
) -> Result<(), Error> {
    scan(
        image,
        bits,
        budget,
        cancel,
        out,
        Symbology::Code128,
        code128::decode_row,
    )
}

/// Appends every Interleaved 2 of 5 symbol found in the image to `out`. A symbol that fails to
/// decode is skipped; only resource errors (`AllocLimit`, `OutOfMemory`, `Cancelled`) are returned.
pub(crate) fn decode_itf(
    image: &Luma<'_>,
    bits: &BitMatrix<'_>,
    budget: &Budget,
    cancel: &AtomicBool,
    out: &mut Vec<Barcode>,
) -> Result<(), Error> {
    scan(
        image,
        bits,
        budget,
        cancel,
        out,
        Symbology::Itf,
        itf::decode_row,
    )
}

fn scan(
    image: &Luma<'_>,
    bits: &BitMatrix<'_>,
    budget: &Budget,
    cancel: &AtomicBool,
    out: &mut Vec<Barcode>,
    symbology: Symbology,
    decoder: RowDecoder,
) -> Result<(), Error> {
    let (w, h) = (image.width(), image.height());
    let len = w.max(h);
    let mut line = Buf::filled(budget, len, 0u8)?;
    let mut runs = Buf::filled(budget, len.checked_add(2).ok_or(Error::AllocLimit)?, 0u32)?;
    let before = out.len();
    for vertical in [false, true] {
        if vertical && out.len() > before {
            break;
        }
        let (lines, along) = if vertical { (w, h) } else { (h, w) };
        let step = (lines / LINES).max(1);
        for k in (step / 2..lines).step_by(step) {
            if cancel.load(Ordering::Relaxed) {
                return Err(Error::Cancelled);
            }
            let px = &mut line[..along];
            if vertical {
                for (y, p) in px.iter_mut().enumerate() {
                    *p = image.row(y)[k];
                }
            } else {
                px.copy_from_slice(image.row(k));
            }
            // The line's own threshold first, then the shared binarizer's.
            let mut found = false;
            for source in 0..2 {
                if found {
                    break;
                }
                let count = if source == 0 {
                    to_runs(px, &mut runs)
                } else {
                    fill_runs(along, &mut runs, |base| {
                        if vertical {
                            (0..64).fold(0, |word, i| {
                                word | (u64::from(bits.get(k, base + i)) << i)
                            })
                        } else {
                            // A row is stored as the words the runs are read from.
                            let at = |i: usize| bits.row(k).get(i).map_or(0, |&w| u64::from(w));
                            at(base / 32) | (at(base / 32 + 1) << 32)
                        }
                    })
                };
                let Some(count) = count else {
                    continue;
                };
                let runs = &mut runs[..count];
                for reversed in [false, true] {
                    if reversed {
                        runs.reverse();
                    }
                    let Some((bytes, first, end)) = decoder(runs) else {
                        continue;
                    };
                    let pos = |i: usize| {
                        let p = runs[..i].iter().map(|&r| r as usize).sum::<usize>();
                        if reversed { along - p } else { p }
                    };
                    let pt = |t: usize| {
                        if vertical {
                            (k as f32 + 0.5, t as f32)
                        } else {
                            (t as f32, k as f32 + 0.5)
                        }
                    };
                    let (a, b) = (pt(pos(first)), pt(pos(end)));
                    push(out, symbology, bytes, [a, b, b, a]);
                    found = true;
                }
            }
        }
    }
    Ok(())
}

/// Adds a symbol unless the same message of the same symbology is already there.
fn push(out: &mut Vec<Barcode>, symbology: Symbology, bytes: Vec<u8>, corners: [(f32, f32); 4]) {
    if out
        .iter()
        .any(|b| b.symbology == symbology && b.bytes == bytes)
    {
        return;
    }
    out.push(Barcode {
        symbology,
        text: bytes.iter().map(|&c| char::from(c)).collect(),
        bytes,
        corners,
    });
}

/// Thresholds a line into run lengths, light first and last; `runs` holds at least
/// `px.len() + 1`. The two end pixels count as light. `None` when the line has no contrast.
fn to_runs(px: &[u8], runs: &mut [u32]) -> Option<usize> {
    let n = px.len();
    if n < 3 || runs.len() <= n {
        return None;
    }
    // Four tables, so a run of one value does not wait for its own store.
    let mut split = [[0u64; 32]; 4];
    let (fours, rest) = px.as_chunks::<4>();
    for four in fours {
        for (t, &p) in split.iter_mut().zip(four) {
            t[usize::from(p >> 3)] += 1;
        }
    }
    for &p in rest {
        split[0][usize::from(p >> 3)] += 1;
    }
    let hist: [u64; 32] = std::array::from_fn(|i| split.iter().map(|t| t[i]).sum());
    let black = i32::from(black_point(&hist)?) << 3;
    // Sharpened against the neighbours: 4c - l - r < 2 * black point. In i16 (at most 1020),
    // a byte per pixel, so the compiler can vectorise it.
    let limit = i16::try_from(2 * black).unwrap_or(i16::MAX);
    fill_runs(n, runs, |base| {
        let mut dark = [0u8; 64];
        let first = base.max(1);
        let windows = px.get(first - 1..).unwrap_or_default().windows(3);
        for (d, w) in dark[first - base..].iter_mut().zip(windows) {
            let sharp = 4 * i16::from(w[1]) - i16::from(w[0]) - i16::from(w[2]);
            *d = u8::from(sharp < limit);
        }
        // Each byte is 0 or 1; the multiply gathers eight of them into eight bits.
        let (eights, _) = dark.as_chunks::<8>();
        eights.iter().rev().fold(0, |word, &e| {
            (word << 8) | (u64::from_le_bytes(e).wrapping_mul(0x0102_0408_1020_4080) >> 56)
        })
    })
}

/// Run lengths of a line of `n` pixels, light first and last; the two end pixels count as
/// light. Bit `i` of `dark(base)` tells whether pixel `base + i` is dark, for `base` a multiple
/// of 64. `None` when `runs` is shorter than `n + 1`.
fn fill_runs(n: usize, runs: &mut [u32], dark: impl Fn(usize) -> u64) -> Option<usize> {
    if runs.len() <= n {
        return None;
    }
    // 64 pixels to a word, then one step per change of colour: no branch on each pixel.
    let (mut count, mut start, mut last) = (0, 0, 0u64);
    for base in (0..n).step_by(64) {
        let mut word = dark(base);
        if base == 0 {
            word &= !1;
        }
        // Clear the last pixel and everything past it.
        let inside = n - 1 - base;
        if inside < 64 {
            word &= (1 << inside) - 1;
        }
        let mut changes = word ^ ((word << 1) | last);
        last = word >> 63;
        while changes != 0 {
            let x = base + changes.trailing_zeros() as usize;
            changes &= changes - 1;
            runs[count] = (x - start) as u32;
            count += 1;
            start = x;
        }
    }
    runs[count] = (n - start) as u32;
    Some(count + 1)
}

/// The valley between the two histogram peaks (32 buckets), in buckets; `None` when the peaks
/// are too close.
fn black_point(hist: &[u64; 32]) -> Option<u8> {
    let max = hist.iter().copied().max().unwrap_or(0);
    let first = (0..32).fold(0, |best, x| if hist[x] > hist[best] { x } else { best });
    let mut second = 0;
    let mut second_score = 0;
    for (x, &v) in hist.iter().enumerate() {
        let d = x.abs_diff(first) as u64;
        let score = v * d * d;
        if score > second_score {
            second = x;
            second_score = score;
        }
    }
    let (lo, hi) = (first.min(second), first.max(second));
    if hi - lo <= 2 {
        return None;
    }
    let mut valley = hi - 1;
    let mut valley_score = None;
    for x in (lo + 1..hi).rev() {
        let from = (x - lo) as u64;
        let score = from * from * (hi - x) as u64 * (max - hist[x]);
        if valley_score.is_none_or(|s| score > s) {
            valley = x;
            valley_score = Some(score);
        }
    }
    u8::try_from(valley).ok()
}

/// How far `counters` are from `pattern` (in modules), as average deviation per pixel; infinite
/// when one element is off by more than `max_individual` modules.
fn variance(counters: &[u32], pattern: &[u8], max_individual: f32) -> f32 {
    let total: u64 = counters.iter().map(|&c| u64::from(c)).sum();
    let modules: u64 = pattern.iter().map(|&p| u64::from(p)).sum();
    if total < modules || total == 0 {
        return f32::INFINITY;
    }
    let unit = total as f32 / modules as f32;
    let max = max_individual * unit;
    let mut sum = 0.0;
    for (&c, &p) in counters.iter().zip(pattern) {
        let v = (c as f32 - f32::from(p) * unit).abs();
        if v > max {
            return f32::INFINITY;
        }
        sum += v;
    }
    sum / total as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Limits;

    /// Runs for bars given in modules, with a 10-module quiet zone on each side.
    pub(super) fn runs_of(modules: &[u8], scale: u32) -> Vec<u32> {
        let mut r = vec![10 * scale];
        r.extend(modules.iter().map(|&m| u32::from(m) * scale));
        r.push(10 * scale);
        r
    }

    #[test]
    fn variance_matches_scaled_pattern() {
        assert_eq!(variance(&[4, 2, 6], &[2, 1, 3], 0.5), 0.0);
        assert_eq!(variance(&[1, 1, 9], &[2, 1, 3], 0.5), f32::INFINITY);
        assert_eq!(variance(&[0, 0, 0], &[2, 1, 3], 0.5), f32::INFINITY);
    }

    #[test]
    fn to_runs_light_first_and_last() {
        let px = [255, 255, 0, 0, 255, 0, 255, 255];
        let mut runs = [0u32; 9];
        let n = to_runs(&px, &mut runs).unwrap();
        assert_eq!(&runs[..n], &[2, 2, 1, 1, 2]);
        // A flat line is one light run.
        assert_eq!(to_runs(&[128; 8], &mut runs), Some(1));
    }

    /// Lengths around the 64-pixel words, against a count pixel by pixel.
    #[test]
    fn fill_runs_matches_pixel_count() {
        let mut s = 0x9e37_79b9_7f4a_7c15u64;
        for n in 0..200 {
            for stay in [1, 4, 100] {
                let mut d = false;
                let dark: Vec<bool> = (0..n)
                    .map(|_| {
                        s ^= s << 13;
                        s ^= s >> 7;
                        s ^= s << 17;
                        d ^= s % stay == 0;
                        d
                    })
                    .collect();
                let (mut want, mut was) = (vec![0u32], false);
                for x in 0..n {
                    let d = x > 0 && x + 1 < n && dark[x];
                    if d != was {
                        want.push(0);
                        was = d;
                    }
                    *want.last_mut().unwrap() += 1;
                }
                let mut runs = vec![7u32; n + 1];
                // Bits past the line are set too: they must not count.
                let count = fill_runs(n, &mut runs, |base| {
                    (0..64).fold(0, |word, i| {
                        word | (u64::from(dark.get(base + i).is_none_or(|&d| d)) << i)
                    })
                })
                .unwrap();
                assert_eq!(runs[..count], want[..], "n {n} stay {stay}");
            }
        }
    }

    /// Renders an upside-down symbol (2 pixels per module) as an image of identical rows.
    #[test]
    fn upside_down_image_reads() {
        let codes = code128::tests::with_check(&[105, 10, 20, 30]);
        let mut runs = runs_of(&code128::tests::modules(&codes), 2);
        runs.reverse();
        let mut row = Vec::new();
        for (i, &r) in runs.iter().enumerate() {
            row.extend(std::iter::repeat_n(
                if i % 2 == 0 { 255u8 } else { 0 },
                r as usize,
            ));
        }
        let (w, h) = (row.len(), 20);
        let px: Vec<u8> = (0..h).flat_map(|_| row.iter().copied()).collect();
        let limits = Limits::default();
        let image = Luma::new(&px, w, h, w, &limits).unwrap();
        let budget = Budget::new(1 << 20);
        let bits = BitMatrix::new(&budget, w, h).unwrap();
        let cancel = AtomicBool::new(false);
        let mut out = Vec::new();
        decode_code128(&image, &bits, &budget, &cancel, &mut out).unwrap();
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].text, "102030");
        assert_eq!(out[0].symbology, Symbology::Code128);
        cancel.store(true, Ordering::Relaxed);
        assert_eq!(
            decode_itf(&image, &bits, &budget, &cancel, &mut out),
            Err(Error::Cancelled)
        );
    }
}
