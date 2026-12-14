use std::collections::{HashMap, HashSet};

use cut_ir::{BBox, Contour, DefectCode, Finding, OperationKind, Pt, Segment, Severity};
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
const ADJACENT_CORNER_T_EPS: f64 = 0.005;
const ADJACENT_CORNER_MIN_DIST_MM: f64 = 0.005;
const T_JUNCTION_T_EPS: f64 = 1e-3;

#[derive(Debug, Clone, Copy)]
struct SegmentHit {
    pt: Pt,
    t_a: f64,
    t_b: f64,
}

impl SegmentHit {
    fn swapped(self) -> Self {
        Self {
            pt: self.pt,
            t_a: self.t_b,
            t_b: self.t_a,
        }
    }
}

/// Runs exact single-cubic self-loop detection and R-tree broad-phase pairwise intersection checks
/// across all active same-layer segments, skipping pairs already flagged by [`crate::overlaps`].
///
/// Same-contour self-intersections are classified into 3 size-calibrated tiers using exact loop
/// bounding-box diagonal (`extent_mm`), and endpoint T-junctions on `Score`/`Engrave` layers are
/// excluded so single-line typography strokes do not trigger false positives.
pub(crate) fn check_intersections(
    contours: &[Contour],
    layer_ops: &HashMap<u16, OperationKind>,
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
        if let Some((pin, t1, t2)) = cubic_self_intersection(p0, p1, p2, p3) {
            let cb = to_kurbo_cubic(p0, p1, p2, p3);
            let loop_bbox = kurbo_rect_to_bbox(cb.subsegment(t1..t2).bounding_box());
            let loop_diag_mm = bbox_diagonal(&loop_bbox);
            classify_and_push_self_loop(
                loop_diag_mm,
                pin,
                (seg_ref.entity_id, seg_ref.layer_index, true),
                cfg,
                collector,
            );
        }
    }

    // 2. Pairwise intersections via R-tree broad-phase pruning.
    let end_tol = cfg.connected_tol_mm.max(5e-4);
    let corner_dist_tol = cfg.connected_tol_mm.max(ADJACENT_CORNER_MIN_DIST_MM);

    for a in segments {
        let is_score_or_engrave = matches!(
            layer_ops.get(&a.layer_index).copied(),
            Some(OperationKind::Score | OperationKind::Engrave)
        );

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
            for hit in raw_hits {
                let pt = hit.pt;
                if !pt.is_finite() {
                    continue;
                }
                if is_shared_endpoint(pt, a_start, a_end, b_start, b_end, end_tol) {
                    continue;
                }

                // Suppress adjacent-segment sharp-corner numerical hits on the same contour.
                let is_adj_corner = a.contour_idx == b.contour_idx
                    && contours.get(a.contour_idx).is_some_and(|contour| {
                        is_adjacent_corner_hit(
                            contour,
                            (a.seg_idx_in_contour, hit.t_a),
                            (b.seg_idx_in_contour, hit.t_b),
                            pt,
                            corner_dist_tol,
                        )
                    });
                if is_adj_corner {
                    continue;
                }

                // Exclude single-line Score/Engrave T-junctions where strictly one segment meets
                // the interior of another at its endpoint (e.g. single-line text `B`/`R` bars).
                let a_at_end = hit.t_a <= T_JUNCTION_T_EPS || hit.t_a >= 1.0 - T_JUNCTION_T_EPS;
                let b_at_end = hit.t_b <= T_JUNCTION_T_EPS || hit.t_b >= 1.0 - T_JUNCTION_T_EPS;
                if is_score_or_engrave && (a_at_end ^ b_at_end) {
                    continue;
                }

                if reported_hits
                    .iter()
                    .any(|prev| prev.distance_to(pt) <= HIT_DEDUP_TOL_MM)
                {
                    continue;
                }
                reported_hits.push(pt);

                if a.contour_idx == b.contour_idx {
                    let loop_diag_mm = contours
                        .get(a.contour_idx)
                        .and_then(|contour| {
                            pairwise_loop_diag_mm(
                                contour,
                                (a.seg_idx_in_contour, hit.t_a),
                                (b.seg_idx_in_contour, hit.t_b),
                            )
                        })
                        .unwrap_or(cfg.micro_kink_warn_max_mm);
                    classify_and_push_self_loop(
                        loop_diag_mm,
                        pt,
                        (a.entity_id, a.layer_index, false),
                        cfg,
                        collector,
                    );
                } else {
                    collector.push(Finding {
                        code: DefectCode::CrossingSegments,
                        severity: Severity::Fail,
                        message: format!("Crossing cut segments at ({:.3}, {:.3}) mm", pt.x, pt.y),
                        pin: Some(pt),
                        entity_id: Some(a.entity_id),
                        layer_index: Some(a.layer_index),
                        extent_mm: None,
                    });
                }
            }
        }
    }
}

fn classify_and_push_self_loop(
    loop_diag_mm: f64,
    pin: Pt,
    meta: (u32, u16, bool),
    cfg: &LintConfig,
    collector: &mut FindingCollector,
) {
    let (entity_id, layer_index, is_single_cubic) = meta;
    if !loop_diag_mm.is_finite() || loop_diag_mm < cfg.micro_kink_ignore_mm.max(0.0) {
        return;
    }

    if loop_diag_mm < cfg.micro_kink_warn_max_mm.max(0.0) {
        collector.push(Finding {
            code: DefectCode::MicroKink,
            severity: Severity::Warn,
            message: format!(
                "{loop_diag_mm:.3} mm micro-kink (usually hidden by laser kerf; may snag vinyl blades or break CNC kerf offset)"
            ),
            pin: Some(pin),
            entity_id: Some(entity_id),
            layer_index: Some(layer_index),
            extent_mm: Some(loop_diag_mm),
        });
    } else {
        let prefix = if is_single_cubic {
            "Cubic Bézier self-intersection loop"
        } else {
            "Self-intersecting contour"
        };
        collector.push(Finding {
            code: DefectCode::SelfIntersection,
            severity: Severity::Fail,
            message: format!(
                "{prefix} ({loop_diag_mm:.3} mm loop) at ({:.3}, {:.3}) mm",
                pin.x, pin.y
            ),
            pin: Some(pin),
            entity_id: Some(entity_id),
            layer_index: Some(layer_index),
            extent_mm: Some(loop_diag_mm),
        });
    }
}

fn is_adjacent_corner_hit(
    contour: &Contour,
    loc_a: (usize, f64),
    loc_b: (usize, f64),
    pt: Pt,
    corner_dist_tol: f64,
) -> bool {
    let n = contour.segments.len();
    if n < 2 {
        return false;
    }
    let ((idx1, t1), (idx2, t2)) = if loc_a.0 <= loc_b.0 {
        (loc_a, loc_b)
    } else {
        (loc_b, loc_a)
    };

    if idx1 + 1 == idx2 {
        let (Some(seg1), Some(seg2)) = (contour.segments.get(idx1), contour.segments.get(idx2))
        else {
            return false;
        };
        let near_t = t1 > 1.0 - ADJACENT_CORNER_T_EPS || t2 < ADJACENT_CORNER_T_EPS;
        let near_v = pt.distance_to(seg1.end()) <= corner_dist_tol
            || pt.distance_to(seg2.start()) <= corner_dist_tol;
        if near_t && near_v {
            return true;
        }
    }

    if contour.closed && idx1 == 0 && idx2 + 1 == n {
        let (Some(seg_first), Some(seg_last)) =
            (contour.segments.get(idx1), contour.segments.get(idx2))
        else {
            return false;
        };
        let near_t = t2 > 1.0 - ADJACENT_CORNER_T_EPS || t1 < ADJACENT_CORNER_T_EPS;
        let near_v = pt.distance_to(seg_last.end()) <= corner_dist_tol
            || pt.distance_to(seg_first.start()) <= corner_dist_tol;
        if near_t && near_v {
            return true;
        }
    }

    false
}

/// Computes the exact tight AABB of a normalized sub-interval `[t0, t1]` along `seg`.
fn segment_sub_bbox(seg: &Segment, t0: f64, t1: f64) -> BBox {
    let lo = t0.min(t1).clamp(0.0, 1.0);
    let hi = t0.max(t1).clamp(0.0, 1.0);
    match *seg {
        Segment::Line { .. } => BBox::from_points(seg.point_at(lo), seg.point_at(hi)),
        Segment::Arc { start, end, bulge } => match ArcCircle::from_bulge(start, end, bulge) {
            Some(arc) => arc.sub_bbox(lo, hi),
            None => BBox::from_points(seg.point_at(lo), seg.point_at(hi)),
        },
        Segment::CubicBez { p0, p1, p2, p3 } => {
            let cb = to_kurbo_cubic(p0, p1, p2, p3);
            kurbo_rect_to_bbox(cb.subsegment(lo..hi).bounding_box())
        }
    }
}

/// Computes the exact physical AABB diagonal (mm) of the closed sub-loop formed between two
/// self-intersecting locations on `contour` (choosing the shorter of the forward vs wrap-around
/// sub-chain when `contour.closed` is `true`).
fn pairwise_loop_diag_mm(
    contour: &Contour,
    loc_a: (usize, f64),
    loc_b: (usize, f64),
) -> Option<f64> {
    let n = contour.segments.len();
    if n < 2 {
        return None;
    }
    let ((idx1, t1), (idx2, t2)) = if loc_a.0 <= loc_b.0 {
        (loc_a, loc_b)
    } else {
        (loc_b, loc_a)
    };
    if idx1 >= idx2 || idx2 >= n {
        return None;
    }

    // Forward sub-chain: (idx1, t1..1) -> (idx1+1..idx2) -> (idx2, 0..t2)
    let mut fwd = segment_sub_bbox(contour.segments.get(idx1)?, t1, 1.0);
    for seg in &contour.segments[(idx1 + 1)..idx2] {
        fwd.expand_bbox(&seg.bbox());
    }
    fwd.expand_bbox(&segment_sub_bbox(contour.segments.get(idx2)?, 0.0, t2));
    let fwd_diag = bbox_diagonal(&fwd);

    if !contour.closed {
        return Some(fwd_diag);
    }

    // Wrap-around sub-chain: (idx2, t2..1) -> (idx2+1..n) -> (0..idx1) -> (idx1, 0..t1)
    let mut wrap = segment_sub_bbox(contour.segments.get(idx2)?, t2, 1.0);
    for seg in &contour.segments[(idx2 + 1)..n] {
        wrap.expand_bbox(&seg.bbox());
    }
    for seg in &contour.segments[0..idx1] {
        wrap.expand_bbox(&seg.bbox());
    }
    wrap.expand_bbox(&segment_sub_bbox(contour.segments.get(idx1)?, 0.0, t1));
    let wrap_diag = bbox_diagonal(&wrap);

    Some(fwd_diag.min(wrap_diag))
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

fn push_unique_hit(hits: &mut Vec<SegmentHit>, candidate: SegmentHit) {
    if !candidate.pt.is_finite() || !candidate.t_a.is_finite() || !candidate.t_b.is_finite() {
        return;
    }
    if !hits
        .iter()
        .any(|prev| prev.pt.distance_to(candidate.pt) <= HIT_DEDUP_TOL_MM)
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

fn line_param_for_point(pt: Pt, l0: Pt, l1: Pt) -> f64 {
    let dx = l1.x - l0.x;
    let dy = l1.y - l0.y;
    let len_sq = dx * dx + dy * dy;
    if len_sq <= 1e-18 {
        return 0.0;
    }
    (((pt.x - l0.x) * dx + (pt.y - l0.y) * dy) / len_sq).clamp(0.0, 1.0)
}

fn intersect_segments(a: &Segment, b: &Segment) -> Vec<SegmentHit> {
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
        ) => intersect_line_arc(l0, l1, a0, a1, bulge),
        (
            Segment::Arc {
                start: a0,
                end: a1,
                bulge,
            },
            Segment::Line {
                start: l0,
                end: l1,
            },
        ) => intersect_line_arc(l0, l1, a0, a1, bulge)
            .into_iter()
            .map(SegmentHit::swapped)
            .collect(),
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
        ) => intersect_cubic_line((p0, p1, p2, p3), l0, l1),
        (
            Segment::Line {
                start: l0,
                end: l1,
            },
            Segment::CubicBez { p0, p1, p2, p3 },
        ) => intersect_cubic_line((p0, p1, p2, p3), l0, l1)
            .into_iter()
            .map(SegmentHit::swapped)
            .collect(),
        (
            Segment::CubicBez { p0, p1, p2, p3 },
            Segment::Arc {
                start: a0,
                end: a1,
                bulge,
            },
        ) => intersect_cubic_arc((p0, p1, p2, p3), a0, a1, bulge),
        (
            Segment::Arc {
                start: a0,
                end: a1,
                bulge,
            },
            Segment::CubicBez { p0, p1, p2, p3 },
        ) => intersect_cubic_arc((p0, p1, p2, p3), a0, a1, bulge)
            .into_iter()
            .map(SegmentHit::swapped)
            .collect(),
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

/// Exact 2D cross-product line-segment intersection solver returning `(pt, t_a, t_b)`.
fn intersect_line_line(a0: Pt, a1: Pt, b0: Pt, b1: Pt) -> Option<SegmentHit> {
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
        let uc = u.clamp(0.0, 1.0);
        Some(SegmentHit {
            pt: Pt::new(a0.x + rx * tc, a0.y + ry * tc),
            t_a: tc,
            t_b: uc,
        })
    } else {
        None
    }
}

/// Analytical quadratic line-segment vs circular-arc intersection solver.
fn intersect_line_arc(l0: Pt, l1: Pt, a0: Pt, a1: Pt, bulge: f64) -> Vec<SegmentHit> {
    let Some(arc) = ArcCircle::from_bulge(a0, a1, bulge) else {
        return intersect_line_line(l0, l1, a0, a1).into_iter().collect();
    };
    intersect_line_arc_circle(l0, l1, &arc)
}

fn intersect_line_arc_circle(l0: Pt, l1: Pt, arc: &ArcCircle) -> Vec<SegmentHit> {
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
                push_unique_hit(
                    &mut hits,
                    SegmentHit {
                        pt,
                        t_a: tc,
                        t_b: arc.param_for_angle(ang),
                    },
                );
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
) -> Vec<SegmentHit> {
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
                    push_unique_hit(
                        &mut hits,
                        SegmentHit {
                            pt,
                            t_a: arc_a.param_for_angle(ang_a),
                            t_b: arc_b.param_for_angle(ang_b),
                        },
                    );
                }
            }
            hits
        }
        (Some(arc_a), None) => intersect_line_arc_circle(b0, b1, &arc_a)
            .into_iter()
            .map(SegmentHit::swapped)
            .collect(),
        (None, Some(arc_b)) => intersect_line_arc_circle(a0, a1, &arc_b),
        (None, None) => intersect_line_line(a0, a1, b0, b1).into_iter().collect(),
    }
}

/// Distance from `pt` to finite line segment `(l0, l1)`.
fn point_to_line_segment_dist(pt: Pt, l0: Pt, l1: Pt) -> f64 {
    let t = line_param_for_point(pt, l0, l1);
    let proj = Pt::new(l0.x + t * (l1.x - l0.x), l0.y + t * (l1.y - l0.y));
    pt.distance_to(proj)
}

/// Iterative de Casteljau subdivision solver for exact Cubic Bézier vs Line intersection.
fn intersect_cubic_line(cubic_pts: (Pt, Pt, Pt, Pt), l0: Pt, l1: Pt) -> Vec<SegmentHit> {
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
    let mut stack: Vec<(kurbo::CubicBez, f64, f64, u8)> = vec![(root, 0.0, 1.0, 0)];
    let mut hits: Vec<SegmentHit> = Vec::new();
    let mut iters = 0usize;

    while let Some((cb, t0, t1, depth)) = stack.pop() {
        iters += 1;
        if iters > MAX_STACK_ITERS {
            break;
        }

        let cb_bbox = kurbo_rect_to_bbox(cb.bounding_box());
        if !bboxes_overlap(&cb_bbox, &line_bbox, 1e-6) {
            continue;
        }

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
            if let Some(chord_hit) = intersect_line_line(c0, c3, l0, l1) {
                push_unique_hit(
                    &mut hits,
                    SegmentHit {
                        pt: chord_hit.pt,
                        t_a: (t0 + chord_hit.t_a * (t1 - t0)).clamp(0.0, 1.0),
                        t_b: chord_hit.t_b,
                    },
                );
            } else {
                let mid = cb.eval(0.5);
                let pt = Pt::new(mid.x, mid.y);
                if point_to_line_segment_dist(pt, l0, l1) <= 2.0 * SUBDIV_CONV_MM {
                    push_unique_hit(
                        &mut hits,
                        SegmentHit {
                            pt,
                            t_a: (0.5 * (t0 + t1)).clamp(0.0, 1.0),
                            t_b: line_param_for_point(pt, l0, l1),
                        },
                    );
                }
            }
            continue;
        }

        let tm = 0.5 * (t0 + t1);
        stack.push((cb.subsegment(0.5..1.0), tm, t1, depth + 1));
        stack.push((cb.subsegment(0.0..0.5), t0, tm, depth + 1));
    }

    hits
}

/// Iterative de Casteljau subdivision solver for exact Cubic Bézier vs Circular Arc intersection.
fn intersect_cubic_arc(
    cubic_pts: (Pt, Pt, Pt, Pt),
    a0: Pt,
    a1: Pt,
    bulge: f64,
) -> Vec<SegmentHit> {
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
    let mut stack: Vec<(kurbo::CubicBez, f64, f64, u8)> = vec![(root, 0.0, 1.0, 0)];
    let mut hits: Vec<SegmentHit> = Vec::new();
    let mut iters = 0usize;

    while let Some((cb, t0, t1, depth)) = stack.pop() {
        iters += 1;
        if iters > MAX_STACK_ITERS {
            break;
        }

        let cb_bbox = kurbo_rect_to_bbox(cb.bounding_box());
        if !bboxes_overlap(&cb_bbox, &arc_bbox, 1e-6) {
            continue;
        }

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
                for ch in chord_hits {
                    push_unique_hit(
                        &mut hits,
                        SegmentHit {
                            pt: ch.pt,
                            t_a: (t0 + ch.t_a * (t1 - t0)).clamp(0.0, 1.0),
                            t_b: ch.t_b,
                        },
                    );
                }
            } else {
                let mid = cb.eval(0.5);
                let pt = Pt::new(mid.x, mid.y);
                let dist_to_circle = (pt.distance_to(arc.center) - arc.radius).abs();
                let ang = (pt.y - arc.center.y).atan2(pt.x - arc.center.x);
                if dist_to_circle <= 2.0 * SUBDIV_CONV_MM && arc.contains_angle(ang, ang_tol) {
                    push_unique_hit(
                        &mut hits,
                        SegmentHit {
                            pt,
                            t_a: (0.5 * (t0 + t1)).clamp(0.0, 1.0),
                            t_b: arc.param_for_angle(ang),
                        },
                    );
                }
            }
            continue;
        }

        let tm = 0.5 * (t0 + t1);
        stack.push((cb.subsegment(0.5..1.0), tm, t1, depth + 1));
        stack.push((cb.subsegment(0.0..0.5), t0, tm, depth + 1));
    }

    hits
}

/// Iterative de Casteljau subdivision solver for exact Cubic Bézier vs Cubic Bézier intersection.
fn intersect_cubic_cubic(
    a_pts: (Pt, Pt, Pt, Pt),
    b_pts: (Pt, Pt, Pt, Pt),
) -> Vec<SegmentHit> {
    let root_a = to_kurbo_cubic(a_pts.0, a_pts.1, a_pts.2, a_pts.3);
    let root_b = to_kurbo_cubic(b_pts.0, b_pts.1, b_pts.2, b_pts.3);

    let mut stack: Vec<(kurbo::CubicBez, f64, f64, kurbo::CubicBez, f64, f64, u8)> =
        vec![(root_a, 0.0, 1.0, root_b, 0.0, 1.0, 0)];
    let mut hits: Vec<SegmentHit> = Vec::new();
    let mut iters = 0usize;

    while let Some((ca, ta0, ta1, cb, tb0, tb1, depth)) = stack.pop() {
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

            if let Some(ch) = intersect_line_line(a0, a3, b0, b3) {
                push_unique_hit(
                    &mut hits,
                    SegmentHit {
                        pt: ch.pt,
                        t_a: (ta0 + ch.t_a * (ta1 - ta0)).clamp(0.0, 1.0),
                        t_b: (tb0 + ch.t_b * (tb1 - tb0)).clamp(0.0, 1.0),
                    },
                );
            } else {
                let ma = ca.eval(0.5);
                let mb = cb.eval(0.5);
                let pa = Pt::new(ma.x, ma.y);
                let pb = Pt::new(mb.x, mb.y);
                if pa.distance_to(pb) <= 2.0 * SUBDIV_CONV_MM {
                    push_unique_hit(
                        &mut hits,
                        SegmentHit {
                            pt: midpoint(pa, pb),
                            t_a: (0.5 * (ta0 + ta1)).clamp(0.0, 1.0),
                            t_b: (0.5 * (tb0 + tb1)).clamp(0.0, 1.0),
                        },
                    );
                }
            }
            continue;
        }

        if da >= db {
            let tam = 0.5 * (ta0 + ta1);
            stack.push((ca.subsegment(0.5..1.0), tam, ta1, cb, tb0, tb1, depth + 1));
            stack.push((ca.subsegment(0.0..0.5), ta0, tam, cb, tb0, tb1, depth + 1));
        } else {
            let tbm = 0.5 * (tb0 + tb1);
            stack.push((ca, ta0, ta1, cb.subsegment(0.5..1.0), tbm, tb1, depth + 1));
            stack.push((ca, ta0, ta1, cb.subsegment(0.0..0.5), tb0, tbm, depth + 1));
        }
    }

    hits
}

/// Exact O(1) closed-form algebraic solver for a single planar cubic Bézier self-intersection loop.
///
/// Returns `(intersection_point, t1, t2)` with `0 <= t1 < t2 <= 1`.
fn cubic_self_intersection(p0: Pt, p1: Pt, p2: Pt, p3: Pt) -> Option<(Pt, f64, f64)> {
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
        Some((midpoint(pt1, pt2), t1c, t2c))
    } else {
        None
    }
}
