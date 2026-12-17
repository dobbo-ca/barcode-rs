//! Finds PDF417 symbols in an upright bit matrix by their start and stop patterns. Ported from
//! ZXing's pdf417 Detector.

use super::{Pt, check, next_set, next_unset, px};
use crate::Error;
use crate::bitmatrix::BitMatrix;
use std::sync::atomic::AtomicBool;

const MAX_AVG_VARIANCE: f32 = 0.42;
const MAX_INDIVIDUAL_VARIANCE: f32 = 0.8;
const MAX_STOP_PATTERN_HEIGHT_VARIANCE: f32 = 0.5;
const START_PATTERN: [u32; 8] = [8, 1, 1, 1, 1, 1, 1, 3];
const STOP_PATTERN: [u32; 9] = [7, 1, 1, 3, 1, 1, 1, 2, 1];
const MAX_PIXEL_DRIFT: i32 = 3;
const MAX_PATTERN_DRIFT: i32 = 5;
/// Rows a start or stop pattern may be missing before the symbol is taken to end.
const SKIPPED_ROW_COUNT_MAX: i32 = 25;
const ROW_STEP: i32 = 5;
const BARCODE_MIN_HEIGHT: i32 = 10;
/// Most symbols looked for in one image.
const MAX_SYMBOLS: usize = 32;

/// Corners of a symbol and of its codeword area:
/// 0 top-left, 1 bottom-left, 2 top-right, 3 bottom-right of the symbol (outer edges of the start
/// and stop patterns), 4 top-left, 5 bottom-left, 6 top-right, 7 bottom-right of the codeword
/// area (inner edges).
pub(super) type Vertices = [Option<Pt>; 8];

/// Every symbol whose start or stop pattern is found, top to bottom.
pub(super) fn detect(m: &BitMatrix<'_>, cancel: &AtomicBool) -> Result<Vec<Vertices>, Error> {
    let h = m.height() as i32;
    let mut out: Vec<Vertices> = Vec::new();
    let (mut row, mut column) = (0, 0);
    let mut found_in_row = false;
    // Each pass either moves down by ROW_STEP, ends, or adds a symbol.
    for _ in 0..(h / ROW_STEP + 2 + MAX_SYMBOLS as i32) {
        if row >= h || out.len() >= MAX_SYMBOLS {
            break;
        }
        check(cancel)?;
        let v = find_vertices(m, row, column, cancel)?;
        if v[0].is_none() && v[3].is_none() {
            if !found_in_row {
                break;
            }
            // Try again from the left, below the lowest symbol found so far.
            found_in_row = false;
            column = 0;
            for s in &out {
                for p in [s[1], s[3]].into_iter().flatten() {
                    row = row.max(p.1);
                }
            }
            row += ROW_STEP;
            continue;
        }
        found_in_row = true;
        let next = v[2].or(v[4]);
        out.push(v);
        match next {
            Some(p) => (column, row) = p,
            None => break,
        }
    }
    Ok(out)
}

fn find_vertices(
    m: &BitMatrix<'_>,
    mut start_row: i32,
    mut start_column: i32,
    cancel: &AtomicBool,
) -> Result<Vertices, Error> {
    let mut result: Vertices = [None; 8];
    let mut min_height = BARCODE_MIN_HEIGHT;
    let start = find_rows_with_pattern(
        m,
        start_row,
        start_column,
        min_height,
        &START_PATTERN,
        cancel,
    )?;
    for (i, &d) in [0, 4, 1, 5].iter().enumerate() {
        result[d] = start[i];
    }
    if let Some(p) = result[4] {
        (start_column, start_row) = p;
        if let Some(q) = result[5] {
            let height = (q.1 - start_row) as f32;
            min_height =
                (height * MAX_STOP_PATTERN_HEIGHT_VARIANCE).max(BARCODE_MIN_HEIGHT as f32) as i32;
        }
    }
    let stop = find_rows_with_pattern(
        m,
        start_row,
        start_column,
        min_height,
        &STOP_PATTERN,
        cancel,
    )?;
    for (i, &d) in [6, 2, 7, 3].iter().enumerate() {
        result[d] = stop[i];
    }
    Ok(result)
}

/// The first row (from `start_row` down) with the pattern and the last row of the same pattern:
/// [start of first, end of first, start of last, end of last].
fn find_rows_with_pattern(
    m: &BitMatrix<'_>,
    mut start_row: i32,
    start_column: i32,
    min_height: i32,
    pattern: &[u32],
    cancel: &AtomicBool,
) -> Result<[Option<Pt>; 4], Error> {
    let (w, h) = (m.width() as i32, m.height() as i32);
    let mut result = [None; 4];
    let mut found = false;
    let min_start_row = start_row;
    let mut counters = [0u32; 9];
    let counters = &mut counters[..pattern.len()];
    while start_row < h {
        check(cancel)?;
        if let Some(mut loc) = find_guard_pattern(m, start_column, start_row, w, pattern, counters)
        {
            // Walk back up to the first row with the pattern.
            while start_row > min_start_row + 1 {
                start_row -= 1;
                match find_guard_pattern(m, start_column, start_row, w, pattern, counters) {
                    Some(l) => loc = l,
                    None => {
                        start_row += 1;
                        break;
                    }
                }
            }
            result[0] = Some((loc.0, start_row));
            result[1] = Some((loc.1, start_row));
            found = true;
            break;
        }
        start_row += ROW_STEP;
    }
    let mut stop_row = start_row + 1;
    if found {
        let mut skipped = 0;
        let mut previous = (start_row, start_row);
        if let (Some(a), Some(b)) = (result[0], result[1]) {
            previous = (a.0, b.0);
        }
        while stop_row < h {
            check(cancel)?;
            match find_guard_pattern(m, previous.0, stop_row, w, pattern, counters) {
                // The same symbol only if the pattern has not drifted far.
                Some(loc)
                    if (previous.0 - loc.0).abs() < MAX_PATTERN_DRIFT
                        && (previous.1 - loc.1).abs() < MAX_PATTERN_DRIFT =>
                {
                    previous = loc;
                    skipped = 0;
                }
                _ => {
                    if skipped > SKIPPED_ROW_COUNT_MAX {
                        break;
                    }
                    skipped += 1;
                }
            }
            stop_row += 1;
        }
        stop_row -= skipped + 1;
        result[2] = Some((previous.0, stop_row));
        result[3] = Some((previous.1, stop_row));
    }
    if stop_row - start_row < min_height {
        result = [None; 4];
    }
    Ok(result)
}

/// The start and end column of `pattern` on `row`, searching right from `column`.
fn find_guard_pattern(
    m: &BitMatrix<'_>,
    column: i32,
    row: i32,
    width: i32,
    pattern: &[u32],
    counters: &mut [u32],
) -> Option<Pt> {
    let mut pattern_start = column;
    // Step left over dark pixels, a few at most.
    let mut drift = 0;
    while px(m, pattern_start, row) && pattern_start > 0 && drift < MAX_PIXEL_DRIFT {
        drift += 1;
        pattern_start -= 1;
    }
    pattern_start = next_set(m, pattern_start, row);
    let mut x = pattern_start;
    let mut position = 0;
    let last = pattern.len() - 1;
    let mut white = false;
    while x < width {
        let next = if white {
            next_set(m, x, row)
        } else {
            next_unset(m, x, row)
        };
        // Each run has at least one pixel, so x moves right.
        counters[position] = (next - x) as u32;
        x = next;
        if x >= width {
            if position == last && variance(counters, pattern) < MAX_AVG_VARIANCE {
                return Some((pattern_start, x - 1));
            }
            break;
        }
        if position == last {
            if variance(counters, pattern) < MAX_AVG_VARIANCE {
                return Some((pattern_start, x));
            }
            pattern_start += (counters[0] + counters[1]) as i32;
            counters.copy_within(2.., 0);
            position -= 1;
        } else {
            position += 1;
        }
        white = !white;
    }
    None
}

/// Mean deviation of the run widths from the pattern, relative to the total width; infinite if
/// one run is far off.
fn variance(counters: &[u32], pattern: &[u32]) -> f32 {
    let total: u32 = counters.iter().sum();
    let pattern_length: u32 = pattern.iter().sum();
    if total < pattern_length {
        return f32::INFINITY;
    }
    let unit = total as f32 / pattern_length as f32;
    let max_individual = MAX_INDIVIDUAL_VARIANCE * unit;
    let mut sum = 0f32;
    for (&c, &p) in counters.iter().zip(pattern) {
        let scaled = p as f32 * unit;
        let v = (c as f32 - scaled).abs();
        if v > max_individual {
            return f32::INFINITY;
        }
        sum += v;
    }
    sum / total as f32
}
