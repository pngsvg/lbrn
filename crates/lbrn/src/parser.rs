use std::collections::HashMap;

use roxmltree::{Document, Node, ParsingOptions};

use crate::ast::{
    DocumentStats, EntityId, LbrnDocument, Prim, ProjectMeta, Shape, ShapeKind,
    UnsupportedFeature, Vertex,
};
use crate::error::{LbrnError, LimitKind};
use crate::limits::{prescan_raw_bytes, ParseLimits};
use crate::settings::{is_tool_layer, CutSettingRaw, CutType, SubLayerRaw};
use crate::xform::{Point2, XForm};

#[derive(Debug, Clone)]
enum RawPrimSpec {
    LineClosed,
    Explicit(Vec<Prim>),
}

struct ParseContext<'a> {
    limits: &'a ParseLimits,
    next_entity_id: u32,
    shape_count: usize,
    max_group_depth_seen: usize,
    instantiated_verts: usize,
    instantiated_prims: usize,
    vert_registry: HashMap<u32, Vec<Vertex>>,
    prim_registry: HashMap<u32, RawPrimSpec>,
    unsupported_features: Vec<UnsupportedFeature>,
}

impl<'a> ParseContext<'a> {
    fn new(limits: &'a ParseLimits) -> Self {
        Self {
            limits,
            next_entity_id: 1,
            shape_count: 0,
            max_group_depth_seen: 0,
            instantiated_verts: 0,
            instantiated_prims: 0,
            vert_registry: HashMap::new(),
            prim_registry: HashMap::new(),
            unsupported_features: Vec::new(),
        }
    }

    fn alloc_entity_id(&mut self) -> EntityId {
        let id = EntityId(self.next_entity_id);
        self.next_entity_id = self.next_entity_id.saturating_add(1);
        self.shape_count = self.shape_count.saturating_add(1);
        id
    }

    fn charge_verts(&mut self, count: usize) -> Result<(), LbrnError> {
        let next = self.instantiated_verts.saturating_add(count);
        if next > self.limits.max_instantiated_verts {
            return Err(LbrnError::LimitExceeded {
                kind: LimitKind::InstantiatedVerts,
                limit: self.limits.max_instantiated_verts,
            });
        }
        self.instantiated_verts = next;
        Ok(())
    }

    fn charge_prims(&mut self, count: usize) -> Result<(), LbrnError> {
        let next = self.instantiated_prims.saturating_add(count);
        if next > self.limits.max_instantiated_prims {
            return Err(LbrnError::LimitExceeded {
                kind: LimitKind::InstantiatedPrims,
                limit: self.limits.max_instantiated_prims,
            });
        }
        self.instantiated_prims = next;
        Ok(())
    }
}

/// Parses raw `.lbrn` (legacy v1) or `.lbrn2` bytes after running Stage-0 admission guards.
pub fn parse_lbrn(input: &[u8], limits: &ParseLimits) -> Result<LbrnDocument, LbrnError> {
    let prescan = prescan_raw_bytes(input, limits)?;

    let options = ParsingOptions {
        allow_dtd: false,
        nodes_limit: u32::try_from(limits.max_xml_nodes).unwrap_or(u32::MAX),
        ..ParsingOptions::default()
    };

    let doc = Document::parse_with_options(prescan.xml, options).map_err(|err| match err {
        roxmltree::Error::NodesLimitReached => LbrnError::LimitExceeded {
            kind: LimitKind::XmlNodes,
            limit: limits.max_xml_nodes,
        },
        other => LbrnError::InvalidXml {
            detail: other.to_string(),
        },
    })?;

    let (xml_nodes, max_xml_depth_seen) = validate_xml_tree_limits(&doc, limits)?;

    let root = doc.root_element();
    if root.tag_name().name() != "LightBurnProject" {
        return Err(LbrnError::InvalidRootElement {
            found: root.tag_name().name().to_string(),
        });
    }

    let meta = parse_project_meta(root)?;
    let mut ctx = ParseContext::new(limits);
    let mut cut_settings = Vec::new();
    let mut shapes = Vec::new();

    for child in root.children().filter(Node::is_element) {
        let tag = child.tag_name().name();
        if tag == "CutSetting" {
            cut_settings.extend(parse_cut_setting(child, None, &mut ctx)?);
        } else if let Some(legacy_type) = CutType::from_legacy_tag(tag) {
            cut_settings.extend(parse_cut_setting(child, Some(legacy_type), &mut ctx)?);
        } else if tag == "Shape" {
            shapes.push(parse_shape(child, 0, &mut ctx)?);
        }
    }

    let stats = DocumentStats {
        total_bytes: prescan.total_bytes,
        non_bitmap_xml_bytes: prescan.non_bitmap_xml_bytes,
        total_bitmap_bytes: prescan.total_bitmap_bytes,
        xml_nodes,
        max_xml_depth_seen,
        max_group_depth_seen: ctx.max_group_depth_seen,
        shape_count: ctx.shape_count,
        instantiated_verts: ctx.instantiated_verts,
        instantiated_prims: ctx.instantiated_prims,
    };

    Ok(LbrnDocument {
        meta,
        cut_settings,
        shapes,
        unsupported_features: ctx.unsupported_features,
        stats,
    })
}

fn validate_xml_tree_limits(
    doc: &Document<'_>,
    limits: &ParseLimits,
) -> Result<(usize, usize), LbrnError> {
    let mut stack: Vec<(Node<'_, '_>, usize)> = vec![(doc.root(), 0)];
    let mut node_count: usize = 0;
    let mut max_depth_seen: usize = 0;

    while let Some((node, depth)) = stack.pop() {
        node_count = node_count.saturating_add(1);
        if node_count > limits.max_xml_nodes {
            return Err(LbrnError::LimitExceeded {
                kind: LimitKind::XmlNodes,
                limit: limits.max_xml_nodes,
            });
        }

        if node.is_element() {
            if depth > limits.max_xml_depth {
                return Err(LbrnError::LimitExceeded {
                    kind: LimitKind::XmlDepth,
                    limit: limits.max_xml_depth,
                });
            }
            if depth > max_depth_seen {
                max_depth_seen = depth;
            }
            if node.attributes().len() > limits.max_attrs_per_element {
                return Err(LbrnError::LimitExceeded {
                    kind: LimitKind::AttrsPerElement,
                    limit: limits.max_attrs_per_element,
                });
            }
        }

        for child in node.children() {
            let next_depth = if child.is_element() {
                depth.saturating_add(1)
            } else {
                depth
            };
            stack.push((child, next_depth));
        }
    }

    Ok((node_count, max_depth_seen))
}

fn parse_project_meta(root: Node<'_, '_>) -> Result<ProjectMeta, LbrnError> {
    let material_height = match root.attribute("MaterialHeight") {
        Some(raw) => Some(parse_finite_f64(raw, "LightBurnProject.MaterialHeight")?),
        None => None,
    };
    let mirror_x = match root.attribute("MirrorX") {
        Some(raw) => parse_bool(raw, "LightBurnProject.MirrorX")?,
        None => false,
    };
    let mirror_y = match root.attribute("MirrorY") {
        Some(raw) => parse_bool(raw, "LightBurnProject.MirrorY")?,
        None => false,
    };

    Ok(ProjectMeta {
        app_version: root.attribute("AppVersion").map(ToString::to_string),
        format_version: root.attribute("FormatVersion").map(ToString::to_string),
        material_height,
        mirror_x,
        mirror_y,
    })
}

fn parse_cut_setting(
    node: Node<'_, '_>,
    legacy_type: Option<CutType>,
    ctx: &mut ParseContext<'_>,
) -> Result<Option<CutSettingRaw>, LbrnError> {
    let explicit_type = match legacy_type {
        Some(ct) => Some(ct),
        None => match node.attribute("type") {
            Some(raw_type) => match CutType::from_type_attr(raw_type) {
                Some(ct) => Some(ct),
                None => {
                    ctx.unsupported_features.push(UnsupportedFeature {
                        entity_id: None,
                        tag_or_type: format!("CutSetting:{raw_type}"),
                        reason: format!("unrecognized CutSetting type \"{raw_type}\""),
                    });
                    return Ok(None);
                }
            },
            None => None,
        },
    };

    let mut fields = SubLayerRaw::default();
    apply_setting_attrs(node, &mut fields, "CutSetting")?;

    let mut sub_layers = Vec::new();
    for child in node.children().filter(Node::is_element) {
        let tag = child.tag_name().name();
        if tag == "SubLayer" {
            sub_layers.push(parse_sub_layer(child)?);
        } else if let Some(val) = child.attribute("Value") {
            apply_setting_kv(tag, val, &mut fields, "CutSetting")?;
        }
    }

    let index = fields.index.unwrap_or(0);
    let cut_type = match explicit_type {
        Some(ct) => ct,
        None if is_tool_layer(index) => CutType::Tool,
        None => CutType::Cut,
    };

    Ok(Some(CutSettingRaw {
        cut_type,
        index,
        name: fields.name,
        speed: fields.speed,
        max_power: fields.max_power,
        min_power: fields.min_power,
        interval: fields.interval,
        num_passes: fields.num_passes,
        kerf: fields.kerf,
        do_output: fields.do_output,
        hide: fields.hide,
        priority: fields.priority,
        mode: fields.mode,
        sub_layers,
    }))
}

fn parse_sub_layer(node: Node<'_, '_>) -> Result<SubLayerRaw, LbrnError> {
    let mut sub = SubLayerRaw {
        cut_type: node.attribute("type").and_then(CutType::from_type_attr),
        ..SubLayerRaw::default()
    };

    apply_setting_attrs(node, &mut sub, "SubLayer")?;

    for child in node.children().filter(Node::is_element) {
        if let Some(val) = child.attribute("Value") {
            apply_setting_kv(child.tag_name().name(), val, &mut sub, "SubLayer")?;
        }
    }

    Ok(sub)
}

fn apply_setting_attrs(
    node: Node<'_, '_>,
    target: &mut SubLayerRaw,
    context: &str,
) -> Result<(), LbrnError> {
    for attr in node.attributes() {
        let name = attr.name();
        if name == "type" {
            continue;
        }
        apply_setting_kv(name, attr.value(), target, context)?;
    }
    Ok(())
}

fn apply_setting_kv(
    key: &str,
    val: &str,
    target: &mut SubLayerRaw,
    context: &str,
) -> Result<(), LbrnError> {
    match key {
        "index" => {
            target.index = Some(parse_u8(val, &format!("{context}.index"))?);
        }
        "name" => {
            target.name = Some(val.to_string());
        }
        "speed" => {
            target.speed = Some(parse_finite_f64(val, &format!("{context}.speed"))?);
        }
        "maxPower" | "max_power" => {
            target.max_power = Some(parse_finite_f64(val, &format!("{context}.maxPower"))?);
        }
        "minPower" | "min_power" => {
            target.min_power = Some(parse_finite_f64(val, &format!("{context}.minPower"))?);
        }
        "interval" => {
            target.interval = Some(parse_finite_f64(val, &format!("{context}.interval"))?);
        }
        "numPasses" | "num_passes" => {
            target.num_passes = Some(parse_u32(val, &format!("{context}.numPasses"))?);
        }
        "kerf" => {
            target.kerf = Some(parse_finite_f64(val, &format!("{context}.kerf"))?);
        }
        "doOutput" | "do_output" => {
            target.do_output = Some(parse_bool(val, &format!("{context}.doOutput"))?);
        }
        "hide" => {
            target.hide = Some(parse_bool(val, &format!("{context}.hide"))?);
        }
        "priority" => {
            target.priority = Some(parse_u32(val, &format!("{context}.priority"))?);
        }
        "mode" => {
            target.mode = Some(val.to_string());
        }
        _ => {}
    }
    Ok(())
}

fn parse_shape(
    node: Node<'_, '_>,
    group_depth: usize,
    ctx: &mut ParseContext<'_>,
) -> Result<Shape, LbrnError> {
    let id = ctx.alloc_entity_id();
    let cut_index = match node.attribute("CutIndex") {
        Some(raw) => parse_u8(raw, "Shape.CutIndex")?,
        None => 0,
    };
    let shape_type = node.attribute("Type").unwrap_or("");
    let xform = parse_child_xform(node)?;

    // Record any unrecognized modifier child elements (e.g. ClipMask, TabList, PathToFollow).
    for child in node.children().filter(Node::is_element) {
        let child_tag = child.tag_name().name();
        let is_known_child = matches!(
            child_tag,
            "XForm" | "VertList" | "PrimList" | "V" | "P" | "Children" | "BackupPath"
        ) || (child_tag == "Data" && shape_type == "Bitmap")
            || (child_tag == "Shape" && shape_type == "Group");

        if !is_known_child {
            ctx.unsupported_features.push(UnsupportedFeature {
                entity_id: Some(id),
                tag_or_type: child_tag.to_string(),
                reason: format!(
                    "unsupported modifier element <{child_tag}> on <Shape Type=\"{shape_type}\">"
                ),
            });
        }
    }

    let kind = match shape_type {
        "Path" => parse_path_shape(node, ctx)?,
        "Rect" => parse_rect_shape(node)?,
        "Ellipse" => parse_ellipse_shape(node)?,
        "Polygon" => parse_polygon_shape(node)?,
        "Group" => parse_group_shape(node, group_depth, ctx)?,
        "Text" => parse_text_shape(node, group_depth, ctx)?,
        "Bitmap" => parse_bitmap_shape(node)?,
        other => {
            ctx.unsupported_features.push(UnsupportedFeature {
                entity_id: Some(id),
                tag_or_type: other.to_string(),
                reason: format!("unrecognized shape Type=\"{other}\""),
            });
            ShapeKind::Unsupported {
                raw_type: other.to_string(),
            }
        }
    };

    Ok(Shape {
        id,
        cut_index,
        xform,
        kind,
    })
}

fn parse_child_xform(node: Node<'_, '_>) -> Result<XForm, LbrnError> {
    if let Some(xf_node) = node
        .children()
        .find(|n| n.is_element() && n.tag_name().name() == "XForm")
    {
        let raw = xf_node.text().unwrap_or("");
        XForm::parse(raw)
    } else {
        Ok(XForm::IDENTITY)
    }
}

fn parse_rect_shape(node: Node<'_, '_>) -> Result<ShapeKind, LbrnError> {
    let w = parse_non_negative_f64(node.attribute("W").unwrap_or("0"), "Rect.W")?;
    let h = parse_non_negative_f64(node.attribute("H").unwrap_or("0"), "Rect.H")?;
    let raw_cr = match node.attribute("Cr") {
        Some(raw) => parse_finite_f64(raw, "Rect.Cr")?,
        None => 0.0,
    };
    let max_cr = w.min(h) / 2.0;
    let cr = raw_cr.clamp(0.0, max_cr);
    Ok(ShapeKind::Rect { w, h, cr })
}

fn parse_ellipse_shape(node: Node<'_, '_>) -> Result<ShapeKind, LbrnError> {
    let rx = parse_non_negative_f64(node.attribute("Rx").unwrap_or("0"), "Ellipse.Rx")?;
    let ry = parse_non_negative_f64(node.attribute("Ry").unwrap_or("0"), "Ellipse.Ry")?;
    Ok(ShapeKind::Ellipse { rx, ry })
}

fn parse_polygon_shape(node: Node<'_, '_>) -> Result<ShapeKind, LbrnError> {
    let w = parse_non_negative_f64(node.attribute("W").unwrap_or("0"), "Polygon.W")?;
    let h = parse_non_negative_f64(node.attribute("H").unwrap_or("0"), "Polygon.H")?;
    let n = parse_u32(node.attribute("N").unwrap_or("3"), "Polygon.N")?;
    if n < 3 {
        return Err(LbrnError::InvalidNumber {
            context: "Polygon.N".to_string(),
            raw: n.to_string(),
        });
    }
    Ok(ShapeKind::Polygon { w, h, n })
}

fn parse_group_shape(
    node: Node<'_, '_>,
    group_depth: usize,
    ctx: &mut ParseContext<'_>,
) -> Result<ShapeKind, LbrnError> {
    let next_depth = group_depth.saturating_add(1);
    if next_depth > ctx.limits.max_group_depth {
        return Err(LbrnError::LimitExceeded {
            kind: LimitKind::GroupDepth,
            limit: ctx.limits.max_group_depth,
        });
    }
    if next_depth > ctx.max_group_depth_seen {
        ctx.max_group_depth_seen = next_depth;
    }

    let mut children = Vec::new();
    for child in node.children().filter(Node::is_element) {
        let tag = child.tag_name().name();
        if tag == "Children" {
            for shape_node in child
                .children()
                .filter(|n| n.is_element() && n.tag_name().name() == "Shape")
            {
                children.push(parse_shape(shape_node, next_depth, ctx)?);
            }
        } else if tag == "Shape" {
            children.push(parse_shape(child, next_depth, ctx)?);
        }
    }

    Ok(ShapeKind::Group { children })
}

fn parse_text_shape(
    node: Node<'_, '_>,
    group_depth: usize,
    ctx: &mut ParseContext<'_>,
) -> Result<ShapeKind, LbrnError> {
    let str_text = node.attribute("Str").unwrap_or("").to_string();
    let eval_variable_text = match node.attribute("Eval") {
        Some(raw) => parse_bool(raw, "Text.Eval")?,
        None => false,
    };

    let backup_node = node
        .children()
        .find(|n| n.is_element() && n.tag_name().name() == "BackupPath");

    let has_backup_attr = match node.attribute("HasBackupPath") {
        Some(raw) => parse_bool(raw, "Text.HasBackupPath")?,
        None => false,
    };

    let backup_path = match backup_node {
        Some(bp_node) => Some(Box::new(parse_backup_path(bp_node, group_depth, ctx)?)),
        None => None,
    };

    let has_backup_path = has_backup_attr || backup_path.is_some();

    Ok(ShapeKind::Text {
        str_text,
        has_backup_path,
        eval_variable_text,
        backup_path,
    })
}

fn parse_backup_path(
    bp_node: Node<'_, '_>,
    group_depth: usize,
    ctx: &mut ParseContext<'_>,
) -> Result<Shape, LbrnError> {
    let bp_xform = parse_child_xform(bp_node)?;
    let bp_has_type = bp_node.attribute("Type").is_some();
    let bp_has_direct_geom = bp_node.children().any(|n| {
        n.is_element()
            && matches!(
                n.tag_name().name(),
                "VertList" | "PrimList" | "V" | "P" | "Children"
            )
    });

    if bp_has_type || bp_has_direct_geom {
        let id = ctx.alloc_entity_id();
        let cut_index = match bp_node.attribute("CutIndex") {
            Some(raw) => parse_u8(raw, "BackupPath.CutIndex")?,
            None => 0,
        };
        let inferred_type = bp_node.attribute("Type").unwrap_or_else(|| {
            if bp_node
                .children()
                .any(|n| n.is_element() && n.tag_name().name() == "Children")
            {
                "Group"
            } else {
                "Path"
            }
        });
        let kind = match inferred_type {
            "Group" => parse_group_shape(bp_node, group_depth, ctx)?,
            "Path" => parse_path_shape(bp_node, ctx)?,
            "Rect" => parse_rect_shape(bp_node)?,
            "Ellipse" => parse_ellipse_shape(bp_node)?,
            "Polygon" => parse_polygon_shape(bp_node)?,
            other => {
                ctx.unsupported_features.push(UnsupportedFeature {
                    entity_id: Some(id),
                    tag_or_type: other.to_string(),
                    reason: format!("unrecognized BackupPath Type=\"{other}\""),
                });
                ShapeKind::Unsupported {
                    raw_type: other.to_string(),
                }
            }
        };
        return Ok(Shape {
            id,
            cut_index,
            xform: bp_xform,
            kind,
        });
    }

    // Wrapper form: <BackupPath><Shape .../></BackupPath>
    let mut inner_shapes = Vec::new();
    for shape_node in bp_node
        .children()
        .filter(|n| n.is_element() && n.tag_name().name() == "Shape")
    {
        inner_shapes.push(parse_shape(shape_node, group_depth, ctx)?);
    }

    if inner_shapes.len() == 1 {
        let Some(mut inner) = inner_shapes.pop() else {
            return Ok(Shape {
                id: ctx.alloc_entity_id(),
                cut_index: 0,
                xform: bp_xform,
                kind: ShapeKind::Group {
                    children: Vec::new(),
                },
            });
        };
        if bp_xform != XForm::IDENTITY {
            inner.xform = XForm::compose(&bp_xform, &inner.xform);
        }
        return Ok(inner);
    }

    let id = ctx.alloc_entity_id();
    Ok(Shape {
        id,
        cut_index: 0,
        xform: bp_xform,
        kind: ShapeKind::Group {
            children: inner_shapes,
        },
    })
}

fn parse_bitmap_shape(node: Node<'_, '_>) -> Result<ShapeKind, LbrnError> {
    let w = parse_non_negative_f64(node.attribute("W").unwrap_or("0"), "Bitmap.W")?;
    let h = parse_non_negative_f64(node.attribute("H").unwrap_or("0"), "Bitmap.H")?;

    let data_byte_len = if let Some(attr_data) = node.attribute("Data") {
        attr_data.len()
    } else if let Some(data_child) = node
        .children()
        .find(|n| n.is_element() && n.tag_name().name() == "Data")
    {
        data_child.text().map_or(0, str::len)
    } else {
        0
    };

    Ok(ShapeKind::Bitmap {
        w,
        h,
        data_byte_len,
    })
}

fn parse_path_shape(node: Node<'_, '_>, ctx: &mut ParseContext<'_>) -> Result<ShapeKind, LbrnError> {
    let vert_id = match node.attribute("VertID") {
        Some(raw) => Some(parse_u32(raw, "Shape.VertID")?),
        None => None,
    };
    let prim_id = match node.attribute("PrimID") {
        Some(raw) => Some(parse_u32(raw, "Shape.PrimID")?),
        None => None,
    };

    let vert_list_node = node
        .children()
        .find(|n| n.is_element() && n.tag_name().name() == "VertList");
    let has_legacy_verts = node
        .children()
        .any(|n| n.is_element() && n.tag_name().name() == "V");

    let verts = if let Some(vl_node) = vert_list_node {
        let parsed = parse_vert_list(vl_node.text().unwrap_or(""), ctx.limits)?;
        ctx.charge_verts(parsed.len())?;
        if let Some(vid) = vert_id {
            ctx.vert_registry.insert(vid, parsed.clone());
        }
        parsed
    } else if has_legacy_verts {
        let parsed = parse_legacy_verts(node, ctx.limits)?;
        ctx.charge_verts(parsed.len())?;
        if let Some(vid) = vert_id {
            ctx.vert_registry.insert(vid, parsed.clone());
        }
        parsed
    } else if let Some(vid) = vert_id {
        let count = ctx
            .vert_registry
            .get(&vid)
            .ok_or_else(|| LbrnError::UnknownReference {
                kind: "VertID".to_string(),
                id: vid,
            })?
            .len();
        ctx.charge_verts(count)?;
        ctx.vert_registry
            .get(&vid)
            .cloned()
            .ok_or_else(|| LbrnError::UnknownReference {
                kind: "VertID".to_string(),
                id: vid,
            })?
    } else {
        Vec::new()
    };

    let prim_list_node = node
        .children()
        .find(|n| n.is_element() && n.tag_name().name() == "PrimList");
    let has_legacy_prims = node
        .children()
        .any(|n| n.is_element() && n.tag_name().name() == "P");

    let prims = if let Some(pl_node) = prim_list_node {
        let spec = parse_prim_list_spec(pl_node.text().unwrap_or(""), ctx.limits)?;
        let instantiated = instantiate_prims(&spec, verts.len(), ctx)?;
        if let Some(pid) = prim_id {
            ctx.prim_registry.insert(pid, spec);
        }
        instantiated
    } else if has_legacy_prims {
        let spec = parse_legacy_prims(node, ctx.limits)?;
        let instantiated = instantiate_prims(&spec, verts.len(), ctx)?;
        if let Some(pid) = prim_id {
            ctx.prim_registry.insert(pid, spec);
        }
        instantiated
    } else if let Some(pid) = prim_id {
        let needed_prims = match ctx.prim_registry.get(&pid) {
            Some(RawPrimSpec::LineClosed) => verts.len(),
            Some(RawPrimSpec::Explicit(p)) => p.len(),
            None => {
                return Err(LbrnError::UnknownReference {
                    kind: "PrimID".to_string(),
                    id: pid,
                });
            }
        };
        if ctx.instantiated_prims.saturating_add(needed_prims) > ctx.limits.max_instantiated_prims {
            return Err(LbrnError::LimitExceeded {
                kind: LimitKind::InstantiatedPrims,
                limit: ctx.limits.max_instantiated_prims,
            });
        }
        let spec = ctx
            .prim_registry
            .get(&pid)
            .cloned()
            .ok_or_else(|| LbrnError::UnknownReference {
                kind: "PrimID".to_string(),
                id: pid,
            })?;
        instantiate_prims(&spec, verts.len(), ctx)?
    } else {
        Vec::new()
    };

    Ok(ShapeKind::Path { verts, prims })
}

fn instantiate_prims(
    spec: &RawPrimSpec,
    vert_count: usize,
    ctx: &mut ParseContext<'_>,
) -> Result<Vec<Prim>, LbrnError> {
    match spec {
        RawPrimSpec::LineClosed => {
            if vert_count < 2 {
                return Err(LbrnError::InvalidGeometrySyntax {
                    context: "PrimList".to_string(),
                    detail: "LineClosed requires at least 2 vertices".to_string(),
                });
            }
            ctx.charge_prims(vert_count)?;
            let mut prims = Vec::with_capacity(vert_count);
            for i in 0..vert_count {
                let p0 = u32::try_from(i).map_err(|_| LbrnError::InvalidVertexIndex {
                    index: u32::MAX,
                    vert_count,
                })?;
                let next_i = (i + 1) % vert_count;
                let p1 = u32::try_from(next_i).map_err(|_| LbrnError::InvalidVertexIndex {
                    index: u32::MAX,
                    vert_count,
                })?;
                prims.push(Prim::Line(p0, p1));
            }
            Ok(prims)
        }
        RawPrimSpec::Explicit(prims) => {
            ctx.charge_prims(prims.len())?;
            for &prim in prims {
                let (p0, p1) = match prim {
                    Prim::Line(a, b) | Prim::Bezier(a, b) => (a, b),
                };
                if (p0 as usize) >= vert_count {
                    return Err(LbrnError::InvalidVertexIndex {
                        index: p0,
                        vert_count,
                    });
                }
                if (p1 as usize) >= vert_count {
                    return Err(LbrnError::InvalidVertexIndex {
                        index: p1,
                        vert_count,
                    });
                }
            }
            Ok(prims.clone())
        }
    }
}

fn parse_legacy_verts(node: Node<'_, '_>, limits: &ParseLimits) -> Result<Vec<Vertex>, LbrnError> {
    let mut verts = Vec::new();
    for v_node in node
        .children()
        .filter(|n| n.is_element() && n.tag_name().name() == "V")
    {
        if verts.len() >= limits.max_verts_per_list {
            return Err(LbrnError::LimitExceeded {
                kind: LimitKind::VertsPerList,
                limit: limits.max_verts_per_list,
            });
        }
        let vx = parse_finite_f64(v_node.attribute("vx").unwrap_or("0"), "V.vx")?;
        let vy = parse_finite_f64(v_node.attribute("vy").unwrap_or("0"), "V.vy")?;

        let c0x = match v_node.attribute("c0x") {
            Some(raw) => Some(parse_finite_f64(raw, "V.c0x")?),
            None => None,
        };
        let c0y = match v_node.attribute("c0y") {
            Some(raw) => Some(parse_finite_f64(raw, "V.c0y")?),
            None => None,
        };
        let c1x = match v_node.attribute("c1x") {
            Some(raw) => Some(parse_finite_f64(raw, "V.c1x")?),
            None => None,
        };
        let c1y = match v_node.attribute("c1y") {
            Some(raw) => Some(parse_finite_f64(raw, "V.c1y")?),
            None => None,
        };
        let smooth = match v_node.attribute("S").or_else(|| v_node.attribute("s")) {
            Some(raw) => parse_bool(raw, "V.S")?,
            None => false,
        };

        let c0 = match (c0x, c0y) {
            (Some(x), Some(y)) => Some(Point2 { x, y }),
            _ => None,
        };
        let c1 = match (c1x, c1y) {
            (Some(x), Some(y)) => Some(Point2 { x, y }),
            _ => None,
        };

        verts.push(Vertex {
            pos: Point2 { x: vx, y: vy },
            c0,
            c1,
            smooth,
        });
    }
    Ok(verts)
}

fn parse_legacy_prims(
    node: Node<'_, '_>,
    limits: &ParseLimits,
) -> Result<RawPrimSpec, LbrnError> {
    let mut prims = Vec::new();
    for p_node in node
        .children()
        .filter(|n| n.is_element() && n.tag_name().name() == "P")
    {
        if prims.len() >= limits.max_instantiated_prims {
            return Err(LbrnError::LimitExceeded {
                kind: LimitKind::InstantiatedPrims,
                limit: limits.max_instantiated_prims,
            });
        }
        let kind = p_node.attribute("T").unwrap_or("");
        let p0 = parse_u32(p_node.attribute("p0").unwrap_or(""), "P.p0")?;
        let p1 = parse_u32(p_node.attribute("p1").unwrap_or(""), "P.p1")?;
        let prim = match kind {
            "L" => Prim::Line(p0, p1),
            "B" => Prim::Bezier(p0, p1),
            other => {
                return Err(LbrnError::InvalidGeometrySyntax {
                    context: "P.T".to_string(),
                    detail: format!("unexpected primitive type '{other}'"),
                });
            }
        };
        prims.push(prim);
    }
    Ok(RawPrimSpec::Explicit(prims))
}

/// Byte-cursor scanner for `.lbrn2` glued `<VertList>` payloads.
///
/// Format example: `V-6.4736 0.0776c0x-6.3601c0y0.1327c1x1S`
fn parse_vert_list(raw: &str, limits: &ParseLimits) -> Result<Vec<Vertex>, LbrnError> {
    let mut cursor = ByteCursor::new(raw);
    let mut verts = Vec::new();

    loop {
        cursor.skip_whitespace();
        if cursor.is_eof() {
            break;
        }

        if cursor.peek() != Some(b'V') {
            return Err(LbrnError::InvalidGeometrySyntax {
                context: "VertList".to_string(),
                detail: format!("expected 'V' at byte offset {}", cursor.pos),
            });
        }
        cursor.advance(1);

        if verts.len() >= limits.max_verts_per_list {
            return Err(LbrnError::LimitExceeded {
                kind: LimitKind::VertsPerList,
                limit: limits.max_verts_per_list,
            });
        }

        let x = cursor.scan_finite_f64("VertList.x")?;
        let y = cursor.scan_finite_f64("VertList.y")?;

        let mut c0x: Option<f64> = None;
        let mut c0y: Option<f64> = None;
        let mut c1x: Option<f64> = None;
        let mut c1y: Option<f64> = None;
        let mut smooth = false;

        loop {
            cursor.skip_whitespace();
            if cursor.is_eof() || cursor.peek() == Some(b'V') {
                break;
            }
            if cursor.starts_with(b"c0x") {
                cursor.advance(3);
                c0x = Some(cursor.scan_finite_f64("VertList.c0x")?);
            } else if cursor.starts_with(b"c0y") {
                cursor.advance(3);
                c0y = Some(cursor.scan_finite_f64("VertList.c0y")?);
            } else if cursor.starts_with(b"c1x") {
                cursor.advance(3);
                c1x = Some(cursor.scan_finite_f64("VertList.c1x")?);
            } else if cursor.starts_with(b"c1y") {
                cursor.advance(3);
                c1y = Some(cursor.scan_finite_f64("VertList.c1y")?);
            } else if cursor.peek() == Some(b'S') {
                cursor.advance(1);
                smooth = true;
            } else {
                return Err(LbrnError::InvalidGeometrySyntax {
                    context: "VertList".to_string(),
                    detail: format!(
                        "unexpected token near byte offset {}: '{}'",
                        cursor.pos,
                        cursor.preview_remaining()
                    ),
                });
            }
        }

        let c0 = match (c0x, c0y) {
            (Some(cx), Some(cy)) => Some(Point2 { x: cx, y: cy }),
            _ => None,
        };
        let c1 = match (c1x, c1y) {
            (Some(cx), Some(cy)) => Some(Point2 { x: cx, y: cy }),
            _ => None,
        };

        verts.push(Vertex {
            pos: Point2 { x, y },
            c0,
            c1,
            smooth,
        });
    }

    Ok(verts)
}

/// Byte-cursor scanner for `.lbrn2` glued `<PrimList>` payloads (`LineClosed`, `L0 1B1 2...`).
fn parse_prim_list_spec(raw: &str, limits: &ParseLimits) -> Result<RawPrimSpec, LbrnError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(RawPrimSpec::Explicit(Vec::new()));
    }
    if trimmed == "LineClosed" {
        return Ok(RawPrimSpec::LineClosed);
    }

    let mut cursor = ByteCursor::new(trimmed);
    let mut prims = Vec::new();

    loop {
        cursor.skip_whitespace();
        if cursor.is_eof() {
            break;
        }

        if prims.len() >= limits.max_instantiated_prims {
            return Err(LbrnError::LimitExceeded {
                kind: LimitKind::InstantiatedPrims,
                limit: limits.max_instantiated_prims,
            });
        }

        let cmd = match cursor.peek() {
            Some(b'L') => {
                cursor.advance(1);
                b'L'
            }
            Some(b'B') => {
                cursor.advance(1);
                b'B'
            }
            _ => {
                return Err(LbrnError::InvalidGeometrySyntax {
                    context: "PrimList".to_string(),
                    detail: format!(
                        "expected 'L' or 'B' command at byte offset {}: '{}'",
                        cursor.pos,
                        cursor.preview_remaining()
                    ),
                });
            }
        };

        let p0 = cursor.scan_u32("PrimList.p0")?;
        if !cursor.skip_whitespace_requiring_one() {
            return Err(LbrnError::InvalidGeometrySyntax {
                context: "PrimList".to_string(),
                detail: format!("expected whitespace between vertex indices at byte offset {}", cursor.pos),
            });
        }
        let p1 = cursor.scan_u32("PrimList.p1")?;

        if cmd == b'L' {
            prims.push(Prim::Line(p0, p1));
        } else {
            prims.push(Prim::Bezier(p0, p1));
        }
    }

    Ok(RawPrimSpec::Explicit(prims))
}

struct ByteCursor<'a> {
    src: &'a str,
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> ByteCursor<'a> {
    fn new(src: &'a str) -> Self {
        Self {
            src,
            bytes: src.as_bytes(),
            pos: 0,
        }
    }

    fn is_eof(&self) -> bool {
        self.pos >= self.bytes.len()
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn starts_with(&self, prefix: &[u8]) -> bool {
        self.bytes[self.pos..].starts_with(prefix)
    }

    fn advance(&mut self, n: usize) {
        self.pos = (self.pos + n).min(self.bytes.len());
    }

    fn skip_whitespace(&mut self) {
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn skip_whitespace_requiring_one(&mut self) -> bool {
        let start = self.pos;
        self.skip_whitespace();
        self.pos > start
    }

    fn preview_remaining(&self) -> String {
        self.src
            .get(self.pos..)
            .map_or_else(String::new, |s| s.chars().take(16).collect())
    }

    fn scan_finite_f64(&mut self, context: &str) -> Result<f64, LbrnError> {
        self.skip_whitespace();
        let start = self.pos;

        if self.pos < self.bytes.len()
            && (self.bytes[self.pos] == b'+' || self.bytes[self.pos] == b'-')
        {
            self.pos += 1;
        }

        // Explicitly catch non-finite float tokens such as NaN, Inf, Infinity.
        let rem = &self.bytes[self.pos..];
        for word in [b"infinity".as_slice(), b"inf".as_slice(), b"nan".as_slice()] {
            if rem.len() >= word.len() && rem[..word.len()].eq_ignore_ascii_case(word) {
                self.pos += word.len();
                let raw = self.src.get(start..self.pos).unwrap_or("").to_string();
                return Err(LbrnError::InvalidNumber {
                    context: context.to_string(),
                    raw,
                });
            }
        }

        let mut has_digits = false;
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_digit() {
            has_digits = true;
            self.pos += 1;
        }

        if self.pos < self.bytes.len() && self.bytes[self.pos] == b'.' {
            self.pos += 1;
            while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_digit() {
                has_digits = true;
                self.pos += 1;
            }
        }

        if !has_digits {
            return Err(LbrnError::InvalidNumber {
                context: context.to_string(),
                raw: self.preview_remaining(),
            });
        }

        // Consume scientific notation exponent only if followed by optional sign + digit.
        if self.pos < self.bytes.len()
            && (self.bytes[self.pos] == b'e' || self.bytes[self.pos] == b'E')
        {
            let exp_pos = self.pos;
            let mut probe = exp_pos + 1;
            if probe < self.bytes.len()
                && (self.bytes[probe] == b'+' || self.bytes[probe] == b'-')
            {
                probe += 1;
            }
            if probe < self.bytes.len() && self.bytes[probe].is_ascii_digit() {
                self.pos = probe;
                while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_digit() {
                    self.pos += 1;
                }
            }
        }

        let token = self.src.get(start..self.pos).unwrap_or("");
        let val: f64 = token.parse().map_err(|_| LbrnError::InvalidNumber {
            context: context.to_string(),
            raw: token.to_string(),
        })?;
        if !val.is_finite() {
            return Err(LbrnError::InvalidNumber {
                context: context.to_string(),
                raw: token.to_string(),
            });
        }
        Ok(val)
    }

    fn scan_u32(&mut self, context: &str) -> Result<u32, LbrnError> {
        self.skip_whitespace();
        let start = self.pos;
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_digit() {
            self.pos += 1;
        }
        if self.pos == start {
            return Err(LbrnError::InvalidNumber {
                context: context.to_string(),
                raw: self.preview_remaining(),
            });
        }
        let token = self.src.get(start..self.pos).unwrap_or("");
        token.parse::<u32>().map_err(|_| LbrnError::InvalidNumber {
            context: context.to_string(),
            raw: token.to_string(),
        })
    }
}

fn parse_finite_f64(raw: &str, context: &str) -> Result<f64, LbrnError> {
    let trimmed = raw.trim();
    let val: f64 = trimmed.parse().map_err(|_| LbrnError::InvalidNumber {
        context: context.to_string(),
        raw: trimmed.to_string(),
    })?;
    if !val.is_finite() {
        return Err(LbrnError::InvalidNumber {
            context: context.to_string(),
            raw: trimmed.to_string(),
        });
    }
    Ok(val)
}

fn parse_non_negative_f64(raw: &str, context: &str) -> Result<f64, LbrnError> {
    let val = parse_finite_f64(raw, context)?;
    if val < 0.0 {
        return Err(LbrnError::InvalidNumber {
            context: context.to_string(),
            raw: raw.trim().to_string(),
        });
    }
    Ok(val)
}

fn parse_u32(raw: &str, context: &str) -> Result<u32, LbrnError> {
    let trimmed = raw.trim();
    trimmed.parse::<u32>().map_err(|_| LbrnError::InvalidNumber {
        context: context.to_string(),
        raw: trimmed.to_string(),
    })
}

fn parse_u8(raw: &str, context: &str) -> Result<u8, LbrnError> {
    let trimmed = raw.trim();
    trimmed.parse::<u8>().map_err(|_| LbrnError::InvalidNumber {
        context: context.to_string(),
        raw: trimmed.to_string(),
    })
}

fn parse_bool(raw: &str, context: &str) -> Result<bool, LbrnError> {
    match raw.trim() {
        "1" | "true" | "True" | "TRUE" => Ok(true),
        "0" | "false" | "False" | "FALSE" => Ok(false),
        other => Err(LbrnError::InvalidNumber {
            context: context.to_string(),
            raw: other.to_string(),
        }),
    }
}
