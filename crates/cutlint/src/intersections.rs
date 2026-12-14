use std::collections::HashSet;

use cut_ir::{BBox, DefectCode, Finding, Pt, Segment, Severity};
use kurbo::{ParamCurve, ParamCurveExtrema};
use rstar::{RTree, RTreeObject};

use crate::index::{bbox_diagonal, bboxes_overlap, midpoint, to_kurbo_cubic, ArcCircle, SegmentRef};
use crate::{FindingCollector, LintConfig};

const SUBDIV_CONV_MM: f64 = 1e-4;
const MAX_SUBDIV_DEPTH: u8 = 24;
const MAX_CUBIC_CUBIC_DEPTH: u8 = 40;
const MAX_STACK_ITERS: usize = 4096;
const HIT_DEDUP_TOL_MM: f64 = 2e-3;
const PARAM_EPS: f64 = 1e-9;

/// Runs exact single-cubic self-loop detection and R-tree broad-phase pairwise intersection checks
/// across all active same-layer segments, skipping pairs already flagged by [`crate::overlaps`].
pub(crate) fn check_intersections(
    segments: &[SegmentRef],
    tree: &RTree<SegmentRef>,
    overlap_pairs: &HashSet<(usize, usize)>,
    cfg: &LintConfig,
    collector: &mut FindingCollector,
) {
    // 1. Exact single-cubic self-loop check (O(1) closed-form algebraic solver per cubic).
    for seg_ref in segments {
        let Segment::CubicBez { p0, p1, p2, p3 } = seg_ref.segment else {
            continue;
        };
        if let Some(pin) = cubic_self_intersection(p0, p1, p2, p3) {
            collector.push(Finding {
                code: DefectCode::SelfIntersection,
                severity: Severity::Fail,
                message: format!(
                    "Cubic Bézier self-intersection loop at ({:.3}, {:.3}) mm",
                    pin.x, pin.y
                ),
                pin: Some(pin),
                entity_id: Some(seg_ref.entity_id),
                layer_index: Some(seg_ref.layer_index),
            });
        }
    }

    // 2. Pairwise intersections via R-tree broad-phase pruning.
    let end_tol = cfg.connected_tol_mm.max(5e-4);

    for a in segments {
        for b in tree.locate_in_envelope_intersecting(a.envelope()) {
            if a.id >= b.id || a.layer_index != b.layer_index {
                continue;
            }
            if overlap_pairs.contains(&(a.id, b.id)) {
                continue;
            }
            if !bboxes_overlap(&a.bbox, &b.bbox, 1e-6) {
                continue;
            }

            let raw_hits = intersect_segments(&a.segment, &b.segment);
            if raw_hits.is_empty() {
                continue;
            }

            let a_start = a.segment.start();
            let a_end = a.segment.end();
            let b_start = b.segment.start();
            let b_end = b.segment.end();

            let mut reported_hits: Vec<Pt> = Vec::new();
            for pt in raw_hits {
                if !pt.is_finite() {
                    continue;
                }
                if is_shared_endpoint(pt, a_start, a_end, b_start, b_end, end_tol) {
                    continue;
                }
                if reported_hits
                    .iter()
                    .any(|prev| prev.distance_to(pt) <= HIT_DEDUP_TOL_MM)
                {
                    continue;
                }
                reported_hits.push(pt);

                let (code, desc) = if a.contour_idx == b.contour_idx {
                    (DefectCode::SelfIntersection, "Self-intersecting contour")
                } else {
                    (DefectCode::CrossingSegments, "Crossing cut segments")
                };

                collector.push(Finding {
                    code,
                    severity: Severity::Fail,
                    message: format!("{desc} at ({:.3}, {:.3}) mm", pt.x, pt.y),
                    pin: Some(pt),
                    entity_id: Some(a.entity_id),
                    layer_index: Some(a.layer_index),
                });
            }
        }
    }
}

fn is_shared_endpoint(
    pt: Pt,
    a_start: Pt,
    a_end: Pt,
    b_start: Pt,
    b_end: Pt,
    end_tol: f64,
) -> bool {
    let on_a_end = pt.distance_to(a_start) <= end_tol || pt.distance_to(a_end) <= end_tol;
    let on_b_end = pt.distance_to(b_start) <= end_tol || pt.distance_to(b_end) <= end_tol;
    on_a_end && on_b_end
}

fn push_unique_hit(hits: &mut Vec<Pt>, candidate: Pt) {
    if !candidate.is_finite() {
        return;
    }
    if !hits
        .iter()
        .any(|prev| prev.distance_to(candidate) <= HIT_DEDUP_TOL_MM)
    {
        hits.push(candidate);
    }
}

fn kurbo_rect_to_bbox(rect: kurbo::Rect) -> BBox {
    BBox {
        min_x: rect.x0,
        min_y: rect.y0,
        max_x: rect.x1,
        max_y: rect.y1,
    }
}

fn intersect_segments(a: &Segment, b: &Segment) -> Vec<Pt> {
    match (*a, *b) {
        (
            Segment::Line {
                start: a0,
                end: a1,
            },
            Segment::Line {
                start: b0,
                end: b1,
            },
        ) => intersect_line_line(a0, a1, b0, b1).into_iter().collect(),
        (
            Segment::Line {
                start: l0,
                end: l1,
            },
            Segment::Arc {
                start: a0,
                end: a1,
                bulge,
            },
        )
        | (
            Segment::Arc {
                start: a0,
                end: a1,
                bulge,
            },
            Segment::Line {
                start: l0,
                end: l1,
            },
        ) => intersect_line_arc(l0, l1, a0, a1, bulge),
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
        ) => intersect_arc_arc(a0, a1, ab, b0, b1, bb),
        (
            Segment::CubicBez { p0, p1, p2, p3 },
            Segment::Line {
                start: l0,
                end: l1,
            },
        )
        | (
            Segment::Line {
                start: l0,
                end: l1,
            },
            Segment::CubicBez { p0, p1, p2, p3 },
        ) => intersect_cubic_line((p0, p1, p2, p3), l0, l1),
        (
            Segment::CubicBez { p0, p1, p2, p3 },
            Segment::Arc {
                start: a0,
                end: a1,
                bulge,
            },
        )
        | (
            Segment::Arc {
                start: a0,
                end: a1,
                bulge,
            },
            Segment::CubicBez { p0, p1, p2, p3 },
        ) => intersect_cubic_arc((p0, p1, p2, p3), a0, a1, bulge),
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
        ) => intersect_cubic_cubic((a0, a1, a2, a3), (b0, b1, b2, b3)),
    }
}

/// Exact 2D cross-product line-segment intersection solver.
fn intersect_line_line(a0: Pt, a1: Pt, b0: Pt, b1: Pt) -> Option<Pt> {
    let rx = a1.x - a0.x;
    let ry = a1.y - a0.y;
    let sx = b1.x - b0.x;
    let sy = b1.y - b0.y;

    let denom = rx * sy - ry * sx;
    if denom.abs() <= 1e-12 {
        return None;
    }

    let qpx = b0.x - a0.x;
    let qpy = b0.y - a0.y;
    let t = (qpx * sy - qpy * sx) / denom;
    let u = (qpx * ry - qpy * rx) / denom;

    if (-PARAM_EPS..=1.0 + PARAM_EPS).contains(&t) && (-PARAM_EPS..=1.0 + PARAM_EPS).contains(&u) {
        let tc = t.clamp(0.0, 1.0);
        Some(Pt::new(a0.x + rx * tc, a0.y + ry * tc))
    } else {
        None
    }
}

/// Analytical quadratic line-segment vs circular-arc intersection solver.
fn intersect_line_arc(l0: Pt, l1: Pt, a0: Pt, a1: Pt, bulge: f64) -> Vec<Pt> {
    let Some(arc) = ArcCircle::from_bulge(a0, a1, bulge) else {
        return intersect_line_line(l0, l1, a0, a1).into_iter().collect();
    };
    intersect_line_arc_circle(l0, l1, &arc)
}

fn intersect_line_arc_circle(l0: Pt, l1: Pt, arc: &ArcCircle) -> Vec<Pt> {
    let dx = l1.x - l0.x;
    let dy = l1.y - l0.y;
    let a_coef = dx * dx + dy * dy;
    if a_coef <= 1e-18 {
        return Vec::new();
    }

    let fx = l0.x - arc.center.x;
    let fy = l0.y - arc.center.y;
    let b_coef = 2.0 * (fx * dx + fy * dy);
    let c_coef = fx * fx + fy * fy - arc.radius * arc.radius;

    let disc = b_coef * b_coef - 4.0 * a_coef * c_coef;
    let disc_eps = 1e-9 * a_coef * arc.radius * arc.radius;
    if !disc.is_finite() || disc < -disc_eps {
        return Vec::new();
    }

    let sqrt_d = disc.max(0.0).sqrt();
    let inv_2a = 0.5 / a_coef;
    let roots = [(-b_coef - sqrt_d) * inv_2a, (-b_coef + sqrt_d) * inv_2a];
    let ang_tol = (1e-6 / arc.radius.max(1e-6)).min(1e-3);

    let mut hits = Vec::new();
    for t in roots {
        if (-PARAM_EPS..=1.0 + PARAM_EPS).contains(&t) {
            let tc = t.clamp(0.0, 1.0);
            let pt = Pt::new(l0.x + dx * tc, l0.y + dy * tc);
            let ang = (pt.y - arc.center.y).atan2(pt.x - arc.center.x);
            if arc.contains_angle(ang, ang_tol) {
                push_unique_hit(&mut hits, pt);
            }
        }
    }
    hits
}

/// Analytical circle-circle intersection solver filtered by both arcs' angular sweeps.
fn intersect_arc_arc(
    a0: Pt,
    a1: Pt,
    ab: f64,
    b0: Pt,
    b1: Pt,
    bb: f64,
) -> Vec<Pt> {
    match (
        ArcCircle::from_bulge(a0, a1, ab),
        ArcCircle::from_bulge(b0, b1, bb),
    ) {
        (Some(arc_a), Some(arc_b)) => {
            let dx = arc_b.center.x - arc_a.center.x;
            let dy = arc_b.center.y - arc_a.center.y;
            let d = dx.hypot(dy);
            if !d.is_finite() || d <= 1e-12 {
                return Vec::new();
            }
            if d > arc_a.radius + arc_b.radius + 1e-7
                || d < (arc_a.radius - arc_b.radius).abs() - 1e-7
            {
                return Vec::new();
            }

            let dist_a =
                (arc_a.radius * arc_a.radius - arc_b.radius * arc_b.radius + d * d) / (2.0 * d);
            let h_sq = (arc_a.radius * arc_a.radius - dist_a * dist_a).max(0.0);
            let h = h_sq.sqrt();

            let ux = dx / d;
            let uy = dy / d;
            let px = arc_a.center.x + dist_a * ux;
            let py = arc_a.center.y + dist_a * uy;

            let candidates = [
                Pt::new(px - h * uy, py + h * ux),
                Pt::new(px + h * uy, py - h * ux),
            ];
            let tol_a = (1e-6 / arc_a.radius.max(1e-6)).min(1e-3);
            let tol_b = (1e-6 / arc_b.radius.max(1e-6)).min(1e-3);

            let mut hits = Vec::new();
            for pt in candidates {
                let ang_a = (pt.y - arc_a.center.y).atan2(pt.x - arc_a.center.x);
                let ang_b = (pt.y - arc_b.center.y).atan2(pt.x - arc_b.center.x);
                if arc_a.contains_angle(ang_a, tol_a) && arc_b.contains_angle(ang_b, tol_b) {
                    push_unique_hit(&mut hits, pt);
                }
            }
            hits
        }
        (Some(arc_a), None) => intersect_line_arc_circle(b0, b1, &arc_a),
        (None, Some(arc_b)) => intersect_line_arc_circle(a0, a1, &arc_b),
        (None, None) => intersect_line_line(a0, a1, b0, b1).into_iter().collect(),
    }
}

/// Distance from `pt` to finite line segment `(l0, l1)`.
fn point_to_line_segment_dist(pt: Pt, l0: Pt, l1: Pt) -> f64 {
    let dx = l1.x - l0.x;
    let dy = l1.y - l0.y;
    let len_sq = dx * dx + dy * dy;
    if len_sq <= 1e-18 {
        return pt.distance_to(l0);
    }
    let t = (((pt.x - l0.x) * dx + (pt.y - l0.y) * dy) / len_sq).clamp(0.0, 1.0);
    let proj = Pt::new(l0.x + t * dx, l0.y + t * dy);
    pt.distance_to(proj)
}

/// Iterative de Casteljau subdivision solver for exact Cubic Bézier vs Line intersection.
fn intersect_cubic_line(cubic_pts: (Pt, Pt, Pt, Pt), l0: Pt, l1: Pt) -> Vec<Pt> {
    let dx = l1.x - l0.x;
    let dy = l1.y - l0.y;
    let len = dx.hypot(dy);
    if len <= 1e-12 {
        return Vec::new();
    }
    let ux = dx / len;
    let uy = dy / len;
    let line_bbox = BBox::from_points(l0, l1);

    let root = to_kurbo_cubic(cubic_pts.0, cubic_pts.1, cubic_pts.2, cubic_pts.3);
    let mut stack: Vec<(kurbo::CubicBez, u8)> = vec![(root, 0)];
    let mut hits: Vec<Pt> = Vec::new();
    let mut iters = 0usize;

    while let Some((cb, depth)) = stack.pop() {
        iters += 1;
        if iters > MAX_STACK_ITERS {
            break;
        }

        let cb_bbox = kurbo_rect_to_bbox(cb.bounding_box());
        if !bboxes_overlap(&cb_bbox, &line_bbox, 1e-6) {
            continue;
        }

        // Convex-hull side test: if all 4 control points are strictly on one side of infinite
        // line `(l0, l1)`, the Bézier curve cannot cross the line.
        let s0 = (cb.p0.x - l0.x) * uy - (cb.p0.y - l0.y) * ux;
        let s1 = (cb.p1.x - l0.x) * uy - (cb.p1.y - l0.y) * ux;
        let s2 = (cb.p2.x - l0.x) * uy - (cb.p2.y - l0.y) * ux;
        let s3 = (cb.p3.x - l0.x) * uy - (cb.p3.y - l0.y) * ux;
        if (s0 > 1e-7 && s1 > 1e-7 && s2 > 1e-7 && s3 > 1e-7)
            || (s0 < -1e-7 && s1 < -1e-7 && s2 < -1e-7 && s3 < -1e-7)
        {
            continue;
        }

        if depth >= MAX_SUBDIV_DEPTH || bbox_diagonal(&cb_bbox) <= SUBDIV_CONV_MM {
            let c0 = Pt::new(cb.p0.x, cb.p0.y);
            let c3 = Pt::new(cb.p3.x, cb.p3.y);
            if let Some(pt) = intersect_line_line(c0, c3, l0, l1) {
                push_unique_hit(&mut hits, pt);
            } else {
                let mid = cb.eval(0.5);
                let pt = Pt::new(mid.x, mid.y);
                if point_to_line_segment_dist(pt, l0, l1) <= 2.0 * SUBDIV_CONV_MM {
                    push_unique_hit(&mut hits, pt);
                }
            }
            continue;
        }

        stack.push((cb.subsegment(0.5..1.0), depth + 1));
        stack.push((cb.subsegment(0.0..0.5), depth + 1));
    }

    hits
}

/// Iterative de Casteljau subdivision solver for exact Cubic Bézier vs Circular Arc intersection.
fn intersect_cubic_arc(
    cubic_pts: (Pt, Pt, Pt, Pt),
    a0: Pt,
    a1: Pt,
    bulge: f64,
) -> Vec<Pt> {
    let Some(arc) = ArcCircle::from_bulge(a0, a1, bulge) else {
        return intersect_cubic_line(cubic_pts, a0, a1);
    };
    let arc_bbox = Segment::Arc {
        start: a0,
        end: a1,
        bulge,
    }
    .bbox();
    let ang_tol = (1e-6 / arc.radius.max(1e-6)).min(1e-3);

    let root = to_kurbo_cubic(cubic_pts.0, cubic_pts.1, cubic_pts.2, cubic_pts.3);
    let mut stack: Vec<(kurbo::CubicBez, u8)> = vec![(root, 0)];
    let mut hits: Vec<Pt> = Vec::new();
    let mut iters = 0usize;

    while let Some((cb, depth)) = stack.pop() {
        iters += 1;
        if iters > MAX_STACK_ITERS {
            break;
        }

        let cb_bbox = kurbo_rect_to_bbox(cb.bounding_box());
        if !bboxes_overlap(&cb_bbox, &arc_bbox, 1e-6) {
            continue;
        }

        // Circle-ring pruning against the sub-curve AABB.
        let cx = arc.center.x.clamp(cb_bbox.min_x, cb_bbox.max_x);
        let cy = arc.center.y.clamp(cb_bbox.min_y, cb_bbox.max_y);
        let min_d = (cx - arc.center.x).hypot(cy - arc.center.y);

        let far_dx = (arc.center.x - cb_bbox.min_x)
            .abs()
            .max((arc.center.x - cb_bbox.max_x).abs());
        let far_dy = (arc.center.y - cb_bbox.min_y)
            .abs()
            .max((arc.center.y - cb_bbox.max_y).abs());
        let max_d = far_dx.hypot(far_dy);

        if min_d > arc.radius + 1e-6 || max_d < arc.radius - 1e-6 {
            continue;
        }

        if depth >= MAX_SUBDIV_DEPTH || bbox_diagonal(&cb_bbox) <= SUBDIV_CONV_MM {
            let c0 = Pt::new(cb.p0.x, cb.p0.y);
            let c3 = Pt::new(cb.p3.x, cb.p3.y);
            let chord_hits = intersect_line_arc_circle(c0, c3, &arc);
            if !chord_hits.is_empty() {
                for pt in chord_hits {
                    push_unique_hit(&mut hits, pt);
                }
            } else {
                let mid = cb.eval(0.5);
                let pt = Pt::new(mid.x, mid.y);
                let dist_to_circle = (pt.distance_to(arc.center) - arc.radius).abs();
                let ang = (pt.y - arc.center.y).atan2(pt.x - arc.center.x);
                if dist_to_circle <= 2.0 * SUBDIV_CONV_MM && arc.contains_angle(ang, ang_tol) {
                    push_unique_hit(&mut hits, pt);
                }
            }
            continue;
        }

        stack.push((cb.subsegment(0.5..1.0), depth + 1));
        stack.push((cb.subsegment(0.0..0.5), depth + 1));
    }

    hits
}

/// Iterative de Casteljau subdivision solver for exact Cubic Bézier vs Cubic Bézier intersection.
fn intersect_cubic_cubic(
    a_pts: (Pt, Pt, Pt, Pt),
    b_pts: (Pt, Pt, Pt, Pt),
) -> Vec<Pt> {
    let root_a = to_kurbo_cubic(a_pts.0, a_pts.1, a_pts.2, a_pts.3);
    let root_b = to_kurbo_cubic(b_pts.0, b_pts.1, b_pts.2, b_pts.3);

    let mut stack: Vec<(kurbo::CubicBez, kurbo::CubicBez, u8)> = vec![(root_a, root_b, 0)];
    let mut hits: Vec<Pt> = Vec::new();
    let mut iters = 0usize;

    while let Some((ca, cb, depth)) = stack.pop() {
        iters += 1;
        if iters > MAX_STACK_ITERS {
            break;
        }

        let ba = kurbo_rect_to_bbox(ca.bounding_box());
        let bb = kurbo_rect_to_bbox(cb.bounding_box());
        if !bboxes_overlap(&ba, &bb, 1e-6) {
            continue;
        }

        let da = bbox_diagonal(&ba);
        let db = bbox_diagonal(&bb);

        if depth >= MAX_CUBIC_CUBIC_DEPTH || (da <= SUBDIV_CONV_MM && db <= SUBDIV_CONV_MM) {
            let a0 = Pt::new(ca.p0.x, ca.p0.y);
            let a3 = Pt::new(ca.p3.x, ca.p3.y);
            let b0 = Pt::new(cb.p0.x, cb.p0.y);
            let b3 = Pt::new(cb.p3.x, cb.p3.y);

            if let Some(pt) = intersect_line_line(a0, a3, b0, b3) {
                push_unique_hit(&mut hits, pt);
            } else {
                let ma = ca.eval(0.5);
                let mb = cb.eval(0.5);
                let pa = Pt::new(ma.x, ma.y);
                let pb = Pt::new(mb.x, mb.y);
                if pa.distance_to(pb) <= 2.0 * SUBDIV_CONV_MM {
                    push_unique_hit(&mut hits, midpoint(pa, pb));
                }
            }
            continue;
        }

        // Subdivide whichever sub-curve currently has the larger bounding diagonal to keep
        // branching factor 2 instead of 4.
        if da >= db {
            stack.push((ca.subsegment(0.5..1.0), cb, depth + 1));
            stack.push((ca.subsegment(0.0..0.5), cb, depth + 1));
        } else {
            stack.push((ca, cb.subsegment(0.5..1.0), depth + 1));
            stack.push((ca, cb.subsegment(0.0..0.5), depth + 1));
        }
    }

    hits
}

/// Exact O(1) closed-form algebraic solver for a single planar cubic Bézier self-intersection loop.
///
/// Writing `B(t) = a t^3 + b t^2 + c t + p0`, a self-intersection `B(t1) = B(t2)` with `t1 < t2`
/// satisfies `a (s^2 - p) + b s + c = 0` where `s = t1 + t2` and `p = t1 * t2`.
/// Taking 2D cross products with `a` and `b` yields exact `s = -(a × c) / (a × b)` and
/// `p = s^2 - (b × c) / (a × b)`. Real roots `(t1, t2)` of `t^2 - s t + p = 0` inside `[0, 1]`
/// locate the loop crossing to machine precision without subdivision ambiguity.
fn cubic_self_intersection(p0: Pt, p1: Pt, p2: Pt, p3: Pt) -> Option<Pt> {
    let ax = -p0.x + 3.0 * p1.x - 3.0 * p2.x + p3.x;
    let ay = -p0.y + 3.0 * p1.y - 3.0 * p2.y + p3.y;
    let bx = 3.0 * p0.x - 6.0 * p1.x + 3.0 * p2.x;
    let by = 3.0 * p0.y - 6.0 * p1.y + 3.0 * p2.y;
    let cx = 3.0 * (p1.x - p0.x);
    let cy = 3.0 * (p1.y - p0.y);

    let d1 = ax * by - ay * bx;
    if !d1.is_finite() || d1.abs() <= 1e-12 {
        return None;
    }
    let d2 = ax * cy - ay * cx;
    let d3 = bx * cy - by * cx;

    let s = -d2 / d1;
    let p = s * s - d3 / d1;
    let disc = s * s - 4.0 * p;
    if !disc.is_finite() || disc <= 1e-12 {
        return None;
    }

    let sqrt_disc = disc.sqrt();
    let t1 = 0.5 * (s - sqrt_disc);
    let t2 = 0.5 * (s + sqrt_disc);

    if t1 < -PARAM_EPS || t2 > 1.0 + PARAM_EPS || (t2 - t1) <= 1e-4 {
        return None;
    }

    let t1c = t1.clamp(0.0, 1.0);
    let t2c = t2.clamp(0.0, 1.0);

    // Exclude clean closed teardrop loops where only the endpoints `t=0` and `t=1` meet.
    if t1c <= 1e-5 && t2c >= 1.0 - 1e-5 {
        return None;
    }

    let seg = Segment::CubicBez { p0, p1, p2, p3 };
    let pt1 = seg.point_at(t1c);
    let pt2 = seg.point_at(t2c);
    if pt1.distance_to(pt2) <= 1e-3 {
        Some(midpoint(pt1, pt2))
    } else {
        None
    }
}
