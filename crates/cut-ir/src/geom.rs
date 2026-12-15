use std::f64::consts::{FRAC_PI_2, PI, TAU};

use kurbo::{ParamCurve, ParamCurveArclen, ParamCurveExtrema};

use crate::model::SourceProvenance;

const BULGE_LINEAR_EPS: f64 = 1e-12;
const CHORD_ZERO_EPS: f64 = 1e-12;
const CUBIC_ARCLEN_ACCURACY_MM: f64 = 1e-5;
const WINDING_AREA_EPS: f64 = 1e-9;

/// A 2D point in canonical world millimeters (once document units are normalized).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Pt {
    pub x: f64,
    pub y: f64,
}

impl Pt {
    /// Creates a new 2D point.
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    /// Euclidean distance between `self` and `other`.
    pub fn distance_to(self, other: Self) -> f64 {
        (other.x - self.x).hypot(other.y - self.y)
    }

    /// Returns `true` if both coordinates are finite (`!NaN` and `!Inf`).
    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite()
    }
}

/// Axis-aligned bounding box in 2D world millimeters.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct BBox {
    pub min_x: f64,
    pub min_y: f64,
    pub max_x: f64,
    pub max_y: f64,
}

impl BBox {
    /// Creates a degenerate bounding box enclosing a single point.
    pub const fn from_point(p: Pt) -> Self {
        Self {
            min_x: p.x,
            min_y: p.y,
            max_x: p.x,
            max_y: p.y,
        }
    }

    /// Creates the tight bounding box enclosing two points.
    pub fn from_points(a: Pt, b: Pt) -> Self {
        Self {
            min_x: a.x.min(b.x),
            min_y: a.y.min(b.y),
            max_x: a.x.max(b.x),
            max_y: a.y.max(b.y),
        }
    }

    /// Expands this bounding box to enclose `p`.
    pub fn expand_point(&mut self, p: Pt) {
        if p.x < self.min_x {
            self.min_x = p.x;
        }
        if p.y < self.min_y {
            self.min_y = p.y;
        }
        if p.x > self.max_x {
            self.max_x = p.x;
        }
        if p.y > self.max_y {
            self.max_y = p.y;
        }
    }

    /// Expands this bounding box to enclose `other`.
    pub fn expand_bbox(&mut self, other: &Self) {
        if other.min_x < self.min_x {
            self.min_x = other.min_x;
        }
        if other.min_y < self.min_y {
            self.min_y = other.min_y;
        }
        if other.max_x > self.max_x {
            self.max_x = other.max_x;
        }
        if other.max_y > self.max_y {
            self.max_y = other.max_y;
        }
    }

    /// Returns a new bounding box equal to the union of `self` and `other`.
    pub fn union(&self, other: &Self) -> Self {
        Self {
            min_x: self.min_x.min(other.min_x),
            min_y: self.min_y.min(other.min_y),
            max_x: self.max_x.max(other.max_x),
            max_y: self.max_y.max(other.max_y),
        }
    }

    /// Width of the bounding box (`max_x - min_x`).
    pub fn width(&self) -> f64 {
        (self.max_x - self.min_x).max(0.0)
    }

    /// Height of the bounding box (`max_y - min_y`).
    pub fn height(&self) -> f64 {
        (self.max_y - self.min_y).max(0.0)
    }

    /// Geometric center of the bounding box.
    pub fn center(&self) -> Pt {
        Pt {
            x: 0.5 * (self.min_x + self.max_x),
            y: 0.5 * (self.min_y + self.max_y),
        }
    }
}

/// Exact geometric curve primitive retained without destructive polyline flattening.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Segment {
    Line {
        start: Pt,
        end: Pt,
    },
    /// Circular arc defined by endpoints and DXF-style `bulge = tan(sweep_angle / 4.0)`.
    /// Positive `bulge` sweeps counter-clockwise (CCW); negative `bulge` sweeps clockwise (CW).
    /// Values with `|bulge| < 1e-12` are treated as a straight chord.
    Arc {
        start: Pt,
        end: Pt,
        bulge: f64,
    },
    CubicBez {
        p0: Pt,
        p1: Pt,
        p2: Pt,
        p3: Pt,
    },
}

/// Geometric circular-arc parameters derived from a DXF-style bulge arc `(start, end, bulge)`.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ArcParams {
    pub center: Pt,
    pub radius: f64,
    pub start_angle: f64,
    pub sweep: f64,
}

/// Computes circular-arc center, radius, start angle (radians), and signed sweep angle (radians)
/// from endpoints and DXF-style `bulge = tan(sweep / 4)`. Returns `None` for straight or
/// zero-length chords.
pub fn compute_arc_params(start: Pt, end: Pt, bulge: f64) -> Option<ArcParams> {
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
    let sweep = 4.0 * bulge.atan();

    // Signed apothem ratio along the left unit normal (-dy/chord, dx/chord).
    // Note: `chord` cancels cleanly out of `(chord / 2) * cot(sweep / 2) * (1 / chord)`.
    let k = (1.0 - bulge * bulge) / (4.0 * bulge);
    let mx = 0.5 * (start.x + end.x);
    let my = 0.5 * (start.y + end.y);
    let center = Pt {
        x: mx - dy * k,
        y: my + dx * k,
    };

    let start_angle = (start.y - center.y).atan2(start.x - center.x);
    Some(ArcParams {
        center,
        radius,
        start_angle,
        sweep,
    })
}

fn angle_within_sweep(angle: f64, start_angle: f64, sweep: f64) -> bool {
    if sweep > 0.0 {
        let delta = (angle - start_angle).rem_euclid(TAU);
        delta <= sweep
    } else {
        let delta = (start_angle - angle).rem_euclid(TAU);
        delta <= -sweep
    }
}

fn to_kurbo_cubic(p0: Pt, p1: Pt, p2: Pt, p3: Pt) -> kurbo::CubicBez {
    kurbo::CubicBez::new(
        kurbo::Point::new(p0.x, p0.y),
        kurbo::Point::new(p1.x, p1.y),
        kurbo::Point::new(p2.x, p2.y),
        kurbo::Point::new(p3.x, p3.y),
    )
}

impl Segment {
    /// Starting endpoint of this segment.
    pub fn start(&self) -> Pt {
        match *self {
            Self::Line { start, .. } | Self::Arc { start, .. } => start,
            Self::CubicBez { p0, .. } => p0,
        }
    }

    /// Ending endpoint of this segment.
    pub fn end(&self) -> Pt {
        match *self {
            Self::Line { end, .. } | Self::Arc { end, .. } => end,
            Self::CubicBez { p3, .. } => p3,
        }
    }

    /// Exact tight axis-aligned bounding box of this segment.
    pub fn bbox(&self) -> BBox {
        match *self {
            Self::Line { start, end } => BBox::from_points(start, end),
            Self::Arc { start, end, bulge } => {
                let mut bbox = BBox::from_points(start, end);
                let Some(params) = compute_arc_params(start, end, bulge) else {
                    return bbox;
                };

                const CARDINALS: [f64; 4] = [0.0, FRAC_PI_2, PI, -FRAC_PI_2];
                for card in CARDINALS {
                    if angle_within_sweep(card, params.start_angle, params.sweep) {
                        bbox.expand_point(Pt {
                            x: params.center.x + params.radius * card.cos(),
                            y: params.center.y + params.radius * card.sin(),
                        });
                    }
                }
                bbox
            }
            Self::CubicBez { p0, p1, p2, p3 } => {
                let cb = to_kurbo_cubic(p0, p1, p2, p3);
                let rect = cb.bounding_box();
                BBox {
                    min_x: rect.x0,
                    min_y: rect.y0,
                    max_x: rect.x1,
                    max_y: rect.y1,
                }
            }
        }
    }

    /// Exact arc length of this segment in world units (mm).
    pub fn length(&self) -> f64 {
        match *self {
            Self::Line { start, end } => start.distance_to(end),
            Self::Arc { start, end, bulge } => match compute_arc_params(start, end, bulge) {
                Some(params) => params.radius * params.sweep.abs(),
                None => start.distance_to(end),
            },
            Self::CubicBez { p0, p1, p2, p3 } => {
                let cb = to_kurbo_cubic(p0, p1, p2, p3);
                cb.arclen(CUBIC_ARCLEN_ACCURACY_MM)
            }
        }
    }

    /// Returns `true` if the segment's total arc length is less than or equal to `tol`.
    pub fn is_zero_length(&self, tol: f64) -> bool {
        let limit = tol.max(0.0);
        self.length() <= limit
    }

    /// Evaluates the point along this segment at normalized parameter `t` (clamped to `0.0..=1.0`).
    pub fn point_at(&self, t: f64) -> Pt {
        let tc = if t.is_finite() {
            t.clamp(0.0, 1.0)
        } else {
            0.0
        };
        match *self {
            Self::Line { start, end } => Pt {
                x: start.x + (end.x - start.x) * tc,
                y: start.y + (end.y - start.y) * tc,
            },
            Self::Arc { start, end, bulge } => match compute_arc_params(start, end, bulge) {
                Some(params) => {
                    let angle = params.start_angle + tc * params.sweep;
                    Pt {
                        x: params.center.x + params.radius * angle.cos(),
                        y: params.center.y + params.radius * angle.sin(),
                    }
                }
                None => Pt {
                    x: start.x + (end.x - start.x) * tc,
                    y: start.y + (end.y - start.y) * tc,
                },
            },
            Self::CubicBez { p0, p1, p2, p3 } => {
                let cb = to_kurbo_cubic(p0, p1, p2, p3);
                let pt = cb.eval(tc);
                Pt { x: pt.x, y: pt.y }
            }
        }
    }

    /// Exact Green's theorem contribution `0.5 * integral(x dy - y dx)` along this segment.
    /// Summing around a closed contour yields positive area for CCW winding and negative for CW.
    pub(crate) fn green_area_contribution(&self) -> f64 {
        match *self {
            Self::Line { start, end } => 0.5 * (start.x * end.y - end.x * start.y),
            Self::Arc { start, end, bulge } => {
                let chord_area = 0.5 * (start.x * end.y - end.x * start.y);
                match compute_arc_params(start, end, bulge) {
                    Some(params) => {
                        let cap_area =
                            0.5 * params.radius * params.radius * (params.sweep - params.sweep.sin());
                        chord_area + cap_area
                    }
                    None => chord_area,
                }
            }
            Self::CubicBez { p0, p1, p2, p3 } => {
                let cross = |a: Pt, b: Pt| a.x * b.y - a.y * b.x;
                (6.0 * cross(p0, p1)
                    + 3.0 * cross(p0, p2)
                    + cross(p0, p3)
                    + 3.0 * cross(p1, p2)
                    + 3.0 * cross(p1, p3)
                    + 6.0 * cross(p2, p3))
                    / 20.0
            }
        }
    }
}

/// Topological closure classification for a contour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum ContourState {
    Closed,
    Open,
    OpenSharedEdge,
}

/// Orientation of a closed contour in Cartesian `(x right, y up)` coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Winding {
    Ccw,
    Cw,
    Degenerate,
}

/// A single continuous sequence of exact curve segments belonging to one layer and source entity.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Contour {
    pub id: u32,
    pub layer_index: u16,
    pub segments: Vec<Segment>,
    pub closed: bool,
    pub state: ContourState,
    pub provenance: SourceProvenance,
}

impl Contour {
    /// Tight axis-aligned bounding box of all segments in this contour, or `None` if empty.
    pub fn bbox(&self) -> Option<BBox> {
        let mut iter = self.segments.iter();
        let first = iter.next()?;
        let mut acc = first.bbox();
        for seg in iter {
            acc.expand_bbox(&seg.bbox());
        }
        Some(acc)
    }

    /// Total arc length of all segments in this contour in world millimeters.
    pub fn length(&self) -> f64 {
        self.segments.iter().map(Segment::length).sum()
    }

    /// Exact signed area via Green's theorem.
    /// Positive for CCW contours, negative for CW contours, and `0.0` for empty contours.
    /// If the final endpoint does not meet the initial start point, includes the closing chord.
    pub fn signed_area(&self) -> f64 {
        let (Some(first), Some(last)) = (self.segments.first(), self.segments.last()) else {
            return 0.0;
        };

        let mut area: f64 = self
            .segments
            .iter()
            .map(Segment::green_area_contribution)
            .sum();

        let start = first.start();
        let end = last.end();
        if end.distance_to(start) > CHORD_ZERO_EPS {
            area += 0.5 * (end.x * start.y - start.x * end.y);
        }
        area
    }

    /// Winding direction of this contour (`Ccw`, `Cw`, or `Degenerate`).
    /// Returns `Winding::Degenerate` for open contours or contours with near-zero signed area.
    pub fn winding(&self) -> Winding {
        if !self.closed || self.segments.is_empty() {
            return Winding::Degenerate;
        }
        let area = self.signed_area();
        if !area.is_finite() || area.abs() <= WINDING_AREA_EPS {
            Winding::Degenerate
        } else if area > 0.0 {
            Winding::Ccw
        } else {
            Winding::Cw
        }
    }
}
