use std::f64::consts::{FRAC_PI_2, TAU};

use crate::geom::{Pt, Segment};

const BULGE_LINEAR_EPS: f64 = 1e-12;
const CHORD_ZERO_EPS: f64 = 1e-12;
const PLANAR_Z_THRESHOLD: f64 = 0.9999;
const UNIFORM_EPS: f64 = 1e-6;

/// 2D affine transformation matrix:
/// ```text
/// x' = a * x + c * y + tx
/// y' = b * x + d * y + ty
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Affine2D {
    pub a: f64,
    pub b: f64,
    pub c: f64,
    pub d: f64,
    pub tx: f64,
    pub ty: f64,
}

impl Affine2D {
    pub(crate) const fn identity() -> Self {
        Self {
            a: 1.0,
            b: 0.0,
            c: 0.0,
            d: 1.0,
            tx: 0.0,
            ty: 0.0,
        }
    }

    pub(crate) const fn translate(dx: f64, dy: f64) -> Self {
        Self {
            a: 1.0,
            b: 0.0,
            c: 0.0,
            d: 1.0,
            tx: dx,
            ty: dy,
        }
    }

    pub(crate) const fn scale(sx: f64, sy: f64) -> Self {
        Self {
            a: sx,
            b: 0.0,
            c: 0.0,
            d: sy,
            tx: 0.0,
            ty: 0.0,
        }
    }

    pub(crate) fn rotate_deg(deg: f64) -> Self {
        let (sin, cos) = deg.to_radians().sin_cos();
        Self {
            a: cos,
            b: sin,
            c: -sin,
            d: cos,
            tx: 0.0,
            ty: 0.0,
        }
    }

    /// Matrix composition `self * rhs` such that `self.mul(rhs).apply(p) == self.apply(rhs.apply(p))`.
    pub(crate) fn mul(&self, rhs: &Self) -> Self {
        Self {
            a: self.a * rhs.a + self.c * rhs.b,
            b: self.b * rhs.a + self.d * rhs.b,
            c: self.a * rhs.c + self.c * rhs.d,
            d: self.b * rhs.c + self.d * rhs.d,
            tx: self.a * rhs.tx + self.c * rhs.ty + self.tx,
            ty: self.b * rhs.tx + self.d * rhs.ty + self.ty,
        }
    }

    pub(crate) fn apply(&self, p: Pt) -> Pt {
        Pt::new(
            self.a * p.x + self.c * p.y + self.tx,
            self.b * p.x + self.d * p.y + self.ty,
        )
    }

    /// Determinant of the 2x2 linear part (`< 0.0` indicates a mirror / reflection).
    pub(crate) fn det(&self) -> f64 {
        self.a * self.d - self.b * self.c
    }

    /// Returns `true` if all matrix entries are finite.
    pub(crate) fn is_finite(&self) -> bool {
        self.a.is_finite()
            && self.b.is_finite()
            && self.c.is_finite()
            && self.d.is_finite()
            && self.tx.is_finite()
            && self.ty.is_finite()
    }

    /// Returns `true` when this transform is a uniform similarity (uniform scale + rotation +
    /// optional pure reflection, with zero shear or non-uniform scaling).
    pub(crate) fn is_uniform_similarity(&self) -> bool {
        let n0 = self.a.hypot(self.b);
        let n1 = self.c.hypot(self.d);
        let max_n = n0.max(n1);
        if max_n <= 1e-12 {
            return true;
        }
        let dot = self.a * self.c + self.b * self.d;
        (n0 - n1).abs() <= UNIFORM_EPS * max_n.max(1.0)
            && dot.abs() <= UNIFORM_EPS * max_n * max_n
    }
}

/// Classification of an AutoCAD OCS extrusion vector `(210, 220, 230)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum OcsTransform {
    /// Planar XY extrusion (`+Z` identity or `-Z` reflected OCS per Arbitrary Axis Algorithm).
    Planar(Affine2D),
    /// Tilted 3D plane (`|nz| < 0.9999`) that cannot be faithfully squashed into 2D.
    NonPlanar,
}

/// Implements AutoCAD's Arbitrary Axis Algorithm for planar XY extrusion vectors.
///
/// - Default `(0, 0, 1)` (or any unit normal with `nz >= 0.9999`) maps to identity.
/// - Mirrored `(0, 0, -1)` (unit normal with `nz <= -0.9999`) maps OCS `(x, y)` to WCS `(-x, y)`,
///   matching `Ax = Wy × (0, 0, -1) = (-1, 0, 0)` and `Ay = N × Ax = (0, 1, 0)`.
/// - Any tilted normal with `|nz| < 0.9999` returns [`OcsTransform::NonPlanar`].
pub(crate) fn ocs_to_wcs_2d(nx: f64, ny: f64, nz: f64) -> OcsTransform {
    let mag = (nx * nx + ny * ny + nz * nz).sqrt();
    if !mag.is_finite() || mag <= 1e-12 {
        return OcsTransform::Planar(Affine2D::identity());
    }
    let uz = nz / mag;
    if uz.abs() < PLANAR_Z_THRESHOLD {
        OcsTransform::NonPlanar
    } else if uz < 0.0 {
        OcsTransform::Planar(Affine2D::scale(-1.0, 1.0))
    } else {
        OcsTransform::Planar(Affine2D::identity())
    }
}

/// Converts a local circular arc `(center, radius, start_angle, sweep)` into exact cubic Bézier
/// spans (`<= 90°` each) and transforms every control point through `xform`, preserving exact
/// elliptical geometry under non-uniform scaling or shear.
pub(crate) fn arc_to_transformed_cubics(
    center: Pt,
    radius: f64,
    start_angle: f64,
    sweep: f64,
    xform: &Affine2D,
    out: &mut Vec<Segment>,
) {
    if !radius.is_finite() || radius <= 0.0 || !sweep.is_finite() || sweep.abs() <= 1e-12 {
        return;
    }

    let raw_spans = (sweep.abs() / FRAC_PI_2).ceil();
    let span_count = if raw_spans.is_finite() && raw_spans >= 1.0 {
        (raw_spans as usize).clamp(1, 8)
    } else {
        1
    };
    let dtheta = sweep / (span_count as f64);
    let alpha = (4.0 / 3.0) * (dtheta / 4.0).tan();

    for i in 0..span_count {
        let t0 = start_angle + (i as f64) * dtheta;
        let t1 = t0 + dtheta;
        let (s0, c0) = t0.sin_cos();
        let (s1, c1) = t1.sin_cos();

        let lp0 = Pt::new(center.x + radius * c0, center.y + radius * s0);
        let lp3 = Pt::new(center.x + radius * c1, center.y + radius * s1);
        let lp1 = Pt::new(lp0.x - alpha * radius * s0, lp0.y + alpha * radius * c0);
        let lp2 = Pt::new(lp3.x + alpha * radius * s1, lp3.y - alpha * radius * c1);

        out.push(Segment::CubicBez {
            p0: xform.apply(lp0),
            p1: xform.apply(lp1),
            p2: xform.apply(lp2),
            p3: xform.apply(lp3),
        });
    }
}

/// Converts a local DXF `ELLIPSE` (`center`, `major_axis`, `ratio`, `start_param`, `end_param`)
/// into exact `Segment::CubicBez` spans transformed through `xform`.
/// Returns `true` if the ellipse spans a full closed loop.
pub(crate) fn ellipse_to_transformed_cubics(
    center: Pt,
    major_axis: Pt,
    ratio: f64,
    start_param: f64,
    end_param: f64,
    xform: &Affine2D,
    out: &mut Vec<Segment>,
) -> bool {
    let major_len = major_axis.x.hypot(major_axis.y);
    if !major_len.is_finite() || major_len <= 1e-12 || !ratio.is_finite() || ratio.abs() <= 1e-12 {
        return false;
    }

    // Map unit circle (cos t, sin t) into local ellipse coordinates:
    // P(t) = center + cos(t) * major_axis + sin(t) * ratio * rot90(major_axis).
    let minor_axis = Pt::new(-major_axis.y * ratio, major_axis.x * ratio);
    let ellipse_frame = Affine2D {
        a: major_axis.x,
        b: major_axis.y,
        c: minor_axis.x,
        d: minor_axis.y,
        tx: center.x,
        ty: center.y,
    };
    let total = xform.mul(&ellipse_frame);

    let raw_delta = end_param - start_param;
    let (sweep, closed) = if raw_delta.abs() <= 1e-9 || raw_delta.abs() >= TAU - 1e-7 {
        (TAU, true)
    } else {
        let mut s = raw_delta.rem_euclid(TAU);
        if s <= 1e-9 || s >= TAU - 1e-7 {
            (TAU, true)
        } else {
            if s < 0.0 {
                s += TAU;
            }
            (s, false)
        }
    };

    arc_to_transformed_cubics(Pt::new(0.0, 0.0), 1.0, start_param, sweep, &total, out);
    closed
}

/// Transforms a local `Segment` through `xform` into `out`:
/// - Under uniform similarity (including pure mirror / reflection), `Segment::Arc` stays an exact
///   `Segment::Arc` with `bulge` negated whenever `xform.det() < 0.0`.
/// - Under non-uniform scale or shear, `Segment::Arc` is converted to exact elliptical-arc
///   `Segment::CubicBez` spans with zero polyline flattening.
pub(crate) fn transform_segment(seg: Segment, xform: &Affine2D, out: &mut Vec<Segment>) {
    match seg {
        Segment::Line { start, end } => {
            out.push(Segment::Line {
                start: xform.apply(start),
                end: xform.apply(end),
            });
        }
        Segment::CubicBez { p0, p1, p2, p3 } => {
            out.push(Segment::CubicBez {
                p0: xform.apply(p0),
                p1: xform.apply(p1),
                p2: xform.apply(p2),
                p3: xform.apply(p3),
            });
        }
        Segment::Arc { start, end, bulge } => {
            if !bulge.is_finite() || bulge.abs() < BULGE_LINEAR_EPS {
                out.push(Segment::Line {
                    start: xform.apply(start),
                    end: xform.apply(end),
                });
                return;
            }

            if xform.is_uniform_similarity() {
                let signed_bulge = if xform.det() < 0.0 { -bulge } else { bulge };
                out.push(Segment::Arc {
                    start: xform.apply(start),
                    end: xform.apply(end),
                    bulge: signed_bulge,
                });
            } else if let Some((center, radius, start_angle, sweep)) =
                bulge_to_circle_params(start, end, bulge)
            {
                arc_to_transformed_cubics(center, radius, start_angle, sweep, xform, out);
            } else {
                out.push(Segment::Line {
                    start: xform.apply(start),
                    end: xform.apply(end),
                });
            }
        }
    }
}

fn bulge_to_circle_params(start: Pt, end: Pt, bulge: f64) -> Option<(Pt, f64, f64, f64)> {
    let dx = end.x - start.x;
    let dy = end.y - start.y;
    let chord = dx.hypot(dy);
    if !chord.is_finite() || chord < CHORD_ZERO_EPS {
        return None;
    }

    let abs_b = bulge.abs();
    let radius = chord * (1.0 + abs_b * abs_b) / (4.0 * abs_b);
    let sweep = 4.0 * bulge.atan();
    let k = (1.0 - bulge * bulge) / (4.0 * bulge);
    let center = Pt::new(0.5 * (start.x + end.x) - dy * k, 0.5 * (start.y + end.y) + dx * k);
    let start_angle = (start.y - center.y).atan2(start.x - center.x);
    Some((center, radius, start_angle, sweep))
}
