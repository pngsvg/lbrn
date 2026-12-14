use std::f64::consts::PI;

use lbrn::{
    build_render_pack, escape_xml, evaluate_document, parse_lbrn, resolve_backup_path_xform,
    resolve_cubic_handles, to_svg, ParseLimits, PathCmd, Point2, ValueSource, Vertex, WarningKind,
    XForm, FLAG_DO_OUTPUT_FALSE, FLAG_IS_BITMAP, FLAG_IS_TOOL_LAYER, OP_CLOSE_PATH, OP_CUBIC_TO,
    OP_LINE_TO, OP_MOVE_TO,
};

fn assert_approx(actual: f64, expected: f64, tol: f64, label: &str) {
    let diff = (actual - expected).abs();
    assert!(
        diff <= tol,
        "{label}: expected {expected} +/- {tol}, got {actual} (diff {diff})"
    );
}

#[test]
fn rect_rounded_corners_and_ellipse_cubic_accuracy() {
    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<LightBurnProject AppVersion="1.6.00" FormatVersion="1">
  <CutSetting type="Cut">
    <index Value="0"/>
    <name Value="Outer"/>
    <doOutput Value="1"/>
  </CutSetting>
  <Shape Type="Rect" CutIndex="0" W="100" H="60" Cr="10">
    <XForm>1 0 0 1 50 30</XForm>
  </Shape>
  <Shape Type="Rect" CutIndex="0" W="40" H="20" Cr="50">
    <XForm>1 0 0 1 150 30</XForm>
  </Shape>
  <Shape Type="Ellipse" CutIndex="0" Rx="25" Ry="25">
    <XForm>1 0 0 1 225 30</XForm>
  </Shape>
</LightBurnProject>"#;

    let doc = parse_lbrn(xml.as_bytes(), &ParseLimits::default()).expect("parse should succeed");
    let eval = evaluate_document(&doc);
    assert_eq!(eval.entities.len(), 3);

    // 1. Rounded Rect 100x60 with Cr=10 -> 4 cubic corner arcs
    let rect1 = &eval.entities[0];
    let rect1_cubics = rect1
        .cmds
        .iter()
        .filter(|c| matches!(c, PathCmd::CubicTo { .. }))
        .count();
    assert_eq!(rect1_cubics, 4);
    assert_approx(rect1.aabb.min_x, 0.0, 1e-6, "rect1 min_x");
    assert_approx(rect1.aabb.max_x, 100.0, 1e-6, "rect1 max_x");
    assert_approx(rect1.aabb.min_y, 0.0, 1e-6, "rect1 min_y");
    assert_approx(rect1.aabb.max_y, 60.0, 1e-6, "rect1 max_y");
    let expected_rect1_len = 2.0 * (100.0 - 20.0) + 2.0 * (60.0 - 20.0) + 2.0 * PI * 10.0;
    assert_approx(rect1.length_mm, expected_rect1_len, 0.05, "rect1 perimeter");

    // 2. Clamped Cr=50 on 40x20 -> effective r=10 stadium shape
    let rect2 = &eval.entities[1];
    let rect2_cubics = rect2
        .cmds
        .iter()
        .filter(|c| matches!(c, PathCmd::CubicTo { .. }))
        .count();
    assert_eq!(rect2_cubics, 4);
    let expected_rect2_len = 2.0 * (40.0 - 20.0) + 2.0 * PI * 10.0;
    assert_approx(rect2.length_mm, expected_rect2_len, 0.05, "rect2 clamped Cr perimeter");

    // 3. Circle Rx=25 Ry=25 -> 4 exact kappa cubics
    let circle = &eval.entities[2];
    let circle_cubics = circle
        .cmds
        .iter()
        .filter(|c| matches!(c, PathCmd::CubicTo { .. }))
        .count();
    assert_eq!(circle_cubics, 4);
    assert_approx(circle.aabb.width(), 50.0, 1e-6, "circle width");
    assert_approx(circle.aabb.height(), 50.0, 1e-6, "circle height");
    assert_approx(circle.length_mm, 2.0 * PI * 25.0, 0.05, "circle circumference");
}

#[test]
fn active_cut_length_excludes_do_output_false_and_tool_layers() {
    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<LightBurnProject AppVersion="1.6.00" FormatVersion="1">
  <CutSetting type="Cut">
    <index Value="0"/>
    <name Value="Active Cut"/>
    <doOutput Value="1"/>
  </CutSetting>
  <CutSetting type="Cut">
    <index Value="1"/>
    <name Value="Disabled Cut"/>
    <doOutput Value="0"/>
  </CutSetting>
  <CutSetting type="Tool">
    <index Value="30"/>
    <name Value="Frame T1"/>
  </CutSetting>
  <CutSetting type="Tool">
    <index Value="31"/>
    <name Value="Guide T2"/>
  </CutSetting>
  <Shape Type="Rect" CutIndex="0" W="100" H="50" Cr="0">
    <XForm>1 0 0 1 50 25</XForm>
  </Shape>
  <Shape Type="Rect" CutIndex="1" W="40" H="40" Cr="0">
    <XForm>1 0 0 1 20 20</XForm>
  </Shape>
  <Shape Type="Rect" CutIndex="30" W="200" H="100" Cr="0">
    <XForm>1 0 0 1 100 50</XForm>
  </Shape>
  <Shape Type="Rect" CutIndex="31" W="50" H="50" Cr="0">
    <XForm>1 0 0 1 25 25</XForm>
  </Shape>
</LightBurnProject>"#;

    let doc = parse_lbrn(xml.as_bytes(), &ParseLimits::default()).expect("parse should succeed");
    let eval = evaluate_document(&doc);

    assert_approx(eval.active_cut_length_mm, 300.0, 1e-6, "active_cut_length_mm");
    assert_approx(
        eval.non_output_length_mm,
        160.0 + 600.0 + 200.0,
        1e-6,
        "non_output_length_mm",
    );
    assert_approx(
        *eval.layer_lengths_mm.get(&0).expect("C00 length"),
        300.0,
        1e-6,
        "C00 length",
    );
    assert_approx(
        *eval.layer_lengths_mm.get(&1).expect("C01 length"),
        160.0,
        1e-6,
        "C01 length",
    );
    assert_approx(
        *eval.layer_lengths_mm.get(&30).expect("T1 length"),
        600.0,
        1e-6,
        "T1 length",
    );
    assert_approx(
        *eval.layer_lengths_mm.get(&31).expect("T2 length"),
        200.0,
        1e-6,
        "T2 length",
    );

    assert_eq!(eval.entities[0].flags, 0);
    assert_ne!(eval.entities[1].flags & FLAG_DO_OUTPUT_FALSE, 0);
    assert_ne!(eval.entities[2].flags & FLAG_IS_TOOL_LAYER, 0);
    assert_ne!(eval.entities[3].flags & FLAG_IS_TOOL_LAYER, 0);
}

#[test]
fn svg_xml_escaping_exact_cubics_mirror_y_and_layer_filter() {
    assert_eq!(
        escape_xml("Cut & <Score> \"Main\" 'A'"),
        "Cut &amp; &lt;Score&gt; &quot;Main&quot; &apos;A&apos;"
    );

    let make_xml = |mirror_y: &str| {
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<LightBurnProject AppVersion="1.6.00" FormatVersion="1" MirrorY="{mirror_y}">
  <CutSetting type="Cut">
    <index Value="0"/>
    <name Value="Cut &amp; &lt;Score&gt; &quot;Main&quot; &apos;A&apos;"/>
  </CutSetting>
  <CutSetting type="Cut">
    <index Value="2"/>
    <name Value="Hidden Layer"/>
  </CutSetting>
  <Shape Type="Ellipse" CutIndex="0" Rx="20" Ry="10">
    <XForm>1 0 0 1 20 10</XForm>
  </Shape>
  <Shape Type="Rect" CutIndex="2" W="10" H="10" Cr="0">
    <XForm>1 0 0 1 5 55</XForm>
  </Shape>
</LightBurnProject>"#
        )
    };

    let doc_normal =
        parse_lbrn(make_xml("False").as_bytes(), &ParseLimits::default()).expect("parse normal");
    let svg_all = to_svg(&doc_normal, None);

    assert!(svg_all.contains("width=\"40mm\" height=\"60mm\" viewBox=\"0 0 40 60\""));
    assert!(svg_all.contains(
        "data-layer-name=\"Cut &amp; &lt;Score&gt; &quot;Main&quot; &apos;A&apos;\""
    ));
    assert!(svg_all.contains("<g id=\"C00\""));
    assert!(svg_all.contains("<g id=\"C02\""));
    assert!(svg_all.contains(" C "), "SVG must preserve exact cubic C commands");
    assert!(svg_all.contains(" Z\""), "SVG closed shapes must emit Z");

    // Layer filtering exports only C00 and tightens viewBox to C00 bounds (40x20 mm).
    let svg_c00 = to_svg(&doc_normal, Some(&[0]));
    assert!(svg_c00.contains("<g id=\"C00\""));
    assert!(!svg_c00.contains("<g id=\"C02\""));
    assert!(svg_c00.contains("width=\"40mm\" height=\"20mm\" viewBox=\"0 0 40 20\""));

    // MirrorY flips vertical coordinates within the document viewBox.
    let doc_mirrored =
        parse_lbrn(make_xml("True").as_bytes(), &ParseLimits::default()).expect("parse mirrored");
    let svg_mirrored = to_svg(&doc_mirrored, None);
    assert_ne!(svg_all, svg_mirrored);
    assert!(svg_mirrored.contains("M 40 50 C "));
}

#[test]
fn missing_backup_path_emits_warning_and_zero_fake_geometry() {
    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<LightBurnProject AppVersion="1.6.00" FormatVersion="1">
  <Shape Type="Text" CutIndex="0" Str="NO BACKUP TEXT">
    <XForm>1 0 0 1 25 25</XForm>
  </Shape>
</LightBurnProject>"#;

    let doc = parse_lbrn(xml.as_bytes(), &ParseLimits::default()).expect("parse should succeed");
    let eval = evaluate_document(&doc);

    assert!(
        eval.entities.is_empty(),
        "missing <BackupPath> must not synthesize fake vector geometry"
    );
    assert_eq!(eval.warnings.len(), 1);
    assert_eq!(eval.warnings[0].kind, WarningKind::MissingBackupPath);
    assert_eq!(eval.warnings[0].text_preview, "NO BACKUP TEXT");

    // Text WITH BackupPath evaluates the backup outline and emits zero warnings.
    let xml_with_bp = r#"<?xml version="1.0" encoding="UTF-8"?>
<LightBurnProject AppVersion="1.6.00" FormatVersion="1">
  <Shape Type="Text" CutIndex="1" Str="HAS BACKUP">
    <XForm>1 0 0 1 10 10</XForm>
    <BackupPath>
      <Shape Type="Rect" CutIndex="0" W="30" H="8" Cr="0">
        <XForm>1 0 0 1 25 14</XForm>
      </Shape>
    </BackupPath>
  </Shape>
</LightBurnProject>"#;

    let doc_bp = parse_lbrn(xml_with_bp.as_bytes(), &ParseLimits::default()).expect("parse bp");
    let eval_bp = evaluate_document(&doc_bp);
    assert!(eval_bp.warnings.is_empty());
    assert_eq!(eval_bp.entities.len(), 1);
    assert_eq!(eval_bp.entities[0].cut_index, 1);
}

#[test]
fn render_pack_spans_aabbs_and_metadata_invariants() {
    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<LightBurnProject AppVersion="1.6.00" FormatVersion="1">
  <CutSetting type="Cut">
    <index Value="0"/>
    <name Value="Cut Outline"/>
    <speed Value="15"/>
    <maxPower Value="80"/>
  </CutSetting>
  <CutSetting type="Tool">
    <index Value="30"/>
    <name Value="Jig Frame"/>
  </CutSetting>
  <Shape Type="Path" CutIndex="0">
    <XForm>1 0 0 1 0 0</XForm>
    <VertList>V0 0c0x0c0y0c1x10c1y20V40 0c0x30c0y20c1x40c1y0V40 30</VertList>
    <PrimList>B0 1L1 2L2 0</PrimList>
  </Shape>
  <Shape Type="Bitmap" CutIndex="0" W="20" H="10" Data="AAAA">
    <XForm>1 0 0 1 60 10</XForm>
  </Shape>
  <Shape Type="Rect" CutIndex="30" W="100" H="60" Cr="0">
    <XForm>1 0 0 1 50 30</XForm>
  </Shape>
</LightBurnProject>"#;

    let doc = parse_lbrn(xml.as_bytes(), &ParseLimits::default()).expect("parse should succeed");
    let pack = build_render_pack(&doc);

    assert_eq!(pack.entity_spans.len() % 6, 0);
    let entity_count = pack.entity_spans.len() / 6;
    assert_eq!(entity_count, 3);
    assert_eq!(pack.entity_aabbs.len(), entity_count * 4);

    // Verify exact op stream -> coord stream consumption for every span.
    let mut saw_cubic = false;
    let mut saw_bitmap = false;
    let mut saw_tool = false;

    for i in 0..entity_count {
        let base = i * 6;
        let op_start = pack.entity_spans[base + 2] as usize;
        let op_len = pack.entity_spans[base + 3] as usize;
        let coord_start = pack.entity_spans[base + 4] as usize;
        let flags = pack.entity_spans[base + 5];

        if (flags & FLAG_IS_BITMAP) != 0 {
            saw_bitmap = true;
        }
        if (flags & FLAG_IS_TOOL_LAYER) != 0 {
            saw_tool = true;
        }

        assert!(op_start + op_len <= pack.ops.len());
        let mut cursor = coord_start;
        for &op in &pack.ops[op_start..op_start + op_len] {
            match op {
                OP_MOVE_TO | OP_LINE_TO => cursor += 2,
                OP_CUBIC_TO => {
                    saw_cubic = true;
                    cursor += 6;
                }
                OP_CLOSE_PATH => {}
                other => panic!("unexpected RenderPack opcode {other}"),
            }
        }
        assert!(cursor <= pack.coords.len());

        let ab = i * 4;
        assert!(pack.entity_aabbs[ab] <= pack.entity_aabbs[ab + 2]);
        assert!(pack.entity_aabbs[ab + 1] <= pack.entity_aabbs[ab + 3]);
    }

    assert!(saw_cubic, "Path Bezier primitive must emit OP_CUBIC_TO");
    assert!(saw_bitmap, "Bitmap must set FLAG_IS_BITMAP");
    assert!(saw_tool, "T1 layer must set FLAG_IS_TOOL_LAYER");

    let c00 = pack
        .meta
        .layers
        .iter()
        .find(|l| l.cut_index == 0)
        .expect("C00 metadata");
    assert_eq!(c00.resolved.speed.source, ValueSource::Explicit);
    assert_eq!(c00.resolved.kerf.source, ValueSource::ImplicitDefault);
}

#[test]
fn parity_gate_fixture_02_bezier_handle_polarity() {
    // Empirically verified against real LightBurn `.lbrn2` files:
    // `B 0 1` uses `v0.c0` as the outgoing handle from `v0` and `v1.c1` as the incoming handle
    // into `v1`, falling back to `(v0.pos, v1.pos)` when retracted (`c0x1`/`c1x1` -> `None`).
    let v_start = Vertex {
        pos: Point2 { x: 0.0, y: 0.0 },
        c0: Some(Point2 { x: 10.0, y: 20.0 }),
        c1: Some(Point2 { x: -5.0, y: 0.0 }),
        smooth: true,
    };
    let v_end = Vertex {
        pos: Point2 { x: 40.0, y: 0.0 },
        c0: Some(Point2 { x: 50.0, y: 0.0 }),
        c1: Some(Point2 { x: 30.0, y: 20.0 }),
        smooth: true,
    };

    let (c1, c2) = resolve_cubic_handles(&v_start, &v_end);
    assert_approx(c1.x, 10.0, 1e-6, "c1.x");
    assert_approx(c1.y, 20.0, 1e-6, "c1.y");
    assert_approx(c2.x, 30.0, 1e-6, "c2.x");
    assert_approx(c2.y, 20.0, 1e-6, "c2.y");

    // End-to-end `.lbrn2` test: explicit handles use (v0.c0, v1.c1) and retracted
    // `c0x1`/`c1x1` sentinels produce `None` and fall back to `(v0.pos, v1.pos)`.
    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<LightBurnProject AppVersion="1.6.00" FormatVersion="1">
  <Shape Type="Path" CutIndex="0">
    <XForm>1 0 0 1 0 0</XForm>
    <VertList>V0 0c0x10c0y20c1x-5c1y0V40 0c0x50c0y0c1x30c1y20</VertList>
    <PrimList>B0 1</PrimList>
  </Shape>
  <Shape Type="Path" CutIndex="0">
    <XForm>1 0 0 1 0 0</XForm>
    <VertList>V0 0c0x1c1x1V40 0c0x1c1x1</VertList>
    <PrimList>B0 1</PrimList>
  </Shape>
</LightBurnProject>"#;

    let doc = parse_lbrn(xml.as_bytes(), &ParseLimits::default()).expect("parse should succeed");
    let eval = evaluate_document(&doc);
    assert_eq!(eval.entities.len(), 2);

    match eval.entities[0].cmds[1] {
        PathCmd::CubicTo { c1, c2, end } => {
            assert_approx(c1.x, 10.0, 1e-6, "explicit B0 1 c1.x");
            assert_approx(c1.y, 20.0, 1e-6, "explicit B0 1 c1.y");
            assert_approx(c2.x, 30.0, 1e-6, "explicit B0 1 c2.x");
            assert_approx(c2.y, 20.0, 1e-6, "explicit B0 1 c2.y");
            assert_approx(end.x, 40.0, 1e-6, "explicit B0 1 end.x");
            assert_approx(end.y, 0.0, 1e-6, "explicit B0 1 end.y");
        }
        other => panic!("expected CubicTo, got {other:?}"),
    }

    match eval.entities[1].cmds[1] {
        PathCmd::CubicTo { c1, c2, end } => {
            assert_approx(c1.x, 0.0, 1e-6, "retracted B0 1 c1.x fallback");
            assert_approx(c1.y, 0.0, 1e-6, "retracted B0 1 c1.y fallback");
            assert_approx(c2.x, 40.0, 1e-6, "retracted B0 1 c2.x fallback");
            assert_approx(c2.y, 0.0, 1e-6, "retracted B0 1 c2.y fallback");
            assert_approx(end.x, 40.0, 1e-6, "retracted B0 1 end.x");
            assert_approx(end.y, 0.0, 1e-6, "retracted B0 1 end.y");
        }
        other => panic!("expected CubicTo, got {other:?}"),
    }
}

#[test]
fn parity_gate_fixture_06_backup_path_xform_inheritance() {
    // Empirically verified on `pocket maze hexagon.lbrn2` rotated `START` text:
    // <BackupPath> transforms compose onto parent_group directly via
    // XForm::compose(parent_group, backup_xform) without double-applying text_xform.
    let parent_group = XForm {
        m11: 1.0,
        m12: 0.0,
        m21: 0.0,
        m22: 1.0,
        m31: 100.0,
        m32: 50.0,
    };
    let text_xform = XForm {
        m11: 1.0,
        m12: 0.0,
        m21: 0.0,
        m22: 1.0,
        m31: 20.0,
        m32: 10.0,
    };
    let backup_xform = XForm {
        m11: 1.0,
        m12: 0.0,
        m21: 0.0,
        m22: 1.0,
        m31: 20.0,
        m32: 10.0,
    };

    let composed = resolve_backup_path_xform(&parent_group, &text_xform, &backup_xform);
    let origin = composed.transform_point(Point2 { x: 0.0, y: 0.0 });
    assert_approx(origin.x, 120.0, 1e-6, "backup origin x");
    assert_approx(origin.y, 60.0, 1e-6, "backup origin y");
}
