use std::f64::consts::TAU;

use cut_ir::{BBox, Pt, Segment};
use rstar::{PointDistance, RTreeObject, AABB};

const BULGE_LINEAR_EPS: f64 = 1e-12;
const CHORD_ZERO_EPS: f64 = 1e-12;

/// Indexed reference to a single active, non-zero geometric segment in a `CutDocument`.
#[derive(Debug, Clone)]
pub(crate) struct SegmentRef {
    pub id: usize,
    pub contour_idx: usize,
    pub seg_idx_in_contour: usize,
    pub entity_id: u32,
    pub layer_index: u16,
    pub segment: Segment,
    pub bbox: BBox,
    pub pad: f64,
}

impl RTreeObject for SegmentRef {
    type Envelope = AABB<[f64; 2]>;

    fn envelope(&self) -> Self::Envelope {
        let p = self.pad.max(0.0);
        AABB::from_corners(
            [self.bbox.min_x - p, self.bbox.min_y - p],
            [self.bbox.max_x + p, self.bbox.max_y + p],
        )
    }
}

/// Indexed reference to an open contour endpoint used for watertight loop stitching and micro-gap checks.
#[derive(Debug, Clone, Copy)]
pub(crate) struct EndpointRef {
    pub id: usize,
    pub contour_idx: usize,
    pub entity_id: u32,
    pub layer_index: u16,
    pub point: Pt,
}

impl RTreeObject for EndpointRef {
    type Envelope = AABB<[f64; 2]>;

    fn envelope(&self) -> Self::Envelope {
        AABB::from_point([self.point.x, self.point.y])
    }
}

impl PointDistance for EndpointRef {
    fn distance_2(&self, point: &[f64; 2]) -> f64 {
        let dx = self.point.x - point[0];
        let dy = self.point.y - point[1];
        dx * dx + dy * dy
    }
}

/// Exact circle parameters decoded from a `Segment::Arc { start, end, bulge }`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ArcCircle {
    pub center: Pt,
    pub radius: f64,
    pub start_angle: f64,
    pub sweep: f64,
}

impl ArcCircle {
    /// Decodes exact center, radius, starting angle, and signed sweep angle from bulge form.
    /// Returns `None` if `bulge` is near-linear or endpoints are degenerate/non-finite.
    pub fn from_bulge(start: Pt, end: Pt, bulge: f64) -> Option<Self> {
        if !bulge.is_finite() || bulge.abs() < BULGE_LINEAR_EPS {
            return None;
        }
        let dx = end.x - start.x;
        let dy = end.y - start.y;
        let chord = dx.hypot(dy);
        if !chord.is_finite() || chord < CHORD_ZERO_EPS {
            return None;
        }

        let abs_b = bulge.abs();
        let radius = chord * (1.0 + abs_b * abs_b) / (4.0 * abs_b);
        if !radius.is_finite() || radius <= CHORD_ZERO_EPS {
            return None;
        }
        let sweep = 4.0 * bulge.atan();

        let k = (1.0 - bulge * bulge) / (4.0 * bulge);
        let mx = 0.5 * (start.x + end.x);
        let my = 0.5 * (start.y + end.y);
        let center = Pt::new(mx - dy * k, my + dx * k);
        if !center.is_finite() {
            return None;
        }

        let start_angle = (start.y - center.y).atan2(start.x - center.x);
        Some(Self {
            center,
            radius,
            start_angle,
            sweep,
        })
    }

    /// Returns `true` if `angle` lies within this arc's angular sweep (allowing `tol_rad` slack at ends).
    pub fn contains_angle(&self, angle: f64, tol_rad: f64) -> bool {
        let tol = tol_rad.max(0.0);
        if self.sweep > 0.0 {
            let delta = (angle - self.start_angle).rem_euclid(TAU);
            delta <= self.sweep + tol || (TAU - delta) <= tol
        } else {
            let delta = (self.start_angle - angle).rem_euclid(TAU);
            delta <= -self.sweep + tol || (TAU - delta) <= tol
        }
    }

    /// Evaluates the point on this circle at `angle` (radians).
    pub fn point_at_angle(&self, angle: f64) -> Pt {
        Pt::new(
            self.center.x + self.radius * angle.cos(),
            self.center.y + self.radius * angle.sin(),
        )
    }

    /// Returns the normalized parameter `t in [0.0, 1.0]` corresponding to `angle` along this arc.
    pub fn param_for_angle(&self, angle: f64) -> f64 {
        let abs_sweep = self.sweep.abs();
        if abs_sweep <= 1e-12 {
            return 0.0;
        }
        let mut delta = if self.sweep > 0.0 {
            (angle - self.start_angle).rem_euclid(TAU)
        } else {
            (self.start_angle - angle).rem_euclid(TAU)
        };
        if delta > abs_sweep && (TAU - delta) < (delta - abs_sweep) {
            delta = 0.0;
        }
        (delta / abs_sweep).clamp(0.0, 1.0)
    }

    /// Computes the exact tight bounding box for the sub-arc spanning normalized parameters `[t0, t1]`.
    pub fn sub_bbox(&self, t0: f64, t1: f64) -> BBox {
        let lo = t0.min(t1).clamp(0.0, 1.0);
        let hi = t0.max(t1).clamp(0.0, 1.0);
        let sub_start = self.start_angle + lo * self.sweep;
        let sub_sweep = (hi - lo) * self.sweep;
        let sub_arc = Self {
            center: self.center,
            radius: self.radius,
            start_angle: sub_start,
            sweep: sub_sweep,
        };
        let mut bbox = BBox::from_points(
            sub_arc.point_at_angle(sub_start),
            sub_arc.point_at_angle(sub_start + sub_sweep),
        );
        const CARDINALS: [f64; 4] = [
            0.0,
            std::f64::consts::FRAC_PI_2,
            std::f64::consts::PI,
            -std::f64::consts::FRAC_PI_2,
        ];
        for card in CARDINALS {
            if sub_arc.contains_angle(card, 0.0) {
                bbox.expand_point(sub_arc.point_at_angle(card));
            }
        }
        bbox
    }

    /// Converts this arc's covered angular set into 1 or 2 non-wrapping CCW intervals in `[0, TAU]`.
    pub fn normalized_ccw_intervals(&self) -> (usize, [(f64, f64); 2]) {
        let (raw_start, abs_sweep) = if self.sweep >= 0.0 {
            (self.start_angle, self.sweep.min(TAU))
        } else {
            (self.start_angle + self.sweep, (-self.sweep).min(TAU))
        };

        let s = raw_start.rem_euclid(TAU);
        let e = s + abs_sweep;
        if e <= TAU {
            (1, [(s, e), (0.0, 0.0)])
        } else {
            let wrap_end = (e - TAU).min(s);
            (2, [(s, TAU), (0.0, wrap_end)])
        }
    }
}

/// Converts four `cut_ir::Pt` control points into a `kurbo::CubicBez`.
pub(crate) fn to_kurbo_cubic(p0: Pt, p1: Pt, p2: Pt, p3: Pt) -> kurbo::CubicBez {
    kurbo::CubicBez::new(
        kurbo::Point::new(p0.x, p0.y),
        kurbo::Point::new(p1.x, p1.y),
        kurbo::Point::new(p2.x, p2.y),
        kurbo::Point::new(p3.x, p3.y),
    )
}

/// Returns `true` if two bounding boxes overlap or touch within `tol`.
pub(crate) fn bboxes_overlap(a: &BBox, b: &BBox, tol: f64) -> bool {
    a.min_x <= b.max_x + tol
        && a.max_x + tol >= b.min_x
        && a.min_y <= b.max_y + tol
        && a.max_y + tol >= b.min_y
}

/// Euclidean diagonal length of a bounding box.
pub(crate) fn bbox_diagonal(b: &BBox) -> f64 {
    b.width().hypot(b.height())
}

/// Exact midpoint between two points.
pub(crate) fn midpoint(a: Pt, b: Pt) -> Pt {
    Pt::new(0.5 * (a.x + b.x), 0.5 * (a.y + b.y))
}

/// Returns `true` if all coordinates/parameters of `seg` are finite.
pub(crate) fn is_finite_segment(seg: &Segment) -> bool {
    match *seg {
        Segment::Line { start, end } => start.is_finite() && end.is_finite(),
        Segment::Arc { start, end, bulge } => {
            start.is_finite() && end.is_finite() && bulge.is_finite()
        }
        Segment::CubicBez { p0, p1, p2, p3 } => {
            p0.is_finite() && p1.is_finite() && p2.is_finite() && p3.is_finite()
        }
    }
}
