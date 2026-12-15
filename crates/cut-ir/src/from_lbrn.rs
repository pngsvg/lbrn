use std::collections::BTreeMap;

use lbrn::{
    evaluate_document, is_tool_layer, layer_code, layer_hex_color, resolve_cut_setting,
    CutSettingRaw, CutType, LbrnDocument, PathCmd, WarningKind, FLAG_IS_BITMAP,
};

use crate::geom::{Contour, ContourState, Pt, Segment};
use crate::model::{
    CutDocument, FormatAudit, IngestWarning, LayerMeta, OperationKind, SourceFormat,
    SourceProvenance, Units, UnsupportedEntity,
};

const CLOSE_EPSILON_MM: f64 = 1e-5;

/// Parses raw `.lbrn` / `.lbrn2` bytes through `lbrn::parse_lbrn` and converts into a
/// canonical [`CutDocument`] with `source_bytes_len = bytes.len()` and `format_audit = FormatAudit::None`.
pub fn from_lbrn_bytes(
    bytes: &[u8],
    limits: &lbrn::ParseLimits,
) -> Result<CutDocument, lbrn::LbrnError> {
    let parsed = lbrn::parse_lbrn(bytes, limits)?;
    let mut doc = from_lbrn_document(&parsed);
    doc.source_bytes_len = bytes.len();
    Ok(doc)
}

/// Converts a parsed `lbrn::LbrnDocument` into a canonical `CutDocument` without flattening
/// cubic Bézier curves to polylines.
///
/// - Multi-subpath shapes are split into separate [`Contour`]s sharing the same
///   `SourceProvenance.entity_id`.
/// - Unrecognized features in `doc.unsupported_features` map to `unsupported_entities`,
///   guaranteeing `evaluate_verdict` cannot return `Verdict::Pass`.
/// - Missing `<BackupPath>` warnings map to `ingest_warnings`, downgrading clean docs to `Warn`.
pub fn from_lbrn_document(doc: &LbrnDocument) -> CutDocument {
    let evaluated = evaluate_document(doc);

    let format = match doc.meta.format_version.as_deref() {
        Some("0") | None => SourceFormat::Lbrn,
        Some(_) => SourceFormat::Lbrn2,
    };

    let mut raw_by_index: BTreeMap<u8, CutSettingRaw> = BTreeMap::new();
    for setting in &doc.cut_settings {
        raw_by_index.insert(setting.index, setting.clone());
    }
    for entity in &evaluated.entities {
        raw_by_index
            .entry(entity.cut_index)
            .or_insert_with(|| CutSettingRaw {
                cut_type: if is_tool_layer(entity.cut_index) {
                    CutType::Tool
                } else {
                    CutType::Cut
                },
                index: entity.cut_index,
                name: None,
                speed: None,
                max_power: None,
                min_power: None,
                interval: None,
                num_passes: None,
                kerf: None,
                do_output: None,
                hide: None,
                priority: None,
                mode: None,
                sub_layers: Vec::new(),
            });
    }

    let mut layers = Vec::with_capacity(raw_by_index.len());
    for (cut_index, raw) in raw_by_index {
        let resolved = resolve_cut_setting(&raw);
        let code = layer_code(cut_index);
        let hex_color = layer_hex_color(cut_index).to_string();
        let tool = is_tool_layer(cut_index) || raw.cut_type == CutType::Tool;
        let operation = map_operation(raw.cut_type, tool);
        let do_output = if tool { false } else { resolved.do_output.value };

        let sublayer_kerfs_mm: Vec<f64> = raw
            .sub_layers
            .iter()
            .filter_map(|sub| sub.kerf)
            .filter(|&v| v.is_finite() && v.abs() > 1e-6)
            .collect();

        layers.push(LayerMeta {
            index: u16::from(cut_index),
            code,
            name: resolved.name.value,
            hex_color,
            operation,
            do_output,
            is_tool_layer: tool,
            hidden: resolved.hide.value,
            kerf_mm: raw.kerf,
            sublayer_kerfs_mm,
        });
    }

    let mut contours: Vec<Contour> = Vec::new();
    let mut ingest_warnings: Vec<IngestWarning> = Vec::new();
    let mut next_contour_id: u32 = 1;
    let mut raw_path_count: usize = 0;

    for entity in &evaluated.entities {
        if (entity.flags & FLAG_IS_BITMAP) != 0 {
            ingest_warnings.push(IngestWarning {
                entity_id: Some(entity.entity_id.0),
                code: "RasterBitmap".to_string(),
                message: format!(
                    "Bitmap entity #{} omitted from vector contours (raster image)",
                    entity.entity_id.0
                ),
                location: Some(Pt::new(
                    0.5 * (entity.aabb.min_x + entity.aabb.max_x),
                    0.5 * (entity.aabb.min_y + entity.aabb.max_y),
                )),
            });
            continue;
        }

        raw_path_count += 1;
        let provenance = SourceProvenance {
            entity_id: entity.entity_id.0,
            format,
            source_layer: Some(layer_code(entity.cut_index)),
            source_handle: None,
            source_line: None,
        };

        split_cmds_into_contours(
            &entity.cmds,
            u16::from(entity.cut_index),
            &provenance,
            &mut next_contour_id,
            &mut contours,
        );
    }

    for warning in &evaluated.warnings {
        let code = match warning.kind {
            WarningKind::MissingBackupPath => "MissingBackupPath",
        };
        ingest_warnings.push(IngestWarning {
            entity_id: Some(warning.entity_id.0),
            code: code.to_string(),
            message: warning.message.clone(),
            location: None,
        });
    }

    let unsupported_entities = doc
        .unsupported_features
        .iter()
        .map(|u| UnsupportedEntity {
            entity_id: u.entity_id.map(|id| id.0),
            format,
            tag_or_type: u.tag_or_type.clone(),
            reason: u.reason.clone(),
            location: None,
        })
        .collect();

    CutDocument {
        format,
        units: Units::Millimeters,
        layers,
        contours,
        unsupported_entities,
        ingest_warnings,
        raw_path_count,
        source_bytes_len: doc.stats.total_bytes,
        format_audit: FormatAudit::None,
    }
}

fn map_operation(cut_type: CutType, is_tool: bool) -> OperationKind {
    if is_tool {
        return OperationKind::Tool;
    }
    match cut_type {
        CutType::Cut => OperationKind::Cut,
        CutType::Scan | CutType::OffsetFill => OperationKind::Engrave,
        CutType::Image => OperationKind::Image,
        CutType::Tool => OperationKind::Tool,
    }
}

fn flush_subpath(
    segments: &mut Vec<Segment>,
    explicit_close: bool,
    layer_index: u16,
    provenance: &SourceProvenance,
    next_contour_id: &mut u32,
    out: &mut Vec<Contour>,
) {
    if segments.is_empty() {
        return;
    }

    let closed = explicit_close
        || match (segments.first(), segments.last()) {
            (Some(first), Some(last)) => first.start().distance_to(last.end()) <= CLOSE_EPSILON_MM,
            _ => false,
        };
    let state = if closed {
        ContourState::Closed
    } else {
        ContourState::Open
    };

    let id = *next_contour_id;
    *next_contour_id = next_contour_id.saturating_add(1);

    out.push(Contour {
        id,
        layer_index,
        segments: std::mem::take(segments),
        closed,
        state,
        provenance: provenance.clone(),
    });
}

fn split_cmds_into_contours(
    cmds: &[PathCmd],
    layer_index: u16,
    provenance: &SourceProvenance,
    next_contour_id: &mut u32,
    out: &mut Vec<Contour>,
) {
    let mut segments: Vec<Segment> = Vec::new();
    let mut subpath_start: Option<Pt> = None;
    let mut current_pt: Option<Pt> = None;

    for &cmd in cmds {
        match cmd {
            PathCmd::MoveTo(p) => {
                flush_subpath(
                    &mut segments,
                    false,
                    layer_index,
                    provenance,
                    next_contour_id,
                    out,
                );
                let pt = Pt::new(p.x, p.y);
                subpath_start = Some(pt);
                current_pt = Some(pt);
            }
            PathCmd::LineTo(p) => {
                let end = Pt::new(p.x, p.y);
                if let Some(start) = current_pt {
                    segments.push(Segment::Line { start, end });
                } else {
                    subpath_start = Some(end);
                }
                current_pt = Some(end);
            }
            PathCmd::CubicTo { c1, c2, end } => {
                let end_pt = Pt::new(end.x, end.y);
                if let Some(p0) = current_pt {
                    segments.push(Segment::CubicBez {
                        p0,
                        p1: Pt::new(c1.x, c1.y),
                        p2: Pt::new(c2.x, c2.y),
                        p3: end_pt,
                    });
                } else {
                    subpath_start = Some(end_pt);
                }
                current_pt = Some(end_pt);
            }
            PathCmd::Close => {
                if let (Some(cur), Some(start)) = (current_pt, subpath_start) {
                    if cur.distance_to(start) > CLOSE_EPSILON_MM {
                        segments.push(Segment::Line { start: cur, end: start });
                    }
                    flush_subpath(
                        &mut segments,
                        true,
                        layer_index,
                        provenance,
                        next_contour_id,
                        out,
                    );
                }
                subpath_start = None;
                current_pt = None;
            }
        }
    }

    flush_subpath(
        &mut segments,
        false,
        layer_index,
        provenance,
        next_contour_id,
        out,
    );
}
