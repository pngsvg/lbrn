#![forbid(unsafe_code)]

pub mod ast;
pub mod colors;
pub mod error;
pub mod geometry;
pub mod limits;
pub mod parser;
pub mod render_pack;
pub mod settings;
pub mod svg;
pub mod xform;

pub use ast::{
    DocumentStats, EntityId, LbrnDocument, Prim, ProjectMeta, Shape, ShapeKind,
    UnsupportedFeature, Vertex,
};
pub use colors::{layer_code, layer_hex_color, TOOL_LAYER_T1_COLOR, TOOL_LAYER_T2_COLOR};
pub use error::{LbrnError, LimitKind};
pub use geometry::{
    evaluate_document, resolve_backup_path_xform, resolve_cubic_handles, DocumentBounds,
    EvalWarning, EvaluatedDocument, EvaluatedEntity, PathCmd, WarningKind, FLAG_DO_OUTPUT_FALSE,
    FLAG_IS_BITMAP, FLAG_IS_TOOL_LAYER, KAPPA,
};
pub use limits::ParseLimits;
pub use render_pack::{
    build_render_pack, RenderLayerMeta, RenderPack, RenderPackMeta, OP_CLOSE_PATH, OP_CUBIC_TO,
    OP_LINE_TO, OP_MOVE_TO,
};
pub use settings::{
    is_tool_layer, layer_label, resolve_cut_setting, CutSettingRaw, CutType, ResolvedCutSetting,
    ResolvedValue, SubLayerRaw, ValueSource,
};
pub use svg::{escape_xml, to_svg};
pub use xform::{Point2, XForm};

/// Returns the semantic version of the `lbrn` core library.
pub fn crate_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// Parses a `.lbrn` (v1) or `.lbrn2` XML byte slice under the provided Stage-0 admission limits.
pub fn parse_lbrn(input: &[u8], limits: &ParseLimits) -> Result<LbrnDocument, LbrnError> {
    parser::parse_lbrn(input, limits)
}

#[cfg(test)]
mod tests {
    use super::crate_version;

    #[test]
    fn crate_version_matches_manifest() {
        assert_eq!(crate_version(), "0.1.0");
    }
}
