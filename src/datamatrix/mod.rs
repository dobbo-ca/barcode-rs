//! Data Matrix ECC 200 (ISO/IEC 16022, with the rectangular extension sizes of ISO/IEC 21471)
//! detection and decoding.
//!
//! Detection and the bit stream parser follow ZXing (Java); the symbol size table, module
//! placement and block de-interleaving follow zxing-cpp. Both are Apache-2.0.

mod bitstream;
mod detector;

use crate::bitmatrix::BitMatrix;
use crate::budget::Budget;
use crate::reed_solomon::DATA_MATRIX;
use crate::{Barcode, Error, Luma, Symbology};
use std::sync::atomic::{AtomicBool, Ordering};

/// Appends every Data Matrix symbol found in the image to `out`. A symbol that fails to decode is
/// skipped; only resource errors (`AllocLimit`, `OutOfMemory`, `Cancelled`) are returned.
pub(crate) fn decode(
    _image: &Luma<'_>,
    bits: &BitMatrix<'_>,
    budget: &Budget,
    cancel: &AtomicBool,
    out: &mut Vec<Barcode>,
) -> Result<(), Error> {
    if cancel.load(Ordering::Relaxed) {
        return Err(Error::Cancelled);
    }
    // The fast path for a lone upright symbol first.
    if let Some(found) = detector::detect_pure(bits, budget, cancel)?
        && let Some(d) = decode_grid(&found.grid, budget)?
    {
        push(out, d, found.corners);
        return Ok(());
    }
    let Some(found) = detector::detect(bits, budget, cancel)? else {
        return Ok(());
    };
    if let Some(d) = decode_grid(&found.grid, budget)? {
        push(out, d, found.corners);
        return Ok(());
    }
    // The corners of a photographed symbol are often off by a fraction of a module: retry with
    // each corner moved by a half, a quarter or a whole module up, down, left and right.
    let (cols, rows) = (found.grid.width(), found.grid.height());
    let [tl, tr, ..] = found.corners;
    let module = ((tr.x - tl.x).hypot(tr.y - tl.y) / cols as f32).max(1.0);
    for k in 0..48 {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        let mut corners = found.corners;
        let (dx, dy) = [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)][k % 4];
        let step = [0.5, 0.25, 1.0][k / 16] * module;
        corners[k / 4 % 4].x += dx * step;
        corners[k / 4 % 4].y += dy * step;
        let Some(grid) = detector::sample_grid(bits, budget, cols, rows, corners)? else {
            continue;
        };
        if let Some(d) = decode_grid(&grid, budget)? {
            push(out, d, corners);
            return Ok(());
        }
    }
    Ok(())
}

fn push(out: &mut Vec<Barcode>, d: Decoded, corners: [detector::Point; 4]) {
    out.push(Barcode {
        symbology: Symbology::DataMatrix,
        text: d.text,
        bytes: d.bytes,
        corners: corners.map(|p| (p.x, p.y)),
    });
}

/// One symbol size (ISO/IEC 16022 Table 7, ISO/IEC 21471 Table 7).
#[derive(Debug, PartialEq)]
struct Version {
    rows: usize,
    cols: usize,
    /// Size of one data region, without its finder and timing border.
    region_rows: usize,
    region_cols: usize,
    /// Check codewords per block.
    ec: usize,
    /// (block count, data codewords per block).
    blocks: [(usize, usize); 2],
}

const fn v(
    rows: usize,
    cols: usize,
    region_rows: usize,
    region_cols: usize,
    ec: usize,
    blocks: [(usize, usize); 2],
) -> Version {
    Version {
        rows,
        cols,
        region_rows,
        region_cols,
        ec,
        blocks,
    }
}

const NO: (usize, usize) = (0, 0);

#[rustfmt::skip]
static VERSIONS: [Version; 48] = [
    v(10, 10, 8, 8, 5, [(1, 3), NO]),
    v(12, 12, 10, 10, 7, [(1, 5), NO]),
    v(14, 14, 12, 12, 10, [(1, 8), NO]),
    v(16, 16, 14, 14, 12, [(1, 12), NO]),
    v(18, 18, 16, 16, 14, [(1, 18), NO]),
    v(20, 20, 18, 18, 18, [(1, 22), NO]),
    v(22, 22, 20, 20, 20, [(1, 30), NO]),
    v(24, 24, 22, 22, 24, [(1, 36), NO]),
    v(26, 26, 24, 24, 28, [(1, 44), NO]),
    v(32, 32, 14, 14, 36, [(1, 62), NO]),
    v(36, 36, 16, 16, 42, [(1, 86), NO]),
    v(40, 40, 18, 18, 48, [(1, 114), NO]),
    v(44, 44, 20, 20, 56, [(1, 144), NO]),
    v(48, 48, 22, 22, 68, [(1, 174), NO]),
    v(52, 52, 24, 24, 42, [(2, 102), NO]),
    v(64, 64, 14, 14, 56, [(2, 140), NO]),
    v(72, 72, 16, 16, 36, [(4, 92), NO]),
    v(80, 80, 18, 18, 48, [(4, 114), NO]),
    v(88, 88, 20, 20, 56, [(4, 144), NO]),
    v(96, 96, 22, 22, 68, [(4, 174), NO]),
    v(104, 104, 24, 24, 56, [(6, 136), NO]),
    v(120, 120, 18, 18, 68, [(6, 175), NO]),
    v(132, 132, 20, 20, 62, [(8, 163), NO]),
    v(144, 144, 22, 22, 62, [(8, 156), (2, 155)]),
    v(8, 18, 6, 16, 7, [(1, 5), NO]),
    v(8, 32, 6, 14, 11, [(1, 10), NO]),
    v(12, 26, 10, 24, 14, [(1, 16), NO]),
    v(12, 36, 10, 16, 18, [(1, 22), NO]),
    v(16, 36, 14, 16, 24, [(1, 32), NO]),
    v(16, 48, 14, 22, 28, [(1, 49), NO]),
    // ISO/IEC 21471 (DMRE).
    v(8, 48, 6, 22, 15, [(1, 18), NO]),
    v(8, 64, 6, 14, 18, [(1, 24), NO]),
    v(8, 80, 6, 18, 22, [(1, 32), NO]),
    v(8, 96, 6, 22, 28, [(1, 38), NO]),
    v(8, 120, 6, 18, 32, [(1, 49), NO]),
    v(8, 144, 6, 22, 36, [(1, 63), NO]),
    v(12, 64, 10, 14, 27, [(1, 43), NO]),
    v(12, 88, 10, 20, 36, [(1, 64), NO]),
    v(16, 64, 14, 14, 36, [(1, 62), NO]),
    v(20, 36, 18, 16, 28, [(1, 44), NO]),
    v(20, 44, 18, 20, 34, [(1, 56), NO]),
    v(20, 64, 18, 14, 42, [(1, 84), NO]),
    v(22, 48, 20, 22, 38, [(1, 72), NO]),
    v(24, 48, 22, 22, 41, [(1, 80), NO]),
    v(24, 64, 22, 14, 46, [(1, 108), NO]),
    v(26, 40, 24, 18, 38, [(1, 70), NO]),
    v(26, 48, 24, 22, 42, [(1, 90), NO]),
    v(26, 64, 24, 14, 50, [(1, 118), NO]),
];

/// The most codewords of any size (144x144: 1558 data + 10 x 62 check).
const MAX_CODEWORDS: usize = 2178;
/// The most blocks of any size, and the longest block.
const MAX_BLOCKS: usize = 10;
const MAX_BLOCK_LEN: usize = 255;

fn version_for(rows: usize, cols: usize) -> Option<&'static Version> {
    VERSIONS.iter().find(|v| v.rows == rows && v.cols == cols)
}

impl Version {
    fn regions_y(&self) -> usize {
        self.rows / self.region_rows
    }
    fn regions_x(&self) -> usize {
        self.cols / self.region_cols
    }
    fn data_codewords(&self) -> usize {
        self.blocks.iter().map(|&(n, d)| n * d).sum()
    }
    fn block_count(&self) -> usize {
        self.blocks[0].0 + self.blocks[1].0
    }
    fn total_codewords(&self) -> usize {
        self.data_codewords() + self.block_count() * self.ec
    }
}

struct Decoded {
    bytes: Vec<u8>,
    text: String,
}

/// Decodes a sampled module grid (finder and timing patterns included). A grid that is not a
/// valid symbol gives `Ok(None)`; a mirrored symbol is read too.
fn decode_grid(grid: &BitMatrix<'_>, budget: &Budget) -> Result<Option<Decoded>, Error> {
    if let Some(d) = decode_unmirrored(grid, budget)? {
        return Ok(Some(d));
    }
    // A mirrored symbol samples as the grid flipped about its anti-diagonal.
    let (w, h) = (grid.width(), grid.height());
    if version_for(w, h).is_none() {
        return Ok(None);
    }
    let mut flipped = BitMatrix::new(budget, h, w)?;
    for y in 0..w {
        for x in 0..h {
            if grid.get(w - 1 - y, h - 1 - x) {
                flipped.set(x, y);
            }
        }
    }
    decode_unmirrored(&flipped, budget)
}

fn decode_unmirrored(grid: &BitMatrix<'_>, budget: &Budget) -> Result<Option<Decoded>, Error> {
    let Some(version) = version_for(grid.height(), grid.width()) else {
        return Ok(None);
    };
    let mut raw = [0u8; MAX_CODEWORDS];
    let raw = &mut raw[..version.total_codewords()];
    if !read_codewords(grid, version, budget, raw)? {
        return Ok(None);
    }
    let mut data = [0u8; MAX_CODEWORDS];
    let data = &mut data[..version.data_codewords()];
    // Some encoders interleave the check codewords of 144x144 off by two blocks (zxing-cpp issue
    // 259); try the standard order first.
    for shifted in [false, true] {
        if shifted && version.rows != 144 {
            break;
        }
        if correct_blocks(raw, version, shifted, data) {
            return Ok(bitstream::decode(data));
        }
    }
    Ok(None)
}

/// Splits the interleaved codewords into blocks, corrects each and writes the de-interleaved
/// data codewords to `data`. False if a block is uncorrectable.
fn correct_blocks(raw: &[u8], version: &Version, shifted: bool, data: &mut [u8]) -> bool {
    let mut blocks = [[0u8; MAX_BLOCK_LEN]; MAX_BLOCKS];
    let n = version.block_count();
    let long_data = version.blocks[0].1;
    // Only 144x144 has shorter blocks (the last two hold one data codeword less).
    let long_blocks = version.blocks[0].0;
    let mut it = raw.iter().copied();
    let mut next = || it.next().unwrap_or(0);
    for i in 0..long_data - 1 {
        for block in blocks.iter_mut().take(n) {
            block[i] = next();
        }
    }
    for block in blocks.iter_mut().take(long_blocks) {
        block[long_data - 1] = next();
    }
    for i in long_data..long_data + version.ec {
        for j in 0..n {
            let j = if shifted { (j + 8) % n } else { j };
            let i = if j >= long_blocks { i - 1 } else { i };
            blocks[j][i] = next();
        }
    }
    for (j, block) in blocks.iter_mut().take(n).enumerate() {
        let len_data = if j < long_blocks {
            long_data
        } else {
            long_data - 1
        };
        let block = &mut block[..len_data + version.ec];
        if DATA_MATRIX.correct(block, version.ec).is_err() {
            return false;
        }
        for (i, &c) in block[..len_data].iter().enumerate() {
            if let Some(d) = data.get_mut(i * n + j) {
                *d = c;
            }
        }
    }
    true
}

/// Reads the codewords of `grid` into `out` (ISO/IEC 16022 Annex F). False if the placement does
/// not fill `out` exactly.
fn read_codewords(
    grid: &BitMatrix<'_>,
    version: &Version,
    budget: &Budget,
    out: &mut [u8],
) -> Result<bool, Error> {
    let (rows, cols) = (
        version.regions_y() * version.region_rows,
        version.regions_x() * version.region_cols,
    );
    // The mapping matrix: the data regions without their finder and timing borders.
    let mut m = BitMatrix::new(budget, cols, rows)?;
    for y in 0..rows {
        for x in 0..cols {
            let gx = x + 1 + x / version.region_cols * 2;
            let gy = y + 1 + y / version.region_rows * 2;
            if grid.get(gx, gy) {
                m.set(x, y);
            }
        }
    }
    let mut n = 0;
    place(rows, cols, budget, |pos| {
        let mut c = 0u8;
        for &(r, col) in pos {
            c = (c << 1) | u8::from(m.get(col, r));
        }
        if let Some(o) = out.get_mut(n) {
            *o = c;
        }
        n += 1;
    })?;
    Ok(n == out.len())
}

type Bits8 = [(usize, usize); 8];

/// Walks the codeword placement of ISO/IEC 16022 Annex F in a `rows x cols` mapping matrix and
/// calls `visit` with the (row, col) of the 8 bits of each codeword, most significant first.
/// Returns whether a codeword covers the bottom-right module (else it holds a fixed pattern).
fn place(
    rows: usize,
    cols: usize,
    budget: &Budget,
    mut visit: impl FnMut(&Bits8),
) -> Result<bool, Error> {
    // Figures F.3 to F.6: the four corner shapes as (row, col), a negative value counted from the
    // far edge; and the regular "utah" shape relative to its bottom-right bit.
    #[rustfmt::skip]
    const CORNERS: [[(i8, i8); 8]; 4] = [
        [(-1, 0), (-1, 1), (-1, 2), (0, -2), (0, -1), (1, -1), (2, -1), (3, -1)],
        [(-3, 0), (-2, 0), (-1, 0), (0, -4), (0, -3), (0, -2), (0, -1), (1, -1)],
        [(-1, 0), (-1, -1), (0, -3), (0, -2), (0, -1), (1, -3), (1, -2), (1, -1)],
        [(-3, 0), (-2, 0), (-1, 0), (0, -2), (0, -1), (1, -1), (2, -1), (3, -1)],
    ];
    #[rustfmt::skip]
    const UTAH: [(i8, i8); 8] = [(-2, -2), (-2, -1), (-1, -2), (-1, -1), (-1, 0), (0, -2), (0, -1), (0, 0)];

    let mut visited = BitMatrix::new(budget, cols, rows)?;
    // Sizes are at most 144, so the signed arithmetic cannot overflow. A negative position casts
    // to a huge index, which reads light and is never set.
    let (nr, nc) = (rows as isize, cols as isize);
    let mut emit = |pos: Bits8, visited: &mut BitMatrix<'_>| {
        for &(r, c) in &pos {
            visited.set(c, r);
        }
        visit(&pos);
    };
    let corner = |k: usize| {
        CORNERS[k].map(|(r, c)| {
            let (r, c) = (isize::from(r), isize::from(c));
            let r = if r < 0 { r + nr } else { r };
            let c = if c < 0 { c + nc } else { c };
            (r as usize, c as usize)
        })
    };
    let utah = |row: isize, col: isize| {
        UTAH.map(|(dr, dc)| {
            let (mut r, mut c) = (row + isize::from(dr), col + isize::from(dc));
            if r < 0 {
                r += nr;
                c += 4 - (nr + 4) % 8;
            }
            if c < 0 {
                c += nc;
                r += 4 - (nc + 4) % 8;
            }
            if r >= nr {
                r -= nr;
            }
            (r as usize, c as usize)
        })
    };

    let (mut row, mut col) = (4isize, 0isize);
    // Each pass moves the start down and right, so the loop ends once it passes both edges.
    loop {
        if row == nr && col == 0 {
            emit(corner(0), &mut visited);
        } else if row == nr - 2 && col == 0 && nc % 4 != 0 {
            emit(corner(1), &mut visited);
        } else if row == nr + 4 && col == 2 && nc % 8 == 0 {
            emit(corner(2), &mut visited);
        } else if row == nr - 2 && col == 0 && nc % 8 == 4 {
            emit(corner(3), &mut visited);
        }
        // Sweep up and to the right.
        loop {
            if row < nr && col >= 0 && !visited.get(col as usize, row as usize) {
                emit(utah(row, col), &mut visited);
            }
            row -= 2;
            col += 2;
            if row < 0 || col >= nc {
                break;
            }
        }
        row += 1;
        col += 3;
        // Sweep down and to the left.
        loop {
            if row >= 0 && col < nc && !visited.get(col as usize, row as usize) {
                emit(utah(row, col), &mut visited);
            }
            row += 2;
            col -= 2;
            if row >= nr || col < 0 {
                break;
            }
        }
        row += 3;
        col += 1;
        if row >= nr && col >= nc {
            break;
        }
    }
    Ok(visited.get(cols.wrapping_sub(1), rows.wrapping_sub(1)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A symbol grid holding `codewords` in its data regions; the finder and timing patterns are
    /// left out, the reader does not look at them.
    fn grid<'a>(b: &'a Budget, v: &Version, codewords: &[u8]) -> BitMatrix<'a> {
        let (rows, cols) = (v.regions_y() * v.region_rows, v.regions_x() * v.region_cols);
        let mut g = BitMatrix::new(b, v.cols, v.rows).unwrap();
        let mut k = 0;
        place(rows, cols, b, |pos| {
            for (bit, &(r, c)) in pos.iter().enumerate() {
                if codewords[k] & (0x80 >> bit) != 0 {
                    g.set(c + 1 + c / v.region_cols * 2, r + 1 + r / v.region_rows * 2);
                }
            }
            k += 1;
        })
        .unwrap();
        assert_eq!(k, codewords.len());
        g
    }

    #[test]
    fn placement_10x10() {
        let b = Budget::new(1 << 20);
        let mut seen = Vec::new();
        place(8, 8, &b, |pos| seen.push(*pos)).unwrap();
        assert_eq!(seen.len(), 8);
        // Codeword 1 is the regular shape with its last bit at row 4, column 0; it wraps to the
        // right edge.
        assert_eq!(
            seen[0],
            [
                (2, 6),
                (2, 7),
                (3, 6),
                (3, 7),
                (3, 0),
                (4, 6),
                (4, 7),
                (4, 0)
            ]
        );
        // Every module holds exactly one bit.
        let mut all: Vec<_> = seen.iter().flatten().copied().collect();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), 64);
    }

    #[test]
    fn codewords_round_trip_for_every_size() {
        let b = Budget::new(1 << 20);
        for v in &VERSIONS {
            let n = v.total_codewords();
            assert!(n <= MAX_CODEWORDS && v.block_count() <= MAX_BLOCKS);
            assert!(v.blocks[0].1 + v.ec <= MAX_BLOCK_LEN);
            assert_eq!(v.rows % (v.region_rows + 2), 0, "{v:?}");
            assert_eq!(v.cols % (v.region_cols + 2), 0, "{v:?}");
            let cw: Vec<u8> = (0..n).map(|i| (i * 37 + 11) as u8).collect();
            let g = grid(&b, v, &cw);
            let mut out = vec![0u8; n];
            assert!(read_codewords(&g, v, &b, &mut out).unwrap(), "{v:?}");
            assert_eq!(out, cw, "{v:?}");
        }
    }

    #[test]
    fn decodes_iso_example_and_its_mirror() {
        // ISO/IEC 16022: "123456" in a 10x10 symbol.
        let b = Budget::new(1 << 20);
        let v = version_for(10, 10).unwrap();
        let g = grid(&b, v, &[142, 164, 186, 114, 25, 5, 88, 102]);
        let d = decode_grid(&g, &b).unwrap().unwrap();
        assert_eq!(
            (d.text.as_str(), d.bytes.as_slice()),
            ("123456", &b"123456"[..])
        );

        let mut m = BitMatrix::new(&b, 10, 10).unwrap();
        for y in 0..10 {
            for x in 0..10 {
                if g.get(9 - y, 9 - x) {
                    m.set(x, y);
                }
            }
        }
        assert_eq!(decode_grid(&m, &b).unwrap().unwrap().text, "123456");

        // One codeword wrong is corrected; garbage is not decoded.
        let g = grid(&b, v, &[142, 164, 0, 114, 25, 5, 88, 102]);
        assert_eq!(decode_grid(&g, &b).unwrap().unwrap().text, "123456");
        let g = grid(&b, v, &[1, 2, 3, 4, 5, 6, 7, 8]);
        assert!(decode_grid(&g, &b).unwrap().is_none());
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
        let limits = crate::Limits::default();
        for i in 0..100 {
            let (w, h) = ((next() % 120 + 1) as usize, (next() % 120 + 1) as usize);
            // Blocky noise, so the detectors find edges to follow.
            let cell = (i % 4 + 1) as u64;
            let px: Vec<u8> = (0..w * h)
                .map(|p| {
                    let (x, y) = ((p % w) as u64 / cell, (p / w) as u64 / cell);
                    if (x * 7919 + y * 104_729 + next() % 3) % 5 < 2 {
                        0
                    } else {
                        255
                    }
                })
                .collect();
            let img = Luma::new(&px, w, h, w, &limits).unwrap();
            let b = Budget::new(1 << 24);
            let cancel = AtomicBool::new(false);
            let bits = crate::binarize::binarize(&img, &b, &cancel).unwrap();
            let mut out = Vec::new();
            decode(&img, &bits, &b, &cancel, &mut out).unwrap();
            cancel.store(true, Ordering::Relaxed);
            assert_eq!(
                decode(&img, &bits, &b, &cancel, &mut out),
                Err(Error::Cancelled)
            );
        }
    }
}
