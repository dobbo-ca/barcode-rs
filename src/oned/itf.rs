//! Interleaved 2 of 5, ISO/IEC 16390: digit pairs, the first digit in the bars and the second in
//! the spaces. Tables, variance limits and the accepted lengths follow ZXing's `ITFReader`: 6, 8,
//! 10, 12 or 14 digits, or more than 14. There is no check digit to verify.

use super::variance;

const MAX_AVG_VARIANCE: f32 = 0.38;
/// Wide elements twice the narrow width: stricter.
const MAX_INDIVIDUAL_VARIANCE_2X: f32 = 0.5;
/// Wide elements three times the narrow width: less strict.
const MAX_INDIVIDUAL_VARIANCE_3X: f32 = 0.75;

/// Digits 0 to 9 with a 2x wide element, then with 3x.
const PATTERNS: [[u8; 5]; 20] = [
    [1, 1, 2, 2, 1],
    [2, 1, 1, 1, 2],
    [1, 2, 1, 1, 2],
    [2, 2, 1, 1, 1],
    [1, 1, 2, 1, 2],
    [2, 1, 2, 1, 1],
    [1, 2, 2, 1, 1],
    [1, 1, 1, 2, 2],
    [2, 1, 1, 2, 1],
    [1, 2, 1, 2, 1],
    [1, 1, 3, 3, 1],
    [3, 1, 1, 1, 3],
    [1, 3, 1, 1, 3],
    [3, 3, 1, 1, 1],
    [1, 1, 3, 1, 3],
    [3, 1, 3, 1, 1],
    [1, 3, 3, 1, 1],
    [1, 1, 1, 3, 3],
    [3, 1, 1, 3, 1],
    [1, 3, 1, 3, 1],
];

const START: [u8; 4] = [1, 1, 1, 1];
/// Wide bar, narrow space, narrow bar.
const ENDS: [[u8; 3]; 2] = [[2, 1, 1], [3, 1, 1]];

/// Digits in one symbol, at most.
const MAX_DIGITS: usize = 256;

pub(super) fn decode_row(runs: &[u32]) -> Option<(Vec<u8>, usize, usize)> {
    (1..runs.len()).step_by(2).find_map(|s| decode_at(runs, s))
}

/// Reads a symbol whose start pattern begins at dark run `s`.
fn decode_at(runs: &[u32], s: usize) -> Option<(Vec<u8>, usize, usize)> {
    let start = runs.get(s..s + 4)?;
    if variance(start, &START, MAX_INDIVIDUAL_VARIANCE_2X) >= MAX_AVG_VARIANCE {
        return None;
    }
    // Quiet zone: ten narrow widths of light, or the edge of the line.
    let quiet = (start.iter().sum::<u32>() / 4).saturating_mul(10);
    if s > 1 && runs[s - 1] < quiet {
        return None;
    }
    let mut digits = Vec::new();
    let mut i = s + 4;
    while !is_end(runs, i, quiet) {
        let pair = runs.get(i..i + 10)?;
        let bars = [pair[0], pair[2], pair[4], pair[6], pair[8]];
        let spaces = [pair[1], pair[3], pair[5], pair[7], pair[9]];
        digits.push(b'0' + digit(&bars)?);
        digits.push(b'0' + digit(&spaces)?);
        if digits.len() > MAX_DIGITS {
            return None;
        }
        i += 10;
    }
    let n = digits.len();
    if !(matches!(n, 6 | 8 | 10 | 12 | 14) || n > 14) {
        return None;
    }
    Some((digits, s, i + 3))
}

/// Whether the end pattern begins at dark run `i`, followed by a quiet zone or the line's edge.
fn is_end(runs: &[u32], i: usize, quiet: u32) -> bool {
    let (Some(end), Some(&light)) = (runs.get(i..i + 3), runs.get(i + 3)) else {
        return false;
    };
    (i + 4 == runs.len() || light >= quiet)
        && ENDS
            .iter()
            .any(|p| variance(end, p, MAX_INDIVIDUAL_VARIANCE_2X) < MAX_AVG_VARIANCE)
}

/// The digit of five bars or five spaces; `None` when no pattern is close enough or two tie.
fn digit(counters: &[u32; 5]) -> Option<u8> {
    let mut best = None;
    let mut best_variance = MAX_AVG_VARIANCE;
    for (i, p) in (0u8..).zip(&PATTERNS) {
        let max = if i < 10 {
            MAX_INDIVIDUAL_VARIANCE_2X
        } else {
            MAX_INDIVIDUAL_VARIANCE_3X
        };
        let v = variance(counters, p, max);
        if v < best_variance {
            best_variance = v;
            best = Some(i % 10);
        } else if v == best_variance {
            best = None;
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::oned::tests::runs_of;

    /// The module widths of an ITF symbol with wide elements `wide` modules across.
    fn modules(digits: &[u8], wide: u8) -> Vec<u8> {
        let w = |m: u8| if m == 1 { 1 } else { wide };
        let mut m = START.to_vec();
        for pair in digits.chunks(2) {
            let (a, b) = (
                PATTERNS[usize::from(pair[0])],
                PATTERNS[usize::from(pair[1])],
            );
            for k in 0..5 {
                m.push(w(a[k]));
                m.push(w(b[k]));
            }
        }
        m.extend([wide, 1, 1]);
        m
    }

    fn read(digits: &[u8], wide: u8) -> Option<Vec<u8>> {
        decode_row(&runs_of(&modules(digits, wide), 3)).map(|r| r.0)
    }

    #[test]
    fn pairs_with_2x_and_3x_wide() {
        assert_eq!(read(&[0, 7, 0, 4, 2, 9], 3).unwrap(), b"070429");
        assert_eq!(read(&[0, 7, 0, 4, 2, 9], 2).unwrap(), b"070429");
        let long = [1, 2, 3, 4, 5, 6, 7, 8, 9, 0, 1, 2, 3, 4, 5, 6];
        assert_eq!(read(&long, 3).unwrap(), b"1234567890123456");
    }

    #[test]
    fn disallowed_length_rejected() {
        assert_eq!(read(&[1, 2, 3, 4], 3), None);
    }

    #[test]
    fn missing_end_quiet_zone_rejected() {
        let mut runs = runs_of(&modules(&[0, 7, 0, 4, 2, 9], 3), 3);
        let n = runs.len();
        runs[n - 1] = 3;
        runs.extend([3, 30]);
        assert_eq!(decode_row(&runs), None);
    }

    #[test]
    fn ties_rejected() {
        // Five equal elements match no digit.
        assert_eq!(digit(&[4, 4, 4, 4, 4]), None);
        assert_eq!(digit(&[3, 3, 6, 6, 3]), Some(0));
    }
}
