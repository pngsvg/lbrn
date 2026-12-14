//! Stage-0 raw SVG XML audit (`roxmltree` + `svgtypes`) and lossless `usvg` normalization
//! into canonical [`CutDocument`] geometry.

mod audit;
mod convert;

use std::fmt;

use crate::model::CutDocument;

/// Admission limits enforced during Stage-0 raw XML auditing and `usvg` path extraction.
///
/// All caps are checked before handing the XML tree to `usvg` (or while extracting
/// normalized segments) to prevent memory exhaustion, billion-laughs DTD bombs, and
/// recursive or exponentially expanding `<use>` graphs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SvgParseLimits {
    /// Maximum raw input byte length (default: 32 MiB).
    pub max_total_bytes: usize,
    /// Maximum XML element nesting depth (default: 64).
    pub max_xml_depth: usize,
    /// Maximum XML nodes permitted by `roxmltree` (default: 500,000).
    pub max_xml_nodes: usize,
    /// Maximum attributes on any single XML element (default: 128).
    pub max_attrs_per_element: usize,
    /// Maximum raw or transitively expanded `<use>` instances (default: 10,000).
    pub max_use_elements: usize,
    /// Maximum transitive `<use>` reference nesting depth (default: 16).
    pub max_use_nesting_depth: usize,
    /// Maximum total output `Segment` primitives emitted into `CutDocument` (default: 2,000,000).
    pub max_output_segments: usize,
}

impl Default for SvgParseLimits {
    fn default() -> Self {
        Self {
            max_total_bytes: 32 * 1024 * 1024,
            max_xml_depth: 64,
            max_xml_nodes: 500_000,
            max_attrs_per_element: 128,
            max_use_elements: 10_000,
            max_use_nesting_depth: 16,
            max_output_segments: 2_000_000,
        }
    }
}

/// Raw pre-normalization SVG audit counters captured from the source XML before `usvg`
/// simplifies or drops unsupported constructs.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SvgRawAudit {
    pub raw_path_count: usize,
    pub text_count: usize,
    pub clip_path_count: usize,
    pub mask_count: usize,
    pub filter_count: usize,
    pub image_count: usize,
    pub gradient_or_pattern_count: usize,
    pub even_odd_count: usize,
    pub style_tag_count: usize,
    pub has_physical_units: bool,
}

/// Error returned when Stage-0 admission, XML parsing, or `usvg` normalization fails.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SvgError {
    LimitExceeded(String),
    InvalidUtf8(String),
    InvalidXml(String),
    InvalidSvg(String),
    UsvgError(String),
}

impl fmt::Display for SvgError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LimitExceeded(msg) => write!(f, "SVG limit exceeded: {msg}"),
            Self::InvalidUtf8(msg) => write!(f, "invalid UTF-8 in SVG input: {msg}"),
            Self::InvalidXml(msg) => write!(f, "invalid XML in SVG input: {msg}"),
            Self::InvalidSvg(msg) => write!(f, "invalid SVG document: {msg}"),
            Self::UsvgError(msg) => write!(f, "usvg normalization failed: {msg}"),
        }
    }
}

impl std::error::Error for SvgError {}

/// Parses and audits raw SVG bytes through Stage-0 admission guards (`roxmltree` + `svgtypes`),
/// then normalizes vector geometry losslessly via `usvg` into a canonical [`CutDocument`].
pub fn from_svg_bytes(
    input: &[u8],
    limits: &SvgParseLimits,
) -> Result<(CutDocument, SvgRawAudit), SvgError> {
    let text = audit::validate_input_bytes(input, limits)?;
    let xml_doc = audit::parse_xml_strict(text, limits)?;
    let outcome = audit::audit_svg_xml(&xml_doc, limits)?;

    let opt = usvg::Options {
        resources_dir: None,
        dpi: 96.0,
        ..usvg::Options::default()
    };
    let resolvers = usvg::Resolvers::default();
    let tree = usvg::Tree::from_xmltree(&xml_doc, &opt, &resolvers)
        .map_err(|err| SvgError::UsvgError(err.to_string()))?;

    let doc = convert::convert_usvg_tree(&tree, outcome.units, &outcome, limits)?;
    Ok((doc, outcome.audit))
}
