use crate::settings::CutSettingRaw;
use crate::xform::{Point2, XForm};

/// Monotonic identifier assigned to every parsed `<Shape>` entity in a document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct EntityId(pub u32);

/// Project-level metadata extracted from `<LightBurnProject ...>`.
#[derive(Debug, Clone, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ProjectMeta {
    pub app_version: Option<String>,
    pub format_version: Option<String>,
    pub material_height: Option<f64>,
    pub mirror_x: bool,
    pub mirror_y: bool,
}

/// A path vertex with optional paired Bezier control handles (`c0` and `c1`) and smooth flag.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Vertex {
    pub pos: Point2,
    pub c0: Option<Point2>,
    pub c1: Option<Point2>,
    pub smooth: bool,
}

/// A geometric primitive connecting two vertex indices inside a path's vertex list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Prim {
    Line(u32, u32),
    Bezier(u32, u32),
}

/// Geometry payload of a parsed `<Shape>` node.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum ShapeKind {
    Path {
        verts: Vec<Vertex>,
        prims: Vec<Prim>,
    },
    Rect {
        w: f64,
        h: f64,
        cr: f64,
    },
    Ellipse {
        rx: f64,
        ry: f64,
    },
    Polygon {
        w: f64,
        h: f64,
        n: u32,
    },
    Group {
        children: Vec<Shape>,
    },
    Text {
        str_text: String,
        has_backup_path: bool,
        eval_variable_text: bool,
        backup_path: Option<Box<Shape>>,
    },
    Bitmap {
        w: f64,
        h: f64,
        data_byte_len: usize,
    },
    Unsupported {
        raw_type: String,
    },
}

/// A single `<Shape>` entity in the LightBurn AST.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Shape {
    pub id: EntityId,
    pub cut_index: u8,
    pub xform: XForm,
    pub kind: ShapeKind,
}

/// Diagnostic record for any unrecognized shape type or modifier element encountered
/// during parsing. Never silently dropped.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct UnsupportedFeature {
    pub entity_id: Option<EntityId>,
    pub tag_or_type: String,
    pub reason: String,
}

/// Aggregate counters collected during Stage-0 pre-scan and XML AST parsing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct DocumentStats {
    pub total_bytes: usize,
    pub non_bitmap_xml_bytes: usize,
    pub total_bitmap_bytes: usize,
    pub xml_nodes: usize,
    pub max_xml_depth_seen: usize,
    pub max_group_depth_seen: usize,
    pub shape_count: usize,
    pub instantiated_verts: usize,
    pub instantiated_prims: usize,
}

/// Root parsed AST of a `.lbrn` or `.lbrn2` project document.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct LbrnDocument {
    pub meta: ProjectMeta,
    pub cut_settings: Vec<CutSettingRaw>,
    pub shapes: Vec<Shape>,
    pub unsupported_features: Vec<UnsupportedFeature>,
    pub stats: DocumentStats,
}
