//! One codeword: eight bar/space widths in pixels to a 17-module symbol, its codeword value and
//! its cluster. The width-to-symbol sampling follows ZXing's PDF417CodewordDecoder.

use super::tables::{CODEWORD_TABLE, SYMBOL_TABLE};

const MODULES: u32 = 17;

/// The eight run lengths (bar first) of a 17-bit symbol, most significant bit first.
const fn runs(symbol: u32) -> [u8; 8] {
    let mut out = [0u8; 8];
    let mut s = symbol;
    let mut bit = s & 1;
    let mut j = 0;
    while j < 8 {
        let mut size = 0;
        while s & 1 == bit && size < MODULES as u8 {
            size += 1;
            s >>= 1;
        }
        bit = s & 1;
        out[7 - j] = size;
        j += 1;
    }
    out
}

static RUNS: [[u8; 8]; SYMBOL_TABLE.len()] = {
    let mut t = [[0u8; 8]; SYMBOL_TABLE.len()];
    let mut i = 0;
    while i < t.len() {
        t[i] = runs(SYMBOL_TABLE[i]);
        i += 1;
    }
    t
};

/// `RUNS` in modules of the symbol width, divided once here instead of per symbol per call.
static RATIOS: [[f32; 8]; SYMBOL_TABLE.len()] = {
    let mut t = [[0f32; 8]; SYMBOL_TABLE.len()];
    let mut i = 0;
    while i < t.len() {
        let mut j = 0;
        while j < 8 {
            t[i][j] = RUNS[i][j] as f32 / MODULES as f32;
            j += 1;
        }
        i += 1;
    }
    t
};

/// The codeword (0..929) of a symbol, or `None` if the pattern is not a symbol.
pub(super) fn codeword(symbol: u32) -> Option<u16> {
    let i = SYMBOL_TABLE.binary_search(&(symbol & 0x3ffff)).ok()?;
    Some((CODEWORD_TABLE[i] + 928) % 929)
}

/// The cluster of a symbol: 0, 3 or 6 ((b0 - b2 + b4 - b6 + 9) mod 9 over the bar widths).
pub(super) fn bucket(symbol: u32) -> i32 {
    let r = runs(symbol).map(i32::from);
    (r[0] - r[2] + r[4] - r[6] + 9) % 9
}

/// The symbol closest to eight measured widths: sampled at the module centres, or else the
/// symbol whose width ratios are nearest.
pub(super) fn decoded_value(counts: &[i32; 8]) -> Option<u32> {
    let sum: i32 = counts.iter().sum();
    let sampled = sample(counts, sum);
    if codeword(sampled).is_some() {
        return Some(sampled);
    }
    closest(counts, sum)
}

fn sample(counts: &[i32; 8], sum: i32) -> u32 {
    let (mut index, mut previous, mut value) = (0usize, 0i64, 0u32);
    let (scale, sum) = (2 * i64::from(MODULES), i64::from(sum));
    for i in 0..i64::from(MODULES) {
        if index < 8 && (previous + i64::from(counts[index])) * scale <= (2 * i + 1) * sum {
            previous += i64::from(counts[index]);
            index += 1;
        }
        value = (value << 1) | ((index as u32 & 1) ^ 1);
    }
    value
}

fn closest(counts: &[i32; 8], sum: i32) -> Option<u32> {
    let mut r = [0f32; 8];
    if sum > 1 {
        for (ri, &c) in r.iter_mut().zip(counts) {
            *ri = c as f32 / sum as f32;
        }
    }
    let mut best_error = f32::MAX;
    let mut best = None;
    for (ratios, &symbol) in RATIOS.iter().zip(SYMBOL_TABLE.iter()) {
        // All eight squares first, with no early exit, so the compiler can vectorise them. They
        // are then added in order, as ZXing does.
        let squares: [f32; 8] = std::array::from_fn(|i| {
            let diff = ratios[i] - r[i];
            diff * diff
        });
        let error = squares.iter().fold(0f32, |sum, &s| sum + s);
        if error < best_error {
            best_error = error;
            best = Some(symbol);
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_is_sorted_and_complete() {
        assert!(SYMBOL_TABLE.windows(2).all(|w| w[0] < w[1]));
        let mut seen = [[false; 929]; 3];
        for &s in &SYMBOL_TABLE {
            let c = usize::from(codeword(s).unwrap());
            let b = bucket(s);
            assert!(b % 3 == 0, "{s:x}");
            assert!(!seen[b as usize / 3][c]);
            seen[b as usize / 3][c] = true;
            assert_eq!(runs(s).iter().map(|&r| u32::from(r)).sum::<u32>(), 17);
        }
        assert!(seen.iter().all(|c| c.iter().all(|&x| x)));
    }

    #[test]
    fn widths_to_symbol() {
        let s = SYMBOL_TABLE[100];
        let counts = runs(s).map(|r| i32::from(r) * 3);
        assert_eq!(decoded_value(&counts), Some(s));
        // One pixel off on two runs still finds it.
        let mut noisy = counts;
        noisy[1] += 1;
        noisy[4] -= 1;
        assert_eq!(decoded_value(&noisy), Some(s));
        assert_eq!(codeword(0), None);
    }
}
