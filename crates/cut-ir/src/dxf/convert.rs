use std::collections::HashMap;
use std::f64::consts::{PI, TAU};

use crate::geom::{Contour, ContourState, Pt, Segment};
use crate::model::{
    CutDocument, FormatAudit, IngestWarning, LayerMeta, OperationKind, SourceFormat,
    SourceProvenance, Units, UnsupportedEntity,
};

use super::lexer::{DxfLexer, GroupPair};
use super::spline::{decompose_spline, SplineOutcome};
use super::transform::{
    arc_to_transformed_cubics, ellipse_to_transformed_cubics, ocs_to_wcs_2d, transform_segment,
    Affine2D, OcsTransform,
};
use super::{DxfError, DxfParseLimits, DxfRawAudit};

const CLOSE_EPSILON_MM: f64 = 1e-5;
const MAX_RECORDED_UNSUPPORTED: usize = 256;

struct RawLayer {
    name: String,
    aci_color: i32,
    flags: i32,
    plot_flag: i32,
}

struct BlockDef {
    base: Pt,
    entities: Vec<RawEntity>,
}

struct EntityCommon {
    layer: String,
    handle: Option<String>,
    line: usize,
    paper_space: bool,
    extrusion: (f64, f64, f64),
}

impl EntityCommon {
    fn new(line: usize) -> Self {
        Self {
            layer: "0".to_string(),
            handle: None,
            line,
            paper_space: false,
            extrusion: (0.0, 0.0, 1.0),
        }
    }

    fn apply_common_pair(
        &mut self,
        pair: &GroupPair<'_>,
        legacy_codepage_used: &mut bool,
    ) -> Result<bool, DxfError> {
        match pair.code {
            5 => {
                let h = pair.decode_trimmed_string(legacy_codepage_used);
                if !h.is_empty() {
                    self.handle = Some(h);
                }
                Ok(true)
            }
            8 => {
                let l = pair.decode_trimmed_string(legacy_codepage_used);
                if !l.is_empty() {
                    self.layer = l;
                }
                Ok(true)
            }
            67 => {
                self.paper_space = pair.as_i32()? == 1;
                Ok(true)
            }
            210 => {
                self.extrusion.0 = pair.as_f64()?;
                Ok(true)
            }
            220 => {
                self.extrusion.1 = pair.as_f64()?;
                Ok(true)
            }
            230 => {
                self.extrusion.2 = pair.as_f64()?;
                Ok(true)
            }
            _ => Ok(false),
        }
    }
}

struct RawEntity {
    common: EntityCommon,
    kind: RawEntityKind,
}

enum RawEntityKind {
    Line {
        p0: Pt,
        p1: Pt,
    },
    Circle {
        center: Pt,
        radius: f64,
    },
    Arc {
        center: Pt,
        radius: f64,
        start_deg: f64,
        end_deg: f64,
    },
    LwPolyline {
        vertices: Vec<(Pt, f64)>,
        closed: bool,
    },
    Polyline2D {
        vertices: Vec<(Pt, f64)>,
        closed: bool,
    },
    Ellipse {
        center: Pt,
        major_axis: Pt,
        ratio: f64,
        start_param: f64,
        end_param: f64,
    },
    Spline {
        degree: usize,
        flags: i32,
        knots: Vec<f64>,
        control_points: Vec<Pt>,
        weights: Vec<f64>,
    },
    Insert {
        block_name: String,
        insert_pt: Pt,
        scale_x: f64,
        scale_y: f64,
        rot_deg: f64,
        cols: i32,
        rows: i32,
        col_spacing: f64,
        row_spacing: f64,
    },
    Unsupported {
        tag: String,
        reason: String,
    },
}

struct LayerTable {
    by_name: HashMap<String, u16>,
    layers: Vec<LayerMeta>,
}

impl LayerTable {
    fn new() -> Self {
        Self {
            by_name: HashMap::new(),
            layers: Vec::new(),
        }
    }

    fn register_raw(&mut self, raw: RawLayer) {
        let is_off = raw.aci_color < 0;
        let is_frozen = (raw.flags & 1) != 0;
        let hidden = is_off || is_frozen;
        let do_output = !hidden && raw.plot_flag != 0;
        let abs_aci = raw.aci_color.unsigned_abs();
        let (hex_color, operation) = map_aci_color(abs_aci);

        if let Some(&existing_idx) = self.by_name.get(&raw.name) {
            if let Some(layer) = self.layers.get_mut(usize::from(existing_idx)) {
                layer.hex_color = hex_color.to_string();
                layer.operation = operation;
                layer.hidden = hidden;
                layer.do_output = do_output;
            }
            return;
        }

        let index = u16::try_from(self.layers.len()).unwrap_or(u16::MAX);
        self.by_name.insert(raw.name.clone(), index);
        self.layers.push(LayerMeta {
            index,
            code: format!("L{index:02}"),
            name: raw.name,
            hex_color: hex_color.to_string(),
            operation,
            do_output,
            is_tool_layer: false,
            hidden,
            kerf_mm: None,
            sublayer_kerfs_mm: Vec::new(),
        });
    }

    fn ensure_layer(&mut self, name: &str) -> u16 {
        if let Some(&idx) = self.by_name.get(name) {
            return idx;
        }
        let index = u16::try_from(self.layers.len()).unwrap_or(u16::MAX);
        self.by_name.insert(name.to_string(), index);
        self.layers.push(LayerMeta {
            index,
            code: format!("L{index:02}"),
            name: name.to_string(),
            hex_color: "#000000".to_string(),
            operation: OperationKind::Cut,
            do_output: true,
            is_tool_layer: false,
            hidden: false,
            kerf_mm: None,
            sublayer_kerfs_mm: Vec::new(),
        });
        index
    }
}

struct ParseCtx<'a> {
    limits: &'a DxfParseLimits,
    audit: DxfRawAudit,
    total_raw_entities: usize,
    layer_table: LayerTable,
    blocks: HashMap<String, BlockDef>,
    model_entities: Vec<RawEntity>,
}

impl<'a> ParseCtx<'a> {
    fn new(limits: &'a DxfParseLimits) -> Self {
        Self {
            limits,
            audit: DxfRawAudit::default(),
            total_raw_entities: 0,
            layer_table: LayerTable::new(),
            blocks: HashMap::new(),
            model_entities: Vec::new(),
        }
    }

    fn bump_raw_entity(&mut self) -> Result<(), DxfError> {
        self.total_raw_entities = self.total_raw_entities.saturating_add(1);
        if self.total_raw_entities > self.limits.max_entities {
            return Err(DxfError::LimitExceeded(format!(
                "raw DXF entity count exceeded max_entities {}",
                self.limits.max_entities
            )));
        }
        Ok(())
    }
}

/// Streams a complete ASCII DXF input and converts all exact 2D entities into a `CutDocument`.
pub(crate) fn parse_dxf_stream(
    mut lexer: DxfLexer<'_>,
    source_bytes_len: usize,
    limits: &DxfParseLimits,
) -> Result<(CutDocument, DxfRawAudit), DxfError> {
    let mut ctx = ParseCtx::new(limits);

    while let Some(pair) = lexer.next_pair()? {
        if pair.code != 0 {
            continue;
        }
        if pair.value_eq_ignore_ascii_case("EOF") {
            break;
        }
        if pair.value_eq_ignore_ascii_case("SECTION") {
            let Some(name_pair) = lexer.next_pair()? else {
                break;
            };
            if name_pair.code != 2 {
                skip_to_endsec(&mut lexer)?;
                continue;
            }
            if name_pair.value_eq_ignore_ascii_case("HEADER") {
                parse_header_section(&mut lexer, &mut ctx)?;
            } else if name_pair.value_eq_ignore_ascii_case("TABLES") {
                parse_tables_section(&mut lexer, &mut ctx)?;
            } else if name_pair.value_eq_ignore_ascii_case("BLOCKS") {
                parse_blocks_section(&mut lexer, &mut ctx)?;
            } else if name_pair.value_eq_ignore_ascii_case("ENTITIES") {
                parse_entities_section(&mut lexer, &mut ctx)?;
            } else {
                skip_to_endsec(&mut lexer)?;
            }
        }
    }

    ctx.audit.block_count = ctx.blocks.len();

    let mut emitter = Emitter::new(limits, &mut ctx.layer_table, &ctx.blocks, &mut ctx.audit);
    let (units, unit_scale) = resolve_units(
        emitter.audit.insunits,
        emitter.audit.measurement,
        &mut emitter.ingest_warnings,
    );

    if emitter.audit.legacy_codepage_used {
        let cp = emitter
            .audit
            .codepage
            .as_deref()
            .unwrap_or("ANSI_1252 (inferred)");
        emitter.ingest_warnings.push(IngestWarning {
            entity_id: None,
            code: "LegacyDxfCodepage".to_string(),
            message: format!(
                "Decoded non-UTF-8 pre-R2007 DXF text using Windows-1252 fallback ($DWGCODEPAGE={cp})"
            ),
            location: None,
        });
    }

    if emitter.audit.paper_space_entity_count > 0 {
        emitter.ingest_warnings.push(IngestWarning {
            entity_id: None,
            code: "PaperSpaceEntitiesSkipped".to_string(),
            message: format!(
                "Skipped {} Paper Space (group 67=1) entity(ies) from vector cut contours",
                emitter.audit.paper_space_entity_count
            ),
            location: None,
        });
    }

    let root_xform = Affine2D::scale(unit_scale, unit_scale);
    let mut in_progress: Vec<String> = Vec::new();
    for ent in &ctx.model_entities {
        emitter.emit_entity(ent, &root_xform, None, 0, &mut in_progress)?;
    }

    let Emitter {
        contours,
        unsupported_entities,
        ingest_warnings,
        raw_path_count,
        ..
    } = emitter;

    let doc = CutDocument {
        format: SourceFormat::Dxf,
        units,
        layers: ctx.layer_table.layers,
        contours,
        unsupported_entities,
        ingest_warnings,
        raw_path_count,
        source_bytes_len,
        format_audit: FormatAudit::Dxf(ctx.audit.clone()),
    };

    Ok((doc, ctx.audit))
}

fn skip_to_endsec(lexer: &mut DxfLexer<'_>) -> Result<(), DxfError> {
    while let Some(pair) = lexer.next_pair()? {
        if pair.code == 0
            && (pair.value_eq_ignore_ascii_case("ENDSEC") || pair.value_eq_ignore_ascii_case("EOF"))
        {
            break;
        }
    }
    Ok(())
}

fn parse_header_section(lexer: &mut DxfLexer<'_>, ctx: &mut ParseCtx<'_>) -> Result<(), DxfError> {
    let mut current_var: Option<String> = None;
    while let Some(pair) = lexer.next_pair()? {
        if pair.code == 0 {
            if pair.value_eq_ignore_ascii_case("ENDSEC") || pair.value_eq_ignore_ascii_case("EOF") {
                break;
            }
            continue;
        }
        if pair.code == 9 {
            let var_name = pair
                .decode_trimmed_string(&mut ctx.audit.legacy_codepage_used)
                .to_ascii_uppercase();
            current_var = Some(var_name);
            continue;
        }
        let Some(var) = current_var.as_deref() else {
            continue;
        };
        match (var, pair.code) {
            ("$ACADVER", 1) => {
                ctx.audit.acad_version =
                    Some(pair.decode_trimmed_string(&mut ctx.audit.legacy_codepage_used));
            }
            ("$DWGCODEPAGE", 3) => {
                ctx.audit.codepage =
                    Some(pair.decode_trimmed_string(&mut ctx.audit.legacy_codepage_used));
            }
            ("$INSUNITS", 70) => {
                ctx.audit.insunits = Some(pair.as_i32()?);
            }
            ("$MEASUREMENT", 70) => {
                ctx.audit.measurement = Some(pair.as_i32()?);
            }
            _ => {}
        }
    }
    Ok(())
}

fn parse_tables_section(lexer: &mut DxfLexer<'_>, ctx: &mut ParseCtx<'_>) -> Result<(), DxfError> {
    while let Some(pair) = lexer.next_pair()? {
        if pair.code != 0 {
            continue;
        }
        if pair.value_eq_ignore_ascii_case("ENDSEC") || pair.value_eq_ignore_ascii_case("EOF") {
            break;
        }
        if pair.value_eq_ignore_ascii_case("TABLE") {
            let mut is_layer_table = false;
            while let Some(peek) = lexer.peek_pair()? {
                if peek.code == 0 {
                    break;
                }
                let p = match lexer.next_pair()? {
                    Some(v) => v,
                    None => break,
                };
                if p.code == 2 && p.value_eq_ignore_ascii_case("LAYER") {
                    is_layer_table = true;
                }
            }
            if is_layer_table {
                parse_layer_table(lexer, ctx)?;
            } else {
                skip_to_endtab(lexer)?;
            }
        }
    }
    Ok(())
}

fn skip_to_endtab(lexer: &mut DxfLexer<'_>) -> Result<(), DxfError> {
    while let Some(pair) = lexer.next_pair()? {
        if pair.code == 0
            && (pair.value_eq_ignore_ascii_case("ENDTAB")
                || pair.value_eq_ignore_ascii_case("ENDSEC")
                || pair.value_eq_ignore_ascii_case("EOF"))
        {
            break;
        }
    }
    Ok(())
}

fn parse_layer_table(lexer: &mut DxfLexer<'_>, ctx: &mut ParseCtx<'_>) -> Result<(), DxfError> {
    while let Some(pair) = lexer.next_pair()? {
        if pair.code != 0 {
            continue;
        }
        if pair.value_eq_ignore_ascii_case("ENDTAB")
            || pair.value_eq_ignore_ascii_case("ENDSEC")
            || pair.value_eq_ignore_ascii_case("EOF")
        {
            break;
        }
        if pair.value_eq_ignore_ascii_case("LAYER") {
            let mut name = String::new();
            let mut aci_color: i32 = 7;
            let mut flags: i32 = 0;
            let mut plot_flag: i32 = 1;

            while let Some(peek) = lexer.peek_pair()? {
                if peek.code == 0 {
                    break;
                }
                let p = match lexer.next_pair()? {
                    Some(v) => v,
                    None => break,
                };
                match p.code {
                    2 => {
                        name = p.decode_trimmed_string(&mut ctx.audit.legacy_codepage_used);
                    }
                    62 => {
                        aci_color = p.as_i32()?;
                    }
                    70 => {
                        flags = p.as_i32()?;
                    }
                    290 => {
                        plot_flag = p.as_i32()?;
                    }
                    _ => {}
                }
            }

            if !name.is_empty() {
                ctx.layer_table.register_raw(RawLayer {
                    name,
                    aci_color,
                    flags,
                    plot_flag,
                });
            }
        }
    }
    Ok(())
}

fn parse_blocks_section(lexer: &mut DxfLexer<'_>, ctx: &mut ParseCtx<'_>) -> Result<(), DxfError> {
    while let Some(pair) = lexer.next_pair()? {
        if pair.code != 0 {
            continue;
        }
        if pair.value_eq_ignore_ascii_case("ENDSEC") || pair.value_eq_ignore_ascii_case("EOF") {
            break;
        }
        if pair.value_eq_ignore_ascii_case("BLOCK") {
            if ctx.blocks.len() >= ctx.limits.max_blocks {
                return Err(DxfError::LimitExceeded(format!(
                    "BLOCK definition count exceeded max_blocks {}",
                    ctx.limits.max_blocks
                )));
            }

            let mut block_name = String::new();
            let mut base_x = 0.0;
            let mut base_y = 0.0;

            while let Some(peek) = lexer.peek_pair()? {
                if peek.code == 0 {
                    break;
                }
                let p = match lexer.next_pair()? {
                    Some(v) => v,
                    None => break,
                };
                match p.code {
                    2 => {
                        block_name = p.decode_trimmed_string(&mut ctx.audit.legacy_codepage_used);
                    }
                    10 => {
                        base_x = p.as_f64()?;
                    }
                    20 => {
                        base_y = p.as_f64()?;
                    }
                    _ => {}
                }
            }

            let entities = parse_entity_list(lexer, ctx, true)?;
            if !block_name.is_empty() {
                ctx.blocks.insert(
                    block_name,
                    BlockDef {
                        base: Pt::new(base_x, base_y),
                        entities,
                    },
                );
            }
        }
    }
    Ok(())
}

fn parse_entities_section(lexer: &mut DxfLexer<'_>, ctx: &mut ParseCtx<'_>) -> Result<(), DxfError> {
    let parsed = parse_entity_list(lexer, ctx, false)?;
    for ent in parsed {
        if ent.common.paper_space {
            ctx.audit.paper_space_entity_count =
                ctx.audit.paper_space_entity_count.saturating_add(1);
        } else {
            ctx.model_entities.push(ent);
        }
    }
    Ok(())
}

fn parse_entity_list(
    lexer: &mut DxfLexer<'_>,
    ctx: &mut ParseCtx<'_>,
    stop_at_endblk: bool,
) -> Result<Vec<RawEntity>, DxfError> {
    let mut out: Vec<RawEntity> = Vec::new();

    while let Some(pair) = lexer.next_pair()? {
        if pair.code != 0 {
            continue;
        }
        if pair.value_eq_ignore_ascii_case("EOF") || pair.value_eq_ignore_ascii_case("ENDSEC") {
            break;
        }
        if stop_at_endblk && pair.value_eq_ignore_ascii_case("ENDBLK") {
            // Consume any trailing group codes on ENDBLK before the next 0 tag.
            consume_entity_tail(lexer)?;
            break;
        }
        if pair.value_eq_ignore_ascii_case("SEQEND") {
            consume_entity_tail(lexer)?;
            continue;
        }

        ctx.bump_raw_entity()?;
        let line = pair.code_line;

        if pair.value_eq_ignore_ascii_case("LINE") {
            out.push(parse_line(lexer, ctx, line)?);
        } else if pair.value_eq_ignore_ascii_case("CIRCLE") {
            out.push(parse_circle(lexer, ctx, line)?);
        } else if pair.value_eq_ignore_ascii_case("ARC") {
            out.push(parse_arc(lexer, ctx, line)?);
        } else if pair.value_eq_ignore_ascii_case("LWPOLYLINE") {
            out.push(parse_lwpolyline(lexer, ctx, line)?);
        } else if pair.value_eq_ignore_ascii_case("POLYLINE") {
            out.push(parse_polyline(lexer, ctx, line)?);
        } else if pair.value_eq_ignore_ascii_case("ELLIPSE") {
            out.push(parse_ellipse(lexer, ctx, line)?);
        } else if pair.value_eq_ignore_ascii_case("SPLINE") {
            ctx.audit.spline_count = ctx.audit.spline_count.saturating_add(1);
            out.push(parse_spline(lexer, ctx, line)?);
        } else if pair.value_eq_ignore_ascii_case("INSERT") {
            out.push(parse_insert(lexer, ctx, line)?);
        } else {
            let tag = pair
                .decode_trimmed_string(&mut ctx.audit.legacy_codepage_used)
                .to_ascii_uppercase();
            out.push(parse_unsupported_entity(lexer, ctx, line, tag)?);
        }
    }

    Ok(out)
}

fn consume_entity_tail(lexer: &mut DxfLexer<'_>) -> Result<(), DxfError> {
    while let Some(peek) = lexer.peek_pair()? {
        if peek.code == 0 {
            break;
        }
        let _ = lexer.next_pair()?;
    }
    Ok(())
}

fn parse_line(
    lexer: &mut DxfLexer<'_>,
    ctx: &mut ParseCtx<'_>,
    line: usize,
) -> Result<RawEntity, DxfError> {
    let mut common = EntityCommon::new(line);
    let mut x0 = 0.0;
    let mut y0 = 0.0;
    let mut x1 = 0.0;
    let mut y1 = 0.0;

    while let Some(peek) = lexer.peek_pair()? {
        if peek.code == 0 {
            break;
        }
        let p = match lexer.next_pair()? {
            Some(v) => v,
            None => break,
        };
        if common.apply_common_pair(&p, &mut ctx.audit.legacy_codepage_used)? {
            continue;
        }
        match p.code {
            10 => x0 = p.as_f64()?,
            20 => y0 = p.as_f64()?,
            11 => x1 = p.as_f64()?,
            21 => y1 = p.as_f64()?,
            _ => {}
        }
    }

    Ok(RawEntity {
        common,
        kind: RawEntityKind::Line {
            p0: Pt::new(x0, y0),
            p1: Pt::new(x1, y1),
        },
    })
}

fn parse_circle(
    lexer: &mut DxfLexer<'_>,
    ctx: &mut ParseCtx<'_>,
    line: usize,
) -> Result<RawEntity, DxfError> {
    let mut common = EntityCommon::new(line);
    let mut cx = 0.0;
    let mut cy = 0.0;
    let mut radius = 0.0;

    while let Some(peek) = lexer.peek_pair()? {
        if peek.code == 0 {
            break;
        }
        let p = match lexer.next_pair()? {
            Some(v) => v,
            None => break,
        };
        if common.apply_common_pair(&p, &mut ctx.audit.legacy_codepage_used)? {
            continue;
        }
        match p.code {
            10 => cx = p.as_f64()?,
            20 => cy = p.as_f64()?,
            40 => radius = p.as_f64()?,
            _ => {}
        }
    }

    Ok(RawEntity {
        common,
        kind: RawEntityKind::Circle {
            center: Pt::new(cx, cy),
            radius,
        },
    })
}

fn parse_arc(
    lexer: &mut DxfLexer<'_>,
    ctx: &mut ParseCtx<'_>,
    line: usize,
) -> Result<RawEntity, DxfError> {
    let mut common = EntityCommon::new(line);
    let mut cx = 0.0;
    let mut cy = 0.0;
    let mut radius = 0.0;
    let mut start_deg = 0.0;
    let mut end_deg = 360.0;

    while let Some(peek) = lexer.peek_pair()? {
        if peek.code == 0 {
            break;
        }
        let p = match lexer.next_pair()? {
            Some(v) => v,
            None => break,
        };
        if common.apply_common_pair(&p, &mut ctx.audit.legacy_codepage_used)? {
            continue;
        }
        match p.code {
            10 => cx = p.as_f64()?,
            20 => cy = p.as_f64()?,
            40 => radius = p.as_f64()?,
            50 => start_deg = p.as_f64()?,
            51 => end_deg = p.as_f64()?,
            _ => {}
        }
    }

    Ok(RawEntity {
        common,
        kind: RawEntityKind::Arc {
            center: Pt::new(cx, cy),
            radius,
            start_deg,
            end_deg,
        },
    })
}

fn parse_lwpolyline(
    lexer: &mut DxfLexer<'_>,
    ctx: &mut ParseCtx<'_>,
    line: usize,
) -> Result<RawEntity, DxfError> {
    let mut common = EntityCommon::new(line);
    let mut flags: i32 = 0;
    let mut vertices: Vec<(Pt, f64)> = Vec::new();
    let mut current: Option<(Pt, f64)> = None;

    while let Some(peek) = lexer.peek_pair()? {
        if peek.code == 0 {
            break;
        }
        let p = match lexer.next_pair()? {
            Some(v) => v,
            None => break,
        };
        if common.apply_common_pair(&p, &mut ctx.audit.legacy_codepage_used)? {
            continue;
        }
        match p.code {
            70 => flags = p.as_i32()?,
            10 => {
                if let Some(prev) = current.take() {
                    vertices.push(prev);
                }
                if vertices.len() >= ctx.limits.max_instantiated_segments {
                    return Err(DxfError::LimitExceeded(format!(
                        "LWPOLYLINE vertex count exceeded max_instantiated_segments {}",
                        ctx.limits.max_instantiated_segments
                    )));
                }
                current = Some((Pt::new(p.as_f64()?, 0.0), 0.0));
            }
            20 => {
                if let Some((pt, _)) = current.as_mut() {
                    pt.y = p.as_f64()?;
                }
            }
            42 => {
                if let Some((_, bulge)) = current.as_mut() {
                    *bulge = p.as_f64()?;
                }
            }
            _ => {}
        }
    }

    if let Some(last) = current {
        vertices.push(last);
    }

    Ok(RawEntity {
        common,
        kind: RawEntityKind::LwPolyline {
            vertices,
            closed: (flags & 1) != 0,
        },
    })
}

fn parse_polyline(
    lexer: &mut DxfLexer<'_>,
    ctx: &mut ParseCtx<'_>,
    line: usize,
) -> Result<RawEntity, DxfError> {
    let mut common = EntityCommon::new(line);
    let mut poly_flags: i32 = 0;

    while let Some(peek) = lexer.peek_pair()? {
        if peek.code == 0 {
            break;
        }
        let p = match lexer.next_pair()? {
            Some(v) => v,
            None => break,
        };
        if common.apply_common_pair(&p, &mut ctx.audit.legacy_codepage_used)? {
            continue;
        }
        if p.code == 70 {
            poly_flags = p.as_i32()?;
        }
    }

    let mut vertices: Vec<(Pt, f64)> = Vec::new();
    while let Some(peek) = lexer.peek_pair()? {
        if peek.code != 0 {
            let _ = lexer.next_pair()?;
            continue;
        }
        if peek.value_eq_ignore_ascii_case("VERTEX") {
            let _ = lexer.next_pair()?;
            ctx.bump_raw_entity()?;

            let mut vx = 0.0;
            let mut vy = 0.0;
            let mut bulge = 0.0;
            let mut vflags: i32 = 0;

            while let Some(vp) = lexer.peek_pair()? {
                if vp.code == 0 {
                    break;
                }
                let p = match lexer.next_pair()? {
                    Some(v) => v,
                    None => break,
                };
                match p.code {
                    10 => vx = p.as_f64()?,
                    20 => vy = p.as_f64()?,
                    42 => bulge = p.as_f64()?,
                    70 => vflags = p.as_i32()?,
                    _ => {}
                }
            }

            // Skip spline frame control vertices (16) and polyface mesh face records (128).
            if (vflags & (16 | 128)) == 0 {
                if vertices.len() >= ctx.limits.max_instantiated_segments {
                    return Err(DxfError::LimitExceeded(format!(
                        "POLYLINE vertex count exceeded max_instantiated_segments {}",
                        ctx.limits.max_instantiated_segments
                    )));
                }
                vertices.push((Pt::new(vx, vy), bulge));
            }
        } else if peek.value_eq_ignore_ascii_case("SEQEND") {
            let _ = lexer.next_pair()?;
            consume_entity_tail(lexer)?;
            break;
        } else {
            break;
        }
    }

    if (poly_flags & (16 | 64)) != 0 {
        return Ok(RawEntity {
            common,
            kind: RawEntityKind::Unsupported {
                tag: "3DPolyMesh".to_string(),
                reason: "3D polygon mesh or polyface mesh POLYLINE cannot be represented as exact 2D CAM geometry".to_string(),
            },
        });
    }

    Ok(RawEntity {
        common,
        kind: RawEntityKind::Polyline2D {
            vertices,
            closed: (poly_flags & 1) != 0,
        },
    })
}

fn parse_ellipse(
    lexer: &mut DxfLexer<'_>,
    ctx: &mut ParseCtx<'_>,
    line: usize,
) -> Result<RawEntity, DxfError> {
    let mut common = EntityCommon::new(line);
    let mut cx = 0.0;
    let mut cy = 0.0;
    let mut mx = 1.0;
    let mut my = 0.0;
    let mut ratio = 1.0;
    let mut start_param = 0.0;
    let mut end_param = TAU;

    while let Some(peek) = lexer.peek_pair()? {
        if peek.code == 0 {
            break;
        }
        let p = match lexer.next_pair()? {
            Some(v) => v,
            None => break,
        };
        if common.apply_common_pair(&p, &mut ctx.audit.legacy_codepage_used)? {
            continue;
        }
        match p.code {
            10 => cx = p.as_f64()?,
            20 => cy = p.as_f64()?,
            11 => mx = p.as_f64()?,
            21 => my = p.as_f64()?,
            40 => ratio = p.as_f64()?,
            41 => start_param = p.as_f64()?,
            42 => end_param = p.as_f64()?,
            _ => {}
        }
    }

    Ok(RawEntity {
        common,
        kind: RawEntityKind::Ellipse {
            center: Pt::new(cx, cy),
            major_axis: Pt::new(mx, my),
            ratio,
            start_param,
            end_param,
        },
    })
}

fn parse_spline(
    lexer: &mut DxfLexer<'_>,
    ctx: &mut ParseCtx<'_>,
    line: usize,
) -> Result<RawEntity, DxfError> {
    let mut common = EntityCommon::new(line);
    let mut flags: i32 = 0;
    let mut degree: usize = 3;
    let mut knots: Vec<f64> = Vec::new();
    let mut control_points: Vec<Pt> = Vec::new();
    let mut weights: Vec<f64> = Vec::new();

    while let Some(peek) = lexer.peek_pair()? {
        if peek.code == 0 {
            break;
        }
        let p = match lexer.next_pair()? {
            Some(v) => v,
            None => break,
        };
        if common.apply_common_pair(&p, &mut ctx.audit.legacy_codepage_used)? {
            continue;
        }
        match p.code {
            70 => flags = p.as_i32()?,
            71 => degree = usize::try_from(p.as_i32()?).unwrap_or(0),
            40 => {
                if knots.len() >= ctx.limits.max_spline_knots {
                    return Err(DxfError::LimitExceeded(format!(
                        "SPLINE knot count exceeded max_spline_knots {}",
                        ctx.limits.max_spline_knots
                    )));
                }
                knots.push(p.as_f64()?);
            }
            10 => {
                if control_points.len() >= ctx.limits.max_spline_control_points {
                    return Err(DxfError::LimitExceeded(format!(
                        "SPLINE control point count exceeded max_spline_control_points {}",
                        ctx.limits.max_spline_control_points
                    )));
                }
                control_points.push(Pt::new(p.as_f64()?, 0.0));
            }
            20 => {
                if let Some(last_pt) = control_points.last_mut() {
                    last_pt.y = p.as_f64()?;
                }
            }
            41 => {
                if weights.len() >= ctx.limits.max_spline_control_points {
                    return Err(DxfError::LimitExceeded(format!(
                        "SPLINE weight count exceeded max_spline_control_points {}",
                        ctx.limits.max_spline_control_points
                    )));
                }
                weights.push(p.as_f64()?);
            }
            _ => {}
        }
    }

    Ok(RawEntity {
        common,
        kind: RawEntityKind::Spline {
            degree,
            flags,
            knots,
            control_points,
            weights,
        },
    })
}

fn parse_insert(
    lexer: &mut DxfLexer<'_>,
    ctx: &mut ParseCtx<'_>,
    line: usize,
) -> Result<RawEntity, DxfError> {
    let mut common = EntityCommon::new(line);
    let mut block_name = String::new();
    let mut ix = 0.0;
    let mut iy = 0.0;
    let mut scale_x = 1.0;
    let mut scale_y = 1.0;
    let mut rot_deg = 0.0;
    let mut cols: i32 = 1;
    let mut rows: i32 = 1;
    let mut col_spacing = 0.0;
    let mut row_spacing = 0.0;

    while let Some(peek) = lexer.peek_pair()? {
        if peek.code == 0 {
            break;
        }
        let p = match lexer.next_pair()? {
            Some(v) => v,
            None => break,
        };
        if common.apply_common_pair(&p, &mut ctx.audit.legacy_codepage_used)? {
            continue;
        }
        match p.code {
            2 => block_name = p.decode_trimmed_string(&mut ctx.audit.legacy_codepage_used),
            10 => ix = p.as_f64()?,
            20 => iy = p.as_f64()?,
            41 => scale_x = p.as_f64()?,
            42 => scale_y = p.as_f64()?,
            50 => rot_deg = p.as_f64()?,
            70 => cols = p.as_i32()?,
            71 => rows = p.as_i32()?,
            44 => col_spacing = p.as_f64()?,
            45 => row_spacing = p.as_f64()?,
            _ => {}
        }
    }

    Ok(RawEntity {
        common,
        kind: RawEntityKind::Insert {
            block_name,
            insert_pt: Pt::new(ix, iy),
            scale_x,
            scale_y,
            rot_deg,
            cols,
            rows,
            col_spacing,
            row_spacing,
        },
    })
}

fn parse_unsupported_entity(
    lexer: &mut DxfLexer<'_>,
    ctx: &mut ParseCtx<'_>,
    line: usize,
    tag: String,
) -> Result<RawEntity, DxfError> {
    let mut common = EntityCommon::new(line);
    while let Some(peek) = lexer.peek_pair()? {
        if peek.code == 0 {
            break;
        }
        let p = match lexer.next_pair()? {
            Some(v) => v,
            None => break,
        };
        let _ = common.apply_common_pair(&p, &mut ctx.audit.legacy_codepage_used)?;
    }

    let reason = format!(
        "DXF entity <{tag}> at line {line} cannot be converted to exact 2D CAM vector geometry"
    );
    Ok(RawEntity {
        common,
        kind: RawEntityKind::Unsupported { tag, reason },
    })
}

struct Emitter<'a> {
    limits: &'a DxfParseLimits,
    layer_table: &'a mut LayerTable,
    blocks: &'a HashMap<String, BlockDef>,
    audit: &'a mut DxfRawAudit,
    contours: Vec<Contour>,
    unsupported_entities: Vec<UnsupportedEntity>,
    ingest_warnings: Vec<IngestWarning>,
    next_entity_id: u32,
    next_contour_id: u32,
    total_segments: usize,
    total_insert_expansions: usize,
    raw_path_count: usize,
}

impl<'a> Emitter<'a> {
    fn new(
        limits: &'a DxfParseLimits,
        layer_table: &'a mut LayerTable,
        blocks: &'a HashMap<String, BlockDef>,
        audit: &'a mut DxfRawAudit,
    ) -> Self {
        Self {
            limits,
            layer_table,
            blocks,
            audit,
            contours: Vec::new(),
            unsupported_entities: Vec::new(),
            ingest_warnings: Vec::new(),
            next_entity_id: 1,
            next_contour_id: 1,
            total_segments: 0,
            total_insert_expansions: 0,
            raw_path_count: 0,
        }
    }

    fn alloc_entity_id(&mut self) -> u32 {
        let id = self.next_entity_id;
        self.next_entity_id = self.next_entity_id.saturating_add(1);
        id
    }

    fn record_unsupported(&mut self, entity_id: Option<u32>, tag: &str, reason: String) {
        self.audit.unsupported_count = self.audit.unsupported_count.saturating_add(1);
        if self.unsupported_entities.len() >= MAX_RECORDED_UNSUPPORTED {
            return;
        }
        self.unsupported_entities.push(UnsupportedEntity {
            entity_id,
            format: SourceFormat::Dxf,
            tag_or_type: tag.to_string(),
            reason,
            location: None,
        });
    }

    fn commit_contour(
        &mut self,
        segments: Vec<Segment>,
        explicit_closed: bool,
        layer_index: u16,
        provenance: SourceProvenance,
    ) -> Result<(), DxfError> {
        if segments.is_empty() {
            return Ok(());
        }
        let next_total = self.total_segments.saturating_add(segments.len());
        if next_total > self.limits.max_instantiated_segments {
            return Err(DxfError::LimitExceeded(format!(
                "instantiated segment count {next_total} exceeded max_instantiated_segments {}",
                self.limits.max_instantiated_segments
            )));
        }
        self.total_segments = next_total;

        let closed = explicit_closed
            || segments
                .first()
                .zip(segments.last())
                .is_some_and(|(first, last)| {
                    first.start().distance_to(last.end()) <= CLOSE_EPSILON_MM
                });
        let state = if closed {
            ContourState::Closed
        } else {
            ContourState::Open
        };

        let id = self.next_contour_id;
        self.next_contour_id = self.next_contour_id.saturating_add(1);
        self.raw_path_count = self.raw_path_count.saturating_add(1);

        self.contours.push(Contour {
            id,
            layer_index,
            segments,
            closed,
            state,
            provenance,
        });
        Ok(())
    }

    fn emit_entity(
        &mut self,
        ent: &RawEntity,
        parent_xform: &Affine2D,
        inherited_layer: Option<&str>,
        depth: usize,
        in_progress: &mut Vec<String>,
    ) -> Result<(), DxfError> {
        let effective_layer = match inherited_layer {
            Some(parent_layer) if ent.common.layer == "0" => parent_layer,
            _ => ent.common.layer.as_str(),
        };

        if let RawEntityKind::Unsupported { tag, reason } = &ent.kind {
            let entity_id = self.alloc_entity_id();
            self.record_unsupported(Some(entity_id), tag, reason.clone());
            return Ok(());
        }

        // Check OCS extrusion vector (210, 220, 230) before emitting geometry.
        let (nx, ny, nz) = ent.common.extrusion;
        let ocs_xform = match ocs_to_wcs_2d(nx, ny, nz) {
            OcsTransform::Planar(xf) => xf,
            OcsTransform::NonPlanar => {
                let entity_id = self.alloc_entity_id();
                self.record_unsupported(
                    Some(entity_id),
                    "NonPlanar3dExtrusion",
                    format!(
                        "Entity at line {} has tilted 3D extrusion vector ({nx:.4}, {ny:.4}, {nz:.4}); cannot squash into 2D",
                        ent.common.line
                    ),
                );
                return Ok(());
            }
        };

        // Handle INSERT / MINSERT recursively with cycle, depth, and fan-out guards.
        if let RawEntityKind::Insert {
            block_name,
            insert_pt,
            scale_x,
            scale_y,
            rot_deg,
            cols,
            rows,
            col_spacing,
            row_spacing,
        } = &ent.kind
        {
            return self.expand_insert(
                ent,
                block_name,
                *insert_pt,
                (*scale_x, *scale_y, *rot_deg),
                (*cols, *rows, *col_spacing, *row_spacing),
                parent_xform,
                &ocs_xform,
                effective_layer,
                depth,
                in_progress,
            );
        }

        let layer_index = self.layer_table.ensure_layer(effective_layer);
        let entity_id = self.alloc_entity_id();
        let provenance = SourceProvenance {
            entity_id,
            format: SourceFormat::Dxf,
            source_layer: Some(effective_layer.to_string()),
            source_handle: ent.common.handle.clone(),
            source_line: u32::try_from(ent.common.line).ok(),
        };

        // LINE endpoints are in WCS; planar entities (CIRCLE, ARC, LWPOLYLINE, POLYLINE,
        // ELLIPSE, SPLINE) are transformed by their OCS extrusion frame.
        let total_xform = match &ent.kind {
            RawEntityKind::Line { .. } => *parent_xform,
            _ => parent_xform.mul(&ocs_xform),
        };
        if !total_xform.is_finite() {
            return Err(DxfError::InvalidNumber {
                line: ent.common.line,
                code: 10,
                raw: "non-finite transform".to_string(),
            });
        }

        match &ent.kind {
            RawEntityKind::Line { p0, p1 } => {
                let mut segs = Vec::with_capacity(1);
                transform_segment(Segment::Line { start: *p0, end: *p1 }, &total_xform, &mut segs);
                self.commit_contour(segs, false, layer_index, provenance)?;
            }
            RawEntityKind::Circle { center, radius } => {
                if *radius <= 0.0 || !radius.is_finite() {
                    return Ok(());
                }
                let mut segs = Vec::with_capacity(4);
                if total_xform.is_uniform_similarity() {
                    let right = Pt::new(center.x + *radius, center.y);
                    let left = Pt::new(center.x - *radius, center.y);
                    transform_segment(
                        Segment::Arc {
                            start: right,
                            end: left,
                            bulge: 1.0,
                        },
                        &total_xform,
                        &mut segs,
                    );
                    transform_segment(
                        Segment::Arc {
                            start: left,
                            end: right,
                            bulge: 1.0,
                        },
                        &total_xform,
                        &mut segs,
                    );
                } else {
                    arc_to_transformed_cubics(*center, *radius, 0.0, TAU, &total_xform, &mut segs);
                }
                self.commit_contour(segs, true, layer_index, provenance)?;
            }
            RawEntityKind::Arc {
                center,
                radius,
                start_deg,
                end_deg,
            } => {
                if *radius <= 0.0 || !radius.is_finite() {
                    return Ok(());
                }
                let start_rad = start_deg.to_radians();
                let end_rad = end_deg.to_radians();
                let mut sweep = (end_rad - start_rad).rem_euclid(TAU);
                if sweep <= 1e-12 {
                    sweep = TAU;
                }
                let is_full = sweep >= TAU - 1e-9;

                let mut segs = Vec::with_capacity(4);
                if total_xform.is_uniform_similarity() {
                    if sweep > PI {
                        let half = 0.5 * sweep;
                        let bulge = (half / 4.0).tan();
                        let mid_rad = start_rad + half;
                        let p0 = Pt::new(
                            center.x + radius * start_rad.cos(),
                            center.y + radius * start_rad.sin(),
                        );
                        let pm = Pt::new(
                            center.x + radius * mid_rad.cos(),
                            center.y + radius * mid_rad.sin(),
                        );
                        let p1 = Pt::new(
                            center.x + radius * (start_rad + sweep).cos(),
                            center.y + radius * (start_rad + sweep).sin(),
                        );
                        transform_segment(
                            Segment::Arc {
                                start: p0,
                                end: pm,
                                bulge,
                            },
                            &total_xform,
                            &mut segs,
                        );
                        transform_segment(
                            Segment::Arc {
                                start: pm,
                                end: p1,
                                bulge,
                            },
                            &total_xform,
                            &mut segs,
                        );
                    } else {
                        let bulge = (sweep / 4.0).tan();
                        let p0 = Pt::new(
                            center.x + radius * start_rad.cos(),
                            center.y + radius * start_rad.sin(),
                        );
                        let p1 = Pt::new(
                            center.x + radius * (start_rad + sweep).cos(),
                            center.y + radius * (start_rad + sweep).sin(),
                        );
                        transform_segment(
                            Segment::Arc {
                                start: p0,
                                end: p1,
                                bulge,
                            },
                            &total_xform,
                            &mut segs,
                        );
                    }
                } else {
                    arc_to_transformed_cubics(
                        *center,
                        *radius,
                        start_rad,
                        sweep,
                        &total_xform,
                        &mut segs,
                    );
                }
                self.commit_contour(segs, is_full, layer_index, provenance)?;
            }
            RawEntityKind::LwPolyline { vertices, closed }
            | RawEntityKind::Polyline2D { vertices, closed } => {
                if vertices.len() < 2 {
                    return Ok(());
                }
                let is_lwpolyline = matches!(ent.kind, RawEntityKind::LwPolyline { .. });
                let mut segs: Vec<Segment> = Vec::with_capacity(vertices.len());
                let mut distorted_arcs = 0usize;
                for pair in vertices.windows(2) {
                    let (start, bulge) = pair[0];
                    let (end, _) = pair[1];
                    if push_poly_segment(start, end, bulge, &total_xform, &mut segs)
                        && is_lwpolyline
                    {
                        distorted_arcs += 1;
                    }
                }
                let closing_pair = if *closed {
                    vertices
                        .last()
                        .zip(vertices.first())
                        .filter(|&(&(lp, lb), &(fp, _))| {
                            lp.distance_to(fp) > CLOSE_EPSILON_MM || lb.abs() > 1e-12
                        })
                } else {
                    None
                };
                if let Some((&(last_pt, last_bulge), &(first_pt, _))) = closing_pair {
                    if push_poly_segment(last_pt, first_pt, last_bulge, &total_xform, &mut segs)
                        && is_lwpolyline
                    {
                        distorted_arcs += 1;
                    }
                }
                if distorted_arcs > 0 {
                    self.audit.distorted_lwpolyline_arcs = self
                        .audit
                        .distorted_lwpolyline_arcs
                        .saturating_add(distorted_arcs);
                    self.ingest_warnings.push(IngestWarning {
                        entity_id: Some(entity_id),
                        code: "DistortedLwpolylineArc".to_string(),
                        message: format!(
                            "Non-uniformly scaled LWPOLYLINE arc was converted to cubic curves ({distorted_arcs} distorted arc segment(s))"
                        ),
                        location: None,
                    });
                }
                self.commit_contour(segs, *closed, layer_index, provenance)?;
            }
            RawEntityKind::Ellipse {
                center,
                major_axis,
                ratio,
                start_param,
                end_param,
            } => {
                let mut segs = Vec::with_capacity(4);
                let closed = ellipse_to_transformed_cubics(
                    *center,
                    *major_axis,
                    *ratio,
                    *start_param,
                    *end_param,
                    &total_xform,
                    &mut segs,
                );
                self.commit_contour(segs, closed, layer_index, provenance)?;
            }
            RawEntityKind::Spline {
                degree,
                flags,
                knots,
                control_points,
                weights,
            } => {
                let remaining = self
                    .limits
                    .max_instantiated_segments
                    .saturating_sub(self.total_segments);
                match decompose_spline(*degree, knots, control_points, weights, *flags, remaining) {
                    Ok(SplineOutcome::Segments { segments, closed }) => {
                        let mut transformed = Vec::with_capacity(segments.len());
                        for seg in segments {
                            transform_segment(seg, &total_xform, &mut transformed);
                        }
                        self.commit_contour(transformed, closed, layer_index, provenance)?;
                    }
                    Ok(SplineOutcome::Unsupported { tag, reason }) => {
                        self.record_unsupported(Some(entity_id), tag, reason);
                    }
                    Err(msg) => {
                        return Err(DxfError::LimitExceeded(msg));
                    }
                }
            }
            RawEntityKind::Insert { .. } | RawEntityKind::Unsupported { .. } => {}
        }

        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn expand_insert(
        &mut self,
        ent: &RawEntity,
        block_name: &str,
        insert_pt: Pt,
        scale_rot: (f64, f64, f64),
        grid: (i32, i32, f64, f64),
        parent_xform: &Affine2D,
        ocs_xform: &Affine2D,
        effective_layer: &str,
        depth: usize,
        in_progress: &mut Vec<String>,
    ) -> Result<(), DxfError> {
        self.audit.insert_count = self.audit.insert_count.saturating_add(1);

        if depth >= self.limits.max_insert_depth {
            return Err(DxfError::LimitExceeded(format!(
                "INSERT nesting depth {} exceeds max_insert_depth {}",
                depth + 1,
                self.limits.max_insert_depth
            )));
        }

        if in_progress.iter().any(|active| active == block_name) {
            return Err(DxfError::LimitExceeded(format!(
                "cyclic BLOCK/INSERT reference detected for block \"{block_name}\""
            )));
        }

        let (cols_raw, rows_raw, col_spacing, row_spacing) = grid;
        let cols = usize::try_from(cols_raw.max(1)).unwrap_or(1);
        let rows = usize::try_from(rows_raw.max(1)).unwrap_or(1);
        let cell_count = cols.checked_mul(rows).ok_or_else(|| {
            DxfError::LimitExceeded(format!(
                "MINSERT grid {cols}x{rows} overflows max_instantiated_segments {}",
                self.limits.max_instantiated_segments
            ))
        })?;
        if cell_count > self.limits.max_instantiated_segments {
            return Err(DxfError::LimitExceeded(format!(
                "MINSERT grid {cols}x{rows} ({cell_count} cells) exceeds max_instantiated_segments {}",
                self.limits.max_instantiated_segments
            )));
        }

        let Some(block) = self.blocks.get(block_name) else {
            self.ingest_warnings.push(IngestWarning {
                entity_id: None,
                code: "MissingBlockDefinition".to_string(),
                message: format!(
                    "INSERT at line {} references undefined BLOCK \"{block_name}\"",
                    ent.common.line
                ),
                location: None,
            });
            return Ok(());
        };

        let (scale_x, scale_y, rot_deg) = scale_rot;
        let rot = Affine2D::rotate_deg(rot_deg);
        let scale = Affine2D::scale(scale_x, scale_y);
        let base_shift = Affine2D::translate(-block.base.x, -block.base.y);
        let local_rsb = rot.mul(&scale).mul(&base_shift);
        let parent_ocs = parent_xform.mul(ocs_xform);

        in_progress.push(block_name.to_string());

        for r in 0..rows {
            for c in 0..cols {
                self.total_insert_expansions = self.total_insert_expansions.saturating_add(1);
                if self.total_insert_expansions > self.limits.max_instantiated_segments {
                    in_progress.pop();
                    return Err(DxfError::LimitExceeded(format!(
                        "total INSERT instantiations exceeded max_instantiated_segments {}",
                        self.limits.max_instantiated_segments
                    )));
                }

                let grid_offset = rot.apply(Pt::new(
                    (c as f64) * col_spacing,
                    (r as f64) * row_spacing,
                ));
                let cell_translate = Affine2D::translate(
                    insert_pt.x + grid_offset.x,
                    insert_pt.y + grid_offset.y,
                );
                let cell_xform = parent_ocs.mul(&cell_translate).mul(&local_rsb);

                for child in &block.entities {
                    self.emit_entity(
                        child,
                        &cell_xform,
                        Some(effective_layer),
                        depth + 1,
                        in_progress,
                    )?;
                }
            }
        }

        in_progress.pop();
        Ok(())
    }
}

/// Pushes a transformed polyline edge into `out`, returning `true` if a non-zero arc bulge
/// was converted to cubic curves due to non-uniform scaling or shear.
fn push_poly_segment(
    start: Pt,
    end: Pt,
    bulge: f64,
    xform: &Affine2D,
    out: &mut Vec<Segment>,
) -> bool {
    if !bulge.is_finite() || bulge.abs() < 1e-12 {
        transform_segment(Segment::Line { start, end }, xform, out);
        false
    } else {
        let before_len = out.len();
        transform_segment(Segment::Arc { start, end, bulge }, xform, out);
        !xform.is_uniform_similarity()
            && out
                .get(before_len..)
                .is_some_and(|added| added.iter().any(|seg| matches!(seg, Segment::CubicBez { .. })))
    }
}

fn resolve_units(
    insunits: Option<i32>,
    measurement: Option<i32>,
    warnings: &mut Vec<IngestWarning>,
) -> (Units, f64) {
    match insunits {
        Some(1) => (Units::Inches, 25.4),
        Some(2) => (Units::Inches, 304.8),
        Some(4) => (Units::Millimeters, 1.0),
        Some(5) => (Units::Millimeters, 10.0),
        Some(6) => (Units::Millimeters, 1000.0),
        other => {
            let hint = match measurement {
                Some(0) => "Imperial ($MEASUREMENT=0)",
                Some(1) => "Metric ($MEASUREMENT=1)",
                _ => "None",
            };
            warnings.push(IngestWarning {
                entity_id: None,
                code: "UndeclaredDxfUnits".to_string(),
                message: format!(
                    "DXF $INSUNITS is {:?} (undeclared or unsupported); coordinates kept at 1:1 without silent scaling (measurement_hint: {hint})",
                    other
                ),
                location: None,
            });
            (Units::Undeclared, 1.0)
        }
    }
}

fn map_aci_color(aci: u32) -> (&'static str, OperationKind) {
    match aci {
        1 => ("#FF0000", OperationKind::Cut),
        2 => ("#FFFF00", OperationKind::Cut),
        3 => ("#00FF00", OperationKind::Cut),
        4 => ("#00FFFF", OperationKind::Cut),
        5 => ("#0000FF", OperationKind::Score),
        6 => ("#FF00FF", OperationKind::Engrave),
        7 => ("#000000", OperationKind::Cut),
        8 => ("#808080", OperationKind::Cut),
        9 => ("#C0C0C0", OperationKind::Cut),
        _ => ("#000000", OperationKind::Cut),
    }
}
