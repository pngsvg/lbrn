use std::fmt;

/// Identifies which Stage-0 admission or runtime cap was exceeded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum LimitKind {
    TotalBytes,
    NonBitmapXmlBytes,
    SingleBitmapBytes,
    TotalBitmapBytes,
    XmlDepth,
    GroupDepth,
    XmlNodes,
    AttrsPerElement,
    VertsPerList,
    InstantiatedVerts,
    InstantiatedPrims,
}

impl fmt::Display for LimitKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = match self {
            Self::TotalBytes => "max_total_bytes",
            Self::NonBitmapXmlBytes => "max_non_bitmap_xml_bytes",
            Self::SingleBitmapBytes => "max_single_bitmap_bytes",
            Self::TotalBitmapBytes => "max_total_bitmap_bytes",
            Self::XmlDepth => "max_xml_depth",
            Self::GroupDepth => "max_group_depth",
            Self::XmlNodes => "max_xml_nodes",
            Self::AttrsPerElement => "max_attrs_per_element",
            Self::VertsPerList => "max_verts_per_list",
            Self::InstantiatedVerts => "max_instantiated_verts",
            Self::InstantiatedPrims => "max_instantiated_prims",
        };
        f.write_str(label)
    }
}

/// Structured error returned by the Stage-0 admission guard and LBRN XML parser.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum LbrnError {
    /// Input exceeded a configured safety or anti-DoS cap.
    LimitExceeded { kind: LimitKind, limit: usize },
    /// Input bytes were not valid UTF-8.
    InvalidUtf8 { detail: String },
    /// XML failed well-formedness checks.
    InvalidXml { detail: String },
    /// Root element was not `<LightBurnProject>`.
    InvalidRootElement { found: String },
    /// A numeric value failed parsing, was out of range, or was `NaN` / `Inf`.
    InvalidNumber { context: String, raw: String },
    /// A `<VertList>`, `<PrimList>`, or geometry element was syntactically malformed.
    InvalidGeometrySyntax { context: String, detail: String },
    /// A primitive referenced a vertex index outside `0..vert_count`.
    InvalidVertexIndex { index: u32, vert_count: usize },
    /// A shape referenced a `VertID` or `PrimID` that was not previously defined.
    UnknownReference { kind: String, id: u32 },
}

impl fmt::Display for LbrnError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LimitExceeded { kind, limit } => {
                write!(f, "admission limit exceeded: {kind} (max {limit})")
            }
            Self::InvalidUtf8 { detail } => write!(f, "invalid UTF-8 input: {detail}"),
            Self::InvalidXml { detail } => write!(f, "malformed XML: {detail}"),
            Self::InvalidRootElement { found } => {
                write!(f, "expected <LightBurnProject> root element, found <{found}>")
            }
            Self::InvalidNumber { context, raw } => {
                write!(f, "invalid numeric value in {context}: '{raw}'")
            }
            Self::InvalidGeometrySyntax { context, detail } => {
                write!(f, "invalid geometry syntax in {context}: {detail}")
            }
            Self::InvalidVertexIndex { index, vert_count } => {
                write!(
                    f,
                    "vertex index {index} out of bounds for list of length {vert_count}"
                )
            }
            Self::UnknownReference { kind, id } => {
                write!(f, "unknown {kind} reference: {id}")
            }
        }
    }
}

impl std::error::Error for LbrnError {}
