use std::cmp::Ordering;
use std::collections::VecDeque;

use cut_ir::{BBox, Contour, DefectCode, Finding, Severity};
use rstar::RTree;

use crate::index::{bbox_diagonal, is_finite_segment, midpoint, EndpointRef, SegmentRef};
use crate::{FindingCollector, LintConfig};

/// Metadata collected per active contour during the initial geometry scan.
struct ActiveContourInfo {
    contour_idx: usize,
    entity_id: u32,
    layer_index: u16,
    closed: bool,
    bbox: Option<BBox>,
    total_length: f64,
    non_zero_segments: usize,
}

/// Runs zero-length checks, watertight multi-entity endpoint stitching, micro-gap detection,
/// open-contour reporting, and tiny stray contour detection.
///
/// Returns the list of valid active non-zero [`SegmentRef`]s ready for R-tree bulk loading.
pub(crate) fn check_gaps_and_collect_segments(
    contours: &[Contour],
    active_flags: &[bool],
    cfg: &LintConfig,
    collector: &mut FindingCollector,
) -> (Vec<SegmentRef>, usize) {
    let mut seg_refs: Vec<SegmentRef> = Vec::new();
    let mut endpoints: Vec<EndpointRef> = Vec::new();
    let mut contour_infos: Vec<ActiveContourInfo> = Vec::new();
    let mut contour_total_length: Vec<f64> = vec![0.0; contours.len()];
    let mut active_contour_count = 0usize;

    let pad = cfg.overlap_tol_mm.max(cfg.connected_tol_mm).max(1e-5);

    for (contour_idx, contour) in contours.iter().enumerate() {
        if !active_flags.get(contour_idx).copied().unwrap_or(false) {
            continue;
        }
        active_contour_count += 1;

        let mut contour_bbox: Option<BBox> = None;
        let mut first_start = None;
        let mut last_end = None;
        let mut total_len = 0.0_f64;
        let mut non_zero_count = 0usize;

        for (seg_idx_in_contour, seg) in contour.segments.iter().enumerate() {
            if !is_finite_segment(seg) {
                continue;
            }
            if seg.is_zero_length(cfg.zero_length_tol_mm) {
                collector.push(Finding {
                    code: DefectCode::ZeroLengthSegment,
                    severity: Severity::Warn,
                    message: format!(
                        "Zero-length segment (<= {:.4} mm) on contour {}",
                        cfg.zero_length_tol_mm, contour.id
                    ),
                    pin: Some(seg.start()),
                    entity_id: Some(contour.provenance.entity_id),
                    layer_index: Some(contour.layer_index),
                    extent_mm: None,
                });
                continue;
            }

            let seg_bbox = seg.bbox();
            match &mut contour_bbox {
                Some(existing) => existing.expand_bbox(&seg_bbox),
                None => contour_bbox = Some(seg_bbox),
            }

            if first_start.is_none() {
                first_start = Some(seg.start());
            }
            last_end = Some(seg.end());
            total_len += seg.length();
            non_zero_count += 1;

            let id = seg_refs.len();
            seg_refs.push(SegmentRef {
                id,
                contour_idx,
                seg_idx_in_contour,
                entity_id: contour.provenance.entity_id,
                layer_index: contour.layer_index,
                segment: *seg,
                bbox: seg_bbox,
                pad,
            });
        }

        contour_total_length[contour_idx] = total_len;
        contour_infos.push(ActiveContourInfo {
            contour_idx,
            entity_id: contour.provenance.entity_id,
            layer_index: contour.layer_index,
            closed: contour.closed,
            bbox: contour_bbox,
            total_length: total_len,
            non_zero_segments: non_zero_count,
        });

        if let (false, Some(start_pt), Some(end_pt)) = (contour.closed, first_start, last_end) {
            let start_id = endpoints.len();
            endpoints.push(EndpointRef {
                id: start_id,
                contour_idx,
                entity_id: contour.provenance.entity_id,
                layer_index: contour.layer_index,
                point: start_pt,
            });
            let end_id = endpoints.len();
            endpoints.push(EndpointRef {
                id: end_id,
                contour_idx,
                entity_id: contour.provenance.entity_id,
                layer_index: contour.layer_index,
                point: end_pt,
            });
        }
    }

    // Track whether each open contour was stitched to at least one distinct contour so small
    // fillet/chamfer segments in watertight exploded DXF loops are not misclassified as stray dust.
    let mut stitched_to_other = vec![false; contours.len()];
    let dangling = cluster_and_find_dangling(
        &endpoints,
        cfg.connected_tol_mm,
        &mut stitched_to_other,
    );

    detect_micro_gaps_and_open_ends(&dangling, &contour_total_length, cfg, collector);
    detect_tiny_stray_contours(&contour_infos, &stitched_to_other, cfg, collector);

    (seg_refs, active_contour_count)
}

/// Clusters open endpoints on the same layer within `connected_tol_mm` via an `RTree`.
///
/// Clusters of even size (`>= 2`) represent watertight paired junctions (e.g., 4 separate DXF
/// `LINE` entities forming a closed square) and produce zero dangling endpoints.
/// Clusters of size 1 or odd valence (`>= 3`) emit a single dangling endpoint.
fn cluster_and_find_dangling(
    endpoints: &[EndpointRef],
    connected_tol_mm: f64,
    stitched_to_other: &mut [bool],
) -> Vec<EndpointRef> {
    if endpoints.is_empty() {
        return Vec::new();
    }

    let tree = RTree::bulk_load(endpoints.to_vec());
    let tol_sq = connected_tol_mm.max(0.0).powi(2);
    let mut visited = vec![false; endpoints.len()];
    let mut dangling: Vec<EndpointRef> = Vec::new();
    let mut queue: VecDeque<usize> = VecDeque::new();

    for idx in 0..endpoints.len() {
        if visited[idx] {
            continue;
        }
        visited[idx] = true;
        queue.push_back(idx);

        let mut cluster: Vec<usize> = Vec::new();
        while let Some(cur) = queue.pop_front() {
            cluster.push(cur);
            let ep = endpoints[cur];
            for neighbor in tree.locate_within_distance([ep.point.x, ep.point.y], tol_sq) {
                if neighbor.layer_index == ep.layer_index && !visited[neighbor.id] {
                    visited[neighbor.id] = true;
                    queue.push_back(neighbor.id);
                }
            }
        }

        if cluster.len() >= 2 {
            let first_contour = endpoints[cluster[0]].contour_idx;
            let has_distinct_contour = cluster
                .iter()
                .any(|&i| endpoints[i].contour_idx != first_contour);
            if has_distinct_contour {
                for &i in &cluster {
                    let c_idx = endpoints[i].contour_idx;
                    if let Some(flag) = stitched_to_other.get_mut(c_idx) {
                        *flag = true;
                    }
                }
            }
        }

        if cluster.len() & 1 == 1 {
            dangling.push(endpoints[cluster[0]]);
        }
    }

    dangling
}

/// Pairs nearby same-layer dangling endpoints within `(connected_tol_mm, micro_gap_max_mm]` as
/// `DefectCode::MicroGap` (`Severity::Fail`), and emits `DefectCode::OpenContour` (`Severity::Warn`)
/// for all remaining unmatched dangling endpoints.
fn detect_micro_gaps_and_open_ends(
    dangling: &[EndpointRef],
    contour_total_length: &[f64],
    cfg: &LintConfig,
    collector: &mut FindingCollector,
) {
    if dangling.is_empty() {
        return;
    }

    // Re-index dangling endpoints 0..dangling.len() for O(1) lookup inside the R-tree query.
    let reindexed: Vec<EndpointRef> = dangling
        .iter()
        .enumerate()
        .map(|(i, ep)| EndpointRef { id: i, ..*ep })
        .collect();

    let tree = RTree::bulk_load(reindexed.clone());
    let max_gap = cfg.micro_gap_max_mm.max(0.0);
    let max_gap_sq = max_gap * max_gap;
    let min_gap = cfg.connected_tol_mm.max(0.0);

    let mut candidate_pairs: Vec<(f64, usize, usize)> = Vec::new();
    for a in &reindexed {
        for b in tree.locate_within_distance([a.point.x, a.point.y], max_gap_sq) {
            if a.id >= b.id || a.layer_index != b.layer_index {
                continue;
            }
            let dist = a.point.distance_to(b.point);
            if !dist.is_finite() || dist <= min_gap || dist > max_gap {
                continue;
            }
            // If both endpoints belong to the same contour, avoid flagging a short isolated
            // straight line segment as a self-closing micro-gap: a genuine near-closed contour
            // has total path length significantly larger than the chord distance between its ends.
            if a.contour_idx == b.contour_idx {
                let total_len = contour_total_length
                    .get(a.contour_idx)
                    .copied()
                    .unwrap_or(0.0);
                if total_len <= 2.0 * dist {
                    continue;
                }
            }
            candidate_pairs.push((dist, a.id, b.id));
        }
    }

    candidate_pairs.sort_by(|x, y| {
        x.0.partial_cmp(&y.0)
            .unwrap_or(Ordering::Equal)
            .then_with(|| x.1.cmp(&y.1))
            .then_with(|| x.2.cmp(&y.2))
    });

    let mut matched = vec![false; reindexed.len()];
    for (dist, idx_a, idx_b) in candidate_pairs {
        if matched[idx_a] || matched[idx_b] {
            continue;
        }
        matched[idx_a] = true;
        matched[idx_b] = true;

        let ep_a = reindexed[idx_a];
        let ep_b = reindexed[idx_b];
        let pin = midpoint(ep_a.point, ep_b.point);
        collector.push(Finding {
            code: DefectCode::MicroGap,
            severity: Severity::Fail,
            message: format!("{dist:.4} mm micro-gap between open endpoints"),
            pin: Some(pin),
            entity_id: Some(ep_a.entity_id),
            layer_index: Some(ep_a.layer_index),
            extent_mm: Some(dist),
        });
    }

    for (idx, ep) in reindexed.iter().enumerate() {
        if matched[idx] {
            continue;
        }
        collector.push(Finding {
            code: DefectCode::OpenContour,
            severity: Severity::Warn,
            message: format!(
                "Open contour endpoint at ({:.3}, {:.3}) mm",
                ep.point.x, ep.point.y
            ),
            pin: Some(ep.point),
            entity_id: Some(ep.entity_id),
            layer_index: Some(ep.layer_index),
            extent_mm: None,
        });
    }
}

/// Emits `DefectCode::TinyStrayContour` (`Severity::Warn`) for standalone active contours whose
/// bounding-box diagonal is positive and at most `cfg.tiny_contour_max_diag_mm`.
fn detect_tiny_stray_contours(
    contour_infos: &[ActiveContourInfo],
    stitched_to_other: &[bool],
    cfg: &LintConfig,
    collector: &mut FindingCollector,
) {
    let max_diag = cfg.tiny_contour_max_diag_mm.max(0.0);
    if max_diag <= 0.0 {
        return;
    }

    for info in contour_infos {
        if info.non_zero_segments == 0 || info.total_length <= 0.0 {
            continue;
        }
        if !info.closed && stitched_to_other.get(info.contour_idx).copied().unwrap_or(false) {
            continue;
        }
        let Some(bbox) = info.bbox else {
            continue;
        };
        let diag = bbox_diagonal(&bbox);
        if diag.is_finite() && diag > 0.0 && diag <= max_diag {
            collector.push(Finding {
                code: DefectCode::TinyStrayContour,
                severity: Severity::Warn,
                message: format!(
                    "Tiny stray contour ({diag:.4} mm diagonal <= {max_diag:.4} mm)"
                ),
                pin: Some(bbox.center()),
                entity_id: Some(info.entity_id),
                layer_index: Some(info.layer_index),
                extent_mm: Some(diag),
            });
        }
    }
}
