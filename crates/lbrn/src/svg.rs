use std::collections::{BTreeMap, HashMap};
use std::fmt::Write;

use crate::ast::LbrnDocument;
use crate::colors::{layer_code, layer_hex_color};
use crate::geometry::{
    evaluate_document, DocumentBounds, EvaluatedEntity, PathCmd, FLAG_DO_OUTPUT_FALSE,
    FLAG_IS_BITMAP, FLAG_IS_TOOL_LAYER,
};
use crate::settings::{resolve_cut_setting, CutSettingRaw};
use crate::xform::Point2;

/// Escapes XML special characters (`&`, `<`, `>`, `"`, `'`) for safe attribute and text output.
pub fn escape_xml(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            other => out.push(other),
        }
    }
    out
}

/// Deterministic, zero-dependency SVG exporter for an `LbrnDocument`.
///
/// - Outputs physical `width="...mm" height="...mm"` and exact `viewBox`.
/// - Applies Y-axis normalization cleanly based on `doc.meta.mirror_y`.
/// - Groups paths by layer (`<g id="C00" data-layer-name="...">`) using canonical stroke
///   colors and exact SVG `M`/`L`/`C`/`Z` commands (never flattened to polylines).
pub fn to_svg(doc: &LbrnDocument, visible_layers: Option<&[u8]>) -> String {
    let evaluated = evaluate_document(doc);

    let mut settings_by_index: HashMap<u8, &CutSettingRaw> = HashMap::new();
    for setting in &doc.cut_settings {
        settings_by_index.insert(setting.index, setting);
    }

    let mut grouped: BTreeMap<u8, Vec<&EvaluatedEntity>> = BTreeMap::new();
    let mut export_bounds: Option<DocumentBounds> = None;

    for entity in &evaluated.entities {
        if visible_layers.is_some_and(|allowed| !allowed.contains(&entity.cut_index)) {
            continue;
        }
        match &mut export_bounds {
            Some(existing) => existing.expand_bounds(&entity.aabb),
            None => export_bounds = Some(entity.aabb),
        }
        grouped.entry(entity.cut_index).or_default().push(entity);
    }

    let bounds = export_bounds.unwrap_or(DocumentBounds {
        min_x: 0.0,
        min_y: 0.0,
        max_x: 100.0,
        max_y: 100.0,
    });
    let width = bounds.width().max(0.001);
    let height = bounds.height().max(0.001);
    let mirror_y = doc.meta.mirror_y;

    let mut svg = String::with_capacity(1024);
    svg.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    let _ = writeln!(
        svg,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{}mm\" height=\"{}mm\" viewBox=\"0 0 {} {}\">",
        fmt_num(width),
        fmt_num(height),
        fmt_num(width),
        fmt_num(height)
    );

    for (cut_index, entities) in grouped {
        let code = layer_code(cut_index);
        let stroke = layer_hex_color(cut_index);
        let layer_name = match settings_by_index.get(&cut_index) {
            Some(raw) => resolve_cut_setting(raw).name.value,
            None => code.clone(),
        };
        let escaped_code = escape_xml(&code);
        let escaped_name = escape_xml(&layer_name);

        let _ = writeln!(
            svg,
            "  <g id=\"{escaped_code}\" data-layer-name=\"{escaped_name}\" fill=\"none\" stroke=\"{stroke}\" stroke-width=\"0.2\" stroke-linecap=\"round\" stroke-linejoin=\"round\">"
        );

        for entity in entities {
            let d = build_path_d(&entity.cmds, &bounds, mirror_y);
            if d.is_empty() {
                continue;
            }
            let is_dashed = (entity.flags & (FLAG_IS_TOOL_LAYER | FLAG_IS_BITMAP)) != 0;
            let is_disabled = (entity.flags & FLAG_DO_OUTPUT_FALSE) != 0;

            let _ = write!(svg, "    <path data-entity-id=\"{}\" d=\"{d}\"", entity.entity_id.0);
            if is_dashed {
                svg.push_str(" stroke-dasharray=\"2 1.5\"");
            }
            if is_disabled {
                svg.push_str(" stroke-opacity=\"0.55\"");
            }
            svg.push_str("/>\n");
        }

        svg.push_str("  </g>\n");
    }

    svg.push_str("</svg>\n");
    svg
}

fn build_path_d(cmds: &[PathCmd], bounds: &DocumentBounds, mirror_y: bool) -> String {
    let mut d = String::new();
    let map_pt = |p: Point2| -> (f64, f64) {
        let x = p.x - bounds.min_x;
        let y = if mirror_y {
            bounds.max_y - p.y
        } else {
            p.y - bounds.min_y
        };
        (x, y)
    };

    for &cmd in cmds {
        if !d.is_empty() {
            d.push(' ');
        }
        match cmd {
            PathCmd::MoveTo(p) => {
                let (x, y) = map_pt(p);
                let _ = write!(d, "M {} {}", fmt_num(x), fmt_num(y));
            }
            PathCmd::LineTo(p) => {
                let (x, y) = map_pt(p);
                let _ = write!(d, "L {} {}", fmt_num(x), fmt_num(y));
            }
            PathCmd::CubicTo { c1, c2, end } => {
                let (x1, y1) = map_pt(c1);
                let (x2, y2) = map_pt(c2);
                let (xe, ye) = map_pt(end);
                let _ = write!(
                    d,
                    "C {} {} {} {} {} {}",
                    fmt_num(x1),
                    fmt_num(y1),
                    fmt_num(x2),
                    fmt_num(y2),
                    fmt_num(xe),
                    fmt_num(ye)
                );
            }
            PathCmd::Close => {
                d.push('Z');
            }
        }
    }
    d
}

fn fmt_num(v: f64) -> String {
    let normalized = if v.abs() < 5e-5 { 0.0 } else { v };
    let formatted = format!("{normalized:.4}");
    let trimmed = formatted.trim_end_matches('0').trim_end_matches('.');
    if trimmed.is_empty() || trimmed == "-0" {
        "0".to_string()
    } else {
        trimmed.to_string()
    }
}
