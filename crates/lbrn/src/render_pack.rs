use std::collections::BTreeMap;

use crate::ast::{DocumentStats, LbrnDocument, ProjectMeta, UnsupportedFeature};
use crate::colors::{layer_code, layer_hex_color};
use crate::geometry::{evaluate_document, DocumentBounds, EvalWarning, PathCmd};
use crate::settings::{
    is_tool_layer, resolve_cut_setting, CutSettingRaw, CutType, ResolvedCutSetting, SubLayerRaw,
};

/// RenderPack opcode: `MoveTo(x, y)` (consumes 2 `f32` coords).
pub const OP_MOVE_TO: u8 = 0;
/// RenderPack opcode: `LineTo(x, y)` (consumes 2 `f32` coords).
pub const OP_LINE_TO: u8 = 1;
/// RenderPack opcode: `CubicTo(c1x, c1y, c2x, c2y, ex, ey)` (consumes 6 `f32` coords).
pub const OP_CUBIC_TO: u8 = 2;
/// RenderPack opcode: `ClosePath` (consumes 0 `f32` coords).
pub const OP_CLOSE_PATH: u8 = 3;

/// Resolved metadata for a single cut or tool layer in the `RenderPack`.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct RenderLayerMeta {
    pub cut_index: u8,
    pub code: String,
    pub hex_color: String,
    pub is_tool_layer: bool,
    pub resolved: ResolvedCutSetting,
    pub sub_layers: Vec<SubLayerRaw>,
    pub cut_length_mm: f64,
    pub entity_count: usize,
}

/// Serializable metadata bundle accompanying the flat binary `RenderPack` typed arrays.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct RenderPackMeta {
    pub project_meta: ProjectMeta,
    pub bounds: Option<DocumentBounds>,
    pub layers: Vec<RenderLayerMeta>,
    pub active_cut_length_mm: f64,
    pub non_output_length_mm: f64,
    pub stats: DocumentStats,
    pub unsupported_features: Vec<UnsupportedFeature>,
    pub warnings: Vec<EvalWarning>,
}

/// Flat binary render representation designed for zero-copy TypedArray transfer to Canvas 2D.
///
/// Layout invariants:
/// - `coords`: interleaved `[x, y, ...]` in world millimeters (`f32`)
/// - `ops`: command byte stream (`0 = MoveTo`, `1 = LineTo`, `2 = CubicTo`, `3 = ClosePath`)
/// - `entity_spans`: stride 6 (`[entity_id, cut_index, op_start, op_len, coord_start, flags]`)
/// - `entity_aabbs`: stride 4 (`[min_x, min_y, max_x, max_y]`), aligned 1:1 with `entity_spans`
#[derive(Debug, Clone, PartialEq)]
pub struct RenderPack {
    pub coords: Vec<f32>,
    pub ops: Vec<u8>,
    pub entity_spans: Vec<u32>,
    pub entity_aabbs: Vec<f32>,
    pub meta: RenderPackMeta,
}

/// Evaluates `doc` and packs all exact vector geometry into flat TypedArray-ready buffers.
pub fn build_render_pack(doc: &LbrnDocument) -> RenderPack {
    let evaluated = evaluate_document(doc);

    let mut coords: Vec<f32> = Vec::new();
    let mut ops: Vec<u8> = Vec::new();
    let mut entity_spans: Vec<u32> = Vec::with_capacity(evaluated.entities.len() * 6);
    let mut entity_aabbs: Vec<f32> = Vec::with_capacity(evaluated.entities.len() * 4);
    let mut entity_counts: BTreeMap<u8, usize> = BTreeMap::new();

    for entity in &evaluated.entities {
        let op_start = u32::try_from(ops.len()).unwrap_or(u32::MAX);
        let coord_start = u32::try_from(coords.len()).unwrap_or(u32::MAX);

        for &cmd in &entity.cmds {
            match cmd {
                PathCmd::MoveTo(p) => {
                    ops.push(OP_MOVE_TO);
                    coords.push(p.x as f32);
                    coords.push(p.y as f32);
                }
                PathCmd::LineTo(p) => {
                    ops.push(OP_LINE_TO);
                    coords.push(p.x as f32);
                    coords.push(p.y as f32);
                }
                PathCmd::CubicTo { c1, c2, end } => {
                    ops.push(OP_CUBIC_TO);
                    coords.push(c1.x as f32);
                    coords.push(c1.y as f32);
                    coords.push(c2.x as f32);
                    coords.push(c2.y as f32);
                    coords.push(end.x as f32);
                    coords.push(end.y as f32);
                }
                PathCmd::Close => {
                    ops.push(OP_CLOSE_PATH);
                }
            }
        }

        let op_end = u32::try_from(ops.len()).unwrap_or(u32::MAX);
        let op_len = op_end.saturating_sub(op_start);

        entity_spans.push(entity.entity_id.0);
        entity_spans.push(u32::from(entity.cut_index));
        entity_spans.push(op_start);
        entity_spans.push(op_len);
        entity_spans.push(coord_start);
        entity_spans.push(entity.flags);

        entity_aabbs.push(entity.aabb.min_x as f32);
        entity_aabbs.push(entity.aabb.min_y as f32);
        entity_aabbs.push(entity.aabb.max_x as f32);
        entity_aabbs.push(entity.aabb.max_y as f32);

        *entity_counts.entry(entity.cut_index).or_insert(0) += 1;
    }

    let mut raw_by_index: BTreeMap<u8, CutSettingRaw> = BTreeMap::new();
    for setting in &doc.cut_settings {
        raw_by_index.insert(setting.index, setting.clone());
    }
    for &cut_index in entity_counts.keys() {
        raw_by_index.entry(cut_index).or_insert_with(|| CutSettingRaw {
            cut_type: if is_tool_layer(cut_index) {
                CutType::Tool
            } else {
                CutType::Cut
            },
            index: cut_index,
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
        let cut_length_mm = evaluated
            .layer_lengths_mm
            .get(&cut_index)
            .copied()
            .unwrap_or(0.0);
        let entity_count = entity_counts.get(&cut_index).copied().unwrap_or(0);
        let tool = is_tool_layer(cut_index) || raw.cut_type == CutType::Tool;

        layers.push(RenderLayerMeta {
            cut_index,
            code: layer_code(cut_index),
            hex_color: layer_hex_color(cut_index).to_string(),
            is_tool_layer: tool,
            resolved,
            sub_layers: raw.sub_layers,
            cut_length_mm,
            entity_count,
        });
    }

    let meta = RenderPackMeta {
        project_meta: doc.meta.clone(),
        bounds: evaluated.bounds,
        layers,
        active_cut_length_mm: evaluated.active_cut_length_mm,
        non_output_length_mm: evaluated.non_output_length_mm,
        stats: doc.stats,
        unsupported_features: doc.unsupported_features.clone(),
        warnings: evaluated.warnings,
    };

    RenderPack {
        coords,
        ops,
        entity_spans,
        entity_aabbs,
        meta,
    }
}
