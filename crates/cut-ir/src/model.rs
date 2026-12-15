use std::collections::HashMap;

use crate::geom::{BBox, Contour, Pt};

/// Source file format from which a `CutDocument` was ingested.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum SourceFormat {
    Lbrn,
    Lbrn2,
    Svg,
    Dxf,
}

/// Physical unit declaration of the ingested source document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Units {
    Millimeters,
    Inches,
    Undeclared,
}

impl Units {
    /// Returns `true` when the document explicitly declared a physical unit system.
    pub const fn is_declared(&self) -> bool {
        !matches!(self, Self::Undeclared)
    }

    /// Multiplier that converts native source coordinates into canonical millimeters,
    /// or `None` if units were not declared.
    pub const fn scale_to_mm(&self) -> Option<f64> {
        match self {
            Self::Millimeters => Some(1.0),
            Self::Inches => Some(25.4),
            Self::Undeclared => None,
        }
    }
}

/// Traceability record linking an IR contour back to its original entity in the source file.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SourceProvenance {
    pub entity_id: u32,
    pub format: SourceFormat,
    pub source_layer: Option<String>,
    pub source_handle: Option<String>,
    pub source_line: Option<u32>,
}

/// Semantic CAM operation type assigned to a layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum OperationKind {
    Cut,
    Score,
    Engrave,
    Image,
    Tool,
    Bend,
    Unknown,
}

/// Layer metadata preserved across all supported CAM formats.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct LayerMeta {
    pub index: u16,
    pub code: String,
    pub name: String,
    pub hex_color: String,
    pub operation: OperationKind,
    pub do_output: bool,
    pub is_tool_layer: bool,
    pub hidden: bool,
    pub kerf_mm: Option<f64>,
    #[cfg_attr(feature = "serde", serde(default))]
    pub sublayer_kerfs_mm: Vec<f64>,
}

impl LayerMeta {
    /// Returns `true` when this layer or any LightBurn sub-layer declares a finite non-zero kerf.
    pub fn has_any_kerf(&self) -> bool {
        self.kerf_mm.is_some_and(|v| v.is_finite() && v.abs() > 1e-6)
            || self
                .sublayer_kerfs_mm
                .iter()
                .any(|&v| v.is_finite() && v.abs() > 1e-6)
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
    #[cfg_attr(feature = "serde", serde(default))]
    pub distorted_lwpolyline_arcs: usize,
}

/// Format-specific pre-normalization audit metadata attached directly to a [`CutDocument`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum FormatAudit {
    #[default]
    None,
    Svg(SvgRawAudit),
    Dxf(DxfRawAudit),
}

/// Record of an entity or modifier in the source file that could not be faithfully translated
/// into exact `cut-ir` geometry. Any non-empty list prevents a `Verdict::Pass`.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct UnsupportedEntity {
    pub entity_id: Option<u32>,
    pub format: SourceFormat,
    pub tag_or_type: String,
    pub reason: String,
    pub location: Option<Pt>,
}

/// Non-fatal ingestion warning (e.g., missing `<BackupPath>` on a `<Text>` node).
/// Any non-empty list downgrades an otherwise clean document to `Verdict::Warn`.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct IngestWarning {
    pub entity_id: Option<u32>,
    pub code: String,
    pub message: String,
    pub location: Option<Pt>,
}

/// Aggregate geometric and diagnostic summary computed from a `CutDocument`.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct DocumentMetrics {
    pub contour_count: usize,
    pub closed_contour_count: usize,
    pub open_contour_count: usize,
    pub segment_count: usize,
    pub active_cut_length_mm: f64,
    pub non_output_length_mm: f64,
    pub total_length_mm: f64,
    pub bbox: Option<BBox>,
    pub layer_count: usize,
    pub unsupported_count: usize,
    pub warning_count: usize,
}

/// Canonical 2D CAM intermediate document consumed by downstream geometry checks and toolpaths.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct CutDocument {
    pub format: SourceFormat,
    pub units: Units,
    pub layers: Vec<LayerMeta>,
    pub contours: Vec<Contour>,
    pub unsupported_entities: Vec<UnsupportedEntity>,
    pub ingest_warnings: Vec<IngestWarning>,
    pub raw_path_count: usize,
    #[cfg_attr(feature = "serde", serde(default))]
    pub source_bytes_len: usize,
    #[cfg_attr(feature = "serde", serde(default))]
    pub format_audit: FormatAudit,
}

impl CutDocument {
    /// Computes aggregate length, closure, bounding-box, and diagnostic metrics for this document.
    pub fn metrics(&self) -> DocumentMetrics {
        let mut layer_map: HashMap<u16, &LayerMeta> = HashMap::with_capacity(self.layers.len());
        for layer in &self.layers {
            layer_map.insert(layer.index, layer);
        }

        let mut closed_contour_count = 0usize;
        let mut open_contour_count = 0usize;
        let mut segment_count = 0usize;
        let mut active_cut_length_mm = 0.0_f64;
        let mut non_output_length_mm = 0.0_f64;
        let mut bbox: Option<BBox> = None;

        for contour in &self.contours {
            if contour.closed {
                closed_contour_count += 1;
            } else {
                open_contour_count += 1;
            }
            segment_count += contour.segments.len();

            if let Some(cb) = contour.bbox() {
                match &mut bbox {
                    Some(existing) => existing.expand_bbox(&cb),
                    None => bbox = Some(cb),
                }
            }

            let len = contour.length();
            let is_non_output = layer_map.get(&contour.layer_index).is_some_and(|layer| {
                layer.is_tool_layer
                    || !layer.do_output
                    || layer.operation == OperationKind::Image
            });

            if is_non_output {
                non_output_length_mm += len;
            } else {
                active_cut_length_mm += len;
            }
        }

        DocumentMetrics {
            contour_count: self.contours.len(),
            closed_contour_count,
            open_contour_count,
            segment_count,
            active_cut_length_mm,
            non_output_length_mm,
            total_length_mm: active_cut_length_mm + non_output_length_mm,
            bbox,
            layer_count: self.layers.len(),
            unsupported_count: self.unsupported_entities.len(),
            warning_count: self.ingest_warnings.len(),
        }
    }
}
