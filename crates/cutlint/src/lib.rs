#![forbid(unsafe_code)]

mod gaps;
mod index;
mod intersections;
mod overlaps;

use std::collections::HashMap;

use cut_ir::{
    evaluate_verdict, CutDocument, DefectCode, Finding, LayerMeta, OperationKind, Severity,
    VerdictReport,
};
use rstar::RTree;

/// Returns the semantic version of the `cutlint` crate.
pub fn crate_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// Configuration thresholds and filtering policy for [`lint_document`].
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct LintConfig {
    /// Maximum distance (mm) at which two open endpoints on the same layer are considered
    /// watertight/connected.
    pub connected_tol_mm: f64,
    /// Maximum distance (mm) above `connected_tol_mm` at which two nearby dangling endpoints on
    /// the same layer are flagged as a `DefectCode::MicroGap` (`Severity::Fail`).
    pub micro_gap_max_mm: f64,
    /// Perpendicular / radial / nearest-point tolerance (mm) used to detect duplicate or partial
    /// overlapping cut segments (calibrated to LightBurn 2.2's `0.025 mm` overlap tolerance).
    pub overlap_tol_mm: f64,
    /// Minimum shared arc/line length (mm) required before reporting an overlap defect.
    pub min_overlap_len_mm: f64,
    /// Maximum segment length (mm) classified as a `DefectCode::ZeroLengthSegment`.
    pub zero_length_tol_mm: f64,
    /// Maximum bounding-box diagonal (mm) for a standalone contour to be classified as
    /// `DefectCode::TinyStrayContour`.
    pub tiny_contour_max_diag_mm: f64,
    /// Same-contour self-intersection loops strictly smaller than this AABB diagonal (mm) are
    /// silently ignored as invisible numerical/tracer foldbacks (`0.025 mm`).
    pub micro_kink_ignore_mm: f64,
    /// Same-contour self-intersection loops strictly smaller than this AABB diagonal (mm) (and at
    /// least `micro_kink_ignore_mm`) are downgraded to `DefectCode::MicroKink` (`Severity::Warn`),
    /// calibrated to CO2/fiber laser kerf and Cricut/Silhouette `0.25 mm` swivel blade offset.
    pub micro_kink_warn_max_mm: f64,
    /// Spatial radius (mm) within which findings sharing `(layer_index, code)` collapse to a
    /// single pin before capping and verdict evaluation (calibrated to LightBurn's `0.05 mm`
    /// Auto-Join tolerance).
    pub pin_dedup_tol_mm: f64,
    /// When `true`, skips contours on layers with `!do_output`, `is_tool_layer`, or non-vector
    /// `Image`/`Tool` operations.
    pub ignore_non_output_layers: bool,
    /// Maximum number of findings recorded per [`DefectCode`] before suppressing further hits.
    pub max_findings_per_code: usize,
}

impl Default for LintConfig {
    fn default() -> Self {
        Self {
            connected_tol_mm: 1e-4,
            micro_gap_max_mm: 0.05,
            overlap_tol_mm: 0.025,
            min_overlap_len_mm: 0.05,
            zero_length_tol_mm: 1e-4,
            tiny_contour_max_diag_mm: 0.25,
            micro_kink_ignore_mm: 0.025,
            micro_kink_warn_max_mm: 0.25,
            pin_dedup_tol_mm: 0.05,
            ignore_non_output_layers: true,
            max_findings_per_code: 250,
        }
    }
}

/// Per-category counts and workload telemetry produced by [`lint_document`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct LintStats {
    pub segments_checked: usize,
    pub active_contours: usize,
    pub suppressed_findings: usize,
    pub zero_length_count: usize,
    pub micro_gap_count: usize,
    pub micro_kink_count: usize,
    pub open_contour_count: usize,
    pub tiny_stray_count: usize,
    pub duplicate_overlap_count: usize,
    pub partial_overlap_count: usize,
    pub self_intersection_count: usize,
    pub crossing_segments_count: usize,
}

/// Complete geometric preflight report combining exact world-mm findings, counts, and the
/// type-enforced `cut_ir::VerdictReport`.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct LintReport {
    pub verdict_report: VerdictReport,
    pub findings: Vec<Finding>,
    pub stats: LintStats,
}

pub(crate) struct FindingCollector {
    raw_findings: Vec<Finding>,
    pub stats: LintStats,
}

fn severity_rank(severity: Severity) -> u8 {
    match severity {
        Severity::Info => 1,
        Severity::Warn => 2,
        Severity::Fail => 3,
    }
}

fn is_preferred_over(candidate: &Finding, existing: &Finding) -> bool {
    let cand_rank = severity_rank(candidate.severity);
    let exist_rank = severity_rank(existing.severity);
    if cand_rank != exist_rank {
        return cand_rank > exist_rank;
    }
    let cand_ext = candidate.extent_mm.unwrap_or(-1.0);
    let exist_ext = existing.extent_mm.unwrap_or(-1.0);
    cand_ext > exist_ext
}

fn grid_cell_coord(val: f64, inv_tol: f64) -> Option<i64> {
    let scaled = (val * inv_tol).floor();
    let min_cell = (i64::MIN / 4) as f64;
    let max_cell = (i64::MAX / 4) as f64;
    if !(min_cell..=max_cell).contains(&scaled) {
        return None;
    }
    Some(scaled as i64)
}

/// Collapses findings sharing `(layer_index, code)` whose pins lie within `dedup_tol_mm` of an
/// already-kept finding, retaining the higher severity / larger `extent_mm`.
fn deduplicate_findings(raw: Vec<Finding>, dedup_tol_mm: f64) -> Vec<Finding> {
    if !dedup_tol_mm.is_finite() || dedup_tol_mm <= 0.0 || raw.len() <= 1 {
        return raw;
    }

    let inv_tol = 1.0 / dedup_tol_mm;
    let mut kept: Vec<Finding> = Vec::with_capacity(raw.len());
    // Spatial hash bucket keyed by (layer_index, code, cell_x, cell_y) -> indices in `kept`.
    let mut grid: HashMap<(Option<u16>, DefectCode, i64, i64), Vec<usize>> = HashMap::new();
    // Fallback list for coordinates too large for grid cells.
    let mut overflow: HashMap<(Option<u16>, DefectCode), Vec<usize>> = HashMap::new();

    for finding in raw {
        let Some(pin) = finding.pin.filter(|p| p.is_finite()) else {
            kept.push(finding);
            continue;
        };

        let mut matched_idx: Option<usize> = None;
        if let (Some(cx), Some(cy)) = (
            grid_cell_coord(pin.x, inv_tol),
            grid_cell_coord(pin.y, inv_tol),
        ) {
            'cell_search: for dx in -1..=1 {
                for dy in -1..=1 {
                    let key = (finding.layer_index, finding.code, cx + dx, cy + dy);
                    if let Some(bucket) = grid.get(&key) {
                        for &idx in bucket {
                            if kept[idx]
                                .pin
                                .is_some_and(|ep| pin.distance_to(ep) <= dedup_tol_mm)
                            {
                                matched_idx = Some(idx);
                                break 'cell_search;
                            }
                        }
                    }
                }
            }

            if let Some(idx) = matched_idx {
                if is_preferred_over(&finding, &kept[idx]) {
                    kept[idx] = finding;
                }
            } else {
                let idx = kept.len();
                kept.push(finding);
                grid.entry((kept[idx].layer_index, kept[idx].code, cx, cy))
                    .or_default()
                    .push(idx);
            }
        } else {
            let key = (finding.layer_index, finding.code);
            if let Some(bucket) = overflow.get(&key) {
                for &idx in bucket {
                    if kept[idx]
                        .pin
                        .is_some_and(|ep| pin.distance_to(ep) <= dedup_tol_mm)
                    {
                        matched_idx = Some(idx);
                        break;
                    }
                }
            }
            if let Some(idx) = matched_idx {
                if is_preferred_over(&finding, &kept[idx]) {
                    kept[idx] = finding;
                }
            } else {
                let idx = kept.len();
                kept.push(finding);
                overflow.entry(key).or_default().push(idx);
            }
        }
    }

    kept
}

impl FindingCollector {
    fn new() -> Self {
        Self {
            raw_findings: Vec::new(),
            stats: LintStats::default(),
        }
    }

    pub(crate) fn push(&mut self, finding: Finding) {
        self.raw_findings.push(finding);
    }

    fn finalize(mut self, dedup_tol_mm: f64, max_per_code: usize) -> (Vec<Finding>, LintStats) {
        let deduped = deduplicate_findings(self.raw_findings, dedup_tol_mm);
        let mut counts_by_code: HashMap<DefectCode, usize> = HashMap::new();
        let mut final_findings: Vec<Finding> = Vec::with_capacity(deduped.len());

        for finding in deduped {
            let count = counts_by_code.entry(finding.code).or_insert(0);
            if *count >= max_per_code {
                self.stats.suppressed_findings += 1;
                continue;
            }
            *count += 1;

            match finding.code {
                DefectCode::ZeroLengthSegment => self.stats.zero_length_count += 1,
                DefectCode::MicroGap => self.stats.micro_gap_count += 1,
                DefectCode::MicroKink => self.stats.micro_kink_count += 1,
                DefectCode::OpenContour => self.stats.open_contour_count += 1,
                DefectCode::TinyStrayContour => self.stats.tiny_stray_count += 1,
                DefectCode::DuplicateOverlap => self.stats.duplicate_overlap_count += 1,
                DefectCode::PartialOverlap => self.stats.partial_overlap_count += 1,
                DefectCode::SelfIntersection => self.stats.self_intersection_count += 1,
                DefectCode::CrossingSegments => self.stats.crossing_segments_count += 1,
                _ => {}
            }

            final_findings.push(finding);
        }

        (final_findings, self.stats)
    }
}

/// Runs the full $O(N \log N)$ `rstar`-indexed geometric preflight suite on a [`CutDocument`]
/// directly over exact `cut-ir` primitives (`Line`, `Arc`, `CubicBez`).
pub fn lint_document(doc: &CutDocument, cfg: &LintConfig) -> LintReport {
    let mut layer_map: HashMap<u16, &LayerMeta> = HashMap::with_capacity(doc.layers.len());
    let mut layer_ops: HashMap<u16, OperationKind> = HashMap::with_capacity(doc.layers.len());
    for layer in &doc.layers {
        layer_map.insert(layer.index, layer);
        layer_ops.insert(layer.index, layer.operation);
    }

    let active_flags: Vec<bool> = doc
        .contours
        .iter()
        .map(|contour| {
            if !cfg.ignore_non_output_layers {
                return true;
            }
            match layer_map.get(&contour.layer_index) {
                Some(layer) => {
                    layer.do_output
                        && !layer.is_tool_layer
                        && layer.operation != OperationKind::Image
                        && layer.operation != OperationKind::Tool
                }
                None => true,
            }
        })
        .collect();

    let mut collector = FindingCollector::new();

    let (seg_refs, active_contours) =
        gaps::check_gaps_and_collect_segments(&doc.contours, &active_flags, cfg, &mut collector);

    collector.stats.active_contours = active_contours;
    collector.stats.segments_checked = seg_refs.len();

    let tree = RTree::bulk_load(seg_refs.clone());
    let overlap_pairs = overlaps::check_overlaps(&seg_refs, &tree, cfg, &mut collector);
    intersections::check_intersections(
        &doc.contours,
        &layer_ops,
        &seg_refs,
        &tree,
        &overlap_pairs,
        cfg,
        &mut collector,
    );

    let (findings, stats) = collector.finalize(cfg.pin_dedup_tol_mm, cfg.max_findings_per_code);
    let verdict_report = evaluate_verdict(doc, &findings);
    LintReport {
        verdict_report,
        findings,
        stats,
    }
}

#[cfg(test)]
mod tests {
    use super::{crate_version, LintConfig};

    #[test]
    fn crate_version_and_defaults_match_spec() {
        assert_eq!(crate_version(), "0.1.0");
        let cfg = LintConfig::default();
        assert!((cfg.connected_tol_mm - 1e-4).abs() <= 1e-12);
        assert!((cfg.micro_gap_max_mm - 0.05).abs() <= 1e-12);
        assert!((cfg.overlap_tol_mm - 0.025).abs() <= 1e-12);
        assert!((cfg.min_overlap_len_mm - 0.05).abs() <= 1e-12);
        assert!((cfg.zero_length_tol_mm - 1e-4).abs() <= 1e-12);
        assert!((cfg.tiny_contour_max_diag_mm - 0.25).abs() <= 1e-12);
        assert!((cfg.micro_kink_ignore_mm - 0.025).abs() <= 1e-12);
        assert!((cfg.micro_kink_warn_max_mm - 0.25).abs() <= 1e-12);
        assert!((cfg.pin_dedup_tol_mm - 0.05).abs() <= 1e-12);
        assert!(cfg.ignore_non_output_layers);
        assert_eq!(cfg.max_findings_per_code, 250);
    }
}
