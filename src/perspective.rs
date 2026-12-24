//! The projective transform both detectors sample grids with, ZXing's `PerspectiveTransform`.

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Point {
    pub x: f32,
    pub y: f32,
}

/// A projective map from the unit square, ZXing `PerspectiveTransform`.
#[derive(Clone, Copy)]
pub(crate) struct Transform {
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

    /// Maps quadrilateral `from` onto quadrilateral `to`.
    pub(crate) fn quad_to_quad(from: [Point; 4], to: [Point; 4]) -> Transform {
        Transform::square_to_quad(to).times(Transform::square_to_quad(from).adjoint())
    }

    pub(crate) fn apply(&self, x: f32, y: f32) -> Point {
        let [a11, a21, a31, a12, a22, a32, a13, a23, a33] = self.a;
        let den = a13 * x + a23 * y + a33;
        Point {
            x: (a11 * x + a21 * y + a31) / den,
            y: (a12 * x + a22 * y + a32) / den,
        }
    }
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
            let q = t.apply(a.x, a.y);
            assert!(
                (q.x - b.x).abs() < 1e-3 && (q.y - b.y).abs() < 1e-3,
                "{q:?} {b:?}"
            );
        }
    }
}
