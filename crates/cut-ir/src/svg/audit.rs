use std::collections::HashMap;
use std::str::FromStr;

use roxmltree::{Document, Node, ParsingOptions};
use svgtypes::{Length, LengthUnit, ViewBox};

use crate::model::{IngestWarning, SourceFormat, Units, UnsupportedEntity};

use super::{SvgError, SvgParseLimits, SvgRawAudit};

const XLINK_NS: &str = "http://www.w3.org/1999/xlink";
const MAX_RECORDED_UNSUPPORTED: usize = 256;

/// Output of the Stage-0 raw XML audit carried into `CutDocument` construction.
pub(crate) struct RawAuditOutcome {
    pub units: Units,
    pub audit: SvgRawAudit,
    pub unsupported_entities: Vec<UnsupportedEntity>,
    pub ingest_warnings: Vec<IngestWarning>,
}

/// Enforces the raw byte limit, validates UTF-8, and strips an optional leading UTF-8 BOM.
pub(crate) fn validate_input_bytes<'a>(
    input: &'a [u8],
    limits: &SvgParseLimits,
) -> Result<&'a str, SvgError> {
    if input.len() > limits.max_total_bytes {
        return Err(SvgError::LimitExceeded(format!(
            "input size {} bytes exceeds max_total_bytes {}",
            input.len(),
            limits.max_total_bytes
        )));
    }
    let text = std::str::from_utf8(input).map_err(|err| SvgError::InvalidUtf8(err.to_string()))?;
    Ok(text.strip_prefix('\u{FEFF}').unwrap_or(text))
}

/// Parses XML with DTDs forbidden (`allow_dtd: false`) and a strict `nodes_limit`.
pub(crate) fn parse_xml_strict<'a>(
    text: &'a str,
    limits: &SvgParseLimits,
) -> Result<Document<'a>, SvgError> {
    let nodes_limit = u32::try_from(limits.max_xml_nodes).unwrap_or(u32::MAX);
    let opts = ParsingOptions {
        allow_dtd: false,
        nodes_limit,
        ..ParsingOptions::default()
    };
    Document::parse_with_options(text, opts).map_err(|err| match err {
        roxmltree::Error::NodesLimitReached => SvgError::LimitExceeded(format!(
            "XML node count exceeded max_xml_nodes {}",
            limits.max_xml_nodes
        )),
        other => SvgError::InvalidXml(other.to_string()),
    })
}

/// Runs the Stage-0 iterative raw XML audit before `usvg` normalization:
/// - Verifies `<svg>` root element and inspects physical units (`width` / `height` / `viewBox`).
/// - Enforces `max_xml_depth`, `max_attrs_per_element`, `max_use_elements`, and
///   `max_use_nesting_depth` (including cycle and exponential fan-out detection on `<use>`).
/// - Records blocking unsupported features and non-blocking ingest warnings before `usvg`
///   can silently drop or flatten them.
pub(crate) fn audit_svg_xml(
    doc: &Document<'_>,
    limits: &SvgParseLimits,
) -> Result<RawAuditOutcome, SvgError> {
    let root = doc.root_element();
    if root.tag_name().name() != "svg" {
        return Err(SvgError::InvalidSvg(format!(
            "expected root <svg> element, found <{}>",
            root.tag_name().name()
        )));
    }

    let mut audit = SvgRawAudit::default();
    let mut unsupported_entities: Vec<UnsupportedEntity> = Vec::new();
    let mut ingest_warnings: Vec<IngestWarning> = Vec::new();

    let (units, has_physical_units) = inspect_root_units(root, &mut ingest_warnings);
    audit.has_physical_units = has_physical_units;

    let mut use_count: usize = 0;
    let mut use_adj: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut active_use_targets: Vec<&str> = Vec::new();
    let mut has_class_attr = false;
    let mut clip_path_attr_refs: usize = 0;
    let mut mask_attr_refs: usize = 0;
    let mut filter_attr_refs: usize = 0;

    // Explicit iterative stack: (element node, depth, inside_text, inside_non_rendered_defs)
    let mut stack: Vec<(Node<'_, '_>, usize, bool, bool)> = vec![(root, 1, false, false)];

    while let Some((node, depth, inside_text, inside_defs)) = stack.pop() {
        if depth > limits.max_xml_depth {
            return Err(SvgError::LimitExceeded(format!(
                "XML depth {} exceeds max_xml_depth {}",
                depth, limits.max_xml_depth
            )));
        }

        let attr_count = node.attributes().len();
        if attr_count > limits.max_attrs_per_element {
            return Err(SvgError::LimitExceeded(format!(
                "element <{}> has {} attributes, exceeding max_attrs_per_element {}",
                node.tag_name().name(),
                attr_count,
                limits.max_attrs_per_element
            )));
        }

        let tag = node.tag_name().name();
        let next_inside_defs = inside_defs
            || matches!(
                tag,
                "defs" | "symbol" | "clipPath" | "mask" | "pattern" | "filter" | "marker"
            );

        match tag {
            "path" | "rect" | "circle" | "ellipse" | "line" | "polyline" | "polygon" => {
                audit.raw_path_count += 1;
            }
            "use" => {
                use_count += 1;
                if use_count > limits.max_use_elements {
                    return Err(SvgError::LimitExceeded(format!(
                        "<use> element count exceeded max_use_elements {}",
                        limits.max_use_elements
                    )));
                }
                if let Some(target_id) = extract_use_target_id(node) {
                    if !inside_defs {
                        active_use_targets.push(target_id);
                    }
                    for ancestor in node.ancestors() {
                        if !ancestor.is_element() {
                            continue;
                        }
                        if let Some(anc_id) = ancestor.attribute("id").filter(|id| !id.is_empty())
                        {
                            use_adj.entry(anc_id).or_default().push(target_id);
                        }
                    }
                }
            }
            "text" => {
                audit.text_count += 1;
                push_unsupported(
                    &mut unsupported_entities,
                    "text",
                    "Un-outlined SVG <text> element cannot be converted without font substitution; convert text to paths first",
                );
            }
            "tspan" | "textPath" if !inside_text => {
                audit.text_count += 1;
                push_unsupported(
                    &mut unsupported_entities,
                    "text",
                    "Un-outlined SVG text span/path element cannot be converted without font substitution",
                );
            }
            "clipPath" => {
                audit.clip_path_count += 1;
                push_unsupported(
                    &mut unsupported_entities,
                    "clipPath",
                    "SVG <clipPath> boolean clipping is not supported for exact CAM toolpaths",
                );
            }
            "mask" => {
                audit.mask_count += 1;
                push_unsupported(
                    &mut unsupported_entities,
                    "mask",
                    "SVG <mask> alpha/luminance masking cannot be represented as exact CAM geometry",
                );
            }
            "filter" => {
                audit.filter_count += 1;
                push_unsupported(
                    &mut unsupported_entities,
                    "filter",
                    "SVG <filter> raster effects cannot be converted to vector cut paths",
                );
            }
            "image" => {
                audit.image_count += 1;
                push_unsupported(
                    &mut unsupported_entities,
                    "image",
                    "Embedded or linked raster <image> cannot be converted to vector cut paths",
                );
            }
            "foreignObject" | "script" | "animate" | "animateTransform" | "animateMotion"
            | "set" => {
                push_unsupported(
                    &mut unsupported_entities,
                    tag,
                    &format!("SVG <{tag}> element is not supported for deterministic CAM cutting"),
                );
            }
            "linearGradient" | "radialGradient" | "pattern" => {
                audit.gradient_or_pattern_count += 1;
            }
            "style" => {
                audit.style_tag_count += 1;
            }
            _ => {}
        }

        // Inspect attributes and inline CSS style declarations on every element.
        if node
            .attribute("class")
            .is_some_and(|class_val| !class_val.trim().is_empty())
        {
            has_class_attr = true;
        }
        if node
            .attribute("fill-rule")
            .is_some_and(|fill_rule| fill_rule.trim().eq_ignore_ascii_case("evenodd"))
        {
            audit.even_odd_count += 1;
        }
        if is_active_paint_server_attr(node.attribute("clip-path")) {
            clip_path_attr_refs += 1;
        }
        if is_active_paint_server_attr(node.attribute("mask")) {
            mask_attr_refs += 1;
        }
        if is_active_paint_server_attr(node.attribute("filter")) {
            filter_attr_refs += 1;
        }

        if let Some(style_str) = node.attribute("style") {
            for (prop, val) in parse_inline_style(style_str) {
                if prop.eq_ignore_ascii_case("fill-rule") && val.eq_ignore_ascii_case("evenodd") {
                    audit.even_odd_count += 1;
                } else if prop.eq_ignore_ascii_case("clip-path")
                    && is_active_paint_server_value(val)
                {
                    clip_path_attr_refs += 1;
                } else if prop.eq_ignore_ascii_case("mask") && is_active_paint_server_value(val) {
                    mask_attr_refs += 1;
                } else if prop.eq_ignore_ascii_case("filter") && is_active_paint_server_value(val)
                {
                    filter_attr_refs += 1;
                }
            }
        }

        let next_inside_text = inside_text || tag == "text";
        let child_elements: Vec<Node<'_, '_>> =
            node.children().filter(Node::is_element).collect();
        for child in child_elements.into_iter().rev() {
            stack.push((child, depth + 1, next_inside_text, next_inside_defs));
        }
    }

    // Record attribute/style references to clip-path, mask, or filter even if the definition tag
    // was omitted or external, ensuring Stage-0 never misses them.
    if clip_path_attr_refs > 0 && audit.clip_path_count == 0 {
        audit.clip_path_count = clip_path_attr_refs;
        push_unsupported(
            &mut unsupported_entities,
            "clipPath",
            "SVG clip-path reference is not supported for exact CAM toolpaths",
        );
    }
    if mask_attr_refs > 0 && audit.mask_count == 0 {
        audit.mask_count = mask_attr_refs;
        push_unsupported(
            &mut unsupported_entities,
            "mask",
            "SVG mask reference cannot be represented as exact CAM geometry",
        );
    }
    if filter_attr_refs > 0 && audit.filter_count == 0 {
        audit.filter_count = filter_attr_refs;
        push_unsupported(
            &mut unsupported_entities,
            "filter",
            "SVG filter reference cannot be converted to vector cut paths",
        );
    }

    // Validate <use> graph for cycles, excessive nesting depth, and exponential fan-out BEFORE usvg.
    validate_use_graph(&use_adj, &active_use_targets, limits)?;

    // Emit concise non-blocking audit warnings.
    if audit.gradient_or_pattern_count > 0 {
        ingest_warnings.push(IngestWarning {
            entity_id: None,
            code: "SvgGradientOrPattern".to_string(),
            message: format!(
                "SVG contains {} gradient/pattern definition(s); vector paths are retained with fallback stroke/fill layer assignment",
                audit.gradient_or_pattern_count
            ),
            location: None,
        });
    }
    if audit.even_odd_count > 0 {
        ingest_warnings.push(IngestWarning {
            entity_id: None,
            code: "EvenOddFillRule".to_string(),
            message: format!(
                "SVG contains {} element(s) using fill-rule=\"evenodd\"; verify nested contour winding for CAM cutting",
                audit.even_odd_count
            ),
            location: None,
        });
    }
    if audit.style_tag_count > 0 || has_class_attr {
        ingest_warnings.push(IngestWarning {
            entity_id: None,
            code: "CssStyleClasses".to_string(),
            message: format!(
                "SVG uses CSS <style> ({} block(s)) or class attributes; confirm resolved stroke/fill layer mapping",
                audit.style_tag_count
            ),
            location: None,
        });
    }

    Ok(RawAuditOutcome {
        units,
        audit,
        unsupported_entities,
        ingest_warnings,
    })
}

fn inspect_root_units(
    root: Node<'_, '_>,
    ingest_warnings: &mut Vec<IngestWarning>,
) -> (Units, bool) {
    let invalid_vb = root.attribute("viewBox").and_then(|vb_raw| {
        let vb = ViewBox::from_str(vb_raw.trim()).ok()?;
        let valid = vb.x.is_finite()
            && vb.y.is_finite()
            && vb.w.is_finite()
            && vb.h.is_finite()
            && vb.w > 0.0
            && vb.h > 0.0;
        if valid {
            None
        } else {
            Some(vb_raw)
        }
    });
    if let Some(vb_raw) = invalid_vb {
        ingest_warnings.push(IngestWarning {
            entity_id: None,
            code: "InvalidSvgViewBox".to_string(),
            message: format!("Root <svg> has non-positive or non-finite viewBox=\"{vb_raw}\""),
            location: None,
        });
    }

    let width = root
        .attribute("width")
        .and_then(|raw| Length::from_str(raw.trim()).ok());
    let height = root
        .attribute("height")
        .and_then(|raw| Length::from_str(raw.trim()).ok());

    if let (Some(w), Some(h)) = (width, height) {
        let valid_dims = w.number.is_finite()
            && h.number.is_finite()
            && w.number > 0.0
            && h.number > 0.0;
        if valid_dims && is_physical_unit(w.unit) && is_physical_unit(h.unit) {
            let units = if w.unit == LengthUnit::In && h.unit == LengthUnit::In {
                Units::Inches
            } else {
                Units::Millimeters
            };
            return (units, true);
        }
    }

    ingest_warnings.push(IngestWarning {
        entity_id: None,
        code: "UndeclaredSvgUnits".to_string(),
        message: "Root <svg> lacks explicit physical width/height units (mm, cm, in, pt, pc); scale is ambiguous for CAM cutting".to_string(),
        location: None,
    });
    (Units::Undeclared, false)
}

fn is_physical_unit(unit: LengthUnit) -> bool {
    matches!(
        unit,
        LengthUnit::Mm | LengthUnit::Cm | LengthUnit::In | LengthUnit::Pt | LengthUnit::Pc
    )
}

fn extract_use_target_id<'a>(node: Node<'a, '_>) -> Option<&'a str> {
    let raw = node
        .attribute("href")
        .or_else(|| node.attribute((XLINK_NS, "href")))
        .or_else(|| {
            node.attributes()
                .find(|attr| attr.name() == "href")
                .map(|attr| attr.value())
        })?;
    let trimmed = raw.trim();
    let target = trimmed.strip_prefix('#')?;
    if target.is_empty() {
        None
    } else {
        Some(target)
    }
}

fn is_active_paint_server_attr(attr: Option<&str>) -> bool {
    attr.is_some_and(is_active_paint_server_value)
}

fn is_active_paint_server_value(val: &str) -> bool {
    let trimmed = val.trim();
    !trimmed.is_empty() && !trimmed.eq_ignore_ascii_case("none")
}

fn parse_inline_style(style: &str) -> impl Iterator<Item = (&str, &str)> {
    style.split(';').filter_map(|decl| {
        let (prop, raw_val) = decl.split_once(':')?;
        let prop = prop.trim();
        let val = raw_val.trim();
        let val = val
            .strip_suffix("!important")
            .or_else(|| val.strip_suffix("!IMPORTANT"))
            .unwrap_or(val)
            .trim();
        if prop.is_empty() || val.is_empty() {
            None
        } else {
            Some((prop, val))
        }
    })
}

fn push_unsupported(out: &mut Vec<UnsupportedEntity>, tag_or_type: &str, reason: &str) {
    if out.len() >= MAX_RECORDED_UNSUPPORTED {
        return;
    }
    out.push(UnsupportedEntity {
        entity_id: None,
        format: SourceFormat::Svg,
        tag_or_type: tag_or_type.to_string(),
        reason: reason.to_string(),
        location: None,
    });
}

/// Iterative 3-color DFS over the `<use>` reference graph enforcing:
/// 1. Acyclicity (rejects direct or indirect recursive `<use>` cycles)
/// 2. `max_use_nesting_depth` on every transitive `<use>` chain
/// 3. `max_use_elements` on total transitively expanded `<use>` instances (defeats exponential bombs)
fn validate_use_graph<'a>(
    adj: &HashMap<&'a str, Vec<&'a str>>,
    active_use_targets: &[&'a str],
    limits: &SvgParseLimits,
) -> Result<(), SvgError> {
    if adj.is_empty() && active_use_targets.is_empty() {
        return Ok(());
    }

    // 0 = unvisited, 1 = visiting (on active stack), 2 = done
    let mut state: HashMap<&'a str, u8> = HashMap::with_capacity(adj.len());
    let mut depth_memo: HashMap<&'a str, usize> = HashMap::with_capacity(adj.len());
    let mut expanded_memo: HashMap<&'a str, usize> = HashMap::with_capacity(adj.len());

    let mut stack: Vec<(&'a str, usize)> = Vec::new();

    for &start in adj.keys() {
        if state.get(start).copied().unwrap_or(0) != 0 {
            continue;
        }
        state.insert(start, 1);
        stack.push((start, 0));

        while let Some((u, idx)) = stack.last_mut() {
            let u_key = *u;
            let neighbors = adj.get(u_key).map(Vec::as_slice).unwrap_or(&[]);
            if *idx < neighbors.len() {
                let v = neighbors[*idx];
                *idx += 1;

                match state.get(v).copied().unwrap_or(0) {
                    1 => {
                        return Err(SvgError::LimitExceeded(format!(
                            "recursive <use> reference cycle detected at #{v}"
                        )));
                    }
                    0 => {
                        state.insert(v, 1);
                        stack.push((v, 0));
                    }
                    _ => {}
                }
            } else {
                stack.pop();
                let mut best_depth: usize = 0;
                let mut expanded: usize = 0;
                for &v in neighbors {
                    let child_depth = depth_memo.get(v).copied().unwrap_or(0);
                    best_depth = best_depth.max(child_depth.saturating_add(1));

                    let child_expanded = expanded_memo.get(v).copied().unwrap_or(0);
                    expanded = expanded.saturating_add(child_expanded.saturating_add(1));
                }

                if best_depth > limits.max_use_nesting_depth {
                    return Err(SvgError::LimitExceeded(format!(
                        "<use> nesting depth {} exceeds max_use_nesting_depth {}",
                        best_depth, limits.max_use_nesting_depth
                    )));
                }
                if expanded > limits.max_use_elements {
                    return Err(SvgError::LimitExceeded(format!(
                        "expanded <use> instance count {} exceeds max_use_elements {}",
                        expanded, limits.max_use_elements
                    )));
                }

                depth_memo.insert(u_key, best_depth);
                expanded_memo.insert(u_key, expanded);
                state.insert(u_key, 2);
            }
        }
    }

    let mut total_active_expanded: usize = 0;
    for &target in active_use_targets {
        let chain_depth = depth_memo.get(target).copied().unwrap_or(0).saturating_add(1);
        if chain_depth > limits.max_use_nesting_depth {
            return Err(SvgError::LimitExceeded(format!(
                "<use> nesting depth {} for #{} exceeds max_use_nesting_depth {}",
                chain_depth, target, limits.max_use_nesting_depth
            )));
        }
        let target_expanded = expanded_memo.get(target).copied().unwrap_or(0).saturating_add(1);
        total_active_expanded = total_active_expanded.saturating_add(target_expanded);
        if total_active_expanded > limits.max_use_elements {
            return Err(SvgError::LimitExceeded(format!(
                "total expanded <use> instances {} exceeds max_use_elements {}",
                total_active_expanded, limits.max_use_elements
            )));
        }
    }

    Ok(())
}
