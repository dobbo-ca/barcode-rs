//! Finder and alignment patterns, the perspective transform and grid sampling. A port of ZXing's
//! `FinderPatternFinder`, `Detector`, `AlignmentPatternFinder`, `PerspectiveTransform` and
//! `DefaultGridSampler`, with every candidate triple ranked instead of one picked.

use super::version::Version;
use crate::Error;
use crate::bitmatrix::BitMatrix;
use crate::budget::Budget;
use std::sync::atomic::{AtomicBool, Ordering};

/// Finder candidates kept; more are ignored.
// ponytail: fixed cap; a cluttered image past 128 dark 1:1:3:1:1 crosses loses the later ones.
const MAX_FINDERS: usize = 128;
/// Candidate triples tried per image.
pub(super) const MAX_TRIPLES: usize = 16;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Point {
    pub x: f32,
    pub y: f32,
}

fn dist(a: Point, b: Point) -> f32 {
    (a.x - b.x).hypot(a.y - b.y)
}

fn sq_dist(a: Point, b: Point) -> f32 {
    let (dx, dy) = (a.x - b.x, a.y - b.y);
    dx * dx + dy * dy
}

#[derive(Clone, Copy, Default)]
pub(super) struct Finder {
    pub p: Point,
    /// Estimated module size in pixels.
    pub size: f32,
    count: u32,
}

impl Finder {
    fn about_equals(&self, size: f32, x: f32, y: f32) -> bool {
        if (y - self.p.y).abs() <= size && (x - self.p.x).abs() <= size {
            let diff = (size - self.size).abs();
            diff <= 1.0 || diff <= self.size
        } else {
            false
        }
    }
}

/// The binarized image with signed coordinates; outside reads as light.
pub(super) struct Image<'a> {
    bits: &'a BitMatrix<'a>,
    w: i32,
    h: i32,
}

impl<'a> Image<'a> {
    pub(super) fn new(bits: &'a BitMatrix<'a>) -> Option<Self> {
        let w = i32::try_from(bits.width()).ok().filter(|&w| w > 0)?;
        let h = i32::try_from(bits.height()).ok().filter(|&h| h > 0)?;
        Some(Image { bits, w, h })
    }

    fn get(&self, x: i32, y: i32) -> bool {
        x >= 0 && y >= 0 && self.bits.get(x as usize, y as usize)
    }

    /// First x in `from..limit` whose pixel is `dark`, else `limit`.
    fn next(&self, from: i32, y: i32, limit: i32, dark: bool) -> i32 {
        let mut x = from;
        while x < limit && self.get(x, y) != dark {
            x += 1;
        }
        x
    }
}

fn check(cancel: &AtomicBool) -> Result<(), Error> {
    if cancel.load(Ordering::Relaxed) {
        Err(Error::Cancelled)
    } else {
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------------
// Finder patterns

pub(super) struct Finders {
    list: [Finder; MAX_FINDERS],
    len: usize,
}
impl Finders {
    pub(super) fn len(&self) -> usize {
        for e in &self.list[..self.len.min(12)] {
            println!(
                "  dbg f {:.0},{:.0} s{:.1} c{}",
                e.p.x, e.p.y, e.size, e.count
            );
        }
        self.len
    }
} // DEBUG

/// Scans every other row for dark-light-dark-light-dark runs in ratio 1:1:3:1:1 and keeps the
/// centres that also cross-check vertically, horizontally and diagonally.
pub(super) fn find_finders(img: &Image<'_>, cancel: &AtomicBool) -> Result<Finders, Error> {
    let mut f = Finders {
        list: [Finder::default(); MAX_FINDERS],
        len: 0,
    };
    let mut y = 1;
    while y < img.h {
        check(cancel)?;
        let mut counts = [0i32; 5];
        let mut runs = 0;
        let mut x = 0;
        while x < img.w {
            let dark = img.get(x, y);
            let start = x;
            while x < img.w && img.get(x, y) == dark {
                x += 1;
            }
            counts.copy_within(1.., 0);
            counts[4] = x - start;
            runs += 1;
            if dark && runs >= 5 && cross(&counts) {
                handle_center(img, &mut f, &counts, y, x);
            }
        }
        y += 2;
    }
    Ok(f)
}

fn cross(c: &[i32; 5]) -> bool {
    let total: i32 = c.iter().sum();
    if total < 7 {
        return false;
    }
    let v3 = total * 3;
    let in_range = |count: i32, min: i32, max: i32| (min + 1..max).contains(&(count * 14));
    in_range(c[2], v3, v3 * 3)
        && in_range(c[0], total, v3)
        && in_range(c[1], total, v3)
        && in_range(c[3], total, v3)
        && in_range(c[4], total, v3)
}

fn center_from_end(c: &[i32; 5], end: i32) -> f32 {
    (end - c[4] - c[3]) as f32 - c[2] as f32 / 2.0
}

/// Cross-check along one line through `start`: `get(t)` reads position `t`, `limit` is the line
/// length. `slack` 2 allows a 40 % size change from the row scan, 1 allows 20 %.
fn cross_check(
    get: impl Fn(i32) -> bool,
    start: i32,
    limit: i32,
    max_count: i32,
    total: i32,
    slack: i32,
) -> Option<f32> {
    let mut c = [0i32; 5];
    let mut t = start;
    while t >= 0 && get(t) {
        c[2] += 1;
        t -= 1;
    }
    if t < 0 {
        return None;
    }
    while t >= 0 && !get(t) && c[1] <= max_count {
        c[1] += 1;
        t -= 1;
    }
    if t < 0 || c[1] > max_count {
        return None;
    }
    while t >= 0 && get(t) && c[0] <= max_count {
        c[0] += 1;
        t -= 1;
    }
    if c[0] > max_count {
        return None;
    }
    t = start + 1;
    while t < limit && get(t) {
        c[2] += 1;
        t += 1;
    }
    if t == limit {
        return None;
    }
    while t < limit && !get(t) && c[3] < max_count {
        c[3] += 1;
        t += 1;
    }
    if t == limit || c[3] >= max_count {
        return None;
    }
    while t < limit && get(t) && c[4] < max_count {
        c[4] += 1;
        t += 1;
    }
    if c[4] >= max_count {
        return None;
    }
    let sum: i32 = c.iter().sum();
    if 5 * (sum - total).abs() >= slack * total {
        return None;
    }
    cross(&c).then(|| center_from_end(&c, t))
}

fn cross_check_diagonal(img: &Image<'_>, cy: i32, cx: i32) -> bool {
    let mut c = [0i32; 5];
    let mut i = 0;
    let up = |i: i32| cy >= i && cx >= i;
    while up(i) && img.get(cx - i, cy - i) {
        c[2] += 1;
        i += 1;
    }
    if c[2] == 0 {
        return false;
    }
    while up(i) && !img.get(cx - i, cy - i) {
        c[1] += 1;
        i += 1;
    }
    if c[1] == 0 {
        return false;
    }
    while up(i) && img.get(cx - i, cy - i) {
        c[0] += 1;
        i += 1;
    }
    if c[0] == 0 {
        return false;
    }
    let down = |i: i32| cy + i < img.h && cx + i < img.w;
    i = 1;
    while down(i) && img.get(cx + i, cy + i) {
        c[2] += 1;
        i += 1;
    }
    while down(i) && !img.get(cx + i, cy + i) {
        c[3] += 1;
        i += 1;
    }
    if c[3] == 0 {
        return false;
    }
    while down(i) && img.get(cx + i, cy + i) {
        c[4] += 1;
        i += 1;
    }
    if c[4] == 0 {
        return false;
    }
    let total: i32 = c.iter().sum();
    if total < 7 {
        return false;
    }
    let m = total as f32 / 7.0;
    let var = m / 1.333;
    (m - c[0] as f32).abs() < var
        && (m - c[1] as f32).abs() < var
        && (3.0 * m - c[2] as f32).abs() < 3.0 * var
        && (m - c[3] as f32).abs() < var
        && (m - c[4] as f32).abs() < var
}

fn handle_center(img: &Image<'_>, f: &mut Finders, c: &[i32; 5], y: i32, end: i32) {
    let total: i32 = c.iter().sum();
    let cx = center_from_end(c, end);
    let col = cx as i32;
    let Some(cy) = cross_check(|t| img.get(col, t), y, img.h, c[2], total, 2) else {
        return;
    };
    let row = cy as i32;
    let Some(cx) = cross_check(|t| img.get(t, row), col, img.w, c[2], total, 1) else {
        return;
    };
    if !cross_check_diagonal(img, cy as i32, cx as i32) {
        return;
    }
    let size = total as f32 / 7.0;
    for e in &mut f.list[..f.len] {
        if e.about_equals(size, cx, cy) {
            let n = e.count as f32;
            e.p.x = (n * e.p.x + cx) / (n + 1.0);
            e.p.y = (n * e.p.y + cy) / (n + 1.0);
            e.size = (n * e.size + size) / (n + 1.0);
            e.count += 1;
            return;
        }
    }
    if f.len < MAX_FINDERS {
        f.list[f.len] = Finder {
            p: Point { x: cx, y: cy },
            size,
            count: 1,
        };
        f.len += 1;
    }
}

/// Up to [`MAX_TRIPLES`] finder triples, the most right-isosceles first.
pub(super) fn rank_triples(
    f: &mut Finders,
    cancel: &AtomicBool,
) -> Result<([[Finder; 3]; MAX_TRIPLES], usize), Error> {
    // With three or more centres seen on two rows, drop the ones seen once (ZXing's quorum).
    let confirmed = f.list[..f.len].iter().filter(|e| e.count >= 2).count();
    let mut n = f.len;
    if confirmed >= 3 {
        n = 0;
        for i in 0..f.len {
            if f.list[i].count >= 2 {
                f.list.swap(n, i);
                n += 1;
            }
        }
    }
    f.list[..n].sort_unstable_by(|a, b| a.size.total_cmp(&b.size));
    let list = &f.list[..n];

    let mut best = [([Finder::default(); 3], f32::MAX); MAX_TRIPLES];
    let mut len = 0;
    for (i, &a) in list.iter().enumerate() {
        check(cancel)?;
        for (j, &b) in list.iter().enumerate().skip(i + 1) {
            for &c in &list[j + 1..] {
                if c.size > a.size * 1.4 {
                    break;
                }
                let mut s = [sq_dist(a.p, b.p), sq_dist(b.p, c.p), sq_dist(a.p, c.p)];
                s.sort_unstable_by(f32::total_cmp);
                // The short sides in modules: version 1 has 14 between centres, version 40 has
                // 170.
                let modules = s[0].sqrt() / a.size;
                if !(8.0..=200.0).contains(&modules) {
                    continue;
                }
                let d = ((s[2] - 2.0 * s[1]).abs() + (s[2] - 2.0 * s[0]).abs()) / s[2];
                if !d.is_finite() || (len == MAX_TRIPLES && d >= best[len - 1].1) {
                    continue;
                }
                // Insert in order.
                let mut at = len.min(MAX_TRIPLES - 1);
                while at > 0 && best[at - 1].1 > d {
                    best[at] = best[at - 1];
                    at -= 1;
                }
                best[at] = ([a, b, c], d);
                len = (len + 1).min(MAX_TRIPLES);
            }
        }
    }
    Ok((best.map(|(t, _)| t), len))
}

// ---------------------------------------------------------------------------------------------
// Geometry

/// Orders three finder centres as (bottom-left, top-left, top-right): top-left is opposite the
/// longest side, and the turn from bottom-left over top-left to top-right is clockwise in image
/// coordinates.
fn order(p: [Point; 3]) -> (Point, Point, Point) {
    let (d01, d12, d02) = (dist(p[0], p[1]), dist(p[1], p[2]), dist(p[0], p[2]));
    let (mut a, b, mut c) = if d12 >= d01 && d12 >= d02 {
        (p[1], p[0], p[2])
    } else if d02 >= d12 && d02 >= d01 {
        (p[0], p[1], p[2])
    } else {
        (p[0], p[2], p[1])
    };
    if (c.x - b.x) * (a.y - b.y) - (c.y - b.y) * (a.x - b.x) < 0.0 {
        std::mem::swap(&mut a, &mut c);
    }
    (a, b, c)
}

/// A 3x3 projective transform, ZXing's `PerspectiveTransform`.
#[derive(Clone, Copy)]
struct Transform {
    a11: f32,
    a12: f32,
    a13: f32,
    a21: f32,
    a22: f32,
    a23: f32,
    a31: f32,
    a32: f32,
    a33: f32,
}

impl Transform {
    #[allow(clippy::too_many_arguments)]
    fn new(
        a11: f32,
        a21: f32,
        a31: f32,
        a12: f32,
        a22: f32,
        a32: f32,
        a13: f32,
        a23: f32,
        a33: f32,
    ) -> Self {
        Transform {
            a11,
            a12,
            a13,
            a21,
            a22,
            a23,
            a31,
            a32,
            a33,
        }
    }

    fn square_to_quad(q: [Point; 4]) -> Self {
        let [p0, p1, p2, p3] = q;
        let dx3 = p0.x - p1.x + p2.x - p3.x;
        let dy3 = p0.y - p1.y + p2.y - p3.y;
        if dx3 == 0.0 && dy3 == 0.0 {
            Transform::new(
                p1.x - p0.x,
                p2.x - p1.x,
                p0.x,
                p1.y - p0.y,
                p2.y - p1.y,
                p0.y,
                0.0,
                0.0,
                1.0,
            )
        } else {
            let (dx1, dx2, dy1, dy2) = (p1.x - p2.x, p3.x - p2.x, p1.y - p2.y, p3.y - p2.y);
            let den = dx1 * dy2 - dx2 * dy1;
            let a13 = (dx3 * dy2 - dx2 * dy3) / den;
            let a23 = (dx1 * dy3 - dx3 * dy1) / den;
            Transform::new(
                p1.x - p0.x + a13 * p1.x,
                p3.x - p0.x + a23 * p3.x,
                p0.x,
                p1.y - p0.y + a13 * p1.y,
                p3.y - p0.y + a23 * p3.y,
                p0.y,
                a13,
                a23,
                1.0,
            )
        }
    }

    fn adjoint(&self) -> Self {
        let t = self;
        Transform::new(
            t.a22 * t.a33 - t.a23 * t.a32,
            t.a23 * t.a31 - t.a21 * t.a33,
            t.a21 * t.a32 - t.a22 * t.a31,
            t.a13 * t.a32 - t.a12 * t.a33,
            t.a11 * t.a33 - t.a13 * t.a31,
            t.a12 * t.a31 - t.a11 * t.a32,
            t.a12 * t.a23 - t.a13 * t.a22,
            t.a13 * t.a21 - t.a11 * t.a23,
            t.a11 * t.a22 - t.a12 * t.a21,
        )
    }

    fn times(&self, o: &Self) -> Self {
        let t = self;
        Transform::new(
            t.a11 * o.a11 + t.a21 * o.a12 + t.a31 * o.a13,
            t.a11 * o.a21 + t.a21 * o.a22 + t.a31 * o.a23,
            t.a11 * o.a31 + t.a21 * o.a32 + t.a31 * o.a33,
            t.a12 * o.a11 + t.a22 * o.a12 + t.a32 * o.a13,
            t.a12 * o.a21 + t.a22 * o.a22 + t.a32 * o.a23,
            t.a12 * o.a31 + t.a22 * o.a32 + t.a32 * o.a33,
            t.a13 * o.a11 + t.a23 * o.a12 + t.a33 * o.a13,
            t.a13 * o.a21 + t.a23 * o.a22 + t.a33 * o.a23,
            t.a13 * o.a31 + t.a23 * o.a32 + t.a33 * o.a33,
        )
    }

    /// Maps quadrilateral `from` onto quadrilateral `to`.
    fn quad_to_quad(from: [Point; 4], to: [Point; 4]) -> Self {
        Self::square_to_quad(to).times(&Self::square_to_quad(from).adjoint())
    }

    fn map(&self, x: f32, y: f32) -> Point {
        let den = self.a13 * x + self.a23 * y + self.a33;
        Point {
            x: (self.a11 * x + self.a21 * y + self.a31) / den,
            y: (self.a12 * x + self.a22 * y + self.a32) / den,
        }
    }
}

/// Length of the dark-light-dark run from `from` towards `to` (Bresenham), or NaN.
fn run_bwb(img: &Image<'_>, from: (i32, i32), to: (i32, i32)) -> f32 {
    let inside = |(x, y): (i32, i32)| (0..img.w).contains(&x) && (0..img.h).contains(&y);
    if !inside(from) || !inside(to) {
        return f32::NAN;
    }
    let ((mut fx, mut fy), (mut tx, mut ty)) = (from, to);
    let steep = (ty - fy).abs() > (tx - fx).abs();
    if steep {
        (fx, fy, tx, ty) = (fy, fx, ty, tx);
    }
    let (dx, dy) = ((tx - fx).abs(), (ty - fy).abs());
    let mut error = -dx / 2;
    let xstep = if fx < tx { 1 } else { -1 };
    let ystep = if fy < ty { 1 } else { -1 };
    let mut state = 0;
    let x_limit = tx + xstep;
    let (mut x, mut y) = (fx, fy);
    let len = |x: i32, y: i32| ((x - fx) as f32).hypot((y - fy) as f32);
    while x != x_limit {
        let (rx, ry) = if steep { (y, x) } else { (x, y) };
        if (state == 1) == img.get(rx, ry) {
            if state == 2 {
                return len(x, y);
            }
            state += 1;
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
    if state == 2 {
        return len(tx + xstep, ty);
    }
    f32::NAN
}

/// The dark-light-dark run through `from` in both directions along the line to `to`.
fn run_both_ways(img: &Image<'_>, from: (i32, i32), to: (i32, i32)) -> f32 {
    let (fx, fy) = from;
    let mut result = run_bwb(img, from, to);
    let mut scale = 1.0f32;
    let mut ox = fx - (to.0 - fx);
    if ox < 0 {
        scale = fx as f32 / (fx - ox) as f32;
        ox = 0;
    } else if ox >= img.w {
        scale = (img.w - 1 - fx) as f32 / (ox - fx) as f32;
        ox = img.w - 1;
    }
    let mut oy = (fy as f32 - (to.1 - fy) as f32 * scale) as i32;
    scale = 1.0;
    if oy < 0 {
        scale = fy as f32 / (fy - oy) as f32;
        oy = 0;
    } else if oy >= img.h {
        scale = (img.h - 1 - fy) as f32 / (oy - fy) as f32;
        oy = img.h - 1;
    }
    ox = (fx as f32 + (ox - fx) as f32 * scale) as i32;
    result += run_bwb(img, from, (ox, oy));
    result - 1.0
}

fn module_size_one_way(img: &Image<'_>, a: Point, b: Point) -> f32 {
    let pa = (a.x as i32, a.y as i32);
    let pb = (b.x as i32, b.y as i32);
    let e1 = run_both_ways(img, pa, pb);
    let e2 = run_both_ways(img, pb, pa);
    match (e1.is_nan(), e2.is_nan()) {
        (true, _) => e2 / 7.0,
        (_, true) => e1 / 7.0,
        _ => (e1 + e2) / 14.0,
    }
}

// ---------------------------------------------------------------------------------------------
// Alignment pattern

#[derive(Clone, Copy, Default)]
struct Align {
    p: Point,
    size: f32,
}

fn find_alignment(img: &Image<'_>, ms: f32, est: (i32, i32), factor: f32) -> Option<Point> {
    let allowance = (factor * ms) as i32;
    let left = est.0.saturating_sub(allowance).max(0);
    let right = est.0.saturating_add(allowance).min(img.w - 1);
    let top = est.1.saturating_sub(allowance).max(0);
    let bottom = est.1.saturating_add(allowance).min(img.h - 1);
    if ((right - left) as f32) < ms * 3.0 || ((bottom - top) as f32) < ms * 3.0 {
        return None;
    }
    let (width, height) = (right - left, bottom - top);
    let max_j = left + width;
    let middle = top + height / 2;
    let mut cands = [Align::default(); 8];
    let mut ncands = 0;
    let fits = |c: &[i32; 3]| c.iter().all(|&v| (ms - v as f32).abs() < ms / 2.0);
    for g in 0..height {
        let half = (g + 1) / 2;
        let i = if g % 2 == 0 {
            middle + half
        } else {
            middle - half
        };
        let mut j = img.next(left, i, max_j, true);
        if j >= max_j {
            continue;
        }
        j = img.next(j, i, max_j, false);
        if j >= max_j {
            continue;
        }
        let mut c = [0i32; 3];
        let next = img.next(j, i, max_j, true);
        c[0] = next - j;
        j = next;
        while j < max_j {
            let next = img.next(j, i, max_j, false);
            c[1] = next - j;
            j = next;
            if j >= max_j {
                break;
            }
            let next = img.next(j, i, max_j, true);
            c[2] = next - j;
            j = next;
            if fits(&c) {
                let total = c[0] + c[1] + c[2];
                let cx = (j - c[2]) as f32 - c[1] as f32 / 2.0;
                if let Some(cy) = align_vertical(img, i, cx as i32, 2 * c[1], total, &fits) {
                    let size = total as f32 / 3.0;
                    for e in &cands[..ncands] {
                        if (cy - e.p.y).abs() <= size && (cx - e.p.x).abs() <= size {
                            let diff = (size - e.size).abs();
                            if diff <= 1.0 || diff <= e.size {
                                return Some(Point {
                                    x: (e.p.x + cx) / 2.0,
                                    y: (e.p.y + cy) / 2.0,
                                });
                            }
                        }
                    }
                    if ncands < cands.len() {
                        cands[ncands] = Align {
                            p: Point { x: cx, y: cy },
                            size,
                        };
                        ncands += 1;
                    }
                }
            }
            c[0] = c[2];
        }
    }
    (ncands > 0).then_some(cands[0].p)
}

fn align_vertical(
    img: &Image<'_>,
    start: i32,
    col: i32,
    max_count: i32,
    total: i32,
    fits: &impl Fn(&[i32; 3]) -> bool,
) -> Option<f32> {
    let mut c = [0i32; 3];
    let mut i = start;
    while i >= 0 && img.get(col, i) && c[1] <= max_count {
        c[1] += 1;
        i -= 1;
    }
    if i < 0 || c[1] > max_count {
        return None;
    }
    while i >= 0 && !img.get(col, i) && c[0] <= max_count {
        c[0] += 1;
        i -= 1;
    }
    if c[0] > max_count {
        return None;
    }
    i = start + 1;
    while i < img.h && img.get(col, i) && c[1] <= max_count {
        c[1] += 1;
        i += 1;
    }
    if i == img.h || c[1] > max_count {
        return None;
    }
    while i < img.h && !img.get(col, i) && c[2] <= max_count {
        c[2] += 1;
        i += 1;
    }
    if c[2] > max_count {
        return None;
    }
    let sum = c[0] + c[1] + c[2];
    if 5 * (sum - total).abs() >= 2 * total {
        return None;
    }
    fits(&c).then_some((i - c[2]) as f32 - c[1] as f32 / 2.0)
}

// ---------------------------------------------------------------------------------------------
// Detection

pub(super) struct Detected<'a> {
    pub grid: BitMatrix<'a>,
    /// Top-left, top-right, bottom-right, bottom-left of the symbol in image pixels.
    pub corners: [(f32, f32); 4],
}

/// Samples the module grid of the symbol whose finder centres are `p`. `None` if the geometry
/// does not give a QR Code grid.
pub(super) fn detect<'a>(
    img: &Image<'_>,
    budget: &'a Budget,
    p: [Point; 3],
) -> Result<Option<Detected<'a>>, Error> {
    let (bl, tl, tr) = order(p);
    let ms = (module_size_one_way(img, tl, tr) + module_size_one_way(img, tl, bl)) / 2.0;
    if ms.is_nan() || ms < 1.0 {
        return Ok(None);
    }
    let round = |v: f32| (v + 0.5).floor();
    let raw = (round(dist(tl, tr) / ms) + round(dist(tl, bl) / ms)) / 2.0;
    if !(0.0..=400.0).contains(&raw) {
        return Ok(None);
    }
    // Integer halving as in ZXing, then the nearest 4k + 1.
    let mut dim = (round(dist(tl, tr) / ms) as i32 + round(dist(tl, bl) / ms) as i32) / 2 + 7;
    match dim & 3 {
        0 => dim += 1,
        2 => dim -= 1,
        3 => dim -= 2,
        _ => {}
    }
    println!("  dbg ms {ms} dim {dim}"); // DEBUG
    let Some(version) = usize::try_from(dim - 17)
        .ok()
        .and_then(|d| Version::get(d / 4))
    else {
        return Ok(None);
    };
    let dimf = dim as f32;

    let mut align = None;
    if !version.align.is_empty() {
        let br = Point {
            x: tr.x - tl.x + bl.x,
            y: tr.y - tl.y + bl.y,
        };
        let k = 1.0 - 3.0 / (dimf - 7.0);
        let est = (
            (tl.x + k * (br.x - tl.x)) as i32,
            (tl.y + k * (br.y - tl.y)) as i32,
        );
        align = [4.0, 8.0, 16.0]
            .into_iter()
            .find_map(|f| find_alignment(img, ms, est, f));
    }

    println!("  dbg align {align:?}"); // DEBUG
    let m = dimf - 3.5;
    let (src_br, dst_br) = match align {
        Some(a) => (
            Point {
                x: m - 3.0,
                y: m - 3.0,
            },
            a,
        ),
        None => (
            Point { x: m, y: m },
            Point {
                x: tr.x - tl.x + bl.x,
                y: tr.y - tl.y + bl.y,
            },
        ),
    };
    let t = Transform::quad_to_quad(
        [
            Point { x: 3.5, y: 3.5 },
            Point { x: m, y: 3.5 },
            src_br,
            Point { x: 3.5, y: m },
        ],
        [tl, tr, dst_br, bl],
    );

    let n = version.dimension();
    let mut grid = BitMatrix::new(budget, n, n)?;
    for y in 0..n {
        for x in 0..n {
            let q = t.map(x as f32 + 0.5, y as f32 + 0.5);
            if !q.x.is_finite() || !q.y.is_finite() {
                return Ok(None);
            }
            let (ix, iy) = (q.x as i32, q.y as i32);
            if !(-1..=img.w).contains(&ix) || !(-1..=img.h).contains(&iy) {
                return Ok(None);
            }
            if img.get(ix.clamp(0, img.w - 1), iy.clamp(0, img.h - 1)) {
                grid.set(x, y);
            }
        }
    }
    let corner = |x: f32, y: f32| {
        let q = t.map(x, y);
        (q.x, q.y)
    };
    let corners = [
        corner(0.0, 0.0),
        corner(dimf, 0.0),
        corner(dimf, dimf),
        corner(0.0, dimf),
    ];
    Ok(Some(Detected { grid, corners }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transform_maps_corners() {
        let from = [
            Point { x: 0.0, y: 0.0 },
            Point { x: 10.0, y: 0.0 },
            Point { x: 10.0, y: 10.0 },
            Point { x: 0.0, y: 10.0 },
        ];
        let to = [
            Point { x: 5.0, y: 7.0 },
            Point { x: 40.0, y: 9.0 },
            Point { x: 44.0, y: 50.0 },
            Point { x: 2.0, y: 41.0 },
        ];
        let t = Transform::quad_to_quad(from, to);
        for (a, b) in from.iter().zip(&to) {
            let q = t.map(a.x, a.y);
            assert!(
                (q.x - b.x).abs() < 1e-3 && (q.y - b.y).abs() < 1e-3,
                "{q:?} {b:?}"
            );
        }
    }

    #[test]
    fn order_finds_top_left_and_orientation() {
        let tl = Point { x: 10.0, y: 10.0 };
        let tr = Point { x: 50.0, y: 12.0 };
        let bl = Point { x: 8.0, y: 50.0 };
        for p in [[tl, tr, bl], [tr, bl, tl], [bl, tl, tr], [tr, tl, bl]] {
            assert_eq!(order(p), (bl, tl, tr));
        }
    }
}
