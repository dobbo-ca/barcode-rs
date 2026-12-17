//! Code 128, ISO/IEC 15417: code sets A, B and C, shifts, FNC1 to FNC4 and the mod-103 check.
//! The bar table and the decoding rules follow ZXing's `Code128Reader`.

use super::variance;

/// Bar and space widths in modules of codes 0 to 106. The stop (106) has a seventh element, a
/// 2-module bar, that the decoder checks apart.
const PATTERNS: [[u8; 6]; 107] = [
    [2, 1, 2, 2, 2, 2],
    [2, 2, 2, 1, 2, 2],
    [2, 2, 2, 2, 2, 1],
    [1, 2, 1, 2, 2, 3],
    [1, 2, 1, 3, 2, 2],
    [1, 3, 1, 2, 2, 2],
    [1, 2, 2, 2, 1, 3],
    [1, 2, 2, 3, 1, 2],
    [1, 3, 2, 2, 1, 2],
    [2, 2, 1, 2, 1, 3],
    [2, 2, 1, 3, 1, 2],
    [2, 3, 1, 2, 1, 2],
    [1, 1, 2, 2, 3, 2],
    [1, 2, 2, 1, 3, 2],
    [1, 2, 2, 2, 3, 1],
    [1, 1, 3, 2, 2, 2],
    [1, 2, 3, 1, 2, 2],
    [1, 2, 3, 2, 2, 1],
    [2, 2, 3, 2, 1, 1],
    [2, 2, 1, 1, 3, 2],
    [2, 2, 1, 2, 3, 1],
    [2, 1, 3, 2, 1, 2],
    [2, 2, 3, 1, 1, 2],
    [3, 1, 2, 1, 3, 1],
    [3, 1, 1, 2, 2, 2],
    [3, 2, 1, 1, 2, 2],
    [3, 2, 1, 2, 2, 1],
    [3, 1, 2, 2, 1, 2],
    [3, 2, 2, 1, 1, 2],
    [3, 2, 2, 2, 1, 1],
    [2, 1, 2, 1, 2, 3],
    [2, 1, 2, 3, 2, 1],
    [2, 3, 2, 1, 2, 1],
    [1, 1, 1, 3, 2, 3],
    [1, 3, 1, 1, 2, 3],
    [1, 3, 1, 3, 2, 1],
    [1, 1, 2, 3, 1, 3],
    [1, 3, 2, 1, 1, 3],
    [1, 3, 2, 3, 1, 1],
    [2, 1, 1, 3, 1, 3],
    [2, 3, 1, 1, 1, 3],
    [2, 3, 1, 3, 1, 1],
    [1, 1, 2, 1, 3, 3],
    [1, 1, 2, 3, 3, 1],
    [1, 3, 2, 1, 3, 1],
    [1, 1, 3, 1, 2, 3],
    [1, 1, 3, 3, 2, 1],
    [1, 3, 3, 1, 2, 1],
    [3, 1, 3, 1, 2, 1],
    [2, 1, 1, 3, 3, 1],
    [2, 3, 1, 1, 3, 1],
    [2, 1, 3, 1, 1, 3],
    [2, 1, 3, 3, 1, 1],
    [2, 1, 3, 1, 3, 1],
    [3, 1, 1, 1, 2, 3],
    [3, 1, 1, 3, 2, 1],
    [3, 3, 1, 1, 2, 1],
    [3, 1, 2, 1, 1, 3],
    [3, 1, 2, 3, 1, 1],
    [3, 3, 2, 1, 1, 1],
    [3, 1, 4, 1, 1, 1],
    [2, 2, 1, 4, 1, 1],
    [4, 3, 1, 1, 1, 1],
    [1, 1, 1, 2, 2, 4],
    [1, 1, 1, 4, 2, 2],
    [1, 2, 1, 1, 2, 4],
    [1, 2, 1, 4, 2, 1],
    [1, 4, 1, 1, 2, 2],
    [1, 4, 1, 2, 2, 1],
    [1, 1, 2, 2, 1, 4],
    [1, 1, 2, 4, 1, 2],
    [1, 2, 2, 1, 1, 4],
    [1, 2, 2, 4, 1, 1],
    [1, 4, 2, 1, 1, 2],
    [1, 4, 2, 2, 1, 1],
    [2, 4, 1, 2, 1, 1],
    [2, 2, 1, 1, 1, 4],
    [4, 1, 3, 1, 1, 1],
    [2, 4, 1, 1, 1, 2],
    [1, 3, 4, 1, 1, 1],
    [1, 1, 1, 2, 4, 2],
    [1, 2, 1, 1, 4, 2],
    [1, 2, 1, 2, 4, 1],
    [1, 1, 4, 2, 1, 2],
    [1, 2, 4, 1, 1, 2],
    [1, 2, 4, 2, 1, 1],
    [4, 1, 1, 2, 1, 2],
    [4, 2, 1, 1, 1, 2],
    [4, 2, 1, 2, 1, 1],
    [2, 1, 2, 1, 4, 1],
    [2, 1, 4, 1, 2, 1],
    [4, 1, 2, 1, 2, 1],
    [1, 1, 1, 1, 4, 3],
    [1, 1, 1, 3, 4, 1],
    [1, 3, 1, 1, 4, 1],
    [1, 1, 4, 1, 1, 3],
    [1, 1, 4, 3, 1, 1],
    [4, 1, 1, 1, 1, 3],
    [4, 1, 1, 3, 1, 1],
    [1, 1, 3, 1, 4, 1],
    [1, 1, 4, 1, 3, 1],
    [3, 1, 1, 1, 4, 1],
    [4, 1, 1, 1, 3, 1],
    [2, 1, 1, 4, 1, 2],
    [2, 1, 1, 2, 1, 4],
    [2, 1, 1, 2, 3, 2],
    [2, 3, 3, 1, 1, 1],
];

const MAX_AVG_VARIANCE: f32 = 0.25;
const MAX_INDIVIDUAL_VARIANCE: f32 = 0.7;

const SHIFT: u8 = 98;
const CODE_C: u8 = 99;
const CODE_B: u8 = 100;
const CODE_A: u8 = 101;
const FNC1: u8 = 102;
const FNC2: u8 = 97;
const FNC3: u8 = 96;
const FNC4_A: u8 = 101;
const FNC4_B: u8 = 100;
const START_A: u8 = 103;
const START_C: u8 = 105;
const STOP: u8 = 106;

/// Codes in one symbol, start to stop, at most; bounds the work and the message size.
const MAX_CODES: usize = 256;

/// The code whose pattern is closest to `counters` within the variance limits.
fn best(counters: &[u32], codes: std::ops::RangeInclusive<u8>) -> Option<u8> {
    let mut best = None;
    let mut best_variance = MAX_AVG_VARIANCE;
    for code in codes {
        let v = variance(
            counters,
            &PATTERNS[usize::from(code)],
            MAX_INDIVIDUAL_VARIANCE,
        );
        if v < best_variance {
            best_variance = v;
            best = Some(code);
        }
    }
    best
}

pub(super) fn decode_row(runs: &[u32]) -> Option<(Vec<u8>, usize, usize)> {
    (1..runs.len()).step_by(2).find_map(|s| decode_at(runs, s))
}

/// Reads a symbol whose start code begins at dark run `s`.
fn decode_at(runs: &[u32], s: usize) -> Option<(Vec<u8>, usize, usize)> {
    let start = runs.get(s..s + 6)?;
    let first = best(start, START_A..=START_C)?;
    // Quiet zone: half the start code's width of light, or the edge of the line.
    let half = start.iter().sum::<u32>() / 2;
    if s > 1 && runs[s - 1] < half {
        return None;
    }
    let mut codes = [0u8; MAX_CODES];
    codes[0] = first;
    let mut n = 1;
    let mut i = s + 6;
    loop {
        let code = best(runs.get(i..i + 6)?, 0..=STOP)?;
        *codes.get_mut(n)? = code;
        n += 1;
        if code == STOP {
            break;
        }
        if code >= START_A {
            return None;
        }
        i += 6;
    }
    // The stop's last bar, then half the stop's width of light or the edge.
    let half = runs[i..i + 6].iter().sum::<u32>() / 2;
    let end = i + 7;
    let quiet = *runs.get(end)?;
    if end + 1 < runs.len() && quiet < half {
        return None;
    }
    // Start, at least one data code, check, stop.
    if n < 4 {
        return None;
    }
    let check = n - 2;
    let sum = (1..check).fold(u32::from(first), |acc, j| {
        (acc + j as u32 * u32::from(codes[j])) % 103
    });
    if sum != u32::from(codes[check]) {
        return None;
    }
    Some((message(&codes[..check])?, s, end))
}

/// The message of the start code and data codes. FNC1 first (or second after one character)
/// marks GS1 or AIM and is dropped; any later FNC1 is GS (29). FNC4 adds 128 to the next
/// character, or toggles that for the following ones when doubled. `None` for an empty message
/// without FNC3.
fn message(codes: &[u8]) -> Option<Vec<u8>> {
    let mut set = match codes.first()? {
        103 => CODE_A,
        104 => CODE_B,
        _ => CODE_C,
    };
    let mut out = Vec::new();
    let (mut leading_fnc1, mut second_fnc1, mut reader_init) = (false, false, false);
    let (mut shifted, mut upper, mut shift_upper) = (false, false, false);
    for &code in &codes[1..] {
        let mut current = set;
        if shifted {
            current = if set == CODE_A { CODE_B } else { CODE_A };
            shifted = false;
        }
        if code == FNC1 {
            if out.is_empty() && !leading_fnc1 {
                leading_fnc1 = true;
            } else if out.len() == 1 && !leading_fnc1 && !second_fnc1 {
                second_fnc1 = true;
            } else {
                out.push(29);
            }
            continue;
        }
        let ascii = match current {
            CODE_A if code < 64 => Some(b' ' + code),
            CODE_A if code < 96 => Some(code - 64),
            CODE_B if code < 96 => Some(b' ' + code),
            _ => None,
        };
        if let Some(c) = ascii {
            out.push(if shift_upper == upper { c } else { c + 128 });
            shift_upper = false;
            continue;
        }
        match (current, code) {
            (CODE_C, 0..=99) => {
                out.push(b'0' + code / 10);
                out.push(b'0' + code % 10);
            }
            (CODE_C, CODE_A | CODE_B) => set = code,
            (_, FNC2) => {}
            (_, FNC3) => reader_init = true,
            (CODE_A, FNC4_A) | (CODE_B, FNC4_B) => {
                if shift_upper {
                    upper = !upper;
                    shift_upper = false;
                } else {
                    shift_upper = true;
                }
            }
            (_, SHIFT) => shifted = true,
            (_, CODE_A | CODE_B | CODE_C) => set = code,
            _ => {}
        }
    }
    if out.is_empty() && !reader_init {
        return None;
    }
    Some(out)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::oned::tests::runs_of;

    /// Appends the mod-103 check and the stop to a start code and data codes.
    pub(in crate::oned) fn with_check(codes: &[u8]) -> Vec<u8> {
        let sum = codes
            .iter()
            .enumerate()
            .map(|(i, &c)| i.max(1) as u32 * u32::from(c))
            .sum::<u32>();
        let mut v = codes.to_vec();
        v.push((sum % 103) as u8);
        v.push(STOP);
        v
    }

    /// The module widths of a code sequence ending with the stop.
    pub(in crate::oned) fn modules(codes: &[u8]) -> Vec<u8> {
        let mut m: Vec<u8> = codes
            .iter()
            .flat_map(|&c| PATTERNS[usize::from(c)])
            .collect();
        m.push(2);
        m
    }

    fn read(codes: &[u8]) -> Option<Vec<u8>> {
        decode_row(&runs_of(&modules(&with_check(codes)), 3)).map(|r| r.0)
    }

    #[test]
    fn code_set_c() {
        assert_eq!(read(&[105, 10, 20, 30, 4]).unwrap(), b"10203004");
    }

    #[test]
    fn code_set_b_with_shift_to_a() {
        // A b, shift, TAB in set A, c back in set B.
        assert_eq!(read(&[104, 33, 66, SHIFT, 73, 67]).unwrap(), b"Ab\tc");
    }

    #[test]
    fn code_set_a_switches() {
        // A, to C: 12, to B: z.
        assert_eq!(read(&[103, 33, CODE_C, 12, CODE_B, 90]).unwrap(), b"A12z");
    }

    #[test]
    fn fnc1_leading_dropped_later_gs() {
        assert_eq!(read(&[105, FNC1, 12, 34, FNC1, 56]).unwrap(), b"1234\x1d56");
    }

    #[test]
    fn fnc4_single_and_double() {
        // FNC4 S -> 0xD3; FNC4 FNC4 latches: a b -> 0xE1 0xE2; FNC4 FNC4 unlatches: c.
        let codes = [104, FNC4_B, 51, FNC4_B, FNC4_B, 65, 66, FNC4_B, FNC4_B, 67];
        assert_eq!(read(&codes).unwrap(), [0xD3, 0xE1, 0xE2, b'c']);
    }

    #[test]
    fn fnc3_alone_is_reader_init() {
        assert_eq!(read(&[104, FNC3]).unwrap(), b"");
        assert_eq!(read(&[104, FNC2]), None);
    }

    #[test]
    fn bad_checksum_rejected() {
        let mut codes = with_check(&[105, 10, 20, 30]);
        codes[4] = (codes[4] + 1) % 103;
        assert_eq!(decode_row(&runs_of(&modules(&codes), 3)), None);
    }

    #[test]
    fn missing_quiet_zone_rejected() {
        let mut runs = runs_of(&modules(&with_check(&[105, 10, 20])), 3);
        runs.insert(0, 5);
        runs.insert(1, 2);
        runs[2] = 2;
        assert_eq!(decode_row(&runs), None);
    }

    #[test]
    fn reports_run_range() {
        let runs = runs_of(&modules(&with_check(&[105, 10])), 2);
        assert_eq!(decode_row(&runs), Some((b"10".to_vec(), 1, runs.len() - 1)));
    }
}
