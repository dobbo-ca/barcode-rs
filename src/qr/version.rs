//! Version, format and version-information tables and the function-pattern map (ISO/IEC 18004
//! tables 1, 7, 9 and annexes C, D, E). The tables follow ZXing's `Version` and
//! `FormatInformation`.

/// Error-correction blocks for one level: check codewords per block, then `count1` blocks of
/// `data1` data codewords and `count2` blocks of `data1 + 1`.
#[derive(Clone, Copy)]
pub(super) struct Blocks {
    pub ec: u8,
    pub count1: u8,
    pub data1: u8,
    pub count2: u8,
}

pub(super) struct Version {
    pub number: u8,
    /// Alignment pattern centre coordinates (rows and columns).
    pub align: &'static [u8],
    /// Indexed by [`EcLevel`] order L, M, Q, H.
    pub blocks: [Blocks; 4],
}

impl Version {
    pub(super) fn get(number: usize) -> Option<Version> {
        let &(align, b) = VERSIONS.get(number.checked_sub(1)?)?;
        let blocks = b.map(|(ec, count1, data1, count2, _)| Blocks {
            ec,
            count1,
            data1,
            count2,
        });
        Some(Version {
            number: number as u8,
            align,
            blocks,
        })
    }

    pub(super) fn dimension(&self) -> usize {
        17 + 4 * usize::from(self.number)
    }

    pub(super) fn total_codewords(&self) -> usize {
        let b = self.blocks[0];
        let ec = usize::from(b.ec);
        usize::from(b.count1) * (usize::from(b.data1) + ec)
            + usize::from(b.count2) * (usize::from(b.data1) + 1 + ec)
    }

    /// True for a module of a finder, separator, timing, alignment, format or version pattern.
    pub(super) fn is_function(&self, x: usize, y: usize) -> bool {
        let dim = self.dimension();
        if (x < 9 && y < 9) || (x + 8 >= dim && y < 9) || (x < 9 && y + 8 >= dim) {
            return true;
        }
        if x == 6 || y == 6 {
            return true;
        }
        if self.number > 6
            && ((x + 11 >= dim && x + 8 < dim && y < 6) || (y + 11 >= dim && y + 8 < dim && x < 6))
        {
            return true;
        }
        let near = |v: usize| {
            self.align
                .iter()
                .position(|&c| v.abs_diff(usize::from(c)) <= 2)
        };
        match (near(x), near(y)) {
            (Some(ax), Some(ay)) => {
                let last = self.align.len() - 1;
                // The three positions under the finder patterns hold no alignment pattern.
                !((ay == 0 && (ax == 0 || ax == last)) || (ay == last && ax == 0))
            }
            _ => false,
        }
    }
}

/// Error-correction level as an index into [`Version::blocks`].
pub(super) type EcLevel = usize;

/// Format information: `(level, mask)` from the two 15-bit copies read from the symbol, if one of
/// them is within 3 bits of a valid code word.
pub(super) fn decode_format(a: u32, b: u32) -> Option<(EcLevel, u8)> {
    best_format(a, b).or_else(|| best_format(a ^ 0x5412, b ^ 0x5412))
}

fn best_format(a: u32, b: u32) -> Option<(EcLevel, u8)> {
    let (mut best, mut best_diff) = (0u32, u32::MAX);
    for (info, &code) in (0u32..).zip(FORMAT_CODES.iter()) {
        let diff = (a ^ code).count_ones().min((b ^ code).count_ones());
        if diff < best_diff {
            (best, best_diff) = (info, diff);
        }
    }
    // Format bits 00 are M, 01 L, 10 H, 11 Q.
    const LEVEL: [EcLevel; 4] = [1, 0, 3, 2];
    (best_diff <= 3).then_some((LEVEL[(best >> 3) as usize & 3], (best & 7) as u8))
}

/// The version from the 18-bit version information, if within 3 bits of a valid code word.
pub(super) fn decode_version(bits: u32) -> Option<usize> {
    let (v, diff) = (7usize..)
        .zip(VERSION_CODES.iter())
        .map(|(v, &code)| (v, (bits ^ code).count_ones()))
        .min_by_key(|&(_, d)| d)?;
    (diff <= 3).then_some(v)
}

/// The 32 masked format-information code words, indexed by the 5 data bits.
const FORMAT_CODES: [u32; 32] = [
    0x5412, 0x5125, 0x5E7C, 0x5B4B, 0x45F9, 0x40CE, 0x4F97, 0x4AA0, 0x77C4, 0x72F3, 0x7DAA, 0x789D,
    0x662F, 0x6318, 0x6C41, 0x6976, 0x1689, 0x13BE, 0x1CE7, 0x19D0, 0x0762, 0x0255, 0x0D0C, 0x083B,
    0x355F, 0x3068, 0x3F31, 0x3A06, 0x24B4, 0x2183, 0x2EDA, 0x2BED,
];

/// Version information code words for versions 7 to 40.
const VERSION_CODES: [u32; 34] = [
    0x07C94, 0x085BC, 0x09A99, 0x0A4D3, 0x0BBF6, 0x0C762, 0x0D847, 0x0E60D, 0x0F928, 0x10B78,
    0x1145D, 0x12A17, 0x13532, 0x149A6, 0x15683, 0x168C9, 0x177EC, 0x18EC4, 0x191E1, 0x1AFAB,
    0x1B08E, 0x1CC1A, 0x1D33F, 0x1ED75, 0x1F250, 0x209D5, 0x216F0, 0x228BA, 0x2379F, 0x24B0B,
    0x2542E, 0x26A64, 0x27541, 0x28C69,
];

type Level = (u8, u8, u8, u8, u8);

/// Per version: alignment centres, then for L, M, Q, H: (check codewords per block, count1,
/// data1, count2, data2), data2 = data1 + 1 when count2 > 0.
#[rustfmt::skip]
const VERSIONS: [(&[u8], [Level; 4]); 40] = [
    (&[], [(7, 1, 19, 0, 0), (10, 1, 16, 0, 0), (13, 1, 13, 0, 0), (17, 1, 9, 0, 0)]),
    (&[6, 18], [(10, 1, 34, 0, 0), (16, 1, 28, 0, 0), (22, 1, 22, 0, 0), (28, 1, 16, 0, 0)]),
    (&[6, 22], [(15, 1, 55, 0, 0), (26, 1, 44, 0, 0), (18, 2, 17, 0, 0), (22, 2, 13, 0, 0)]),
    (&[6, 26], [(20, 1, 80, 0, 0), (18, 2, 32, 0, 0), (26, 2, 24, 0, 0), (16, 4, 9, 0, 0)]),
    (&[6, 30], [(26, 1, 108, 0, 0), (24, 2, 43, 0, 0), (18, 2, 15, 2, 16), (22, 2, 11, 2, 12)]),
    (&[6, 34], [(18, 2, 68, 0, 0), (16, 4, 27, 0, 0), (24, 4, 19, 0, 0), (28, 4, 15, 0, 0)]),
    (&[6, 22, 38], [(20, 2, 78, 0, 0), (18, 4, 31, 0, 0), (18, 2, 14, 4, 15), (26, 4, 13, 1, 14)]),
    (&[6, 24, 42], [(24, 2, 97, 0, 0), (22, 2, 38, 2, 39), (22, 4, 18, 2, 19), (26, 4, 14, 2, 15)]),
    (&[6, 26, 46], [(30, 2, 116, 0, 0), (22, 3, 36, 2, 37), (20, 4, 16, 4, 17), (24, 4, 12, 4, 13)]),
    (&[6, 28, 50], [(18, 2, 68, 2, 69), (26, 4, 43, 1, 44), (24, 6, 19, 2, 20), (28, 6, 15, 2, 16)]),
    (&[6, 30, 54], [(20, 4, 81, 0, 0), (30, 1, 50, 4, 51), (28, 4, 22, 4, 23), (24, 3, 12, 8, 13)]),
    (&[6, 32, 58], [(24, 2, 92, 2, 93), (22, 6, 36, 2, 37), (26, 4, 20, 6, 21), (28, 7, 14, 4, 15)]),
    (&[6, 34, 62], [(26, 4, 107, 0, 0), (22, 8, 37, 1, 38), (24, 8, 20, 4, 21), (22, 12, 11, 4, 12)]),
    (&[6, 26, 46, 66], [(30, 3, 115, 1, 116), (24, 4, 40, 5, 41), (20, 11, 16, 5, 17), (24, 11, 12, 5, 13)]),
    (&[6, 26, 48, 70], [(22, 5, 87, 1, 88), (24, 5, 41, 5, 42), (30, 5, 24, 7, 25), (24, 11, 12, 7, 13)]),
    (&[6, 26, 50, 74], [(24, 5, 98, 1, 99), (28, 7, 45, 3, 46), (24, 15, 19, 2, 20), (30, 3, 15, 13, 16)]),
    (&[6, 30, 54, 78], [(28, 1, 107, 5, 108), (28, 10, 46, 1, 47), (28, 1, 22, 15, 23), (28, 2, 14, 17, 15)]),
    (&[6, 30, 56, 82], [(30, 5, 120, 1, 121), (26, 9, 43, 4, 44), (28, 17, 22, 1, 23), (28, 2, 14, 19, 15)]),
    (&[6, 30, 58, 86], [(28, 3, 113, 4, 114), (26, 3, 44, 11, 45), (26, 17, 21, 4, 22), (26, 9, 13, 16, 14)]),
    (&[6, 34, 62, 90], [(28, 3, 107, 5, 108), (26, 3, 41, 13, 42), (30, 15, 24, 5, 25), (28, 15, 15, 10, 16)]),
    (&[6, 28, 50, 72, 94], [(28, 4, 116, 4, 117), (26, 17, 42, 0, 0), (28, 17, 22, 6, 23), (30, 19, 16, 6, 17)]),
    (&[6, 26, 50, 74, 98], [(28, 2, 111, 7, 112), (28, 17, 46, 0, 0), (30, 7, 24, 16, 25), (24, 34, 13, 0, 0)]),
    (&[6, 30, 54, 78, 102], [(30, 4, 121, 5, 122), (28, 4, 47, 14, 48), (30, 11, 24, 14, 25), (30, 16, 15, 14, 16)]),
    (&[6, 28, 54, 80, 106], [(30, 6, 117, 4, 118), (28, 6, 45, 14, 46), (30, 11, 24, 16, 25), (30, 30, 16, 2, 17)]),
    (&[6, 32, 58, 84, 110], [(26, 8, 106, 4, 107), (28, 8, 47, 13, 48), (30, 7, 24, 22, 25), (30, 22, 15, 13, 16)]),
    (&[6, 30, 58, 86, 114], [(28, 10, 114, 2, 115), (28, 19, 46, 4, 47), (28, 28, 22, 6, 23), (30, 33, 16, 4, 17)]),
    (&[6, 34, 62, 90, 118], [(30, 8, 122, 4, 123), (28, 22, 45, 3, 46), (30, 8, 23, 26, 24), (30, 12, 15, 28, 16)]),
    (&[6, 26, 50, 74, 98, 122], [(30, 3, 117, 10, 118), (28, 3, 45, 23, 46), (30, 4, 24, 31, 25), (30, 11, 15, 31, 16)]),
    (&[6, 30, 54, 78, 102, 126], [(30, 7, 116, 7, 117), (28, 21, 45, 7, 46), (30, 1, 23, 37, 24), (30, 19, 15, 26, 16)]),
    (&[6, 26, 52, 78, 104, 130], [(30, 5, 115, 10, 116), (28, 19, 47, 10, 48), (30, 15, 24, 25, 25), (30, 23, 15, 25, 16)]),
    (&[6, 30, 56, 82, 108, 134], [(30, 13, 115, 3, 116), (28, 2, 46, 29, 47), (30, 42, 24, 1, 25), (30, 23, 15, 28, 16)]),
    (&[6, 34, 60, 86, 112, 138], [(30, 17, 115, 0, 0), (28, 10, 46, 23, 47), (30, 10, 24, 35, 25), (30, 19, 15, 35, 16)]),
    (&[6, 30, 58, 86, 114, 142], [(30, 17, 115, 1, 116), (28, 14, 46, 21, 47), (30, 29, 24, 19, 25), (30, 11, 15, 46, 16)]),
    (&[6, 34, 62, 90, 118, 146], [(30, 13, 115, 6, 116), (28, 14, 46, 23, 47), (30, 44, 24, 7, 25), (30, 59, 16, 1, 17)]),
    (&[6, 30, 54, 78, 102, 126, 150], [(30, 12, 121, 7, 122), (28, 12, 47, 26, 48), (30, 39, 24, 14, 25), (30, 22, 15, 41, 16)]),
    (&[6, 24, 50, 76, 102, 128, 154], [(30, 6, 121, 14, 122), (28, 6, 47, 34, 48), (30, 46, 24, 10, 25), (30, 2, 15, 64, 16)]),
    (&[6, 28, 54, 80, 106, 132, 158], [(30, 17, 122, 4, 123), (28, 29, 46, 14, 47), (30, 49, 24, 10, 25), (30, 24, 15, 46, 16)]),
    (&[6, 32, 58, 84, 110, 136, 162], [(30, 4, 122, 18, 123), (28, 13, 46, 32, 47), (30, 48, 24, 14, 25), (30, 42, 15, 32, 16)]),
    (&[6, 26, 54, 82, 110, 138, 166], [(30, 20, 117, 4, 118), (28, 40, 47, 7, 48), (30, 43, 24, 22, 25), (30, 10, 15, 67, 16)]),
    (&[6, 30, 58, 86, 114, 142, 170], [(30, 19, 118, 6, 119), (28, 18, 47, 31, 48), (30, 34, 24, 34, 25), (30, 20, 15, 61, 16)]),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_are_consistent() {
        for n in 1..=40 {
            let v = Version::get(n).unwrap();
            for (l, b) in v.blocks.iter().zip(VERSIONS[n - 1].1) {
                let total = usize::from(b.1) * (usize::from(b.2) + usize::from(b.0))
                    + usize::from(b.3) * (usize::from(b.4) + usize::from(b.0));
                assert_eq!(total, v.total_codewords(), "version {n}");
                assert!(b.3 == 0 || b.4 == b.2 + 1);
                assert_eq!(l.ec, b.0);
            }
            // Every non-function module holds a codeword bit; only the remainder bits are spare.
            let dim = v.dimension();
            let data = (0..dim)
                .flat_map(|y| (0..dim).map(move |x| (x, y)))
                .filter(|&(x, y)| !v.is_function(x, y))
                .count();
            assert!(data >= 8 * v.total_codewords() && data - 8 * v.total_codewords() < 8);
        }
        assert!(Version::get(0).is_none() && Version::get(41).is_none());
        assert_eq!(Version::get(1).unwrap().total_codewords(), 26);
        assert_eq!(Version::get(40).unwrap().total_codewords(), 3706);
    }

    #[test]
    fn format_information() {
        // Level M (00), mask 5 (101): data bits 00101 -> 0x40CE.
        assert_eq!(decode_format(0x40CE, 0), Some((1, 5)));
        // Three wrong bits in one copy are corrected; the second copy may be garbage.
        assert_eq!(decode_format(0x40CE ^ 0b1011, 0), Some((1, 5)));
        // Level L (01), mask 0, from the second copy.
        assert_eq!(decode_format(0, 0x77C4), Some((0, 0)));
        assert_eq!(decode_format(0x2BED, 0x2BED), Some((2, 7)));
    }

    #[test]
    fn version_information() {
        assert_eq!(decode_version(0x07C94), Some(7));
        assert_eq!(decode_version(0x28C69 ^ 0b111), Some(40));
        assert_eq!(decode_version(0), None);
    }
}
