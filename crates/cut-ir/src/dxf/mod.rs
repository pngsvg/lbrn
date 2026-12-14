//! Hardened, zero-extra-dependency, streaming safe-Rust ASCII DXF reader producing canonical
//! [`CutDocument`] geometry with exact curve preservation.

mod convert;
mod lexer;
mod spline;
mod transform;

use std::fmt;

use crate::model::CutDocument;

/// Admission limits enforced during Stage-0 streaming DXF lexing, parsing, spline
/// decomposition, and `BLOCK` / `INSERT` / `MINSERT` instantiation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct DxfParseLimits {
    /// Maximum raw input byte length (default: 64 MiB).
    pub max_total_bytes: usize,
    /// Maximum ASCII lines scanned (default: 5,000,000).
    pub max_lines: usize,
    /// Maximum raw entities parsed across `BLOCKS` and `ENTITIES` (default: 500,000).
    pub max_entities: usize,
    /// Maximum `BLOCK` definitions stored (default: 10,000).
    pub max_blocks: usize,
    /// Maximum nested `INSERT` recursion depth (default: 32).
    pub max_insert_depth: usize,
    /// Maximum total instantiated `Segment` primitives emitted into `CutDocument` (default: 2,000,000).
    pub max_instantiated_segments: usize,
    /// Maximum control points permitted on a single `SPLINE` entity (default: 100,000).
    pub max_spline_control_points: usize,
    /// Maximum knot values permitted on a single `SPLINE` entity (default: 100,000).
    pub max_spline_knots: usize,
}

impl Default for DxfParseLimits {
    fn default() -> Self {
        Self {
            max_total_bytes: 64 * 1024 * 1024,
            max_lines: 5_000_000,
            max_entities: 500_000,
            max_blocks: 10_000,
            max_insert_depth: 32,
            max_instantiated_segments: 2_000_000,
            max_spline_control_points: 100_000,
            max_spline_knots: 100_000,
        }
    }
}

/// Raw pre-normalization DXF audit metadata captured while streaming the file.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct DxfRawAudit {
    pub acad_version: Option<String>,
    pub codepage: Option<String>,
    pub insunits: Option<i32>,
    pub measurement: Option<i32>,
    pub legacy_codepage_used: bool,
    pub paper_space_entity_count: usize,
    pub block_count: usize,
    pub insert_count: usize,
    pub spline_count: usize,
    pub unsupported_count: usize,
}

/// Error returned when Stage-0 admission, ASCII DXF lexing, numeric validation, or block
/// expansion fails.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum DxfError {
    UnsupportedBinaryDxf,
    LimitExceeded(String),
    InvalidGroupCode {
        line: usize,
        raw: String,
    },
    InvalidNumber {
        line: usize,
        code: i32,
        raw: String,
    },
    UnexpectedEof(String),
    MalformedStructure(String),
}

impl fmt::Display for DxfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedBinaryDxf => {
                write!(f, "binary DXF files are not supported; export ASCII DXF")
            }
            Self::LimitExceeded(msg) => write!(f, "DXF limit exceeded: {msg}"),
            Self::InvalidGroupCode { line, raw } => {
                write!(f, "invalid DXF group code at line {line}: \"{raw}\"")
            }
            Self::InvalidNumber { line, code, raw } => {
                write!(
                    f,
                    "invalid numeric value for group code {code} at line {line}: \"{raw}\""
                )
            }
            Self::UnexpectedEof(msg) => write!(f, "unexpected EOF in DXF input: {msg}"),
            Self::MalformedStructure(msg) => write!(f, "malformed DXF structure: {msg}"),
        }
    }
}

impl std::error::Error for DxfError {}

/// Parses raw ASCII DXF bytes through Stage-0 admission caps and converts exact 2D geometry
/// (`LINE`, `CIRCLE`, `ARC`, `LWPOLYLINE`, 2D `POLYLINE`, `ELLIPSE`, non-rational degree 1–3
/// `SPLINE`, and nested `BLOCK`/`INSERT`/`MINSERT`) into a canonical [`CutDocument`].
pub fn from_dxf_bytes(
    input: &[u8],
    limits: &DxfParseLimits,
) -> Result<(CutDocument, DxfRawAudit), DxfError> {
    if input.len() > limits.max_total_bytes {
        return Err(DxfError::LimitExceeded(format!(
            "input size {} bytes exceeds max_total_bytes {}",
            input.len(),
            limits.max_total_bytes
        )));
    }

    let lexer = lexer::DxfLexer::new(input, limits.max_lines)?;
    convert::parse_dxf_stream(lexer, limits)
}
