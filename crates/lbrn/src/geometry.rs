use std::collections::{BTreeMap, HashMap};
use std::f64::consts::{FRAC_PI_2, TAU};

use crate::ast::{EntityId, LbrnDocument, Prim, Shape, ShapeKind, Vertex};
use crate::settings::{is_tool_layer, CutSettingRaw, CutType};
use crate::xform::{Point2, XForm};

/// Cubic Bézier quarter-circle approximation constant: `4 * (sqrt(2) - 1) / 3`.
pub const KAPPA: f64 = 0.552_284_749_830_793_6;

/// Entity flag bit 0: shape belongs to a tool layer (`T1`/`T2` or `CutType::Tool`).
pub const FLAG_IS_TOOL_LAYER: u32 = 1 << 0;
/// Entity flag bit 1: shape is a bitmap bounding rectangle.
pub const FLAG_IS_BITMAP: u32 = 1 << 1;
/// Entity flag bit 2: shape's layer has `doOutput="0"`.
pub const FLAG_DO_OUTPUT_FALSE: u32 = 1 << 2;

const CLOSE_EPSILON_MM: f64 = 1e-5;
const ARC_LEN_TOLERANCE_MM: f64 = 1e-5;
const MAX_ARC_SUBDIV_DEPTH: u8 = 8;

/// Exact world-space vector path command (curves are never flattened to polylines).
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum PathCmd {
    MoveTo(Point2),
    LineTo(Point2),
    CubicTo {
        c1: Point2,
        c2: Point2,
        end: Point2,
    },
    Close,
}

/// Axis-aligned bounding box in world millimeter coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct DocumentBounds {
    pub min_x: f64,
    pub min_y: f64,
    pub max_x: f64,
    pub max_y: f64,
}

impl DocumentBounds {
    /// Creates a tight bounding box containing a single point.
    pub fn from_point(p: Point2) -> Self {
        Self {
            min_x: p.x,
            min_y: p.y,
            max_x: p.x,
            max_y: p.y,
        }
    }

    /// Expands this bounding box to include `p`.
    pub fn expand_point(&mut self, p: Point2) {
        if p.x < self.min_x {
            self.min_x = p.x;
        }
        if p.y < self.min_y {
            self.min_y = p.y;
        }
        if p.x > self.max_x {
            self.max_x = p.x;
        }
        if p.y > self.max_y {
            self.max_y = p.y;
        }
    }

    /// Expands this bounding box to include `other`.
    pub fn expand_bounds(&mut self, other: &Self) {
        if other.min_x < self.min_x {
            self.min_x = other.min_x;
        }
        if other.min_y < self.min_y {
            self.min_y = other.min_y;
        }
        if other.max_x > self.max_x {
            self.max_x = other.max_x;
        }
        if other.max_y > self.max_y {
            self.max_y = other.max_y;
        }
    }

    /// Width of the bounding box in mm.
    pub fn width(&self) -> f64 {
        (self.max_x - self.min_x).max(0.0)
    }

    /// Height of the bounding box in mm.
    pub fn height(&self) -> f64 {
        (self.max_y - self.min_y).max(0.0)
    }
}

/// Classification of non-fatal warnings emitted during geometry evaluation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum WarningKind {
    MissingBackupPath,
}

/// Non-fatal diagnostic warning produced during geometry evaluation.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct EvalWarning {
    pub kind: WarningKind,
    pub entity_id: EntityId,
    pub text_preview: String,
    pub message: String,
}

/// Evaluated world-space vector commands and exact metrics for a single entity.
#[derive(Debug, Clone, PartialEq)]
pub struct EvaluatedEntity {
    pub entity_id: EntityId,
    pub cut_index: u8,
    pub flags: u32,
    pub cmds: Vec<PathCmd>,
    pub aabb: DocumentBounds,
    pub length_mm: f64,
}

/// Full result of evaluating an `LbrnDocument` into world-space exact vector paths.
#[derive(Debug, Clone, PartialEq)]
pub struct EvaluatedDocument {
    pub entities: Vec<EvaluatedEntity>,
    pub bounds: Option<DocumentBounds>,
    pub layer_lengths_mm: BTreeMap<u8, f64>,
    pub active_cut_length_mm: f64,
    pub non_output_length_mm: f64,
    pub warnings: Vec<EvalWarning>,
}

/// Resolves the two cubic Bézier control handles `(c1, c2)` for a segment from `v_start` to `v_end`.
///
/// Empirically verified against LightBurn `.lbrn2` files:
/// `c0` is the outgoing handle from `v_start` (falling back to `v_start.pos`),
/// and `c1` is the incoming handle into `v_end` (falling back to `v_end.pos`).
pub fn resolve_cubic_handles(v_start: &Vertex, v_end: &Vertex) -> (Point2, Point2) {
    (
        v_start.c0.unwrap_or(v_start.pos),
        v_end.c1.unwrap_or(v_end.pos),
    )
}

/// Fixture-gated helper: resolves the world transform for a `<Text>` shape's `<BackupPath>`.
///
/// Default hypothesis: `<BackupPath>` carries its own transform in parent-group space,
/// composed directly onto `parent_group` (`XForm::compose(parent_group, backup_xform)`).
pub fn resolve_backup_path_xform(
    parent_group: &XForm,
    _text_xform: &XForm,
    backup_xform: &XForm,
) -> XForm {
    XForm::compose(parent_group, backup_xform)
}

struct EvalContext<'a> {
    settings_by_index: HashMap<u8, &'a CutSettingRaw>,
    entities: Vec<EvaluatedEntity>,
    bounds: Option<DocumentBounds>,
    layer_lengths_mm: BTreeMap<u8, f64>,
    active_cut_length_mm: f64,
    non_output_length_mm: f64,
    warnings: Vec<EvalWarning>,
}

impl<'a> EvalContext<'a> {
    fn new(doc: &'a LbrnDocument) -> Self {
        let mut settings_by_index = HashMap::new();
        for setting in &doc.cut_settings {
            settings_by_index.insert(setting.index, setting);
        }
        Self {
            settings_by_index,
            entities: Vec::new(),
            bounds: None,
            layer_lengths_mm: BTreeMap::new(),
            active_cut_length_mm: 0.0,
            non_output_length_mm: 0.0,
            warnings: Vec::new(),
        }
    }

    fn layer_flags(&self, cut_index: u8, is_bitmap: bool) -> (u32, bool, bool) {
        let setting = self.settings_by_index.get(&cut_index).copied();
        let is_tool = is_tool_layer(cut_index)
            || setting.is_some_and(|s| s.cut_type == CutType::Tool);
        let do_output_false = setting.and_then(|s| s.do_output) == Some(false);

        let mut flags = 0u32;
        if is_tool {
            flags |= FLAG_IS_TOOL_LAYER;
        }
        if is_bitmap {
            flags |= FLAG_IS_BITMAP;
        }
        if do_output_false {
            flags |= FLAG_DO_OUTPUT_FALSE;
        }
        (flags, is_tool, do_output_false)
    }

    fn push_entity(
        &mut self,
        entity_id: EntityId,
        cut_index: u8,
        is_bitmap: bool,
        cmds: Vec<PathCmd>,
    ) {
        if cmds.is_empty() {
            return;
        }
        let Some((aabb, length_mm)) = compute_path_metrics(&cmds) else {
            return;
        };

        let (flags, is_tool, do_output_false) = self.layer_flags(cut_index, is_bitmap);

        match &mut self.bounds {
            Some(existing) => existing.expand_bounds(&aabb),
            None => self.bounds = Some(aabb),
        }

        if !is_bitmap {
            *self.layer_lengths_mm.entry(cut_index).or_insert(0.0) += length_mm;
            if is_tool || do_output_false {
                self.non_output_length_mm += length_mm;
            } else {
                self.active_cut_length_mm += length_mm;
            }
        }

        self.entities.push(EvaluatedEntity {
            entity_id,
            cut_index,
            flags,
            cmds,
            aabb,
            length_mm: if is_bitmap { 0.0 } else { length_mm },
        });
    }
}

/// Evaluates all shapes in `doc` into exact world-space vector path commands, tight AABBs,
/// per-layer lengths, active/non-output totals, and missing-backup-path warnings.
pub fn evaluate_document(doc: &LbrnDocument) -> EvaluatedDocument {
    let mut ctx = EvalContext::new(doc);
    let root_xform = XForm::IDENTITY;

    for shape in &doc.shapes {
        eval_shape(shape, &root_xform, None, &mut ctx);
    }

    EvaluatedDocument {
        entities: ctx.entities,
        bounds: ctx.bounds,
        layer_lengths_mm: ctx.layer_lengths_mm,
        active_cut_length_mm: ctx.active_cut_length_mm,
        non_output_length_mm: ctx.non_output_length_mm,
        warnings: ctx.warnings,
    }
}

fn eval_shape(
    shape: &Shape,
    parent_xform: &XForm,
    inherited_cut_index: Option<u8>,
    ctx: &mut EvalContext<'_>,
) {
    let cut_index = inherited_cut_index.unwrap_or(shape.cut_index);
    let world_xform = XForm::compose(parent_xform, &shape.xform);

    match &shape.kind {
        ShapeKind::Group { children } => {
            for child in children {
                eval_shape(child, &world_xform, inherited_cut_index, ctx);
            }
        }
        ShapeKind::Rect { w, h, cr } => {
            let cmds = eval_rect(*w, *h, *cr, &world_xform);
            ctx.push_entity(shape.id, cut_index, false, cmds);
        }
        ShapeKind::Ellipse { rx, ry } => {
            let cmds = eval_ellipse(*rx, *ry, &world_xform);
            ctx.push_entity(shape.id, cut_index, false, cmds);
        }
        ShapeKind::Polygon { w, h, n } => {
            let cmds = eval_polygon(*w, *h, *n, &world_xform);
            ctx.push_entity(shape.id, cut_index, false, cmds);
        }
        ShapeKind::Path { verts, prims } => {
            let cmds = eval_path(verts, prims, &world_xform);
            ctx.push_entity(shape.id, cut_index, false, cmds);
        }
        ShapeKind::Text {
            str_text,
            backup_path,
            ..
        } => {
            if let Some(bp) = backup_path {
                let bp_world = resolve_backup_path_xform(parent_xform, &shape.xform, &bp.xform);
                eval_shape_with_world_xform(bp, &bp_world, Some(cut_index), ctx);
            } else {
                let preview: String = str_text.chars().take(48).collect();
                ctx.warnings.push(EvalWarning {
                    kind: WarningKind::MissingBackupPath,
                    entity_id: shape.id,
                    text_preview: preview.clone(),
                    message: format!(
                        "Text entity #{} (\"{}\") has no <BackupPath>; font glyphs are not synthesized",
                        shape.id.0, preview
                    ),
                });
            }
        }
        ShapeKind::Bitmap { w, h, .. } => {
            let cmds = eval_rect(*w, *h, 0.0, &world_xform);
            ctx.push_entity(shape.id, cut_index, true, cmds);
        }
        ShapeKind::Unsupported { .. } => {}
    }
}

fn eval_shape_with_world_xform(
    shape: &Shape,
    world_xform: &XForm,
    inherited_cut_index: Option<u8>,
    ctx: &mut EvalContext<'_>,
) {
    let cut_index = inherited_cut_index.unwrap_or(shape.cut_index);
    match &shape.kind {
        ShapeKind::Group { children } => {
            for child in children {
                eval_shape(child, world_xform, inherited_cut_index, ctx);
            }
        }
        ShapeKind::Rect { w, h, cr } => {
            let cmds = eval_rect(*w, *h, *cr, world_xform);
            ctx.push_entity(shape.id, cut_index, false, cmds);
        }
        ShapeKind::Ellipse { rx, ry } => {
            let cmds = eval_ellipse(*rx, *ry, world_xform);
            ctx.push_entity(shape.id, cut_index, false, cmds);
        }
        ShapeKind::Polygon { w, h, n } => {
            let cmds = eval_polygon(*w, *h, *n, world_xform);
            ctx.push_entity(shape.id, cut_index, false, cmds);
        }
        ShapeKind::Path { verts, prims } => {
            let cmds = eval_path(verts, prims, world_xform);
            ctx.push_entity(shape.id, cut_index, false, cmds);
        }
        ShapeKind::Bitmap { w, h, .. } => {
            let cmds = eval_rect(*w, *h, 0.0, world_xform);
            ctx.push_entity(shape.id, cut_index, true, cmds);
        }
        ShapeKind::Text { .. } | ShapeKind::Unsupported { .. } => {}
    }
}

fn eval_rect(w: f64, h: f64, cr: f64, xf: &XForm) -> Vec<PathCmd> {
    if w <= 0.0 && h <= 0.0 {
        return Vec::new();
    }
    let hw = w / 2.0;
    let hh = h / 2.0;
    let r = cr.clamp(0.0, hw.min(hh));

    let tp = |x: f64, y: f64| xf.transform_point(Point2 { x, y });

    if r <= 1e-9 {
        return vec![
            PathCmd::MoveTo(tp(-hw, -hh)),
            PathCmd::LineTo(tp(hw, -hh)),
            PathCmd::LineTo(tp(hw, hh)),
            PathCmd::LineTo(tp(-hw, hh)),
            PathCmd::Close,
        ];
    }

    let k = r * KAPPA;
    let mut cmds = Vec::with_capacity(10);
    cmds.push(PathCmd::MoveTo(tp(-hw + r, -hh)));

    if hw - r > 1e-9 {
        cmds.push(PathCmd::LineTo(tp(hw - r, -hh)));
    }
    cmds.push(PathCmd::CubicTo {
        c1: tp(hw - r + k, -hh),
        c2: tp(hw, -hh + r - k),
        end: tp(hw, -hh + r),
    });

    if hh - r > 1e-9 {
        cmds.push(PathCmd::LineTo(tp(hw, hh - r)));
    }
    cmds.push(PathCmd::CubicTo {
        c1: tp(hw, hh - r + k),
        c2: tp(hw - r + k, hh),
        end: tp(hw - r, hh),
    });

    if hw - r > 1e-9 {
        cmds.push(PathCmd::LineTo(tp(-hw + r, hh)));
    }
    cmds.push(PathCmd::CubicTo {
        c1: tp(-hw + r - k, hh),
        c2: tp(-hw, hh - r + k),
        end: tp(-hw, hh - r),
    });

    if hh - r > 1e-9 {
        cmds.push(PathCmd::LineTo(tp(-hw, -hh + r)));
    }
    cmds.push(PathCmd::CubicTo {
        c1: tp(-hw, -hh + r - k),
        c2: tp(-hw + r - k, -hh),
        end: tp(-hw + r, -hh),
    });

    cmds.push(PathCmd::Close);
    cmds
}

fn eval_ellipse(rx: f64, ry: f64, xf: &XForm) -> Vec<PathCmd> {
    if rx <= 0.0 && ry <= 0.0 {
        return Vec::new();
    }
    let kx = rx * KAPPA;
    let ky = ry * KAPPA;
    let tp = |x: f64, y: f64| xf.transform_point(Point2 { x, y });

    vec![
        PathCmd::MoveTo(tp(rx, 0.0)),
        PathCmd::CubicTo {
            c1: tp(rx, ky),
            c2: tp(kx, ry),
            end: tp(0.0, ry),
        },
        PathCmd::CubicTo {
            c1: tp(-kx, ry),
            c2: tp(-rx, ky),
            end: tp(-rx, 0.0),
        },
        PathCmd::CubicTo {
            c1: tp(-rx, -ky),
            c2: tp(-kx, -ry),
            end: tp(0.0, -ry),
        },
        PathCmd::CubicTo {
            c1: tp(kx, -ry),
            c2: tp(rx, -ky),
            end: tp(rx, 0.0),
        },
        PathCmd::Close,
    ]
}

fn eval_polygon(w: f64, h: f64, n: u32, xf: &XForm) -> Vec<PathCmd> {
    if n < 3 || (w <= 0.0 && h <= 0.0) {
        return Vec::new();
    }
    let rx = w / 2.0;
    let ry = h / 2.0;
    let count = usize::try_from(n).unwrap_or(3);
    let mut cmds = Vec::with_capacity(count + 1);

    for i in 0..n {
        let angle = -FRAC_PI_2 + TAU * f64::from(i) / f64::from(n);
        let pt = xf.transform_point(Point2 {
            x: rx * angle.cos(),
            y: ry * angle.sin(),
        });
        if i == 0 {
            cmds.push(PathCmd::MoveTo(pt));
        } else {
            cmds.push(PathCmd::LineTo(pt));
        }
    }
    cmds.push(PathCmd::Close);
    cmds
}

fn eval_path(verts: &[Vertex], prims: &[Prim], xf: &XForm) -> Vec<PathCmd> {
    if verts.is_empty() || prims.is_empty() {
        return Vec::new();
    }

    let mut cmds = Vec::with_capacity(prims.len() + 2);
    let mut subpath_start: Option<Point2> = None;
    let mut current_pos: Option<Point2> = None;
    let mut last_idx: Option<u32> = None;

    for &prim in prims {
        let (p0, p1, is_bezier) = match prim {
            Prim::Line(a, b) => (a, b, false),
            Prim::Bezier(a, b) => (a, b, true),
        };
        let (Some(v0), Some(v1)) = (verts.get(p0 as usize), verts.get(p1 as usize)) else {
            continue;
        };

        let start_pt = xf.transform_point(v0.pos);
        let end_pt = xf.transform_point(v1.pos);

        let is_connected = last_idx == Some(p0)
            || current_pos.is_some_and(|cur| point_distance(cur, start_pt) <= CLOSE_EPSILON_MM);

        if !is_connected {
            cmds.push(PathCmd::MoveTo(start_pt));
            subpath_start = Some(start_pt);
        }

        if is_bezier {
            let (local_c1, local_c2) = resolve_cubic_handles(v0, v1);
            cmds.push(PathCmd::CubicTo {
                c1: xf.transform_point(local_c1),
                c2: xf.transform_point(local_c2),
                end: end_pt,
            });
        } else {
            cmds.push(PathCmd::LineTo(end_pt));
        }

        current_pos = Some(end_pt);
        last_idx = Some(p1);

        if subpath_start.is_some_and(|st| point_distance(end_pt, st) <= CLOSE_EPSILON_MM) {
            cmds.push(PathCmd::Close);
            subpath_start = None;
            current_pos = None;
            last_idx = None;
        }
    }

    cmds
}

fn compute_path_metrics(cmds: &[PathCmd]) -> Option<(DocumentBounds, f64)> {
    let mut bounds: Option<DocumentBounds> = None;
    let mut total_len = 0.0_f64;
    let mut subpath_start: Option<Point2> = None;
    let mut current: Option<Point2> = None;

    for &cmd in cmds {
        match cmd {
            PathCmd::MoveTo(p) => {
                expand_opt_bounds(&mut bounds, p);
                subpath_start = Some(p);
                current = Some(p);
            }
            PathCmd::LineTo(p) => {
                expand_opt_bounds(&mut bounds, p);
                if let Some(prev) = current {
                    total_len += point_distance(prev, p);
                }
                current = Some(p);
            }
            PathCmd::CubicTo { c1, c2, end } => {
                if let Some(prev) = current {
                    expand_cubic_bounds(&mut bounds, prev, c1, c2, end);
                    total_len += cubic_arc_length(prev, c1, c2, end, 0);
                } else {
                    expand_opt_bounds(&mut bounds, end);
                }
                current = Some(end);
            }
            PathCmd::Close => {
                if let (Some(cur), Some(start)) = (current, subpath_start) {
                    let closing = point_distance(cur, start);
                    if closing > CLOSE_EPSILON_MM {
                        total_len += closing;
                    }
                    current = Some(start);
                }
            }
        }
    }

    bounds.map(|b| (b, total_len))
}

fn expand_opt_bounds(bounds: &mut Option<DocumentBounds>, p: Point2) {
    match bounds {
        Some(b) => b.expand_point(p),
        None => *bounds = Some(DocumentBounds::from_point(p)),
    }
}

fn expand_cubic_bounds(
    bounds: &mut Option<DocumentBounds>,
    p0: Point2,
    p1: Point2,
    p2: Point2,
    p3: Point2,
) {
    expand_opt_bounds(bounds, p0);
    expand_opt_bounds(bounds, p3);

    for t in cubic_extrema_1d(p0.x, p1.x, p2.x, p3.x) {
        expand_opt_bounds(bounds, eval_cubic_point(p0, p1, p2, p3, t));
    }
    for t in cubic_extrema_1d(p0.y, p1.y, p2.y, p3.y) {
        expand_opt_bounds(bounds, eval_cubic_point(p0, p1, p2, p3, t));
    }
}

fn cubic_extrema_1d(p0: f64, p1: f64, p2: f64, p3: f64) -> [f64; 2] {
    let a = -p0 + 3.0 * p1 - 3.0 * p2 + p3;
    let b = p0 - 2.0 * p1 + p2;
    let c = p1 - p0;

    let mut roots = [0.0_f64; 2];
    if a.abs() < 1e-12 {
        if b.abs() > 1e-12 {
            let t = -c / (2.0 * b);
            if t > 0.0 && t < 1.0 {
                roots[0] = t;
            }
        }
        return roots;
    }

    let disc = b * b - a * c;
    if disc < 0.0 {
        return roots;
    }
    let sqrt_d = disc.sqrt();
    let t1 = (-b + sqrt_d) / a;
    let t2 = (-b - sqrt_d) / a;
    if t1 > 0.0 && t1 < 1.0 {
        roots[0] = t1;
    }
    if t2 > 0.0 && t2 < 1.0 {
        roots[1] = t2;
    }
    roots
}

fn eval_cubic_point(p0: Point2, p1: Point2, p2: Point2, p3: Point2, t: f64) -> Point2 {
    let mt = 1.0 - t;
    let mt2 = mt * mt;
    let t2 = t * t;
    let a = mt2 * mt;
    let b = 3.0 * mt2 * t;
    let c = 3.0 * mt * t2;
    let d = t2 * t;
    Point2 {
        x: a * p0.x + b * p1.x + c * p2.x + d * p3.x,
        y: a * p0.y + b * p1.y + c * p2.y + d * p3.y,
    }
}

/// 5-point Gauss-Legendre quadrature on `[0, 1]` with adaptive de Casteljau subdivision.
fn cubic_arc_length(p0: Point2, p1: Point2, p2: Point2, p3: Point2, depth: u8) -> f64 {
    let full = cubic_gl5_length(p0, p1, p2, p3);
    if depth >= MAX_ARC_SUBDIV_DEPTH {
        return full;
    }

    let (left, right) = split_cubic_half(p0, p1, p2, p3);
    let half_sum = cubic_gl5_length(left.0, left.1, left.2, left.3)
        + cubic_gl5_length(right.0, right.1, right.2, right.3);

    if (full - half_sum).abs() <= ARC_LEN_TOLERANCE_MM {
        half_sum
    } else {
        cubic_arc_length(left.0, left.1, left.2, left.3, depth + 1)
            + cubic_arc_length(right.0, right.1, right.2, right.3, depth + 1)
    }
}

fn cubic_gl5_length(p0: Point2, p1: Point2, p2: Point2, p3: Point2) -> f64 {
    const NODES: [f64; 5] = [
        0.046_910_077_030_668_004,
        0.230_765_344_947_158_45,
        0.5,
        0.769_234_655_052_841_5,
        0.953_089_922_969_332,
    ];
    const WEIGHTS: [f64; 5] = [
        0.118_463_442_528_094_54,
        0.239_314_335_249_683_24,
        0.284_444_444_444_444_44,
        0.239_314_335_249_683_24,
        0.118_463_442_528_094_54,
    ];

    let mut sum = 0.0_f64;
    for (&t, &weight) in NODES.iter().zip(WEIGHTS.iter()) {
        let mt = 1.0 - t;
        let dx = 3.0
            * (mt * mt * (p1.x - p0.x)
                + 2.0 * mt * t * (p2.x - p1.x)
                + t * t * (p3.x - p2.x));
        let dy = 3.0
            * (mt * mt * (p1.y - p0.y)
                + 2.0 * mt * t * (p2.y - p1.y)
                + t * t * (p3.y - p2.y));
        sum += weight * dx.hypot(dy);
    }
    sum
}

type CubicQuad = (Point2, Point2, Point2, Point2);

fn split_cubic_half(p0: Point2, p1: Point2, p2: Point2, p3: Point2) -> (CubicQuad, CubicQuad) {
    let m01 = midpoint(p0, p1);
    let m12 = midpoint(p1, p2);
    let m23 = midpoint(p2, p3);
    let m012 = midpoint(m01, m12);
    let m123 = midpoint(m12, m23);
    let mid = midpoint(m012, m123);
    ((p0, m01, m012, mid), (mid, m123, m23, p3))
}

fn midpoint(a: Point2, b: Point2) -> Point2 {
    Point2 {
        x: 0.5 * (a.x + b.x),
        y: 0.5 * (a.y + b.y),
    }
}

fn point_distance(a: Point2, b: Point2) -> f64 {
    (b.x - a.x).hypot(b.y - a.y)
}
