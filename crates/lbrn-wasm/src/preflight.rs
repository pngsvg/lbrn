use std::collections::HashMap;
use std::f64::consts::FRAC_PI_2;

use cut_ir::{
    from_dxf_bytes, from_lbrn_document, from_svg_bytes, BBox, CutDocument, DefectCode,
    DxfParseLimits, LayerMeta, OperationKind, Pt, Segment, Severity, SourceFormat, SvgParseLimits,
    Units,
};
use cutlint::{lint_document, LintConfig, LintStats};
use lbrn::{
    resolve_cut_setting, CutSettingRaw, LbrnDocument, ParseLimits, ResolvedCutSetting,
    SubLayerRaw, FLAG_DO_OUTPUT_FALSE, FLAG_IS_BITMAP, FLAG_IS_TOOL_LAYER, OP_CLOSE_PATH,
    OP_CUBIC_TO, OP_LINE_TO, OP_MOVE_TO,
};
use serde::Serialize;

const BULGE_LINEAR_EPS: f64 = 1e-12;
const CHORD_ZERO_EPS: f64 = 1e-12;
const MOVE_CONTINUITY_EPS: f64 = 1e-4;
/// `cut-ir`'s SVG importer converts SVG user units using 96 DPI (`25.4 / 96.0` mm per user unit).
const SVG_BASE_PX_TO_MM: f64 = 25.4 / 96.0;

/// Explicit user-selected unit scale applied only when a file has undeclared physical units.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnitOverride {
    Millimeters,
    Inches,
    Px96,
    Pt72,
}

impl UnitOverride {
    /// Parses a unit override identifier from JS or CLI input.
    ///
    /// Returns `Ok(None)` for `""` or `"auto"` so embedded file units are used unchanged.
    pub fn parse(raw: &str) -> Result<Option<Self>, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "" | "auto" => Ok(None),
            "mm" => Ok(Some(Self::Millimeters)),
            "in" => Ok(Some(Self::Inches)),
            "px96" => Ok(Some(Self::Px96)),
            "pt72" => Ok(Some(Self::Pt72)),
            other => Err(format!(
                "Unsupported unit override \"{other}\": expected auto, mm, in, px96, or pt72"
            )),
        }
    }

    /// Physical unit tag assigned to the document once this scale is applied.
    pub const fn target_units(self) -> Units {
        match self {
            Self::Millimeters | Self::Px96 | Self::Pt72 => Units::Millimeters,
            Self::Inches => Units::Inches,
        }
    }

    /// Multiplier converting one raw drawing unit into millimeters.
    pub const fn scale_to_mm(self) -> f64 {
        match self {
            Self::Millimeters => 1.0,
            Self::Inches => 25.4,
            Self::Px96 => 25.4 / 96.0,
            Self::Pt72 => 25.4 / 72.0,
        }
    }

    /// Plain-English label describing the chosen scale.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Millimeters => "Millimeters (1:1)",
            Self::Inches => "Inches (x25.4)",
            Self::Px96 => "SVG 96 DPI",
            Self::Pt72 => "Illustrator 72 DPI",
        }
    }
}

#[cfg(target_arch = "wasm32")]
mod perf_clock {
    use wasm_bindgen::prelude::wasm_bindgen;

    #[wasm_bindgen]
    extern "C" {
        #[wasm_bindgen(js_namespace = performance, js_name = now)]
        fn js_performance_now() -> f64;
    }

    pub fn now_ms() -> f64 {
        js_performance_now()
    }
}

#[cfg(target_arch = "wasm32")]
fn now_ms() -> f64 {
    perf_clock::now_ms()
}

#[cfg(not(target_arch = "wasm32"))]
fn now_ms() -> f64 {
    use std::sync::OnceLock;
    use std::time::Instant;

    static EPOCH: OnceLock<Instant> = OnceLock::new();
    EPOCH.get_or_init(Instant::now).elapsed().as_secs_f64() * 1000.0
}

/// Summary verdict counter bundle emitted alongside the authoritative `verdict` string.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VerdictCounts {
    pub fail: usize,
    pub warn: usize,
    pub unsupported: usize,
    pub ingest_warnings: usize,
    pub suppressed_findings: usize,
}

/// Per-layer metadata returned in [`PreflightMetadata`], preserving all `cut-ir` `LayerMeta`
/// fields plus cut length, contour count, and optional LightBurn resolved settings.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PreflightLayerMeta {
    pub index: u16,
    pub code: String,
    pub name: String,
    pub hex_color: String,
    pub operation: OperationKind,
    pub do_output: bool,
    pub is_tool_layer: bool,
    pub hidden: bool,
    pub kerf_mm: Option<f64>,
    pub cut_length_mm: f64,
    pub contour_count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resolved: Option<ResolvedCutSetting>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sub_layers: Vec<SubLayerRaw>,
}

/// Document geometry metrics and timing telemetry returned by [`run_preflight`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PreflightMetrics {
    pub active_cut_length_mm: f64,
    pub non_output_length_mm: f64,
    pub total_length_mm: f64,
    pub bounds: Option<[f64; 4]>,
    pub contour_count: usize,
    pub segment_count: usize,
    pub raw_path_count: usize,
    pub parse_ms: f64,
    pub lint_ms: f64,
}

/// Actionable geometric defect finding with exact world-mm pin coordinates.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PreflightFinding {
    pub id: usize,
    pub code: String,
    pub severity: String,
    pub message: String,
    pub pin: Option<[f64; 2]>,
    pub entity_id: Option<u32>,
    pub layer_index: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extent_mm: Option<f64>,
}

/// Unsupported entity or modifier blocker that prevented `PASS`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PreflightUnsupported {
    pub id: usize,
    pub tag_or_type: String,
    pub reason: String,
    pub location: Option<[f64; 2]>,
    pub entity_id: Option<u32>,
}

/// Non-fatal ingestion warning (e.g., missing `<BackupPath>` on a LightBurn `<Text>` node).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PreflightWarning {
    pub id: usize,
    pub code: String,
    pub message: String,
    pub location: Option<[f64; 2]>,
    pub entity_id: Option<u32>,
}

/// Complete JSON-serializable preflight metadata payload consumed by the web UI.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PreflightMetadata {
    pub format: String,
    pub units: String,
    pub unit_source: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unit_override_label: Option<String>,
    pub y_up: bool,
    pub verdict: String,
    pub verdict_counts: VerdictCounts,
    pub layers: Vec<PreflightLayerMeta>,
    pub metrics: PreflightMetrics,
    pub findings: Vec<PreflightFinding>,
    pub unsupported_entities: Vec<PreflightUnsupported>,
    pub ingest_warnings: Vec<PreflightWarning>,
    pub stats: LintStats,
}

/// Complete native output of [`run_preflight`]: flat binary display-list buffers plus structured
/// truthful metadata.
#[derive(Debug, Clone, PartialEq)]
pub struct PreflightOutput {
    pub coords: Vec<f32>,
    pub ops: Vec<u8>,
    pub entity_spans: Vec<u32>,
    pub entity_aabbs: Vec<f32>,
    pub meta: PreflightMetadata,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DetectedFormat {
    Lbrn,
    Lbrn2,
    Svg,
    Dxf,
}

fn detect_format(filename: &str, bytes: &[u8]) -> Result<DetectedFormat, String> {
    let lower = filename.trim().to_ascii_lowercase();
    if lower.ends_with(".lbrn2") {
        return Ok(DetectedFormat::Lbrn2);
    }
    if lower.ends_with(".lbrn") {
        return Ok(DetectedFormat::Lbrn);
    }
    if lower.ends_with(".svg") {
        return Ok(DetectedFormat::Svg);
    }
    if lower.ends_with(".dxf") {
        return Ok(DetectedFormat::Dxf);
    }

    // Content-sniffing fallback over the leading 4 KiB (skipping UTF-8 BOM + whitespace).
    let sample_bytes = if bytes.len() > 4096 {
        &bytes[..4096]
    } else {
        bytes
    };
    let sample_str = String::from_utf8_lossy(sample_bytes);
    let trimmed = sample_str.trim_start_matches('\u{feff}').trim_start();
    let trimmed_lower = trimmed.to_ascii_lowercase();

    if trimmed_lower.contains("<lightburnproject") {
        return Ok(DetectedFormat::Lbrn2);
    }
    if trimmed_lower.contains("<svg") {
        return Ok(DetectedFormat::Svg);
    }

    let mut lines = trimmed.lines().map(str::trim).filter(|l| !l.is_empty());
    if let (Some(first), Some(second)) = (lines.next(), lines.next()) {
        if first == "0"
            && (second.eq_ignore_ascii_case("SECTION")
                || second.eq_ignore_ascii_case("EOF")
                || second.eq_ignore_ascii_case("ENTITIES"))
        {
            return Ok(DetectedFormat::Dxf);
        }
        if first == "999" {
            return Ok(DetectedFormat::Dxf);
        }
    }
    if trimmed.starts_with("AutoCAD Binary DXF") {
        return Ok(DetectedFormat::Dxf);
    }

    Err(format!(
        "Unsupported file format for \"{filename}\": expected .lbrn, .lbrn2, .svg, or .dxf"
    ))
}

fn format_label(fmt: SourceFormat) -> &'static str {
    match fmt {
        SourceFormat::Lbrn => "lbrn",
        SourceFormat::Lbrn2 => "lbrn2",
        SourceFormat::Svg => "svg",
        SourceFormat::Dxf => "dxf",
    }
}

fn units_label(units: Units) -> &'static str {
    match units {
        Units::Millimeters => "mm",
        Units::Inches => "in",
        Units::Undeclared => "undeclared",
    }
}

fn defect_code_label(code: DefectCode) -> &'static str {
    match code {
        DefectCode::OpenContour => "OpenContour",
        DefectCode::MicroGap => "MicroGap",
        DefectCode::MicroKink => "MicroKink",
        DefectCode::TinyStrayContour => "TinyStrayContour",
        DefectCode::SelfIntersection => "SelfIntersection",
        DefectCode::CrossingSegments => "CrossingSegments",
        DefectCode::DuplicateOverlap => "DuplicateOverlap",
        DefectCode::PartialOverlap => "PartialOverlap",
        DefectCode::ZeroLengthSegment => "ZeroLengthSegment",
        DefectCode::MicroSegment => "MicroSegment",
        DefectCode::NarrowBridge => "NarrowBridge",
        DefectCode::SmallHole => "SmallHole",
        DefectCode::NestedWindingError => "NestedWindingError",
        DefectCode::UndeclaredUnits => "UndeclaredUnits",
        DefectCode::UnsupportedEntity => "UnsupportedEntity",
        DefectCode::MissingBackupPath => "MissingBackupPath",
        DefectCode::OutOfBounds => "OutOfBounds",
        DefectCode::Other => "Other",
    }
}

fn severity_label(severity: Severity) -> &'static str {
    match severity {
        Severity::Fail => "Fail",
        Severity::Warn => "Warn",
        Severity::Info => "Info",
    }
}

/// Converts a single bulge circular arc into exact `<= 90°` cubic Bézier spans directly into
/// `ops`/`coords` without mutating the source [`CutDocument`].
fn emit_arc_as_cubics(start: Pt, end: Pt, bulge: f64, ops: &mut Vec<u8>, coords: &mut Vec<f32>) {
    if !bulge.is_finite() || bulge.abs() < BULGE_LINEAR_EPS {
        ops.push(OP_LINE_TO);
        coords.push(end.x as f32);
        coords.push(end.y as f32);
        return;
    }

    let dx = end.x - start.x;
    let dy = end.y - start.y;
    let chord = dx.hypot(dy);
    if !chord.is_finite() || chord < CHORD_ZERO_EPS {
        ops.push(OP_LINE_TO);
        coords.push(end.x as f32);
        coords.push(end.y as f32);
        return;
    }

    let abs_b = bulge.abs();
    let radius = chord * (1.0 + abs_b * abs_b) / (4.0 * abs_b);
    let sweep = 4.0 * bulge.atan();
    let k = (1.0 - bulge * bulge) / (4.0 * bulge);
    let cx = 0.5 * (start.x + end.x) - dy * k;
    let cy = 0.5 * (start.y + end.y) + dx * k;

    if !radius.is_finite() || !cx.is_finite() || !cy.is_finite() || radius <= CHORD_ZERO_EPS {
        ops.push(OP_LINE_TO);
        coords.push(end.x as f32);
        coords.push(end.y as f32);
        return;
    }

    let start_angle = (start.y - cy).atan2(start.x - cx);
    let span_count = ((sweep.abs() / FRAC_PI_2).ceil() as usize).clamp(1, 8);
    let dtheta = sweep / (span_count as f64);
    let alpha = (4.0 / 3.0) * (dtheta / 4.0).tan();

    for i in 0..span_count {
        let a0 = start_angle + (i as f64) * dtheta;
        let a1 = start_angle + ((i + 1) as f64) * dtheta;

        let p0x = if i == 0 {
            start.x
        } else {
            cx + radius * a0.cos()
        };
        let p0y = if i == 0 {
            start.y
        } else {
            cy + radius * a0.sin()
        };

        let (p3x, p3y) = if i + 1 == span_count {
            (end.x, end.y)
        } else {
            (cx + radius * a1.cos(), cy + radius * a1.sin())
        };

        let c1x = p0x + alpha * radius * (-a0.sin());
        let c1y = p0y + alpha * radius * a0.cos();
        let c2x = p3x - alpha * radius * (-a1.sin());
        let c2y = p3y - alpha * radius * a1.cos();

        ops.push(OP_CUBIC_TO);
        coords.push(c1x as f32);
        coords.push(c1y as f32);
        coords.push(c2x as f32);
        coords.push(c2y as f32);
        coords.push(p3x as f32);
        coords.push(p3y as f32);
    }
}

struct PackedDisplayList {
    coords: Vec<f32>,
    ops: Vec<u8>,
    entity_spans: Vec<u32>,
    entity_aabbs: Vec<f32>,
    layer_lengths: HashMap<u16, f64>,
    layer_contour_counts: HashMap<u16, usize>,
}

fn layer_flags(layer: Option<&LayerMeta>) -> u32 {
    let Some(meta) = layer else {
        return 0;
    };
    let mut flags = 0u32;
    if meta.is_tool_layer || meta.operation == OperationKind::Tool {
        flags |= FLAG_IS_TOOL_LAYER;
    }
    if meta.operation == OperationKind::Image {
        flags |= FLAG_IS_BITMAP;
    }
    if !meta.do_output {
        flags |= FLAG_DO_OUTPUT_FALSE;
    }
    flags
}

fn pack_cut_document(doc: &CutDocument) -> PackedDisplayList {
    let mut layer_map: HashMap<u16, &LayerMeta> = HashMap::with_capacity(doc.layers.len());
    for layer in &doc.layers {
        layer_map.insert(layer.index, layer);
    }

    let mut coords: Vec<f32> = Vec::new();
    let mut ops: Vec<u8> = Vec::new();
    let mut entity_spans: Vec<u32> = Vec::with_capacity(doc.contours.len() * 6);
    let mut entity_aabbs: Vec<f32> = Vec::with_capacity(doc.contours.len() * 4);
    let mut layer_lengths: HashMap<u16, f64> = HashMap::new();
    let mut layer_contour_counts: HashMap<u16, usize> = HashMap::new();

    for contour in &doc.contours {
        if contour.segments.is_empty() {
            continue;
        }
        let Some(bbox) = contour.bbox() else {
            continue;
        };
        if !bbox_is_finite(&bbox) {
            continue;
        }

        let op_start = u32::try_from(ops.len()).unwrap_or(u32::MAX);
        let coord_start = u32::try_from(coords.len()).unwrap_or(u32::MAX);
        let mut cursor: Option<Pt> = None;

        for seg in &contour.segments {
            let start = seg.start();
            let need_move = match cursor {
                Some(prev) => prev.distance_to(start) > MOVE_CONTINUITY_EPS,
                None => true,
            };
            if need_move {
                ops.push(OP_MOVE_TO);
                coords.push(start.x as f32);
                coords.push(start.y as f32);
            }

            match *seg {
                Segment::Line { end, .. } => {
                    ops.push(OP_LINE_TO);
                    coords.push(end.x as f32);
                    coords.push(end.y as f32);
                    cursor = Some(end);
                }
                Segment::Arc { start, end, bulge } => {
                    emit_arc_as_cubics(start, end, bulge, &mut ops, &mut coords);
                    cursor = Some(end);
                }
                Segment::CubicBez { p1, p2, p3, .. } => {
                    ops.push(OP_CUBIC_TO);
                    coords.push(p1.x as f32);
                    coords.push(p1.y as f32);
                    coords.push(p2.x as f32);
                    coords.push(p2.y as f32);
                    coords.push(p3.x as f32);
                    coords.push(p3.y as f32);
                    cursor = Some(p3);
                }
            }
        }

        if contour.closed {
            ops.push(OP_CLOSE_PATH);
        }

        let op_end = u32::try_from(ops.len()).unwrap_or(u32::MAX);
        let op_len = op_end.saturating_sub(op_start);
        if op_len == 0 {
            continue;
        }

        let flags = layer_flags(layer_map.get(&contour.layer_index).copied());
        entity_spans.push(contour.provenance.entity_id);
        entity_spans.push(u32::from(contour.layer_index));
        entity_spans.push(op_start);
        entity_spans.push(op_len);
        entity_spans.push(coord_start);
        entity_spans.push(flags);

        entity_aabbs.push(bbox.min_x as f32);
        entity_aabbs.push(bbox.min_y as f32);
        entity_aabbs.push(bbox.max_x as f32);
        entity_aabbs.push(bbox.max_y as f32);

        *layer_lengths.entry(contour.layer_index).or_insert(0.0) += contour.length();
        *layer_contour_counts
            .entry(contour.layer_index)
            .or_insert(0) += 1;
    }

    PackedDisplayList {
        coords,
        ops,
        entity_spans,
        entity_aabbs,
        layer_lengths,
        layer_contour_counts,
    }
}

fn bbox_is_finite(b: &BBox) -> bool {
    b.min_x.is_finite() && b.min_y.is_finite() && b.max_x.is_finite() && b.max_y.is_finite()
}

fn build_lbrn_settings_lookup(
    lbrn_doc: Option<&LbrnDocument>,
) -> HashMap<u16, (ResolvedCutSetting, Vec<SubLayerRaw>)> {
    let mut map = HashMap::new();
    let Some(doc) = lbrn_doc else {
        return map;
    };
    for raw in &doc.cut_settings {
        let resolved = resolve_cut_setting(raw);
        map.insert(u16::from(raw.index), (resolved, raw.sub_layers.clone()));
    }
    map
}

fn default_lbrn_resolved_for(layer: &LayerMeta) -> ResolvedCutSetting {
    let cut_index = u8::try_from(layer.index).unwrap_or(0);
    let raw = CutSettingRaw {
        cut_type: if layer.is_tool_layer {
            lbrn::CutType::Tool
        } else if layer.operation == OperationKind::Engrave {
            lbrn::CutType::Scan
        } else if layer.operation == OperationKind::Image {
            lbrn::CutType::Image
        } else {
            lbrn::CutType::Cut
        },
        index: cut_index,
        name: Some(layer.name.clone()),
        speed: None,
        max_power: None,
        min_power: None,
        interval: None,
        num_passes: None,
        kerf: layer.kerf_mm,
        do_output: Some(layer.do_output),
        hide: Some(layer.hidden),
        priority: None,
        mode: None,
        sub_layers: Vec::new(),
    };
    resolve_cut_setting(&raw)
}

fn scale_pt(pt: Pt, factor: f64) -> Pt {
    Pt::new(pt.x * factor, pt.y * factor)
}

/// Applies an explicit user-selected scale override to a document whose original units were
/// `Units::Undeclared`. Leaves dimensionless arc bulges untouched and removes undeclared-unit
/// ingest warnings so `cutlint` evaluates geometry at the chosen physical scale.
fn apply_unit_override(doc: &mut CutDocument, unit_override: UnitOverride) -> bool {
    if doc.units != Units::Undeclared {
        return false;
    }

    let factor = if doc.format == SourceFormat::Svg {
        unit_override.scale_to_mm() / SVG_BASE_PX_TO_MM
    } else {
        unit_override.scale_to_mm()
    };

    if (factor - 1.0).abs() > 1e-12 {
        for contour in &mut doc.contours {
            for seg in &mut contour.segments {
                match seg {
                    Segment::Line { start, end } | Segment::Arc { start, end, .. } => {
                        *start = scale_pt(*start, factor);
                        *end = scale_pt(*end, factor);
                    }
                    Segment::CubicBez { p0, p1, p2, p3 } => {
                        *p0 = scale_pt(*p0, factor);
                        *p1 = scale_pt(*p1, factor);
                        *p2 = scale_pt(*p2, factor);
                        *p3 = scale_pt(*p3, factor);
                    }
                }
            }
        }

        for unsupported in &mut doc.unsupported_entities {
            if let Some(loc) = &mut unsupported.location {
                *loc = scale_pt(*loc, factor);
            }
        }

        for warning in &mut doc.ingest_warnings {
            if let Some(loc) = &mut warning.location {
                *loc = scale_pt(*loc, factor);
            }
        }
    }

    doc.units = unit_override.target_units();
    doc.ingest_warnings
        .retain(|w| w.code != "UndeclaredSvgUnits" && w.code != "UndeclaredDxfUnits");

    true
}

/// Unified multi-format preflight engine operating on `.lbrn`, `.lbrn2`, `.svg`, and `.dxf` bytes.
///
/// Runs format ingestion into `cut-ir`, executes the `cutlint` geometric preflight linter,
/// and packs flat binary display-list buffers without altering embedded file units.
pub fn run_preflight(filename: &str, bytes: &[u8]) -> Result<PreflightOutput, String> {
    run_preflight_with_scale(filename, bytes, None)
}

/// Runs multi-format preflight with an optional explicit [`UnitOverride`] applied only when
/// the file itself did not declare physical units.
pub fn run_preflight_with_scale(
    filename: &str,
    bytes: &[u8],
    unit_override: Option<UnitOverride>,
) -> Result<PreflightOutput, String> {
    let detected = detect_format(filename, bytes)?;

    let parse_start = now_ms();
    let mut lbrn_source: Option<LbrnDocument> = None;
    let mut doc = match detected {
        DetectedFormat::Lbrn | DetectedFormat::Lbrn2 => {
            let parsed =
                lbrn::parse_lbrn(bytes, &ParseLimits::default()).map_err(|err| err.to_string())?;
            let mut ir = from_lbrn_document(&parsed);
            ir.source_bytes_len = bytes.len();
            lbrn_source = Some(parsed);
            ir
        }
        DetectedFormat::Svg => {
            let (ir, _audit) = from_svg_bytes(bytes, &SvgParseLimits::default())
                .map_err(|err| err.to_string())?;
            ir
        }
        DetectedFormat::Dxf => {
            let (ir, _audit) = from_dxf_bytes(bytes, &DxfParseLimits::default())
                .map_err(|err| err.to_string())?;
            ir
        }
    };

    let (unit_source, unit_override_label) = match unit_override {
        Some(ov) if apply_unit_override(&mut doc, ov) => (
            "user_override".to_string(),
            Some(ov.label().to_string()),
        ),
        _ => ("file".to_string(), None),
    };
    let parse_ms = (now_ms() - parse_start).max(0.0);

    let lint_start = now_ms();
    let lint_report = lint_document(&doc, &LintConfig::default());
    let lint_ms = (now_ms() - lint_start).max(0.0);

    let packed = pack_cut_document(&doc);
    let doc_metrics = doc.metrics();

    let y_up = matches!(
        doc.format,
        SourceFormat::Lbrn | SourceFormat::Lbrn2 | SourceFormat::Dxf
    );

    // Derive the authoritative uppercase verdict string strictly from `cut_ir::Verdict::as_str()`.
    let verdict = lint_report
        .verdict_report
        .verdict
        .as_str()
        .to_ascii_uppercase();

    let verdict_counts = VerdictCounts {
        fail: lint_report.verdict_report.fail_count,
        warn: lint_report.verdict_report.warn_count,
        unsupported: lint_report.verdict_report.unsupported_count,
        ingest_warnings: lint_report.verdict_report.ingest_warning_count,
        suppressed_findings: lint_report.stats.suppressed_findings,
    };

    let lbrn_settings = build_lbrn_settings_lookup(lbrn_source.as_ref());
    let is_lbrn = matches!(doc.format, SourceFormat::Lbrn | SourceFormat::Lbrn2);

    let layers: Vec<PreflightLayerMeta> = doc
        .layers
        .iter()
        .map(|layer| {
            let (resolved, sub_layers) = if is_lbrn {
                match lbrn_settings.get(&layer.index) {
                    Some((res, subs)) => (Some(res.clone()), subs.clone()),
                    None => (Some(default_lbrn_resolved_for(layer)), Vec::new()),
                }
            } else {
                (None, Vec::new())
            };
            PreflightLayerMeta {
                index: layer.index,
                code: layer.code.clone(),
                name: layer.name.clone(),
                hex_color: layer.hex_color.clone(),
                operation: layer.operation,
                do_output: layer.do_output,
                is_tool_layer: layer.is_tool_layer,
                hidden: layer.hidden,
                kerf_mm: layer.kerf_mm,
                cut_length_mm: packed
                    .layer_lengths
                    .get(&layer.index)
                    .copied()
                    .unwrap_or(0.0),
                contour_count: packed
                    .layer_contour_counts
                    .get(&layer.index)
                    .copied()
                    .unwrap_or(0),
                resolved,
                sub_layers,
            }
        })
        .collect();

    let bounds = doc_metrics
        .bbox
        .filter(bbox_is_finite)
        .map(|b| [b.min_x, b.min_y, b.max_x, b.max_y]);

    let metrics = PreflightMetrics {
        active_cut_length_mm: doc_metrics.active_cut_length_mm,
        non_output_length_mm: doc_metrics.non_output_length_mm,
        total_length_mm: doc_metrics.total_length_mm,
        bounds,
        contour_count: doc_metrics.contour_count,
        segment_count: doc_metrics.segment_count,
        raw_path_count: doc.raw_path_count,
        parse_ms,
        lint_ms,
    };

    let findings: Vec<PreflightFinding> = lint_report
        .findings
        .iter()
        .enumerate()
        .map(|(id, f)| PreflightFinding {
            id,
            code: defect_code_label(f.code).to_string(),
            severity: severity_label(f.severity).to_string(),
            message: f.message.clone(),
            pin: f.pin.filter(|p| p.is_finite()).map(|p| [p.x, p.y]),
            entity_id: f.entity_id,
            layer_index: f.layer_index,
            extent_mm: f.extent_mm.filter(|v| v.is_finite()),
        })
        .collect();

    let unsupported_entities: Vec<PreflightUnsupported> = doc
        .unsupported_entities
        .iter()
        .enumerate()
        .map(|(id, u)| PreflightUnsupported {
            id,
            tag_or_type: u.tag_or_type.clone(),
            reason: u.reason.clone(),
            location: u.location.filter(|p| p.is_finite()).map(|p| [p.x, p.y]),
            entity_id: u.entity_id,
        })
        .collect();

    let ingest_warnings: Vec<PreflightWarning> = doc
        .ingest_warnings
        .iter()
        .enumerate()
        .map(|(id, w)| PreflightWarning {
            id,
            code: w.code.clone(),
            message: w.message.clone(),
            location: w.location.filter(|p| p.is_finite()).map(|p| [p.x, p.y]),
            entity_id: w.entity_id,
        })
        .collect();

    let meta = PreflightMetadata {
        format: format_label(doc.format).to_string(),
        units: units_label(doc.units).to_string(),
        unit_source,
        unit_override_label,
        y_up,
        verdict,
        verdict_counts,
        layers,
        metrics,
        findings,
        unsupported_entities,
        ingest_warnings,
        stats: lint_report.stats,
    };

    Ok(PreflightOutput {
        coords: packed.coords,
        ops: packed.ops,
        entity_spans: packed.entity_spans,
        entity_aabbs: packed.entity_aabbs,
        meta,
    })
}
