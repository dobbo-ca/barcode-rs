//! A two-dimensional bit grid: `true` is a dark module or pixel.

use crate::Error;
use crate::budget::{Budget, Buf};

pub(crate) struct BitMatrix<'a> {
    width: usize,
    height: usize,
    words_per_row: usize,
    bits: Buf<'a, u32>,
}

impl<'a> BitMatrix<'a> {
    pub(crate) fn new(budget: &'a Budget, width: usize, height: usize) -> Result<Self, Error> {
        let words_per_row = width.div_ceil(32);
        let len = words_per_row.checked_mul(height).ok_or(Error::AllocLimit)?;
        Ok(BitMatrix {
            width,
            height,
            words_per_row,
            bits: Buf::filled(budget, len, 0)?,
        })
    }

    pub(crate) fn width(&self) -> usize {
        self.width
    }

    pub(crate) fn height(&self) -> usize {
        self.height
    }

    /// The words of row `y`: bit `x % 32` of word `x / 32` is pixel `x`. `y < height`, checked by
    /// the caller, which sets no bit past the width.
    pub(crate) fn row_mut(&mut self, y: usize) -> &mut [u32] {
        &mut self.bits[y * self.words_per_row..][..self.words_per_row]
    }

    /// The words of row `y`: bit `x % 32` of word `x / 32` is pixel `x`, and no bit past the
    /// width is set. `y < height`, checked by the caller.
    pub(crate) fn row(&self, y: usize) -> &[u32] {
        &self.bits[y * self.words_per_row..][..self.words_per_row]
    }

    /// Out-of-range coordinates read as light, so a detector that samples past an edge gets no
    /// panic.
    pub(crate) fn get(&self, x: usize, y: usize) -> bool {
        if x >= self.width || y >= self.height {
            return false;
        }
        (self.bits[y * self.words_per_row + x / 32] >> (x % 32)) & 1 != 0
    }

    /// Out-of-range coordinates are ignored.
    pub(crate) fn set(&mut self, x: usize, y: usize) {
        debug_assert!(x < self.width && y < self.height);
        if x < self.width && y < self.height {
            self.bits[y * self.words_per_row + x / 32] |= 1 << (x % 32);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_get_and_edges() {
        let b = Budget::new(1 << 20);
        let mut m = BitMatrix::new(&b, 33, 3).unwrap();
        assert_eq!((m.width(), m.height()), (33, 3));
        assert_eq!(b.used(), 2 * 3 * 4);
        m.set(0, 0);
        m.set(32, 2);
        assert!(m.get(0, 0) && m.get(32, 2));
        assert!(!m.get(1, 0) && !m.get(31, 2) && !m.get(0, 2));
        assert!(!m.get(33, 2) && !m.get(0, 3) && !m.get(usize::MAX, usize::MAX));
    }
}
