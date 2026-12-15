use lbrn::OP_CUBIC_TO;
use lbrn_wasm::{run_preflight, run_preflight_with_scale, UnitOverride};

#[test]
fn clean_lbrn2_passes_with_display_list_and_y_up() {
    let xml = br##"<?xml version="1.0" encoding="UTF-8"?>
<LightBurnProject AppVersion="1.6.00" FormatVersion="1">
  <CutSetting type="Cut">
    <index Value="0"/>
    <name Value="Outer Cut"/>
    <speed Value="18"/>
    <maxPower Value="85"/>
    <kerf Value="0.12"/>
    <doOutput Value="1"/>
  </CutSetting>
  <CutSetting type="Tool">
    <index Value="30"/>
    <name Value="Stock Frame"/>
  </CutSetting>
  <Shape Type="Rect" CutIndex="0" W="100" H="60" Cr="8">
    <XForm>1 0 0 1 50 30</XForm>
  </Shape>
  <Shape Type="Rect" CutIndex="30" W="120" H="80" Cr="0">
    <XForm>1 0 0 1 60 40</XForm>
  </Shape>
</LightBurnProject>"##;

    let out = run_preflight("bracket.lbrn2", xml).expect("clean .lbrn2 should preflight");
    assert_eq!(out.meta.format, "lbrn2");
    assert_eq!(out.meta.units, "mm");
    assert!(out.meta.y_up);
    assert_eq!(out.meta.verdict, "PASS");
    assert_eq!(out.meta.verdict_counts.fail, 0);
    assert_eq!(out.meta.verdict_counts.warn, 0);
    assert_eq!(out.meta.verdict_counts.unsupported, 0);
    assert!(!out.coords.is_empty());
    assert!(!out.ops.is_empty());
    assert!(!out.entity_spans.is_empty());
    assert!(!out.entity_aabbs.is_empty());
    assert!(out.meta.metrics.active_cut_length_mm > 250.0);
    assert!(out.meta.metrics.non_output_length_mm > 350.0);
    assert!(out.meta.layers.iter().any(|l| l.resolved.is_some()));

    let json = serde_json::to_string(&out.meta).expect("PreflightMetadata must serialize to JSON");
    let parsed: serde_json::Value =
        serde_json::from_str(&json).expect("serialized metadata must parse as JSON");
    assert_eq!(parsed["verdict"], "PASS");
    assert_eq!(parsed["y_up"], true);
}

#[test]
fn unitless_svg_is_indeterminate_with_y_down() {
    let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">
  <rect x="10" y="10" width="80" height="80" fill="none" stroke="#000000" stroke-width="1"/>
</svg>"##;

    let out = run_preflight("part.svg", svg).expect("unitless SVG should preflight");
    assert_eq!(out.meta.format, "svg");
    assert_eq!(out.meta.units, "undeclared");
    assert!(!out.meta.y_up);
    assert_eq!(out.meta.verdict, "INDETERMINATE");
    assert!(!out.coords.is_empty());
    assert!(!out.ops.is_empty());

    let json = serde_json::to_string(&out.meta).expect("SVG metadata must serialize to JSON");
    assert!(json.contains("\"verdict\":\"INDETERMINATE\""));
}

#[test]
fn crossing_mm_svg_fails_with_exact_world_pin() {
    let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
  <line x1="10" y1="10" x2="90" y2="90" stroke="#FF0000" stroke-width="0.2"/>
  <line x1="10" y1="90" x2="90" y2="10" stroke="#FF0000" stroke-width="0.2"/>
</svg>"##;

    let out = run_preflight("crossing.svg", svg).expect("crossing mm SVG should preflight");
    assert_eq!(out.meta.format, "svg");
    assert_eq!(out.meta.units, "mm");
    assert!(!out.meta.y_up);
    assert_eq!(out.meta.verdict, "FAIL");
    assert!(out.meta.verdict_counts.fail >= 1);
    assert!(!out.meta.findings.is_empty());

    let crossing = out
        .meta
        .findings
        .iter()
        .find(|f| f.code == "CrossingSegments")
        .expect("CrossingSegments finding expected");
    assert_eq!(crossing.severity, "Fail");
    let pin = crossing.pin.expect("crossing finding must include a pin");
    assert!(pin[0].is_finite() && pin[1].is_finite());
    assert!((pin[0] - 50.0).abs() <= 0.1, "expected x ~ 50, got {}", pin[0]);
    assert!((pin[1] - 50.0).abs() <= 0.1, "expected y ~ 50, got {}", pin[1]);
}

#[test]
fn clean_mm_dxf_with_arc_passes_and_emits_cubic_render_ops() {
    // Closed D-shape made of a 180-degree ARC (center 0,0, R=25, -90°..90°) + vertical closing LINE.
    let dxf = "\
0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n\
0\nSECTION\n2\nENTITIES\n\
0\nARC\n8\nCUT\n10\n0.0\n20\n0.0\n40\n25.0\n50\n-90.0\n51\n90.0\n\
0\nLINE\n8\nCUT\n10\n0.0\n20\n25.0\n11\n0.0\n21\n-25.0\n\
0\nENDSEC\n0\nEOF\n";

    let out = run_preflight("flange.dxf", dxf.as_bytes()).expect("clean DXF with ARC should pass");
    assert_eq!(out.meta.format, "dxf");
    assert_eq!(out.meta.units, "mm");
    assert!(out.meta.y_up);
    assert_eq!(out.meta.verdict, "PASS");
    assert!(out.meta.findings.is_empty());
    // 180-degree arc must be converted into >= 2 exact <=90° cubic Bézier commands in display list
    let cubic_count = out.ops.iter().filter(|&&op| op == OP_CUBIC_TO).count();
    assert!(
        cubic_count >= 2,
        "expected >= 2 OP_CUBIC_TO commands for 180° DXF ARC, got {cubic_count}"
    );
}

#[test]
fn dxf_micro_gap_fails_with_exact_pin_and_serializes_cleanly() {
    let dxf = "\
0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n\
0\nSECTION\n2\nENTITIES\n\
0\nLINE\n8\nCUT\n10\n0.0\n20\n0.0\n11\n100.0\n21\n0.0\n\
0\nLINE\n8\nCUT\n10\n100.0\n20\n0.0\n11\n100.0\n21\n100.0\n\
0\nLINE\n8\nCUT\n10\n100.0\n20\n100.0\n11\n0.0\n21\n100.0\n\
0\nLINE\n8\nCUT\n10\n0.0\n20\n100.0\n11\n0.0\n21\n0.002\n\
0\nENDSEC\n0\nEOF\n";

    // Also verify content-sniffing fallback works when filename lacks a known extension.
    let out = run_preflight("uploaded_file.txt", dxf.as_bytes())
        .expect("DXF should be detected via content sniffing");
    assert_eq!(out.meta.format, "dxf");
    assert_eq!(out.meta.verdict, "FAIL");
    assert_eq!(out.meta.verdict_counts.fail, 1);

    let mg = out
        .meta
        .findings
        .iter()
        .find(|f| f.code == "MicroGap")
        .expect("MicroGap finding expected");
    assert_eq!(mg.severity, "Fail");
    let pin = mg.pin.expect("MicroGap finding must include a pin");
    assert!(pin[0].is_finite() && pin[1].is_finite());
    assert!(pin[0].abs() <= 0.005);
    assert!((pin[1] - 0.001).abs() <= 0.005);

    assert!(mg.extent_mm.is_some_and(|e| (e - 0.002).abs() <= 0.0005));

    let json = serde_json::to_string(&out.meta)
        .expect("PreflightMetadata with MicroGap must serialize cleanly");
    let parsed: serde_json::Value =
        serde_json::from_str(&json).expect("serialized JSON must be valid");
    assert_eq!(parsed["verdict"], "FAIL");
    assert_eq!(parsed["findings"][0]["code"], "MicroGap");
    assert!(parsed["findings"][0]["extent_mm"].as_f64().is_some());
}

#[test]
fn svg_cubic_micro_kink_warns_with_extent_mm() {
    // 50x50 mm closed contour with a ~0.093 mm cubic self-loop along its bottom edge.
    let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="60mm" viewBox="0 0 60 60">
  <path d="M 5 5 L 25 5 C 25.375 5.25 24.875 5.25 25.25 5 L 55 5 L 55 55 L 5 55 Z" fill="none" stroke="#FF0000" stroke-width="0.2"/>
</svg>"##;

    let out = run_preflight("kink.svg", svg).expect("SVG with micro-kink should preflight");
    assert_eq!(out.meta.format, "svg");
    assert_eq!(out.meta.units, "mm");
    assert_eq!(out.meta.verdict, "WARN");
    assert_eq!(out.meta.verdict_counts.fail, 0);
    assert_eq!(out.meta.verdict_counts.warn, 1);

    let mk = out
        .meta
        .findings
        .iter()
        .find(|f| f.code == "MicroKink")
        .expect("MicroKink finding expected");
    assert_eq!(mk.severity, "Warn");
    assert!(mk.extent_mm.is_some_and(|e| (0.025..0.25).contains(&e)));

    let json = serde_json::to_string(&out.meta).expect("MicroKink metadata must serialize");
    let parsed: serde_json::Value = serde_json::from_str(&json).expect("valid JSON");
    assert_eq!(parsed["verdict"], "WARN");
    assert_eq!(parsed["findings"][0]["code"], "MicroKink");
}

#[test]
fn unitless_svg_override_scales_bounds_and_passes() {
    let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">
  <rect x="10" y="10" width="80" height="80" fill="none" stroke="#000000" stroke-width="1"/>
</svg>"##;

    // Under "auto" (None), unitless SVG must remain INDETERMINATE with file unit source.
    assert_eq!(UnitOverride::parse("").expect("empty parses as None"), None);
    assert_eq!(
        UnitOverride::parse("auto").expect("auto parses as None"),
        None
    );
    assert!(UnitOverride::parse("furlongs").is_err());

    let auto_out =
        run_preflight_with_scale("unitless.svg", svg, None).expect("auto preflight should run");
    assert_eq!(auto_out.meta.verdict, "INDETERMINATE");
    assert_eq!(auto_out.meta.units, "undeclared");
    assert_eq!(auto_out.meta.unit_source, "file");
    assert_eq!(auto_out.meta.unit_override_label, None);

    // Explicit 96 DPI override: 80 user units = 80 * 25.4 / 96 = 21.1667 mm -> PASS.
    let px96_ov = UnitOverride::parse("px96")
        .expect("px96 should parse")
        .expect("px96 should produce Some");
    let px96_out = run_preflight_with_scale("unitless.svg", svg, Some(px96_ov))
        .expect("px96 override should preflight");
    assert_eq!(px96_out.meta.verdict, "PASS");
    assert_eq!(px96_out.meta.units, "mm");
    assert_eq!(px96_out.meta.unit_source, "user_override");
    assert_eq!(
        px96_out.meta.unit_override_label.as_deref(),
        Some("SVG 96 DPI")
    );
    let px96_bounds = px96_out
        .meta
        .metrics
        .bounds
        .expect("px96 scaled bounds must exist");
    let expected_px96_w = 80.0 * (25.4 / 96.0);
    assert!(
        ((px96_bounds[2] - px96_bounds[0]) - expected_px96_w).abs() < 0.05,
        "expected px96 width ~ {expected_px96_w}, got {}",
        px96_bounds[2] - px96_bounds[0]
    );

    // Explicit Inches override: 80 user units = 80 * 25.4 = 2032.0 mm -> PASS.
    let in_ov = UnitOverride::parse("in")
        .expect("in should parse")
        .expect("in should produce Some");
    let in_out = run_preflight_with_scale("unitless.svg", svg, Some(in_ov))
        .expect("in override should preflight");
    assert_eq!(in_out.meta.verdict, "PASS");
    assert_eq!(in_out.meta.units, "in");
    assert_eq!(in_out.meta.unit_source, "user_override");
    assert_eq!(
        in_out.meta.unit_override_label.as_deref(),
        Some("Inches (x25.4)")
    );
    let in_bounds = in_out
        .meta
        .metrics
        .bounds
        .expect("inch scaled bounds must exist");
    let expected_in_w = 80.0 * 25.4;
    assert!(
        ((in_bounds[2] - in_bounds[0]) - expected_in_w).abs() < 0.1,
        "expected inch width ~ {expected_in_w} mm, got {}",
        in_bounds[2] - in_bounds[0]
    );

    // Explicit Millimeters override: 80 user units = 80.0 mm -> PASS.
    let mm_out = run_preflight_with_scale("unitless.svg", svg, Some(UnitOverride::Millimeters))
        .expect("mm override should preflight");
    assert_eq!(mm_out.meta.verdict, "PASS");
    assert_eq!(mm_out.meta.units, "mm");
    assert_eq!(mm_out.meta.unit_source, "user_override");
    let mm_bounds = mm_out.meta.metrics.bounds.expect("mm bounds must exist");
    assert!(
        ((mm_bounds[2] - mm_bounds[0]) - 80.0).abs() < 0.05,
        "expected mm width ~ 80.0, got {}",
        mm_bounds[2] - mm_bounds[0]
    );
}
