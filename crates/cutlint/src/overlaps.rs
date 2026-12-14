use std::collections::HashSet;

use cut_ir::{DefectCode, Finding, Pt, Segment, Severity};
use kurbo::{ParamCurve, ParamCurveNearest};
use rstar::{RTree, RTreeObject};

use crate::index::{to_kurbo_cubic, ArcCircle, SegmentRef};
use crate::{FindingCollector, LintConfig};

const LINE_PARALLEL_CROSS_TOL: f64 = 0.01;
const CUBIC_NEAREST_ACCURACY: f64 = 1e-5;
const CUBIC_OVERLAP_SAMPLES: usize = 7;

struct OverlapMatch {
    code: DefectCode,
    pin: Pt,
    overlap_len_mm: f64,
}

/// Detects duplicate and partial overlaps among active same-layer segments using `tree` broad-phase
/// pruning. Returns the set of overlapping `(min_id, max_id)` pairs so downstream intersection checks
/// do not double-report overlapping curves as crossings.
pub(crate) fn check_overlaps(
    segments: &[SegmentRef],
    tree: &RTree<SegmentRef>,
    cfg: &LintConfig,
    collector: &mut FindingCollector,
) -> HashSet<(usize, usize)> {
    let mut overlap_pairs: HashSet<(usize, usize)> = HashSet::new();

    for a in segments {
        for b in tree.locate_in_envelope_intersecting(a.envelope()) {
            if a.id >= b.id || a.layer_index != b.layer_index {
                continue;
            }
            if let Some(hit) = detect_segment_overlap(a, b, cfg) {
                overlap_pairs.insert((a.id, b.id));
                let label = if hit.code == DefectCode::DuplicateOverlap {
                    "Duplicate overlapping"
                } else {
                    "Partially overlapping"
                };
                collector.push(Finding {
                    code: hit.code,
                    severity: Severity::Fail,
                    message: format!(
                        "{label} cut segments ({:.3} mm overlap on layer {})",
                        hit.overlap_len_mm, a.layer_index
                    ),
                    pin: Some(hit.pin),
                    entity_id: Some(a.entity_id),
                    layer_index: Some(a.layer_index),
                    extent_mm: Some(hit.overlap_len_mm),
                });
            }
        }
    }

    overlap_pairs
}

fn detect_segment_overlap(
    a: &SegmentRef,
    b: &SegmentRef,
    cfg: &LintConfig,
) -> Option<OverlapMatch> {
    match (a.segment, b.segment) {
        (
            Segment::Line {
                start: a0,
                end: a1,
            },
            Segment::Line {
                start: b0,
                end: b1,
            },
        ) => overlap_line_line(a0, a1, b0, b1, cfg),
        (
            Segment::Arc {
                start: a0,
                end: a1,
                bulge: ab,
            },
            Segment::Arc {
                start: b0,
                end: b1,
                bulge: bb,
            },
        ) => overlap_arc_arc((a0, a1, ab), (b0, b1, bb), cfg),
        (
            Segment::CubicBez {
                p0: a0,
                p1: a1,
                p2: a2,
                p3: a3,
            },
            Segment::CubicBez {
                p0: b0,
                p1: b1,
                p2: b2,
                p3: b3,
            },
        ) => overlap_cubic_cubic(
            &a.segment,
            &b.segment,
            (a0, a1, a2, a3),
            (b0, b1, b2, b3),
            cfg,
        ),
        _ => None,
    }
}

fn overlap_line_line(a0: Pt, a1: Pt, b0: Pt, b1: Pt, cfg: &LintConfig) -> Option<OverlapMatch> {
    let ax = a1.x - a0.x;
    let ay = a1.y - a0.y;
    let len_a = ax.hypot(ay);

    let bx = b1.x - b0.x;
    let by = b1.y - b0.y;
    let len_b = bx.hypot(by);

    if len_a <= 1e-12 || len_b <= 1e-12 {
        return None;
    }

    let uax = ax / len_a;
    let uay = ay / len_a;
    let ubx = bx / len_b;
    let uby = by / len_b;

    let cross = (uax * uby - uay * ubx).abs();
    if cross > LINE_PARALLEL_CROSS_TOL {
        return None;
    }

    let tol = cfg.overlap_tol_mm.max(0.0);
    let min_len = cfg.min_overlap_len_mm.max(0.0);

    // Project segment B onto ray (a0, ua) to find overlapping 1D interval [lo, hi].
    let t0 = (b0.x - a0.x) * uax + (b0.y - a0.y) * uay;
    let t1 = (b1.x - a0.x) * uax + (b1.y - a0.y) * uay;
    let lo = 0.0_f64.max(t0.min(t1));
    let hi = len_a.min(t0.max(t1));
    let overlap_len = hi - lo;

    if !overlap_len.is_finite() || overlap_len < min_len {
        return None;
    }

    // Verify perpendicular distance to line B at both ends of the overlapping span.
    // By linearity, if both ends lie within `tol` of line B, the entire overlap span does.
    let pa_lo_x = a0.x + uax * lo;
    let pa_lo_y = a0.y + uay * lo;
    let pa_hi_x = a0.x + uax * hi;
    let pa_hi_y = a0.y + uay * hi;

    let perp_lo = ((pa_lo_x - b0.x) * uby - (pa_lo_y - b0.y) * ubx).abs();
    let perp_hi = ((pa_hi_x - b0.x) * uby - (pa_hi_y - b0.y) * ubx).abs();
    if perp_lo > tol || perp_hi > tol {
        return None;
    }

    let full_tol = 2.0 * tol;
    let is_full = (overlap_len - len_a).abs() <= full_tol && (overlap_len - len_b).abs() <= full_tol;
    let code = if is_full {
        DefectCode::DuplicateOverlap
    } else {
        DefectCode::PartialOverlap
    };

    let mid_t = 0.5 * (lo + hi);
    let pin = Pt::new(a0.x + uax * mid_t, a0.y + uay * mid_t);
    Some(OverlapMatch {
        code,
        pin,
        overlap_len_mm: overlap_len,
    })
}

fn overlap_arc_arc(
    arc_a_def: (Pt, Pt, f64),
    arc_b_def: (Pt, Pt, f64),
    cfg: &LintConfig,
) -> Option<OverlapMatch> {
    let (a0, a1, ab) = arc_a_def;
    let (b0, b1, bb) = arc_b_def;
    let Some(arc_a) = ArcCircle::from_bulge(a0, a1, ab) else {
        return overlap_line_line(a0, a1, b0, b1, cfg);
    };
    let arc_b = ArcCircle::from_bulge(b0, b1, bb)?;

    let tol = cfg.overlap_tol_mm.max(0.0);
    if arc_a.center.distance_to(arc_b.center) > tol
        || (arc_a.radius - arc_b.radius).abs() > tol
    {
        return None;
    }

    let (na, ia) = arc_a.normalized_ccw_intervals();
    let (nb, ib) = arc_b.normalized_ccw_intervals();

    let mut total_dtheta = 0.0_f64;
    let mut best_span = 0.0_f64;
    let mut best_mid = arc_a.start_angle;

    for &(sa, ea) in &ia[..na] {
        for &(sb, eb) in &ib[..nb] {
            let lo = sa.max(sb);
            let hi = ea.min(eb);
            if hi > lo {
                let span = hi - lo;
                total_dtheta += span;
                if span > best_span {
                    best_span = span;
                    best_mid = 0.5 * (lo + hi);
                }
            }
        }
    }

    let avg_r = 0.5 * (arc_a.radius + arc_b.radius);
    let overlap_len = avg_r * total_dtheta;
    let min_len = cfg.min_overlap_len_mm.max(0.0);
    if !overlap_len.is_finite() || overlap_len < min_len {
        return None;
    }

    let len_a = arc_a.radius * arc_a.sweep.abs();
    let len_b = arc_b.radius * arc_b.sweep.abs();
    let full_tol = 2.0 * tol;
    let is_full = (overlap_len - len_a).abs() <= full_tol && (overlap_len - len_b).abs() <= full_tol;
    let code = if is_full {
        DefectCode::DuplicateOverlap
    } else {
        DefectCode::PartialOverlap
    };

    let pin = arc_a.point_at_angle(best_mid);
    Some(OverlapMatch {
        code,
        pin,
        overlap_len_mm: overlap_len,
    })
}

fn overlap_cubic_cubic(
    seg_a: &Segment,
    seg_b: &Segment,
    a_pts: (Pt, Pt, Pt, Pt),
    b_pts: (Pt, Pt, Pt, Pt),
    cfg: &LintConfig,
) -> Option<OverlapMatch> {
    let min_len = cfg.min_overlap_len_mm.max(0.0);
    let len_a = seg_a.length();
    let len_b = seg_b.length();
    if len_a < min_len || len_b < min_len {
        return None;
    }

    let cb_a = to_kurbo_cubic(a_pts.0, a_pts.1, a_pts.2, a_pts.3);
    let cb_b = to_kurbo_cubic(b_pts.0, b_pts.1, b_pts.2, b_pts.3);
    let tol_sq = cfg.overlap_tol_mm.max(0.0).powi(2);

    let denom = (CUBIC_OVERLAP_SAMPLES - 1) as f64;
    for i in 0..CUBIC_OVERLAP_SAMPLES {
        let t = i as f64 / denom;
        let pt_a = cb_a.eval(t);
        if cb_b.nearest(pt_a, CUBIC_NEAREST_ACCURACY).distance_sq > tol_sq {
            return None;
        }
        let pt_b = cb_b.eval(t);
        if cb_a.nearest(pt_b, CUBIC_NEAREST_ACCURACY).distance_sq > tol_sq {
            return None;
        }
    }

    Some(OverlapMatch {
        code: DefectCode::DuplicateOverlap,
        pin: seg_a.point_at(0.5),
        overlap_len_mm: 0.5 * (len_a + len_b),
    })
}
