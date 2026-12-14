#![forbid(unsafe_code)]

mod gaps;
mod index;
mod intersections;
mod overlaps;

use std::collections::HashMap;

use cut_ir::{
    evaluate_verdict, CutDocument, DefectCode, Finding, LayerMeta, OperationKind, VerdictReport,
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
    /// overlapping cut segments.
    pub overlap_tol_mm: f64,
    /// Minimum shared arc/line length (mm) required before reporting an overlap defect.
    pub min_overlap_len_mm: f64,
    /// Maximum segment length (mm) classified as a `DefectCode::ZeroLengthSegment`.
    pub zero_length_tol_mm: f64,
    /// Maximum bounding-box diagonal (mm) for a standalone contour to be classified as
    /// `DefectCode::TinyStrayContour`.
    pub tiny_contour_max_diag_mm: f64,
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
            overlap_tol_mm: 0.01,
            min_overlap_len_mm: 0.05,
            zero_length_tol_mm: 1e-4,
            tiny_contour_max_diag_mm: 0.25,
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
    max_per_code: usize,
    counts_by_code: HashMap<DefectCode, usize>,
    pub findings: Vec<Finding>,
    pub stats: LintStats,
}

impl FindingCollector {
    fn new(max_per_code: usize) -> Self {
        Self {
            max_per_code,
            counts_by_code: HashMap::new(),
            findings: Vec::new(),
            stats: LintStats::default(),
        }
    }

    pub(crate) fn push(&mut self, finding: Finding) {
        let count = self.counts_by_code.entry(finding.code).or_insert(0);
        if *count >= self.max_per_code {
            self.stats.suppressed_findings += 1;
            return;
        }
        *count += 1;

        match finding.code {
            DefectCode::ZeroLengthSegment => self.stats.zero_length_count += 1,
            DefectCode::MicroGap => self.stats.micro_gap_count += 1,
            DefectCode::OpenContour => self.stats.open_contour_count += 1,
            DefectCode::TinyStrayContour => self.stats.tiny_stray_count += 1,
            DefectCode::DuplicateOverlap => self.stats.duplicate_overlap_count += 1,
            DefectCode::PartialOverlap => self.stats.partial_overlap_count += 1,
            DefectCode::SelfIntersection => self.stats.self_intersection_count += 1,
            DefectCode::CrossingSegments => self.stats.crossing_segments_count += 1,
            _ => {}
        }

        self.findings.push(finding);
    }
}

/// Runs the full $O(N \log N)$ `rstar`-indexed geometric preflight suite on a [`CutDocument`]
/// directly over exact `cut-ir` primitives (`Line`, `Arc`, `CubicBez`).
pub fn lint_document(doc: &CutDocument, cfg: &LintConfig) -> LintReport {
    let mut layer_map: HashMap<u16, &LayerMeta> = HashMap::with_capacity(doc.layers.len());
    for layer in &doc.layers {
        layer_map.insert(layer.index, layer);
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

    let mut collector = FindingCollector::new(cfg.max_findings_per_code);

    let (seg_refs, active_contours) =
        gaps::check_gaps_and_collect_segments(&doc.contours, &active_flags, cfg, &mut collector);

    collector.stats.active_contours = active_contours;
    collector.stats.segments_checked = seg_refs.len();

    let tree = RTree::bulk_load(seg_refs.clone());
    let overlap_pairs = overlaps::check_overlaps(&seg_refs, &tree, cfg, &mut collector);
    intersections::check_intersections(&seg_refs, &tree, &overlap_pairs, cfg, &mut collector);

    let verdict_report = evaluate_verdict(doc, &collector.findings);
    LintReport {
        verdict_report,
        findings: collector.findings,
        stats: collector.stats,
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
        assert!((cfg.overlap_tol_mm - 0.01).abs() <= 1e-12);
        assert!((cfg.min_overlap_len_mm - 0.05).abs() <= 1e-12);
        assert!((cfg.zero_length_tol_mm - 1e-4).abs() <= 1e-12);
        assert!((cfg.tiny_contour_max_diag_mm - 0.25).abs() <= 1e-12);
        assert!(cfg.ignore_non_output_layers);
        assert_eq!(cfg.max_findings_per_code, 250);
    }
}
