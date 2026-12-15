use std::collections::HashMap;

use usvg::tiny_skia_path::{PathSegment, Point};

use crate::geom::{Contour, ContourState, Pt, Segment};
use crate::model::{
    CutDocument, FormatAudit, LayerMeta, OperationKind, SourceFormat, SourceProvenance, Units,
};

use super::audit::RawAuditOutcome;
use super::{SvgError, SvgParseLimits};

/// Conversion factor from 96-DPI SVG pixels to canonical millimeters.
const PX_TO_MM: f64 = 25.4 / 96.0;
const CLOSE_EPSILON_MM: f64 = 1e-5;

struct LayerRegistry {
    by_hex: HashMap<String, u16>,
    layers: Vec<LayerMeta>,
}

impl LayerRegistry {
    fn new() -> Self {
        Self {
            by_hex: HashMap::new(),
            layers: Vec::new(),
        }
    }

    fn get_or_insert(&mut self, hex_color: String, operation: OperationKind) -> (u16, String) {
        if let Some(&existing_idx) = self.by_hex.get(&hex_color) {
            let code = format!("S{existing_idx:02}");
            return (existing_idx, code);
        }

        let index = u16::try_from(self.layers.len()).unwrap_or(u16::MAX);
        let code = format!("S{index:02}");
        let op_label = match operation {
            OperationKind::Cut => "Cut",
            OperationKind::Score => "Score",
            OperationKind::Engrave => "Engrave",
            OperationKind::Image => "Image",
            OperationKind::Tool => "Tool",
            OperationKind::Bend => "Bend",
            OperationKind::Unknown => "Layer",
        };
        let name = format!("SVG {op_label} ({hex_color})");

        self.by_hex.insert(hex_color.clone(), index);
        self.layers.push(LayerMeta {
            index,
            code: code.clone(),
            name,
            hex_color,
            operation,
            do_output: true,
            is_tool_layer: false,
            hidden: false,
            kerf_mm: None,
            sublayer_kerfs_mm: Vec::new(),
        });

        (index, code)
    }
}

struct ExtractState<'a> {
    limits: &'a SvgParseLimits,
    layers: LayerRegistry,
    contours: Vec<Contour>,
    next_entity_id: u32,
    next_contour_id: u32,
    total_segments: usize,
}

impl<'a> ExtractState<'a> {
    fn new(limits: &'a SvgParseLimits) -> Self {
        Self {
            limits,
            layers: LayerRegistry::new(),
            contours: Vec::new(),
            next_entity_id: 1,
            next_contour_id: 1,
            total_segments: 0,
        }
    }

    fn push_segment(&mut self, segments: &mut Vec<Segment>, seg: Segment) -> Result<(), SvgError> {
        self.total_segments = self.total_segments.saturating_add(1);
        if self.total_segments > self.limits.max_output_segments {
            return Err(SvgError::LimitExceeded(format!(
                "output segment count exceeded max_output_segments {}",
                self.limits.max_output_segments
            )));
        }
        segments.push(seg);
        Ok(())
    }

    fn flush_subpath(
        &mut self,
        segments: &mut Vec<Segment>,
        explicit_close: bool,
        layer_index: u16,
        provenance: &SourceProvenance,
    ) {
        if segments.is_empty() {
            return;
        }

        let closed = explicit_close
            || match (segments.first(), segments.last()) {
                (Some(first), Some(last)) => {
                    first.start().distance_to(last.end()) <= CLOSE_EPSILON_MM
                }
                _ => false,
            };
        let state = if closed {
            ContourState::Closed
        } else {
            ContourState::Open
        };

        let id = self.next_contour_id;
        self.next_contour_id = self.next_contour_id.saturating_add(1);

        self.contours.push(Contour {
            id,
            layer_index,
            segments: std::mem::take(segments),
            closed,
            state,
            provenance: provenance.clone(),
        });
    }
}

/// Converts a normalized `usvg::Tree` into a canonical `CutDocument` without flattening
/// cubic or quadratic Bézier curves to polylines.
pub(crate) fn convert_usvg_tree(
    tree: &usvg::Tree,
    units: Units,
    raw: &RawAuditOutcome,
    source_bytes_len: usize,
    limits: &SvgParseLimits,
) -> Result<CutDocument, SvgError> {
    let mut state = ExtractState::new(limits);

    // Explicit iterative traversal preserving left-to-right document order.
    let mut stack: Vec<&usvg::Node> = Vec::new();
    for child in tree.root().children().iter().rev() {
        stack.push(child);
    }

    while let Some(node) = stack.pop() {
        match node {
            usvg::Node::Group(group) => {
                for child in group.children().iter().rev() {
                    stack.push(child);
                }
            }
            usvg::Node::Path(path) => {
                extract_path(path, &mut state)?;
            }
            _ => {
                // `Node::Image` (and `Node::Text` if enabled) are audited in Stage-0.
            }
        }
    }

    Ok(CutDocument {
        format: SourceFormat::Svg,
        units,
        layers: state.layers.layers,
        contours: state.contours,
        unsupported_entities: raw.unsupported_entities.clone(),
        ingest_warnings: raw.ingest_warnings.clone(),
        raw_path_count: raw.audit.raw_path_count,
        source_bytes_len,
        format_audit: FormatAudit::Svg(raw.audit.clone()),
    })
}

fn extract_path(path: &usvg::Path, state: &mut ExtractState<'_>) -> Result<(), SvgError> {
    if !path.is_visible() {
        return Ok(());
    }

    let (hex_color, operation) = resolve_path_layer_style(path);
    let (layer_index, layer_code) = state.layers.get_or_insert(hex_color, operation);

    let entity_id = state.next_entity_id;
    state.next_entity_id = state.next_entity_id.saturating_add(1);

    let source_handle = if path.id().is_empty() {
        None
    } else {
        Some(path.id().to_string())
    };
    let provenance = SourceProvenance {
        entity_id,
        format: SourceFormat::Svg,
        source_layer: Some(layer_code),
        source_handle,
        source_line: None,
    };

    let transform = path.abs_transform();
    let mut segments: Vec<Segment> = Vec::new();
    let mut subpath_start: Option<Pt> = None;
    let mut current_pt: Option<Pt> = None;

    for seg in path.data().segments() {
        match seg {
            PathSegment::MoveTo(p) => {
                state.flush_subpath(&mut segments, false, layer_index, &provenance);
                let pt = transform_point_mm(&transform, p)?;
                subpath_start = Some(pt);
                current_pt = Some(pt);
            }
            PathSegment::LineTo(p) => {
                let end = transform_point_mm(&transform, p)?;
                if let Some(start) = current_pt {
                    state.push_segment(&mut segments, Segment::Line { start, end })?;
                } else {
                    subpath_start = Some(end);
                }
                current_pt = Some(end);
            }
            PathSegment::QuadTo(q1_raw, p2_raw) => {
                let q1 = transform_point_mm(&transform, q1_raw)?;
                let p2 = transform_point_mm(&transform, p2_raw)?;
                if let Some(p0) = current_pt {
                    // Exact degree elevation from quadratic (p0, q1, p2) to cubic (p0, c1, c2, p2).
                    let c1 = Pt::new(
                        p0.x + (2.0 / 3.0) * (q1.x - p0.x),
                        p0.y + (2.0 / 3.0) * (q1.y - p0.y),
                    );
                    let c2 = Pt::new(
                        p2.x + (2.0 / 3.0) * (q1.x - p2.x),
                        p2.y + (2.0 / 3.0) * (q1.y - p2.y),
                    );
                    state.push_segment(
                        &mut segments,
                        Segment::CubicBez {
                            p0,
                            p1: c1,
                            p2: c2,
                            p3: p2,
                        },
                    )?;
                } else {
                    subpath_start = Some(p2);
                }
                current_pt = Some(p2);
            }
            PathSegment::CubicTo(c1_raw, c2_raw, p3_raw) => {
                let p1 = transform_point_mm(&transform, c1_raw)?;
                let p2 = transform_point_mm(&transform, c2_raw)?;
                let p3 = transform_point_mm(&transform, p3_raw)?;
                if let Some(p0) = current_pt {
                    state.push_segment(&mut segments, Segment::CubicBez { p0, p1, p2, p3 })?;
                } else {
                    subpath_start = Some(p3);
                }
                current_pt = Some(p3);
            }
            PathSegment::Close => {
                if let (Some(cur), Some(start)) = (current_pt, subpath_start) {
                    if cur.distance_to(start) > CLOSE_EPSILON_MM {
                        state.push_segment(
                            &mut segments,
                            Segment::Line {
                                start: cur,
                                end: start,
                            },
                        )?;
                    }
                    state.flush_subpath(&mut segments, true, layer_index, &provenance);
                }
                subpath_start = None;
                current_pt = None;
            }
        }
    }

    state.flush_subpath(&mut segments, false, layer_index, &provenance);
    Ok(())
}

fn transform_point_mm(t: &usvg::Transform, p: Point) -> Result<Pt, SvgError> {
    let px = f64::from(p.x);
    let py = f64::from(p.y);
    let sx = f64::from(t.sx);
    let kx = f64::from(t.kx);
    let ky = f64::from(t.ky);
    let sy = f64::from(t.sy);
    let tx = f64::from(t.tx);
    let ty = f64::from(t.ty);

    let x_mm = (sx * px + kx * py + tx) * PX_TO_MM;
    let y_mm = (ky * px + sy * py + ty) * PX_TO_MM;
    let pt = Pt::new(x_mm, y_mm);
    if !pt.is_finite() {
        return Err(SvgError::InvalidSvg(
            "non-finite coordinate encountered during SVG path transform".to_string(),
        ));
    }
    Ok(pt)
}

fn resolve_path_layer_style(path: &usvg::Path) -> (String, OperationKind) {
    if let Some(usvg::Paint::Color(color)) = path.stroke().map(usvg::Stroke::paint) {
        return classify_rgb(color.red, color.green, color.blue);
    }
    if let Some(usvg::Paint::Color(color)) = path.fill().map(usvg::Fill::paint) {
        return classify_rgb(color.red, color.green, color.blue);
    }
    ("#000000".to_string(), OperationKind::Cut)
}

fn classify_rgb(red: u8, green: u8, blue: u8) -> (String, OperationKind) {
    let hex = format!("#{red:02X}{green:02X}{blue:02X}");
    let op = match (red, green, blue) {
        (255, 0, 0) => OperationKind::Cut,
        (0, 0, 255) => OperationKind::Score,
        _ => OperationKind::Cut,
    };
    (hex, op)
}
