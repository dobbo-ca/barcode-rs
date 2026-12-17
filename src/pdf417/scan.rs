//! Reads the codewords of a detected symbol row by row of pixels: the row indicator columns give
//! the row count, column count and error correction level, then each data column is read and
//! every codeword is given its symbol row. Ported from ZXing's PDF417ScanningDecoder and the
//! DetectionResult classes.

// The row loops change the slots they index, as in ZXing.
#![allow(clippy::needless_range_loop)]

use super::bitstream::{self, Message};
use super::codeword::{bucket, codeword, decoded_value};
use super::detector::Vertices;
use super::{Pt, check, ec, next_set, next_unset, px};
use crate::Error;
use crate::bitmatrix::BitMatrix;
use crate::budget::{Budget, Buf};
use std::sync::atomic::AtomicBool;

const CODEWORD_SKEW_SIZE: i32 = 2;
const MAX_ERRORS: usize = 3;
const MAX_CODEWORDS: i32 = 928;
const MIN_ROWS: i32 = 3;
const MAX_ROWS: usize = 90;
const MAX_COLUMNS: usize = 30;
const MAX_NEARBY_DISTANCE: i32 = 5;
const ADJUST_ROW_NUMBER_SKIP: i32 = 2;
/// Combinations of ambiguous codeword values tried.
const MAX_TRIES: usize = 100;
/// Values kept for one ambiguous codeword.
const MAX_AMBIGUOUS: usize = 4;

#[derive(Clone, Copy, Debug)]
struct Codeword {
    start_x: i32,
    end_x: i32,
    bucket: i32,
    value: i32,
    row: i32,
}

impl Codeword {
    fn has_valid_row(&self) -> bool {
        self.is_valid_row(self.row)
    }

    fn is_valid_row(&self, row: i32) -> bool {
        row != -1 && self.bucket == (row % 3) * 3
    }

    fn set_row_as_indicator(&mut self) {
        self.row = (self.value / 30) * 3 + self.bucket / 3;
    }

    fn width(&self) -> i32 {
        self.end_x - self.start_x
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
struct Meta {
    columns: i32,
    ec_level: i32,
    rows_upper: i32,
    rows_lower: i32,
}

impl Meta {
    fn rows(&self) -> i32 {
        self.rows_upper + self.rows_lower
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct BBox {
    h: i32,
    pub(super) tl: Pt,
    pub(super) bl: Pt,
    pub(super) tr: Pt,
    pub(super) br: Pt,
    min_x: i32,
    max_x: i32,
    min_y: i32,
    max_y: i32,
}

impl BBox {
    fn new(
        m: &BitMatrix<'_>,
        tl: Option<Pt>,
        bl: Option<Pt>,
        tr: Option<Pt>,
        br: Option<Pt>,
    ) -> Option<BBox> {
        let (w, h) = (m.width() as i32, m.height() as i32);
        let (tl, bl, tr, br) = match (tl.zip(bl), tr.zip(br)) {
            (Some((tl, bl)), Some((tr, br))) => (tl, bl, tr, br),
            (None, Some((tr, br))) => ((0, tr.1), (0, br.1), tr, br),
            (Some((tl, bl)), None) => (tl, bl, (w - 1, tl.1), (w - 1, bl.1)),
            (None, None) => return None,
        };
        Some(BBox {
            h,
            tl,
            bl,
            tr,
            br,
            min_x: tl.0.min(bl.0),
            max_x: tr.0.max(br.0),
            min_y: tl.1.min(tr.1),
            max_y: bl.1.max(br.1),
        })
    }

    fn rebuild(&self, m: &BitMatrix<'_>, tl: Pt, bl: Pt, tr: Pt, br: Pt) -> Option<BBox> {
        BBox::new(m, Some(tl), Some(bl), Some(tr), Some(br))
    }

    fn merge(m: &BitMatrix<'_>, left: Option<BBox>, right: Option<BBox>) -> Option<BBox> {
        match (left, right) {
            (Some(l), Some(r)) => l.rebuild(m, l.tl, l.bl, r.tr, r.br),
            (l, None) => l,
            (None, r) => r,
        }
    }

    fn add_missing_rows(
        &self,
        m: &BitMatrix<'_>,
        start: i32,
        end: i32,
        left: bool,
    ) -> Option<BBox> {
        let (mut tl, mut bl, mut tr, mut br) = (self.tl, self.bl, self.tr, self.br);
        if start > 0 {
            let top = if left { tl } else { tr };
            let new = (top.0, (top.1 - start).max(0));
            if left {
                tl = new;
            } else {
                tr = new;
            }
        }
        if end > 0 {
            let bottom = if left { bl } else { br };
            let new = (bottom.0, (bottom.1 + end).min(self.h - 1));
            if left {
                bl = new;
            } else {
                br = new;
            }
        }
        self.rebuild(m, tl, bl, tr, br)
    }
}

/// The codewords read in one symbol column, one slot per image row of the bounding box.
struct Column<'a> {
    bbox: BBox,
    /// `Some(left)` for a row indicator column.
    indicator: Option<bool>,
    cw: Buf<'a, Option<Codeword>>,
}

impl<'a> Column<'a> {
    fn new(budget: &'a Budget, bbox: &BBox, indicator: Option<bool>) -> Result<Self, Error> {
        let len = usize::try_from(bbox.max_y - bbox.min_y + 1).unwrap_or(0);
        Ok(Column {
            bbox: *bbox,
            indicator,
            cw: Buf::filled(budget, len, None)?,
        })
    }

    fn index(&self, image_row: i32) -> Option<usize> {
        usize::try_from(image_row - self.bbox.min_y)
            .ok()
            .filter(|&i| i < self.cw.len())
    }

    fn get(&self, image_row: i32) -> Option<Codeword> {
        self.index(image_row).and_then(|i| self.cw[i])
    }

    fn set(&mut self, image_row: i32, c: Codeword) {
        if let Some(i) = self.index(image_row) {
            self.cw[i] = Some(c);
        }
    }

    fn nearby(&self, image_row: i32) -> Option<Codeword> {
        if let Some(c) = self.get(image_row) {
            return Some(c);
        }
        let at = (image_row - self.bbox.min_y) as isize;
        for i in 1..MAX_NEARBY_DISTANCE as isize {
            for near in [at - i, at + i] {
                if let Some(&Some(c)) = usize::try_from(near).ok().and_then(|n| self.cw.get(n)) {
                    return Some(c);
                }
            }
        }
        None
    }

    fn is_left(&self) -> bool {
        self.indicator == Some(true)
    }

    /// The first and last codeword slot between the top and bottom corner of this side.
    fn slot_range(&self) -> (usize, usize) {
        let (top, bottom) = if self.is_left() {
            (self.bbox.tl, self.bbox.bl)
        } else {
            (self.bbox.tr, self.bbox.br)
        };
        let first = usize::try_from(top.1 - self.bbox.min_y).unwrap_or(0);
        let last = usize::try_from(bottom.1 - self.bbox.min_y).unwrap_or(0);
        (first, last.min(self.cw.len()))
    }

    /// Row indicator: column count, row count and error correction level, by majority over the
    /// codewords read; codewords that disagree are dropped.
    fn metadata(&mut self) -> Option<Meta> {
        let mut columns = Votes::default();
        let mut upper = Votes::default();
        let mut lower = Votes::default();
        let mut level = Votes::default();
        let left = self.is_left();
        for c in self.cw.iter_mut().flatten() {
            c.set_row_as_indicator();
            let value = c.value % 30;
            let row = if left { c.row } else { c.row + 2 };
            match row % 3 {
                0 => upper.add(value * 3 + 1),
                1 => {
                    level.add(value / 3);
                    lower.add(value % 3);
                }
                _ => columns.add(value + 1),
            }
        }
        let meta = Meta {
            columns: columns.best()?,
            ec_level: level.best()?,
            rows_upper: upper.best()?,
            rows_lower: lower.best()?,
        };
        if meta.columns < 1 || meta.rows() < MIN_ROWS || meta.rows() > MAX_ROWS as i32 {
            return None;
        }
        self.remove_incorrect(&meta);
        Some(meta)
    }

    fn remove_incorrect(&mut self, meta: &Meta) {
        let left = self.is_left();
        for slot in self.cw.iter_mut() {
            let Some(c) = slot else { continue };
            let value = c.value % 30;
            if c.row > meta.rows() {
                *slot = None;
                continue;
            }
            let row = if left { c.row } else { c.row + 2 };
            let ok = match row % 3 {
                0 => value * 3 + 1 == meta.rows_upper,
                1 => value / 3 == meta.ec_level && value % 3 == meta.rows_lower,
                _ => value + 1 == meta.columns,
            };
            if !ok {
                *slot = None;
            }
        }
    }

    fn adjust_complete_row_numbers(&mut self, meta: &Meta) {
        for c in self.cw.iter_mut().flatten() {
            c.set_row_as_indicator();
        }
        self.remove_incorrect(meta);
        let (first, last) = self.slot_range();
        let mut barcode_row = -1;
        let mut max_row_height = 1;
        let mut current_row_height = 0;
        for slot in first..last {
            let Some(c) = self.cw[slot] else { continue };
            let diff = c.row - barcode_row;
            if diff == 0 {
                current_row_height += 1;
            } else if diff == 1 {
                max_row_height = max_row_height.max(current_row_height);
                current_row_height = 1;
                barcode_row = c.row;
            } else if diff < 0 || c.row >= meta.rows() || diff as usize > slot {
                self.cw[slot] = None;
            } else {
                let checked = (if max_row_height > 2 {
                    (max_row_height - 2) * diff
                } else {
                    diff
                }) as usize;
                let mut close = checked >= slot;
                for i in 1..=checked {
                    if close {
                        break;
                    }
                    close = self.cw[slot - i].is_some();
                }
                if close {
                    self.cw[slot] = None;
                } else {
                    barcode_row = c.row;
                    current_row_height = 1;
                }
            }
        }
    }

    fn adjust_incomplete_row_numbers(&mut self, meta: &Meta) {
        let (first, last) = self.slot_range();
        let mut barcode_row = -1;
        for slot in first..last {
            let Some(c) = self.cw[slot].as_mut() else {
                continue;
            };
            c.set_row_as_indicator();
            let diff = c.row - barcode_row;
            if diff == 0 {
                continue;
            }
            if diff == 1 || c.row < meta.rows() {
                barcode_row = c.row;
            } else {
                self.cw[slot] = None;
            }
        }
    }

    /// Image rows per symbol row, by symbol row.
    fn row_heights(&mut self) -> Option<([i32; MAX_ROWS], usize)> {
        let meta = self.metadata()?;
        self.adjust_incomplete_row_numbers(&meta);
        let rows = meta.rows() as usize;
        let mut out = [0; MAX_ROWS];
        for c in self.cw.iter().flatten() {
            if let Some(h) = usize::try_from(c.row).ok().filter(|&r| r < rows) {
                out[h] += 1;
            }
        }
        Some((out, rows))
    }
}

/// Counts of small values; the best is the most frequent, the smallest on a tie.
struct Votes([u16; 128]);

impl Default for Votes {
    fn default() -> Self {
        Votes([0; 128])
    }
}

impl Votes {
    fn add(&mut self, v: i32) {
        if let Some(n) = usize::try_from(v).ok().and_then(|v| self.0.get_mut(v)) {
            *n = n.saturating_add(1);
        }
    }

    fn best(&self) -> Option<i32> {
        let (mut best, mut count) = (None, 0);
        for (v, &n) in self.0.iter().enumerate() {
            if n > count {
                (best, count) = (Some(v as i32), n);
            }
        }
        best
    }
}

struct Detection<'a> {
    meta: Meta,
    bbox: BBox,
    columns: Vec<Option<Column<'a>>>,
}

impl Detection<'_> {
    fn column_count(&self) -> usize {
        self.meta.columns as usize
    }

    fn codeword(&self, column: usize, slot: usize) -> Option<Codeword> {
        self.columns
            .get(column)?
            .as_ref()?
            .cw
            .get(slot)
            .copied()
            .flatten()
    }

    fn clear(&mut self, column: usize, slot: usize) {
        if let Some(Some(c)) = self.columns.get_mut(column)
            && let Some(s) = c.cw.get_mut(slot)
        {
            *s = None;
        }
    }

    fn set_row(&mut self, column: usize, slot: usize, row: i32) {
        if let Some(Some(c)) = self.columns.get_mut(column)
            && let Some(Some(cw)) = c.cw.get_mut(slot)
        {
            cw.row = row;
        }
    }

    fn slots(&self) -> usize {
        self.columns
            .iter()
            .flatten()
            .map(|c| c.cw.len())
            .max()
            .unwrap_or(0)
    }

    /// Gives every data codeword the symbol row of its row indicators or neighbours.
    fn adjust_row_numbers_all(&mut self) {
        let last = self.column_count() + 1;
        let meta = self.meta;
        for i in [0, last] {
            if let Some(Some(c)) = self.columns.get_mut(i) {
                c.adjust_complete_row_numbers(&meta);
            }
        }
        let mut unadjusted = MAX_CODEWORDS as usize;
        loop {
            let previous = unadjusted;
            unadjusted = self.adjust_row_numbers();
            if unadjusted == 0 || unadjusted >= previous {
                break;
            }
        }
    }

    fn adjust_row_numbers(&mut self) -> usize {
        let unadjusted = self.adjust_row_numbers_by_row();
        if unadjusted == 0 {
            return 0;
        }
        for column in 1..=self.column_count() {
            for slot in 0..self.slots() {
                if let Some(c) = self.codeword(column, slot)
                    && !c.has_valid_row()
                {
                    self.adjust_from_neighbours(column, slot, c);
                }
            }
        }
        unadjusted
    }

    fn adjust_row_numbers_by_row(&mut self) -> usize {
        self.adjust_from_both_indicators();
        self.adjust_from_indicator(true) + self.adjust_from_indicator(false)
    }

    fn adjust_from_both_indicators(&mut self) {
        let last = self.column_count() + 1;
        if !matches!(self.columns.first(), Some(Some(_)))
            || !matches!(self.columns.get(last), Some(Some(_)))
        {
            return;
        }
        for slot in 0..self.slots() {
            let (Some(l), Some(r)) = (self.codeword(0, slot), self.codeword(last, slot)) else {
                continue;
            };
            if l.row != r.row {
                continue;
            }
            for column in 1..last {
                if let Some(mut c) = self.codeword(column, slot) {
                    c.row = l.row;
                    if c.has_valid_row() {
                        self.set_row(column, slot, l.row);
                    } else {
                        self.clear(column, slot);
                    }
                }
            }
        }
    }

    fn adjust_from_indicator(&mut self, left: bool) -> usize {
        let last = self.column_count() + 1;
        let indicator = if left { 0 } else { last };
        if !matches!(self.columns.get(indicator), Some(Some(_))) {
            return 0;
        }
        let mut unadjusted = 0;
        for slot in 0..self.slots() {
            let Some(ri) = self.codeword(indicator, slot) else {
                continue;
            };
            let mut invalid = 0;
            // From the indicator inwards: 1..last on the left, last down to 1 on the right.
            let steps = if left { last - 1 } else { last };
            for k in 0..steps {
                let column = if left { 1 + k } else { last - k };
                if invalid >= ADJUST_ROW_NUMBER_SKIP {
                    break;
                }
                let Some(c) = self.codeword(column, slot) else {
                    continue;
                };
                if !c.has_valid_row() {
                    if c.is_valid_row(ri.row) {
                        self.set_row(column, slot, ri.row);
                        invalid = 0;
                    } else {
                        invalid += 1;
                        unadjusted += 1;
                    }
                }
            }
        }
        unadjusted
    }

    fn adjust_from_neighbours(&mut self, column: usize, slot: usize, c: Codeword) {
        let next = if matches!(self.columns.get(column + 1), Some(Some(_))) {
            column + 1
        } else {
            column - 1
        };
        let prev = column - 1;
        let at = |col: usize, d: isize| -> Option<Codeword> {
            let s = usize::try_from(slot as isize + d).ok()?;
            self.codeword(col, s)
        };
        let others = [
            at(column, -1),
            at(column, 1),
            at(prev, 0),
            at(next, 0),
            at(prev, -1),
            at(next, -1),
            at(prev, 1),
            at(next, 1),
            at(column, -2),
            at(column, 2),
            at(prev, -2),
            at(next, -2),
            at(prev, 2),
            at(next, 2),
        ];
        for o in others.into_iter().flatten() {
            if o.has_valid_row() && o.bucket == c.bucket {
                self.set_row(column, slot, o.row);
                return;
            }
        }
    }
}

/// The decoded message of one symbol and its bounding box.
pub(super) struct Decoded {
    pub(super) message: Message,
    pub(super) bbox: BBox,
}

/// Reads and decodes the symbol at `v`. `Ok(None)` if it cannot be read.
pub(super) fn decode(
    m: &BitMatrix<'_>,
    v: &Vertices,
    budget: &Budget,
    cancel: &AtomicBool,
) -> Result<Option<Decoded>, Error> {
    let mut min_cw = min_codeword_width(v);
    let mut max_cw = max_codeword_width(v);
    let (tl, bl, tr, br) = (v[4], v[5], v[6], v[7]);
    let Some(mut bbox) = BBox::new(m, tl, bl, tr, br) else {
        return Ok(None);
    };
    let mut first = true;
    let (left, right, meta) = loop {
        let mut left = match tl {
            Some(p) => Some(indicator_column(
                m, budget, &bbox, p, true, min_cw, max_cw, cancel,
            )?),
            None => None,
        };
        let mut right = match tr {
            Some(p) => Some(indicator_column(
                m, budget, &bbox, p, false, min_cw, max_cw, cancel,
            )?),
            None => None,
        };
        let Some((meta, result_box)) = merge(m, left.as_mut(), right.as_mut()) else {
            return Ok(None);
        };
        match result_box {
            Some(r) if first && (r.min_y < bbox.min_y || r.max_y > bbox.max_y) => {
                bbox = r;
                first = false;
            }
            _ => break (left, right, meta),
        }
    };
    let columns = meta.columns as usize;
    if columns > MAX_COLUMNS {
        return Ok(None);
    }
    let max_column = columns + 1;
    let left_to_right = left.is_some();
    let mut columns_vec: Vec<Option<Column<'_>>> = Vec::new();
    columns_vec.resize_with(max_column + 1, || None);
    columns_vec[0] = left;
    columns_vec[max_column] = right;
    let mut det = Detection {
        meta,
        bbox,
        columns: columns_vec,
    };

    for count in 1..=max_column {
        let column = if left_to_right {
            count
        } else {
            max_column - count
        };
        if det.columns[column].is_some() {
            continue;
        }
        let indicator = (column == 0 || column == max_column).then_some(column == 0);
        det.columns[column] = Some(Column::new(budget, &bbox, indicator)?);
        let mut previous_start = -1;
        for image_row in bbox.min_y..=bbox.max_y {
            check(cancel)?;
            let mut start = start_column(&det, column, image_row, left_to_right);
            if start < 0 || start > bbox.max_x {
                if previous_start == -1 {
                    continue;
                }
                start = previous_start;
            }
            let found = detect_codeword(
                m,
                bbox.min_x,
                bbox.max_x,
                left_to_right,
                start,
                image_row,
                min_cw,
                max_cw,
            );
            if let Some(c) = found {
                if let Some(col) = det.columns[column].as_mut() {
                    col.set(image_row, c);
                }
                previous_start = start;
                min_cw = min_cw.min(c.width());
                max_cw = max_cw.max(c.width());
            }
        }
    }
    let message = decoder_result(&mut det, budget, cancel)?;
    Ok(message.map(|message| Decoded { message, bbox }))
}

fn merge(
    m: &BitMatrix<'_>,
    left: Option<&mut Column<'_>>,
    right: Option<&mut Column<'_>>,
) -> Option<(Meta, Option<BBox>)> {
    let (mut left, mut right) = (left, right);
    let meta = barcode_metadata(left.as_deref_mut(), right.as_deref_mut())?;
    let l = left.and_then(|c| adjust_bbox(m, c));
    let r = right.and_then(|c| adjust_bbox(m, c));
    Some((meta, BBox::merge(m, l, r)))
}

fn barcode_metadata(left: Option<&mut Column<'_>>, right: Option<&mut Column<'_>>) -> Option<Meta> {
    let l = match left {
        Some(c) => c.metadata(),
        None => None,
    };
    let Some(l) = l else {
        return right.and_then(|c| c.metadata());
    };
    let Some(r) = right.and_then(|c| c.metadata()) else {
        return Some(l);
    };
    if l.columns != r.columns && l.ec_level != r.ec_level && l.rows() != r.rows() {
        return None;
    }
    Some(l)
}

/// Grows the box by the image rows of symbol rows the indicator column missed at the top or
/// bottom.
fn adjust_bbox(m: &BitMatrix<'_>, c: &mut Column<'_>) -> Option<BBox> {
    let (heights, rows) = c.row_heights()?;
    let heights = &heights[..rows];
    let max = heights.iter().copied().max().unwrap_or(-1);
    let mut missing_start = 0;
    for &h in heights {
        missing_start += max - h;
        if h > 0 {
            break;
        }
    }
    for slot in c.cw.iter() {
        if missing_start <= 0 || slot.is_some() {
            break;
        }
        missing_start -= 1;
    }
    let mut missing_end = 0;
    for &h in heights.iter().rev() {
        missing_end += max - h;
        if h > 0 {
            break;
        }
    }
    for slot in c.cw.iter().rev() {
        if missing_end <= 0 || slot.is_some() {
            break;
        }
        missing_end -= 1;
    }
    c.bbox
        .add_missing_rows(m, missing_start, missing_end, c.is_left())
}

#[allow(clippy::too_many_arguments)]
fn indicator_column<'a>(
    m: &BitMatrix<'_>,
    budget: &'a Budget,
    bbox: &BBox,
    start: Pt,
    left: bool,
    min_cw: i32,
    max_cw: i32,
    cancel: &AtomicBool,
) -> Result<Column<'a>, Error> {
    let mut col = Column::new(budget, bbox, Some(left))?;
    let width = m.width() as i32;
    for step in [1, -1] {
        let mut start_column = start.0;
        let mut row = start.1;
        while row <= bbox.max_y && row >= bbox.min_y {
            check(cancel)?;
            if let Some(c) = detect_codeword(m, 0, width, left, start_column, row, min_cw, max_cw) {
                col.set(row, c);
                start_column = if left { c.start_x } else { c.end_x };
            }
            row += step;
        }
    }
    Ok(col)
}

fn start_column(det: &Detection<'_>, column: usize, image_row: i32, left_to_right: bool) -> i32 {
    let last = det.column_count() + 1;
    let pick_end = |c: Codeword| if left_to_right { c.end_x } else { c.start_x };
    let pick_start = |c: Codeword| if left_to_right { c.start_x } else { c.end_x };
    let col = |i: usize| det.columns.get(i).and_then(Option::as_ref);
    // The column before this one in reading order.
    let before = if left_to_right {
        column.checked_sub(1)
    } else {
        Some(column + 1).filter(|&c| c <= last)
    };
    if let Some(c) = before.and_then(col).and_then(|c| c.get(image_row)) {
        return pick_end(c);
    }
    if let Some(c) = col(column).and_then(|c| c.nearby(image_row)) {
        return pick_start(c);
    }
    if let Some(c) = before.and_then(col).and_then(|c| c.nearby(image_row)) {
        return pick_end(c);
    }
    let mut skipped = 0;
    let mut current = column;
    loop {
        let previous = if left_to_right {
            current.checked_sub(1)
        } else {
            Some(current + 1).filter(|&c| c <= last)
        };
        let Some(p) = previous else { break };
        current = p;
        if let Some(c) = col(p).and_then(|c| c.cw.iter().flatten().next().copied()) {
            let offset = if left_to_right { 1 } else { -1 };
            return pick_end(c) + offset * skipped * (c.end_x - c.start_x);
        }
        skipped += 1;
    }
    if left_to_right {
        det.bbox.min_x
    } else {
        det.bbox.max_x
    }
}

#[allow(clippy::too_many_arguments)]
fn detect_codeword(
    m: &BitMatrix<'_>,
    min_column: i32,
    max_column: i32,
    left_to_right: bool,
    start_column: i32,
    image_row: i32,
    min_width: i32,
    max_width: i32,
) -> Option<Codeword> {
    let mut start = adjust_start_column(
        m,
        min_column,
        max_column,
        left_to_right,
        start_column,
        image_row,
    );
    let mut counts = module_bit_count(m, min_column, max_column, left_to_right, start, image_row)?;
    let sum: i32 = counts.iter().sum();
    let end;
    if left_to_right {
        end = start + sum;
    } else {
        counts.reverse();
        end = start;
        start = end - sum;
    }
    if !(min_width - CODEWORD_SKEW_SIZE <= sum && sum <= max_width + CODEWORD_SKEW_SIZE) {
        return None;
    }
    let symbol = decoded_value(&counts)?;
    let value = codeword(symbol)?;
    Some(Codeword {
        start_x: start,
        end_x: end,
        bucket: bucket(symbol),
        value: i32::from(value),
        row: -1,
    })
}

fn module_bit_count(
    m: &BitMatrix<'_>,
    min_column: i32,
    max_column: i32,
    left_to_right: bool,
    start: i32,
    row: i32,
) -> Option<[i32; 8]> {
    let mut counts = [0i32; 8];
    let mut n = 0;
    let mut col = start;
    if left_to_right {
        let mut black = true;
        while col < max_column && n < 8 {
            let next = if black {
                next_unset(m, col, row)
            } else {
                next_set(m, col, row)
            }
            .min(max_column);
            counts[n] = next - col;
            n += 1;
            col = next;
            black = !black;
        }
        return (n == 8).then_some(counts);
    }
    let mut previous = false;
    while col >= min_column && n < 8 {
        if px(m, col, row) == previous {
            counts[n] += 1;
            col -= 1;
        } else {
            n += 1;
            previous = !previous;
        }
    }
    (n == 8 || (col == min_column && n == 7)).then_some(counts)
}

fn adjust_start_column(
    m: &BitMatrix<'_>,
    min_column: i32,
    max_column: i32,
    left_to_right: bool,
    start: i32,
    row: i32,
) -> i32 {
    let mut corrected = start;
    let mut increment = if left_to_right { -1 } else { 1 };
    let mut ltr = left_to_right;
    // No dark pixel should be just before the start: if there is, start earlier.
    for _ in 0..2 {
        while (if ltr {
            corrected >= min_column
        } else {
            corrected < max_column
        }) && ltr == px(m, corrected, row)
        {
            if (start - corrected).abs() > CODEWORD_SKEW_SIZE {
                return start;
            }
            corrected += increment;
        }
        increment = -increment;
        ltr = !ltr;
    }
    corrected
}

/// Codeword width bounds from the start and stop pattern widths (17 and 18 modules).
fn width(a: Option<Pt>, b: Option<Pt>) -> Option<i64> {
    Some(i64::from((a?.0 - b?.0).abs()))
}

fn max_codeword_width(p: &Vertices) -> i32 {
    let stop = |a, b| width(a, b).map_or(0, |w| w * 17 / 18);
    let w = [
        width(p[0], p[4]).unwrap_or(0),
        stop(p[6], p[2]),
        width(p[1], p[5]).unwrap_or(0),
        stop(p[7], p[3]),
    ];
    w.into_iter().max().unwrap_or(0) as i32
}

fn min_codeword_width(p: &Vertices) -> i32 {
    let big = i64::from(i32::MAX);
    let stop = |a, b| width(a, b).map_or(big * 17 / 18, |w| w * 17 / 18);
    let w = [
        width(p[0], p[4]).unwrap_or(big),
        stop(p[6], p[2]),
        width(p[1], p[5]).unwrap_or(big),
        stop(p[7], p[3]),
    ];
    w.into_iter().min().unwrap_or(big) as i32
}

/// The codeword matrix by majority vote per cell, error correction and the bit stream.
fn decoder_result(
    det: &mut Detection<'_>,
    budget: &Budget,
    cancel: &AtomicBool,
) -> Result<Option<Message>, Error> {
    det.adjust_row_numbers_all();
    let rows = det.meta.rows() as usize;
    let cols = det.column_count();
    let width = cols + 2;
    let cells = rows * width;

    // Every (cell, value) vote; one more for the length descriptor below.
    let votes_len = det
        .columns
        .iter()
        .flatten()
        .map(|c| c.cw.iter().flatten().count())
        .sum::<usize>()
        + 1;
    let mut votes = Buf::filled(budget, votes_len, (0u16, 0u16))?;
    let mut n = 0;
    for (column, c) in det.columns.iter().enumerate() {
        let Some(c) = c else { continue };
        for cw in c.cw.iter().flatten() {
            if let Some(row) = usize::try_from(cw.row).ok().filter(|&r| r < rows) {
                votes[n] = ((row * width + column) as u16, cw.value as u16);
                n += 1;
            }
        }
    }
    check(cancel)?;

    // The length descriptor: the count the row indicators give is more reliable (one vote).
    let calculated = det.meta.columns * det.meta.rows() - (2 << det.meta.ec_level);
    let calc_ok = (1..=MAX_CODEWORDS).contains(&calculated);
    let first = cell_values(&mut votes[..n], 1);
    if first.1 == 0 {
        if !calc_ok {
            return Ok(None);
        }
        votes[n] = (1, calculated as u16);
        n += 1;
    } else if i32::from(first.0[0]) != calculated && calc_ok {
        votes[n] = (1, calculated as u16);
        n += 1;
    }
    let votes = &mut votes[..n];
    votes.sort_unstable();

    let total = rows * cols;
    if total >= 929 {
        return Ok(None);
    }
    let mut codewords = [0u16; 928];
    let mut erasures = [0usize; 928];
    let mut n_erasures = 0;
    let mut ambiguous = [(0usize, [0u16; MAX_AMBIGUOUS], 0usize); 928];
    let mut n_ambiguous = 0;
    let mut runs = votes.chunk_by(|a, b| a.0 == b.0).peekable();
    for row in 0..rows {
        for column in 0..cols {
            let cell = row * width + column + 1;
            let index = row * cols + column;
            while runs.next_if(|r| usize::from(r[0].0) < cell).is_some() {}
            let (values, count) = match runs.peek() {
                Some(r) if usize::from(r[0].0) == cell => best_values(r),
                _ => ([0; MAX_AMBIGUOUS], 0),
            };
            match count {
                0 => {
                    erasures[n_erasures] = index;
                    n_erasures += 1;
                }
                1 => codewords[index] = values[0],
                _ => {
                    ambiguous[n_ambiguous] = (index, values, count);
                    n_ambiguous += 1;
                }
            }
        }
    }
    let ec_level = det.meta.ec_level;
    if !(0..=8).contains(&ec_level) {
        return Ok(None);
    }
    let num_ec = 2usize << ec_level;
    if n_erasures > num_ec / 2 + MAX_ERRORS {
        return Ok(None);
    }
    let codewords = &mut codewords[..total];
    let erasures = &erasures[..n_erasures];
    let ambiguous = &ambiguous[..n_ambiguous];

    let mut choice = [0usize; 928];
    for _ in 0..MAX_TRIES {
        check(cancel)?;
        for (i, &(index, values, _)) in ambiguous.iter().enumerate() {
            codewords[index] = values[choice[i]];
        }
        let mut attempt = [0u16; 928];
        let attempt = &mut attempt[..total];
        attempt.copy_from_slice(codewords);
        if ec::correct(attempt, num_ec, erasures).is_some() {
            return Ok(decode_codewords(attempt, num_ec));
        }
        // Next combination, like an odometer.
        let mut advanced = false;
        for (i, &(_, _, count)) in ambiguous.iter().enumerate() {
            if choice[i] + 1 < count {
                choice[i] += 1;
                advanced = true;
                break;
            }
            choice[i] = 0;
        }
        if !advanced {
            break;
        }
    }
    Ok(None)
}

fn decode_codewords(cw: &mut [u16], num_ec: usize) -> Option<Message> {
    if cw.len() < 4 {
        return None;
    }
    let count = usize::from(cw[0]);
    if count > cw.len() {
        return None;
    }
    if count == 0 {
        if num_ec >= cw.len() {
            return None;
        }
        cw[0] = (cw.len() - num_ec) as u16;
    }
    bitstream::decode(cw)
}

/// The most voted values of one cell (`run` holds its votes, sorted by value).
fn best_values(run: &[(u16, u16)]) -> ([u16; MAX_AMBIGUOUS], usize) {
    let mut out = [0u16; MAX_AMBIGUOUS];
    let (mut n, mut best) = (0, 0);
    for same in run.chunk_by(|a, b| a.1 == b.1) {
        let k = same.len();
        if k > best {
            (best, n) = (k, 0);
        }
        if k == best && n < MAX_AMBIGUOUS {
            out[n] = same[0].1;
            n += 1;
        }
    }
    (out, n)
}

/// The best values of `cell` in unsorted votes.
fn cell_values(votes: &mut [(u16, u16)], cell: u16) -> ([u16; MAX_AMBIGUOUS], usize) {
    votes.sort_unstable();
    let start = votes.partition_point(|v| v.0 < cell);
    let end = votes.partition_point(|v| v.0 <= cell);
    best_values(&votes[start..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn best_values_by_count_then_value() {
        assert_eq!(best_values(&[]).1, 0);
        let v = [(1, 5), (1, 7), (1, 7), (1, 9)];
        assert_eq!(best_values(&v), ([7, 0, 0, 0], 1));
        let v = [(1, 5), (1, 7), (1, 9)];
        assert_eq!(best_values(&v), ([5, 7, 9, 0], 3));
    }

    #[test]
    fn row_indicator_rows() {
        let mut c = Codeword {
            start_x: 0,
            end_x: 17,
            bucket: 3,
            value: 62,
            row: -1,
        };
        c.set_row_as_indicator();
        assert_eq!(c.row, 7);
        assert!(c.has_valid_row());
        assert!(!c.is_valid_row(6));
    }
}
