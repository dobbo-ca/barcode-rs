//! Linear symbologies: Code 128 (ISO/IEC 15417) and Interleaved 2 of 5 (ISO/IEC 16390).
//!
//! Each scan line is thresholded on its own (histogram valley, as ZXing's global histogram
//! binarizer does per row) into run lengths: light, dark, light, ..., light. A row decoder reads
//! the runs left to right; when that reads nothing the line is taken from the shared binarizer
//! instead. The scanner feeds each line in both directions, rows first and
//! columns when the rows read nothing.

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
                    fill_runs(along, &mut runs, |t| {
                        if vertical {
                            bits.get(k, t)
                        } else {
                            bits.get(t, k)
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
    let mut hist = [0u64; 32];
    for &p in px {
        hist[usize::from(p >> 3)] += 1;
    }
    let black = i32::from(black_point(&hist)?) << 3;
    // Sharpened against the neighbours: 4c - l - r < 2 * black point.
    fill_runs(n, runs, |x| {
        4 * i32::from(px[x]) - i32::from(px[x - 1]) - i32::from(px[x + 1]) < 2 * black
    })
}

/// Run lengths of a line of `n` pixels where `dark(x)` tells the dark ones, light first and
/// last; the two end pixels count as light. `None` when `runs` is shorter than `n + 1`.
fn fill_runs(n: usize, runs: &mut [u32], dark: impl Fn(usize) -> bool) -> Option<usize> {
    if runs.len() <= n {
        return None;
    }
    let mut count = 0;
    runs[0] = 0;
    let mut was_dark = false;
    for x in 0..n {
        let d = x > 0 && x + 1 < n && dark(x);
        if d != was_dark {
            count += 1;
            runs[count] = 0;
            was_dark = d;
        }
        runs[count] += 1;
    }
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
