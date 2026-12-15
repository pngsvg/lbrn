#![forbid(unsafe_code)]

pub mod geom;
pub mod model;
pub mod verdict;

#[cfg(feature = "lbrn")]
pub mod from_lbrn;

#[cfg(feature = "svg")]
pub mod svg;

#[cfg(feature = "dxf")]
pub mod dxf;

#[cfg(feature = "dxf")]
pub use dxf::{from_dxf_bytes, DxfError, DxfParseLimits};
#[cfg(feature = "lbrn")]
pub use from_lbrn::{from_lbrn_bytes, from_lbrn_document};
pub use geom::{compute_arc_params, ArcParams, BBox, Contour, ContourState, Pt, Segment, Winding};
pub use model::{
    CutDocument, DocumentMetrics, DxfRawAudit, FormatAudit, IngestWarning, LayerMeta,
    OperationKind, SourceFormat, SourceProvenance, SvgRawAudit, Units, UnsupportedEntity,
};
#[cfg(feature = "svg")]
pub use svg::{from_svg_bytes, SvgError, SvgParseLimits};
pub use verdict::{
    evaluate_verdict, DefectCode, Finding, PassProof, Severity, Verdict, VerdictReport,
};

/// Returns the semantic version of the `cut-ir` core library.
pub fn crate_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[cfg(test)]
mod tests {
    use super::crate_version;

    #[test]
    fn crate_version_matches_manifest() {
        assert_eq!(crate_version(), "0.2.1");
    }
}
