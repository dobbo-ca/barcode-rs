//! Finds one Data Matrix symbol in a bit image and samples its module grid.
//!
//! Ported from ZXing (Java): `WhiteRectangleDetector` grows a white-bordered box around the image
//! centre; its four corners are then sorted into the solid L (left and bottom edges) and the
//! alternating timing edges (top and right) by counting dark/light transitions along each side.
//! The module counts of the top and right edges give the symbol size.

use crate::Error;
use crate::bitmatrix::BitMatrix;
use crate::budget::Budget;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Point {
    pub x: f32,
    pub y: f32,
}

fn pt(x: f32, y: f32) -> Point {
    Point { x, y }
}

/// A sampled module grid and the symbol corners in image pixels: top-left, top-right,
/// bottom-right, bottom-left, with the solid L on the left and bottom.
pub(super) struct Found<'a> {
    pub grid: BitMatrix<'a>,
    pub corners: [Point; 4],
}

fn get(bits: &BitMatrix<'_>, x: i64, y: i64) -> bool {
    match (usize::try_from(x), usize::try_from(y)) {
        (Ok(x), Ok(y)) => bits.get(x, y),
        _ => false,
    }
}

fn check(cancel: &AtomicBool) -> Result<(), Error> {
    if cancel.load(Ordering::Relaxed) {
        Err(Error::Cancelled)
    } else {
        Ok(())
    }
}

/// Java's `Math.round` for floats; NaN gives 0.
fn round(v: f32) -> i64 {
    (v + if v < 0.0 { -0.5 } else { 0.5 }) as i64
}

/// A symbol alone and upright on a light background (zxing-cpp `DetectPure`): the bounding box
/// of the dark pixels must have a solid left and bottom edge, and the module counts come from the
/// transitions along the right and top edges. Works down to one pixel per module.
pub(super) fn detect_pure<'a>(
    bits: &BitMatrix<'_>,
    budget: &'a Budget,
    cancel: &AtomicBool,
) -> Result<Option<Found<'a>>, Error> {
    let (w, h) = (bits.width(), bits.height());
    let (mut left, mut top, mut right, mut bottom) = (w, h, 0, 0);
    for y in 0..h {
        check(cancel)?;
        for x in 0..w {
            if bits.get(x, y) {
                left = left.min(x);
                right = right.max(x);
                top = top.min(y);
                bottom = bottom.max(y);
            }
        }
    }
    if right < left + 7 || bottom < top + 7 {
        return Ok(None);
    }
    let edges = |pixels: &mut dyn Iterator<Item = (usize, usize)>| {
        let mut last = None;
        let mut n = 0usize;
        for (x, y) in pixels {
            let v = bits.get(x, y);
            if last.is_some_and(|l| l != v) {
                n += 1;
            }
            last = Some(v);
        }
        n
    };
    if edges(&mut (top..=bottom).map(|y| (left, y))) != 0
        || edges(&mut (left..=right).map(|x| (x, bottom))) != 0
    {
        return Ok(None);
    }
    let dim_r = edges(&mut (top..=bottom).rev().map(|y| (right, y))) + 1;
    let dim_t = edges(&mut (left..=right).rev().map(|x| (x, top))) + 1;
    if super::version_for(dim_r, dim_t).is_none() {
        return Ok(None);
    }
    let (width, height) = ((right - left + 1) as f32, (bottom - top + 1) as f32);
    let (mod_x, mod_y) = (width / dim_t as f32, height / dim_r as f32);
    let module = (mod_x + mod_y) / 2.0;
    if (mod_x - mod_y).abs() > 1.0 {
        return Ok(None);
    }
    let at = |x: usize, y: usize| {
        (
            left as f32 + mod_x / 2.0 + x as f32 * module,
            top as f32 + mod_y / 2.0 + y as f32 * module,
        )
    };
    let (lx, ly) = at(dim_t - 1, dim_r - 1);
    if lx >= w as f32 || ly >= h as f32 {
        return Ok(None);
    }
    let mut grid = BitMatrix::new(budget, dim_t, dim_r)?;
    for y in 0..dim_r {
        for x in 0..dim_t {
            let (px, py) = at(x, y);
            if bits.get(px as usize, py as usize) {
                grid.set(x, y);
            }
        }
    }
    let (l, t, r, b) = (
        left as f32,
        top as f32,
        right as f32 + 1.0,
        bottom as f32 + 1.0,
    );
    Ok(Some(Found {
        grid,
        corners: [pt(l, t), pt(r, t), pt(r, b), pt(l, b)],
    }))
}

/// `Ok(None)` when no symbol is found.
pub(super) fn detect<'a>(
    bits: &BitMatrix<'_>,
    budget: &'a Budget,
    cancel: &AtomicBool,
) -> Result<Option<Found<'a>>, Error> {
    let Some(box_corners) = white_rectangle(bits, cancel)? else {
        return Ok(None);
    };
    let d = Detector { bits };
    let points = d.detect_solid2(d.detect_solid1(box_corners));
    let Some(top_right) = d.correct_top_right(&points) else {
        return Ok(None);
    };
    let [a, b, c, _] = points;
    let [top_left, bottom_left, bottom_right, top_right] =
        d.shift_to_module_center([a, b, c, top_right]);

    let mut dim_top = d.transitions(top_left, top_right) + 1;
    let mut dim_right = d.transitions(bottom_right, top_right) + 1;
    dim_top += dim_top & 1;
    dim_right += dim_right & 1;
    if 4 * dim_top < 6 * dim_right && 4 * dim_right < 6 * dim_top {
        // Square.
        dim_top = dim_top.max(dim_right);
        dim_right = dim_top;
    }
    if super::version_for(dim_right, dim_top).is_none() {
        return Ok(None);
    }
    let corners = [top_left, top_right, bottom_right, bottom_left];
    let Some(grid) = sample_grid(bits, budget, dim_top, dim_right, corners)? else {
        return Ok(None);
    };
    Ok(Some(Found { grid, corners }))
}

/// Grows a box from the image centre until every side is white, and returns the first dark pixel
/// found from each corner inward (ZXing `WhiteRectangleDetector`), in the order
/// y (bottom right), z (bottom left), x (top right), t (top left) after `center_edges`.
fn white_rectangle(bits: &BitMatrix<'_>, cancel: &AtomicBool) -> Result<Option<[Point; 4]>, Error> {
    const INIT_SIZE: i64 = 10;
    // Image sides are bounded by the image limits, far below i64::MAX.
    let (w, h) = (bits.width() as i64, bits.height() as i64);
    let half = INIT_SIZE / 2;
    let (mut left, mut right) = (w / 2 - half, w / 2 + half);
    let (mut up, mut down) = (h / 2 - half, h / 2 + half);
    if up < 0 || left < 0 || down >= h || right >= w {
        return Ok(None);
    }
    let column_dark = |x: i64, a: i64, b: i64| (a..=b).any(|y| get(bits, x, y));
    let row_dark = |y: i64, a: i64, b: i64| (a..=b).any(|x| get(bits, x, y));

    let (mut seen_right, mut seen_bottom, mut seen_left, mut seen_top) =
        (false, false, false, false);
    let mut grew = true;
    // Every pass but the last moves a side outward, and the sides are bounded by the image.
    while grew {
        check(cancel)?;
        grew = false;

        let mut dark = true;
        while (dark || !seen_right) && right < w {
            check(cancel)?;
            dark = column_dark(right, up, down);
            if dark {
                right += 1;
                grew = true;
                seen_right = true;
            } else if !seen_right {
                right += 1;
            }
        }
        if right >= w {
            return Ok(None);
        }

        dark = true;
        while (dark || !seen_bottom) && down < h {
            check(cancel)?;
            dark = row_dark(down, left, right);
            if dark {
                down += 1;
                grew = true;
                seen_bottom = true;
            } else if !seen_bottom {
                down += 1;
            }
        }
        if down >= h {
            return Ok(None);
        }

        dark = true;
        while (dark || !seen_left) && left >= 0 {
            check(cancel)?;
            dark = column_dark(left, up, down);
            if dark {
                left -= 1;
                grew = true;
                seen_left = true;
            } else if !seen_left {
                left -= 1;
            }
        }
        if left < 0 {
            return Ok(None);
        }

        dark = true;
        while (dark || !seen_top) && up >= 0 {
            check(cancel)?;
            dark = row_dark(up, left, right);
            if dark {
                up -= 1;
                grew = true;
                seen_top = true;
            } else if !seen_top {
                up -= 1;
            }
        }
        if up < 0 {
            return Ok(None);
        }
    }

    let max_size = right - left;
    let corner = |ax: i64, ay: i64, sx: i64, sy: i64| -> Result<Option<Point>, Error> {
        for i in 1..max_size {
            if i % 64 == 0 {
                check(cancel)?;
            }
            let (ax, ay, bx, by) = (ax, ay + sy * i, ax + sx * i, ay);
            if let Some(p) = dark_on_segment(bits, ax as f32, ay as f32, bx as f32, by as f32) {
                return Ok(Some(p));
            }
        }
        Ok(None)
    };
    let Some(z) = corner(left, down, 1, -1)? else {
        return Ok(None);
    };
    let Some(t) = corner(left, up, 1, 1)? else {
        return Ok(None);
    };
    let Some(x) = corner(right, up, -1, 1)? else {
        return Ok(None);
    };
    let Some(y) = corner(right, down, -1, -1)? else {
        return Ok(None);
    };
    Ok(Some(center_edges(y, z, x, t, w as f32)))
}

fn dark_on_segment(bits: &BitMatrix<'_>, ax: f32, ay: f32, bx: f32, by: f32) -> Option<Point> {
    let dist = round(((bx - ax).powi(2) + (by - ay).powi(2)).sqrt());
    let (sx, sy) = ((bx - ax) / dist as f32, (by - ay) / dist as f32);
    for i in 0..dist {
        let x = round(ax + i as f32 * sx);
        let y = round(ay + i as f32 * sy);
        if get(bits, x, y) {
            return Some(pt(x as f32, y as f32));
        }
    }
    None
}

fn center_edges(y: Point, z: Point, x: Point, t: Point, width: f32) -> [Point; 4] {
    const CORR: f32 = 1.0;
    if y.x < width / 2.0 {
        [
            pt(t.x - CORR, t.y + CORR),
            pt(z.x + CORR, z.y + CORR),
            pt(x.x - CORR, x.y - CORR),
            pt(y.x + CORR, y.y - CORR),
        ]
    } else {
        [
            pt(t.x + CORR, t.y + CORR),
            pt(z.x + CORR, z.y - CORR),
            pt(x.x - CORR, x.y + CORR),
            pt(y.x - CORR, y.y - CORR),
        ]
    }
}

struct Detector<'b, 'a> {
    bits: &'b BitMatrix<'a>,
}

fn shift_point(p: Point, to: Point, div: usize) -> Point {
    let d = (div + 1) as f32;
    pt(p.x + (to.x - p.x) / d, p.y + (to.y - p.y) / d)
}

fn move_away(p: Point, from_x: f32, from_y: f32) -> Point {
    pt(
        if p.x < from_x { p.x - 1.0 } else { p.x + 1.0 },
        if p.y < from_y { p.y - 1.0 } else { p.y + 1.0 },
    )
}

impl Detector<'_, '_> {
    /// Rotates the box corners so that the side with the fewest transitions (a solid edge) runs
    /// from `[1]` to `[2]`.
    fn detect_solid1(&self, c: [Point; 4]) -> [Point; 4] {
        // 0  2
        // 1  3
        let (a, b, cc, d) = (c[0], c[1], c[3], c[2]);
        let tr = [
            self.transitions(a, b),
            self.transitions(b, cc),
            self.transitions(cc, d),
            self.transitions(d, a),
        ];
        let mut min = tr[0];
        let mut points = [d, a, b, cc];
        if min > tr[1] {
            min = tr[1];
            points = [a, b, cc, d];
        }
        if min > tr[2] {
            min = tr[2];
            points = [b, cc, d, a];
        }
        if min > tr[3] {
            points = [cc, d, a, b];
        }
        points
    }

    /// Picks the second solid edge, so the L is A-B-C.
    fn detect_solid2(&self, p: [Point; 4]) -> [Point; 4] {
        let [a, b, c, d] = p;
        let tr = self.transitions(a, d);
        let bs = shift_point(b, c, (tr + 1) * 4);
        let cs = shift_point(c, b, (tr + 1) * 4);
        if self.transitions(bs, a) < self.transitions(cs, d) {
            [a, b, c, d]
        } else {
            [b, c, d, a]
        }
    }

    /// The box corner D sits inside the timing corner; estimates the real top-right corner.
    fn correct_top_right(&self, p: &[Point; 4]) -> Option<Point> {
        let [a, b, c, d] = *p;
        let tr_top = self.transitions(a, d);
        let tr_right = self.transitions(b, d);
        let a_s = shift_point(a, b, (tr_right + 1) * 4);
        let c_s = shift_point(c, b, (tr_top + 1) * 4);
        let tr_top = (self.transitions(a_s, d) + 1) as f32;
        let tr_right = (self.transitions(c_s, d) + 1) as f32;
        let c1 = pt(d.x + (c.x - b.x) / tr_top, d.y + (c.y - b.y) / tr_top);
        let c2 = pt(d.x + (a.x - b.x) / tr_right, d.y + (a.y - b.y) / tr_right);
        match (self.is_valid(c1), self.is_valid(c2)) {
            (false, false) => None,
            (false, true) => Some(c2),
            (true, false) => Some(c1),
            (true, true) => {
                let s1 = self.transitions(a_s, c1) + self.transitions(c_s, c1);
                let s2 = self.transitions(a_s, c2) + self.transitions(c_s, c2);
                Some(if s1 > s2 { c1 } else { c2 })
            }
        }
    }

    /// Moves the four corners from the box edge to the centres of the corner modules.
    fn shift_to_module_center(&self, p: [Point; 4]) -> [Point; 4] {
        let [a, b, c, d] = p;
        let dim_h = self.transitions(a, d) + 1;
        let dim_v = self.transitions(c, d) + 1;
        let a_s = shift_point(a, b, dim_v * 4);
        let c_s = shift_point(c, b, dim_h * 4);
        let mut dim_h = self.transitions(a_s, d) + 1;
        let mut dim_v = self.transitions(c_s, d) + 1;
        dim_h += dim_h & 1;
        dim_v += dim_v & 1;

        let cx = (a.x + b.x + c.x + d.x) / 4.0;
        let cy = (a.y + b.y + c.y + d.y) / 4.0;
        let [a, b, c, d] = [a, b, c, d].map(|q| move_away(q, cx, cy));
        let (v, h) = (dim_v * 4, dim_h * 4);
        [
            shift_point(shift_point(a, b, v), d, h),
            shift_point(shift_point(b, a, v), c, h),
            shift_point(shift_point(c, d, v), b, h),
            shift_point(shift_point(d, c, v), a, h),
        ]
    }

    fn is_valid(&self, p: Point) -> bool {
        let (w, h) = (self.bits.width() as f32, self.bits.height() as f32);
        (0.0..=w - 1.0).contains(&p.x) && p.y > 0.0 && p.y <= h - 1.0
    }

    /// Dark/light transitions on the Bresenham line from `from` to `to`.
    fn transitions(&self, from: Point, to: Point) -> usize {
        // Clamping keeps the walk bounded by the image size even for a wild point.
        let (w, h) = (self.bits.width() as i64, self.bits.height() as i64);
        let cx = |v: f32| (v as i64).clamp(-2, w + 2);
        let cy = |v: f32| (v as i64).clamp(-2, h + 2);
        let (mut fx, mut fy) = (cx(from.x), cy(from.y));
        let (mut tx, mut ty) = (cx(to.x), cy(to.y).min(h - 1));
        let steep = (ty - fy).abs() > (tx - fx).abs();
        if steep {
            (fx, fy, tx, ty) = (fy, fx, ty, tx);
        }
        let dx = (tx - fx).abs();
        let dy = (ty - fy).abs();
        let mut error = -dx / 2;
        let ystep = if fy < ty { 1 } else { -1 };
        let xstep = if fx < tx { 1 } else { -1 };
        let at = |x: i64, y: i64| {
            if steep {
                get(self.bits, y, x)
            } else {
                get(self.bits, x, y)
            }
        };
        let mut transitions = 0;
        let mut in_black = at(fx, fy);
        let (mut x, mut y) = (fx, fy);
        while x != tx {
            let black = at(x, y);
            if black != in_black {
                transitions += 1;
                in_black = black;
            }
            error += dy;
            if error > 0 {
                if y == ty {
                    break;
                }
                y += ystep;
                error -= dx;
            }
            x += xstep;
        }
        transitions
    }
}

/// A projective map from the unit square, ZXing `PerspectiveTransform`.
#[derive(Clone, Copy)]
struct Transform {
    a: [f32; 9],
}

impl Transform {
    fn square_to_quad(q: [Point; 4]) -> Transform {
        let [p0, p1, p2, p3] = q;
        let dx3 = p0.x - p1.x + p2.x - p3.x;
        let dy3 = p0.y - p1.y + p2.y - p3.y;
        if dx3 == 0.0 && dy3 == 0.0 {
            Transform {
                a: [
                    p1.x - p0.x,
                    p2.x - p1.x,
                    p0.x,
                    p1.y - p0.y,
                    p2.y - p1.y,
                    p0.y,
                    0.0,
                    0.0,
                    1.0,
                ],
            }
        } else {
            let (dx1, dx2) = (p1.x - p2.x, p3.x - p2.x);
            let (dy1, dy2) = (p1.y - p2.y, p3.y - p2.y);
            let den = dx1 * dy2 - dx2 * dy1;
            let a13 = (dx3 * dy2 - dx2 * dy3) / den;
            let a23 = (dx1 * dy3 - dx3 * dy1) / den;
            Transform {
                a: [
                    p1.x - p0.x + a13 * p1.x,
                    p3.x - p0.x + a23 * p3.x,
                    p0.x,
                    p1.y - p0.y + a13 * p1.y,
                    p3.y - p0.y + a23 * p3.y,
                    p0.y,
                    a13,
                    a23,
                    1.0,
                ],
            }
        }
    }

    /// Fields in ZXing order: a11 a21 a31 a12 a22 a32 a13 a23 a33.
    fn adjoint(self) -> Transform {
        let [a11, a21, a31, a12, a22, a32, a13, a23, a33] = self.a;
        Transform {
            a: [
                a22 * a33 - a23 * a32,
                a23 * a31 - a21 * a33,
                a21 * a32 - a22 * a31,
                a13 * a32 - a12 * a33,
                a11 * a33 - a13 * a31,
                a12 * a31 - a11 * a32,
                a12 * a23 - a13 * a22,
                a13 * a21 - a11 * a23,
                a11 * a22 - a12 * a21,
            ],
        }
    }

    fn times(self, o: Transform) -> Transform {
        let [a11, a21, a31, a12, a22, a32, a13, a23, a33] = self.a;
        let [b11, b21, b31, b12, b22, b32, b13, b23, b33] = o.a;
        Transform {
            a: [
                a11 * b11 + a21 * b12 + a31 * b13,
                a11 * b21 + a21 * b22 + a31 * b23,
                a11 * b31 + a21 * b32 + a31 * b33,
                a12 * b11 + a22 * b12 + a32 * b13,
                a12 * b21 + a22 * b22 + a32 * b23,
                a12 * b31 + a22 * b32 + a32 * b33,
                a13 * b11 + a23 * b12 + a33 * b13,
                a13 * b21 + a23 * b22 + a33 * b23,
                a13 * b31 + a23 * b32 + a33 * b33,
            ],
        }
    }

    fn quad_to_quad(from: [Point; 4], to: [Point; 4]) -> Transform {
        Transform::square_to_quad(to).times(Transform::square_to_quad(from).adjoint())
    }

    fn apply(&self, x: f32, y: f32) -> Point {
        let [a11, a21, a31, a12, a22, a32, a13, a23, a33] = self.a;
        let den = a13 * x + a23 * y + a33;
        pt(
            (a11 * x + a21 * y + a31) / den,
            (a12 * x + a22 * y + a32) / den,
        )
    }
}

/// Samples `cols x rows` module centres; `corners` are the centres of the corner modules
/// (top-left, top-right, bottom-right, bottom-left). `None` if the grid leaves the image.
pub(super) fn sample_grid<'a>(
    bits: &BitMatrix<'_>,
    budget: &'a Budget,
    cols: usize,
    rows: usize,
    corners: [Point; 4],
) -> Result<Option<BitMatrix<'a>>, Error> {
    let (c, r) = (cols as f32, rows as f32);
    let t = Transform::quad_to_quad(
        [
            pt(0.5, 0.5),
            pt(c - 0.5, 0.5),
            pt(c - 0.5, r - 0.5),
            pt(0.5, r - 0.5),
        ],
        corners,
    );
    let (w, h) = (bits.width() as i64, bits.height() as i64);
    let mut grid = BitMatrix::new(budget, cols, rows)?;
    for y in 0..rows {
        for x in 0..cols {
            let p = t.apply(x as f32 + 0.5, y as f32 + 0.5);
            // NaN and infinities saturate, and fail the range check.
            let (px, py) = (p.x as i64, p.y as i64);
            if !(-1..=w).contains(&px) || !(-1..=h).contains(&py) {
                return Ok(None);
            }
            if get(bits, px.clamp(0, w - 1), py.clamp(0, h - 1)) {
                grid.set(x, y);
            }
        }
    }
    Ok(Some(grid))
}
