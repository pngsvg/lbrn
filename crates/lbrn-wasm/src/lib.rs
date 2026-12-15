pub mod preflight;

pub use preflight::{
    run_preflight, run_preflight_with_scale, PreflightFinding, PreflightLayerMeta,
    PreflightMetadata, PreflightMetrics, PreflightOutput, PreflightUnsupported, PreflightWarning,
    UnitOverride, VerdictCounts,
};

use wasm_bindgen::prelude::*;

/// Returns 4 corners `[x0, y0, x1, y1, x2, y2, x3, y3]` in millimeters
/// describing a 100x60 mm smoke-test rectangle.
#[wasm_bindgen]
pub fn smoke_test_box() -> Vec<f32> {
    vec![0.0, 0.0, 100.0, 0.0, 100.0, 60.0, 0.0, 60.0]
}

/// Returns the version string of the underlying `lbrn` core crate.
#[wasm_bindgen]
pub fn version() -> String {
    lbrn::crate_version().to_string()
}

/// Owned WASM handle holding flat binary display-list buffers and serialized JSON metadata.
///
/// Each `take_*` method moves ownership out via `std::mem::take` so JS workers can transfer
/// the underlying TypedArray `ArrayBuffer`s zero-copy to the main thread.
#[wasm_bindgen]
pub struct ParsedScene {
    coords: Vec<f32>,
    ops: Vec<u8>,
    entity_spans: Vec<u32>,
    entity_aabbs: Vec<f32>,
    meta_json: String,
}

#[wasm_bindgen]
impl ParsedScene {
    pub fn take_coords(&mut self) -> Vec<f32> {
        std::mem::take(&mut self.coords)
    }

    pub fn take_ops(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.ops)
    }

    pub fn take_entity_spans(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.entity_spans)
    }

    pub fn take_entity_aabbs(&mut self) -> Vec<f32> {
        std::mem::take(&mut self.entity_aabbs)
    }

    pub fn take_meta_json(&mut self) -> String {
        std::mem::take(&mut self.meta_json)
    }
}

fn parse_lbrn_inner(bytes: &[u8]) -> Result<ParsedScene, String> {
    let doc = lbrn::parse_lbrn(bytes, &lbrn::ParseLimits::default())
        .map_err(|err| err.to_string())?;
    let pack = lbrn::build_render_pack(&doc);
    let meta_json = serde_json::to_string(&pack.meta)
        .map_err(|err| format!("Failed to serialize RenderPack metadata: {err}"))?;

    Ok(ParsedScene {
        coords: pack.coords,
        ops: pack.ops,
        entity_spans: pack.entity_spans,
        entity_aabbs: pack.entity_aabbs,
        meta_json,
    })
}

fn preflight_scene_inner(
    filename: &str,
    bytes: &[u8],
    unit_override: Option<UnitOverride>,
) -> Result<ParsedScene, String> {
    let output = preflight::run_preflight_with_scale(filename, bytes, unit_override)?;
    let meta_json = serde_json::to_string(&output.meta)
        .map_err(|err| format!("Failed to serialize preflight metadata: {err}"))?;

    Ok(ParsedScene {
        coords: output.coords,
        ops: output.ops,
        entity_spans: output.entity_spans,
        entity_aabbs: output.entity_aabbs,
        meta_json,
    })
}

fn export_lbrn_svg_inner(bytes: &[u8], visible_layers: &[u8]) -> Result<String, String> {
    let doc = lbrn::parse_lbrn(bytes, &lbrn::ParseLimits::default())
        .map_err(|err| err.to_string())?;
    Ok(lbrn::to_svg(&doc, Some(visible_layers)))
}

/// Parses raw `.lbrn` or `.lbrn2` bytes and returns a `ParsedScene` containing flat binary
/// RenderPack buffers and JSON metadata.
#[wasm_bindgen]
pub fn parse_lbrn_bytes(bytes: &[u8]) -> Result<ParsedScene, JsValue> {
    parse_lbrn_inner(bytes).map_err(|msg| JsValue::from_str(&msg))
}

/// Parses and preflights `.lbrn`, `.lbrn2`, `.svg`, or `.dxf` bytes via `cut-ir` + `cutlint`
/// and returns a zero-copy `ParsedScene` containing flat display-list buffers and truthful JSON
/// preflight metadata.
#[wasm_bindgen]
pub fn preflight_bytes(filename: &str, bytes: &[u8]) -> Result<ParsedScene, JsValue> {
    preflight_scene_inner(filename, bytes, None).map_err(|msg| JsValue::from_str(&msg))
}

/// Parses and preflights `.lbrn`, `.lbrn2`, `.svg`, or `.dxf` bytes with an explicit user-selected
/// `unit_override` (`""`, `"auto"`, `"mm"`, `"in"`, `"px96"`, or `"pt72"`), applied only when the
/// source file itself does not declare physical units.
#[wasm_bindgen]
pub fn preflight_bytes_with_scale(
    filename: &str,
    bytes: &[u8],
    unit_override: &str,
) -> Result<ParsedScene, JsValue> {
    let parsed_override =
        UnitOverride::parse(unit_override).map_err(|msg| JsValue::from_str(&msg))?;
    preflight_scene_inner(filename, bytes, parsed_override).map_err(|msg| JsValue::from_str(&msg))
}

/// Parses raw `.lbrn` or `.lbrn2` bytes and exports a deterministic SVG restricted to
/// `visible_layers`.
#[wasm_bindgen]
pub fn export_lbrn_svg(bytes: &[u8], visible_layers: &[u8]) -> Result<String, JsValue> {
    export_lbrn_svg_inner(bytes, visible_layers).map_err(|msg| JsValue::from_str(&msg))
}

#[cfg(test)]
mod tests {
    use super::{export_lbrn_svg_inner, parse_lbrn_inner, smoke_test_box, version};

    const SAMPLE_LBRN2: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<LightBurnProject AppVersion="1.6.00" FormatVersion="1">
  <CutSetting type="Cut">
    <index Value="0"/>
    <name Value="Cut Outline"/>
    <speed Value="18"/>
    <maxPower Value="85"/>
    <kerf Value="0.12"/>
  </CutSetting>
  <CutSetting type="Cut">
    <index Value="1"/>
    <name Value="Engrave"/>
    <speed Value="120"/>
    <maxPower Value="35"/>
  </CutSetting>
  <Shape Type="Rect" CutIndex="0" W="80" H="40" Cr="5">
    <XForm>1 0 0 1 40 20</XForm>
  </Shape>
  <Shape Type="Ellipse" CutIndex="1" Rx="12" Ry="12">
    <XForm>1 0 0 1 40 20</XForm>
  </Shape>
</LightBurnProject>"#;

    #[test]
    fn smoke_test_box_returns_100x60_rectangle() {
        let coords = smoke_test_box();
        assert_eq!(coords, vec![0.0, 0.0, 100.0, 0.0, 100.0, 60.0, 0.0, 60.0]);
    }

    #[test]
    fn version_returns_core_crate_version() {
        assert_eq!(version(), lbrn::crate_version());
    }

    #[test]
    fn parse_lbrn_inner_transfers_buffers_and_valid_meta_json() {
        let mut scene = parse_lbrn_inner(SAMPLE_LBRN2.as_bytes()).expect("sample should parse");

        let coords = scene.take_coords();
        let ops = scene.take_ops();
        let spans = scene.take_entity_spans();
        let aabbs = scene.take_entity_aabbs();
        let meta_json = scene.take_meta_json();

        assert!(!coords.is_empty());
        assert!(!ops.is_empty());
        assert_eq!(spans.len(), 12);
        assert_eq!(aabbs.len(), 8);

        // Subsequent takes must return emptied buffers via std::mem::take.
        assert!(scene.take_coords().is_empty());
        assert!(scene.take_ops().is_empty());
        assert!(scene.take_entity_spans().is_empty());
        assert!(scene.take_entity_aabbs().is_empty());
        assert!(scene.take_meta_json().is_empty());

        let parsed: serde_json::Value =
            serde_json::from_str(&meta_json).expect("meta_json must be valid JSON");
        assert_eq!(parsed["layers"].as_array().map(Vec::len), Some(2));
        assert!(parsed["active_cut_length_mm"].as_f64().unwrap_or(0.0) > 200.0);
    }

    #[test]
    fn export_lbrn_svg_inner_respects_visible_layers_and_rejects_bad_input() {
        let svg_c00 = export_lbrn_svg_inner(SAMPLE_LBRN2.as_bytes(), &[0])
            .expect("SVG export should succeed");
        assert!(svg_c00.contains("<g id=\"C00\""));
        assert!(!svg_c00.contains("<g id=\"C01\""));
        assert!(svg_c00.contains(" C "));

        let err = export_lbrn_svg_inner(b"<NotLightBurn/>", &[0]);
        assert!(err.is_err());
    }
}
