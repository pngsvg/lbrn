use lbrn::{
    is_tool_layer, layer_label, parse_lbrn, resolve_cut_setting, CutType, LbrnError, LimitKind,
    ParseLimits, Point2, Prim, ShapeKind, ValueSource, XForm,
};

fn assert_approx(actual: f64, expected: f64, eps: f64) {
    assert!(
        (actual - expected).abs() <= eps,
        "expected {expected} ± {eps}, got {actual}"
    );
}

#[test]
fn rounded_rotated_rect_clamps_cr_and_verifies_xform() {
    // 90-degree CCW rotation + translation (50, 30):
    // m11=0, m12=1, m21=-1, m22=0, m31=50, m32=30
    // Cr="25" on a 40x20 rect must clamp to min(40, 20) / 2 = 10.0.
    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<LightBurnProject AppVersion="1.6.00" FormatVersion="1" MaterialHeight="3.0" MirrorX="0" MirrorY="1">
  <Shape Type="Rect" CutIndex="2" W="40" H="20" Cr="25">
    <XForm>0 1 -1 0 50 30</XForm>
  </Shape>
</LightBurnProject>"#;

    let doc = parse_lbrn(xml.as_bytes(), &ParseLimits::default()).expect("valid rect XML");
    assert_eq!(doc.meta.app_version.as_deref(), Some("1.6.00"));
    assert_eq!(doc.meta.format_version.as_deref(), Some("1"));
    assert_approx(doc.meta.material_height.expect("material height"), 3.0, 1e-9);
    assert!(!doc.meta.mirror_x);
    assert!(doc.meta.mirror_y);

    assert_eq!(doc.shapes.len(), 1);
    let shape = &doc.shapes[0];
    assert_eq!(shape.cut_index, 2);
    match shape.kind {
        ShapeKind::Rect { w, h, cr } => {
            assert_approx(w, 40.0, 1e-9);
            assert_approx(h, 20.0, 1e-9);
            assert_approx(cr, 10.0, 1e-9);
        }
        ref other => panic!("expected Rect, got {other:?}"),
    }

    // Center-origin corner (+20, +10) rotated 90 deg CCW -> (-10, +20), + (50, 30) -> (40, 50)
    let corner = shape.xform.transform_point(Point2 { x: 20.0, y: 10.0 });
    assert_approx(corner.x, 40.0, 1e-9);
    assert_approx(corner.y, 50.0, 1e-9);
}

#[test]
fn glued_bezier_vert_list_handles_retracted_sentinels_and_smooth_flag() {
    let xml = r#"<LightBurnProject FormatVersion="1">
  <Shape Type="Path" CutIndex="0">
    <XForm>1 0 0 1 0 0</XForm>
    <VertList>V-6.4736 0.0776c0x-6.3601c0y0.1327c1x1SV10.5 -20.25c0x1c1x12.0c1y-18.5</VertList>
    <PrimList>B0 1L1 0</PrimList>
  </Shape>
</LightBurnProject>"#;

    let doc = parse_lbrn(xml.as_bytes(), &ParseLimits::default()).expect("valid glued path");
    assert_eq!(doc.shapes.len(), 1);

    match &doc.shapes[0].kind {
        ShapeKind::Path { verts, prims } => {
            assert_eq!(verts.len(), 2);

            let v0 = verts[0];
            assert_approx(v0.pos.x, -6.4736, 1e-9);
            assert_approx(v0.pos.y, 0.0776, 1e-9);
            let v0_c0 = v0.c0.expect("paired c0x+c0y must produce Some(Point2)");
            assert_approx(v0_c0.x, -6.3601, 1e-9);
            assert_approx(v0_c0.y, 0.1327, 1e-9);
            assert!(v0.c1.is_none(), "unpaired c1x1 sentinel must yield None");
            assert!(v0.smooth, "S flag must set smooth = true");

            let v1 = verts[1];
            assert_approx(v1.pos.x, 10.5, 1e-9);
            assert_approx(v1.pos.y, -20.25, 1e-9);
            assert!(v1.c0.is_none(), "unpaired c0x1 sentinel must yield None");
            let v1_c1 = v1.c1.expect("paired c1x+c1y must produce Some(Point2)");
            assert_approx(v1_c1.x, 12.0, 1e-9);
            assert_approx(v1_c1.y, -18.5, 1e-9);
            assert!(!v1.smooth);

            assert_eq!(prims, &[Prim::Bezier(0, 1), Prim::Line(1, 0)]);
        }
        other => panic!("expected Path, got {other:?}"),
    }
}

#[test]
fn line_closed_shorthand_polygon_and_ellipse() {
    let xml = r#"<LightBurnProject FormatVersion="1">
  <Shape Type="Path" CutIndex="0">
    <VertList>V0 0V10 0V10 5V0 5</VertList>
    <PrimList>LineClosed</PrimList>
  </Shape>
  <Shape Type="Polygon" CutIndex="1" W="30" H="30" N="6">
    <XForm>1 0 0 1 15 15</XForm>
  </Shape>
  <Shape Type="Ellipse" CutIndex="2" Rx="12.5" Ry="7.25">
    <XForm>1 0 0 1 40 20</XForm>
  </Shape>
</LightBurnProject>"#;

    let doc = parse_lbrn(xml.as_bytes(), &ParseLimits::default()).expect("valid shapes");
    assert_eq!(doc.shapes.len(), 3);

    match &doc.shapes[0].kind {
        ShapeKind::Path { verts, prims } => {
            assert_eq!(verts.len(), 4);
            assert_eq!(
                prims,
                &[
                    Prim::Line(0, 1),
                    Prim::Line(1, 2),
                    Prim::Line(2, 3),
                    Prim::Line(3, 0),
                ]
            );
        }
        other => panic!("expected Path, got {other:?}"),
    }

    match doc.shapes[1].kind {
        ShapeKind::Polygon { w, h, n } => {
            assert_approx(w, 30.0, 1e-9);
            assert_approx(h, 30.0, 1e-9);
            assert_eq!(n, 6);
        }
        ref other => panic!("expected Polygon, got {other:?}"),
    }

    match doc.shapes[2].kind {
        ShapeKind::Ellipse { rx, ry } => {
            assert_approx(rx, 12.5, 1e-9);
            assert_approx(ry, 7.25, 1e-9);
        }
        ref other => panic!("expected Ellipse, got {other:?}"),
    }
}

#[test]
fn three_level_nested_mirrored_group_composition_order() {
    // Level 1: mirror X and translate (+100, 0): m11=-1, m22=1, m31=100
    // Level 2: scale (2, 2) and translate (0, 10): m11=2, m22=2, m32=10
    // Level 3: rotate 90 deg CCW: m11=0, m12=1, m21=-1, m22=0
    // Leaf Rect local point (3, 4) with leaf xform translate (1, 2):
    //   leaf:   (4, 6)
    //   level3: (-6, 4)
    //   level2: (-12, 18)
    //   level1: (112, 18)
    let xml = r#"<LightBurnProject FormatVersion="1">
  <Shape Type="Group">
    <XForm>-1 0 0 1 100 0</XForm>
    <Children>
      <Shape Type="Group">
        <XForm>2 0 0 2 0 10</XForm>
        <Children>
          <Shape Type="Group">
            <XForm>0 1 -1 0 0 0</XForm>
            <Children>
              <Shape Type="Rect" W="10" H="10">
                <XForm>1 0 0 1 1 2</XForm>
              </Shape>
            </Children>
          </Shape>
        </Children>
      </Shape>
    </Children>
  </Shape>
</LightBurnProject>"#;

    let doc = parse_lbrn(xml.as_bytes(), &ParseLimits::default()).expect("valid nested groups");
    assert_eq!(doc.stats.max_group_depth_seen, 3);

    let g1 = &doc.shapes[0];
    let ShapeKind::Group { children: c1 } = &g1.kind else {
        panic!("expected g1 Group");
    };
    let g2 = &c1[0];
    let ShapeKind::Group { children: c2 } = &g2.kind else {
        panic!("expected g2 Group");
    };
    let g3 = &c2[0];
    let ShapeKind::Group { children: c3 } = &g3.kind else {
        panic!("expected g3 Group");
    };
    let leaf = &c3[0];

    let composed_12 = XForm::compose(&g1.xform, &g2.xform);
    let composed_123 = XForm::compose(&composed_12, &g3.xform);
    let total = XForm::compose(&composed_123, &leaf.xform);

    let p = Point2 { x: 3.0, y: 4.0 };
    let via_composed = total.transform_point(p);
    let step_by_step = g1.xform.transform_point(
        g2.xform
            .transform_point(g3.xform.transform_point(leaf.xform.transform_point(p))),
    );

    assert_approx(via_composed.x, 112.0, 1e-9);
    assert_approx(via_composed.y, 18.0, 1e-9);
    assert_approx(via_composed.x, step_by_step.x, 1e-9);
    assert_approx(via_composed.y, step_by_step.y, 1e-9);
}

#[test]
fn vert_id_and_prim_id_reuse_across_multiple_shapes() {
    let xml = r#"<LightBurnProject FormatVersion="1">
  <Shape Type="Path" CutIndex="0" VertID="7" PrimID="9">
    <XForm>1 0 0 1 0 0</XForm>
    <VertList>V0 0V10 0V10 10</VertList>
    <PrimList>LineClosed</PrimList>
  </Shape>
  <Shape Type="Path" CutIndex="1" VertID="7" PrimID="9">
    <XForm>1 0 0 1 50 0</XForm>
  </Shape>
  <Shape Type="Path" CutIndex="2" VertID="7" PrimID="9">
    <XForm>1 0 0 1 100 0</XForm>
  </Shape>
</LightBurnProject>"#;

    let doc = parse_lbrn(xml.as_bytes(), &ParseLimits::default()).expect("valid VertID reuse");
    assert_eq!(doc.shapes.len(), 3);
    assert_eq!(doc.stats.instantiated_verts, 9);
    assert_eq!(doc.stats.instantiated_prims, 9);

    for shape in &doc.shapes {
        match &shape.kind {
            ShapeKind::Path { verts, prims } => {
                assert_eq!(verts.len(), 3);
                assert_eq!(prims.len(), 3);
            }
            other => panic!("expected Path, got {other:?}"),
        }
    }
}

#[test]
fn rotated_text_with_and_without_backup_path_and_variable_text() {
    let xml = r#"<LightBurnProject FormatVersion="1">
  <Shape Type="Text" CutIndex="0" Str="Serial %04d" HasBackupPath="1" Eval="1">
    <XForm>0 1 -1 0 20 10</XForm>
    <BackupPath Type="Path" CutIndex="0">
      <XForm>1 0 0 1 5 -3</XForm>
      <VertList>V0 0V12 0V12 4V0 4</VertList>
      <PrimList>LineClosed</PrimList>
    </BackupPath>
  </Shape>
  <Shape Type="Text" CutIndex="1" Str="Plain Label" HasBackupPath="0" Eval="0">
    <XForm>1 0 0 1 80 40</XForm>
  </Shape>
</LightBurnProject>"#;

    let doc = parse_lbrn(xml.as_bytes(), &ParseLimits::default()).expect("valid text shapes");
    assert_eq!(doc.shapes.len(), 2);

    let t1 = &doc.shapes[0];
    assert_approx(t1.xform.m12, 1.0, 1e-9);
    assert_approx(t1.xform.m21, -1.0, 1e-9);
    assert_approx(t1.xform.m31, 20.0, 1e-9);
    match &t1.kind {
        ShapeKind::Text {
            str_text,
            has_backup_path,
            eval_variable_text,
            backup_path,
        } => {
            assert_eq!(str_text, "Serial %04d");
            assert!(*has_backup_path);
            assert!(*eval_variable_text);
            let bp = backup_path.as_ref().expect("BackupPath must be preserved");
            assert_approx(bp.xform.m31, 5.0, 1e-9);
            assert_approx(bp.xform.m32, -3.0, 1e-9);
            match &bp.kind {
                ShapeKind::Path { verts, prims } => {
                    assert_eq!(verts.len(), 4);
                    assert_eq!(prims.len(), 4);
                }
                other => panic!("expected Path inside BackupPath, got {other:?}"),
            }
        }
        other => panic!("expected Text, got {other:?}"),
    }

    let t2 = &doc.shapes[1];
    match &t2.kind {
        ShapeKind::Text {
            str_text,
            has_backup_path,
            eval_variable_text,
            backup_path,
        } => {
            assert_eq!(str_text, "Plain Label");
            assert!(!*has_backup_path);
            assert!(!*eval_variable_text);
            assert!(backup_path.is_none());
        }
        other => panic!("expected Text, got {other:?}"),
    }
}

#[test]
fn cut_settings_sublayers_kerf_flags_defaults_and_tool_layers() {
    let xml = r#"<LightBurnProject FormatVersion="1">
  <CutSetting type="Cut">
    <index Value="0"/>
    <name Value="Outer Cut"/>
    <speed Value="18.5"/>
    <maxPower Value="85"/>
    <kerf Value="0.12"/>
    <doOutput Value="0"/>
    <hide Value="1"/>
    <SubLayer type="Scan" index="1">
      <speed Value="250"/>
      <maxPower Value="35"/>
      <interval Value="0.08"/>
    </SubLayer>
  </CutSetting>
  <CutSetting type="Tool">
    <index Value="30"/>
  </CutSetting>
  <CutSetting type="Tool">
    <index Value="31"/>
    <name Value="Fixture Guide"/>
  </CutSetting>
</LightBurnProject>"#;

    let doc = parse_lbrn(xml.as_bytes(), &ParseLimits::default()).expect("valid cut settings");
    assert_eq!(doc.cut_settings.len(), 3);

    let c0 = &doc.cut_settings[0];
    assert_eq!(c0.cut_type, CutType::Cut);
    assert_eq!(c0.index, 0);
    assert_eq!(c0.do_output, Some(false));
    assert_eq!(c0.hide, Some(true));
    assert_approx(c0.kerf.expect("explicit kerf"), 0.12, 1e-9);
    assert!(c0.min_power.is_none());
    assert!(c0.num_passes.is_none());
    assert_eq!(c0.sub_layers.len(), 1);
    assert_eq!(c0.sub_layers[0].cut_type, Some(CutType::Scan));
    assert_approx(c0.sub_layers[0].speed.expect("sublayer speed"), 250.0, 1e-9);

    let resolved_c0 = resolve_cut_setting(c0);
    assert_eq!(resolved_c0.speed.source, ValueSource::Explicit);
    assert_approx(resolved_c0.speed.value, 18.5, 1e-9);
    assert_eq!(resolved_c0.kerf.source, ValueSource::Explicit);
    assert_approx(resolved_c0.kerf.value, 0.12, 1e-9);
    assert_eq!(resolved_c0.do_output.source, ValueSource::Explicit);
    assert!(!resolved_c0.do_output.value);
    assert_eq!(resolved_c0.hide.source, ValueSource::Explicit);
    assert!(resolved_c0.hide.value);
    assert_eq!(resolved_c0.min_power.source, ValueSource::ImplicitDefault);
    assert_approx(resolved_c0.min_power.value, 10.0, 1e-9);
    assert_eq!(resolved_c0.num_passes.source, ValueSource::ImplicitDefault);
    assert_eq!(resolved_c0.num_passes.value, 1);

    let t1 = &doc.cut_settings[1];
    assert!(is_tool_layer(t1.index));
    assert_eq!(layer_label(t1.index), "T1");
    let resolved_t1 = resolve_cut_setting(t1);
    assert_eq!(resolved_t1.name.value, "T1");
    assert_eq!(resolved_t1.name.source, ValueSource::ImplicitDefault);
    assert!(!resolved_t1.do_output.value);

    let t2 = &doc.cut_settings[2];
    assert!(is_tool_layer(t2.index));
    assert_eq!(layer_label(t2.index), "T2");
    let resolved_t2 = resolve_cut_setting(t2);
    assert_eq!(resolved_t2.name.value, "Fixture Guide");
    assert_eq!(resolved_t2.name.source, ValueSource::Explicit);
}

#[test]
fn bitmap_data_attribute_and_clip_mask_logged_without_tripping_non_bitmap_cap() {
    let fake_b64 = "A".repeat(8192);
    let xml = format!(
        r#"<LightBurnProject FormatVersion="1">
  <Shape Type="Bitmap" CutIndex="3" W="120" H="80" Data="{fake_b64}">
    <XForm>1 0 0 1 60 40</XForm>
    <ClipMask>
      <Shape Type="Rect" W="50" H="50"/>
    </ClipMask>
  </Shape>
</LightBurnProject>"#
    );

    // Non-bitmap XML is tiny (< 512 B), while Bitmap payload is 8 KiB.
    let limits = ParseLimits {
        max_non_bitmap_xml_bytes: 1024,
        max_single_bitmap_bytes: 16 * 1024,
        max_total_bitmap_bytes: 16 * 1024,
        ..ParseLimits::default()
    };

    let doc = parse_lbrn(xml.as_bytes(), &limits).expect("bitmap payload excluded from XML cap");
    assert_eq!(doc.stats.total_bitmap_bytes, 8192);
    assert!(doc.stats.non_bitmap_xml_bytes < 1024);

    match doc.shapes[0].kind {
        ShapeKind::Bitmap {
            w,
            h,
            data_byte_len,
        } => {
            assert_approx(w, 120.0, 1e-9);
            assert_approx(h, 80.0, 1e-9);
            assert_eq!(data_byte_len, 8192);
        }
        ref other => panic!("expected Bitmap, got {other:?}"),
    }

    assert!(
        doc.unsupported_features
            .iter()
            .any(|u| u.tag_or_type == "ClipMask" && u.entity_id == Some(doc.shapes[0].id)),
        "ClipMask modifier must be recorded in unsupported_features"
    );
}

#[test]
fn legacy_v1_lbrn_cut_settings_and_v_p_geometry() {
    let xml = r#"<LightBurnProject AppVersion="0.9.24" FormatVersion="0">
  <CutSetting_Cut>
    <index Value="0"/>
    <name Value="Legacy Cut"/>
    <speed Value="15"/>
    <maxPower Value="90"/>
  </CutSetting_Cut>
  <Shape Type="Path" CutIndex="0">
    <XForm>1 0 0 1 0 0</XForm>
    <V vx="0" vy="0" c0x="1" c1x="2.5" c1y="3.5"/>
    <V vx="10" vy="0" c0x="7.5" c0y="3.5"/>
    <P T="B" p0="0" p1="1"/>
    <P T="L" p0="1" p1="0"/>
  </Shape>
</LightBurnProject>"#;

    let doc = parse_lbrn(xml.as_bytes(), &ParseLimits::default()).expect("valid legacy v1 XML");
    assert_eq!(doc.cut_settings.len(), 1);
    assert_eq!(doc.cut_settings[0].cut_type, CutType::Cut);
    assert_eq!(doc.cut_settings[0].name.as_deref(), Some("Legacy Cut"));

    match &doc.shapes[0].kind {
        ShapeKind::Path { verts, prims } => {
            assert_eq!(verts.len(), 2);
            assert!(
                verts[0].c0.is_none(),
                "legacy unpaired c0x without c0y must be None"
            );
            let c1 = verts[0].c1.expect("legacy paired c1x+c1y must be Some");
            assert_approx(c1.x, 2.5, 1e-9);
            assert_approx(c1.y, 3.5, 1e-9);
            assert_eq!(prims, &[Prim::Bezier(0, 1), Prim::Line(1, 0)]);
        }
        other => panic!("expected legacy Path, got {other:?}"),
    }
}

#[test]
fn hostile_vert_id_amplification_bomb_exceeds_instantiated_verts() {
    // 100 vertices defined once, referenced 15 times -> 1500 instantiated verts > cap 1000.
    let mut verts = String::new();
    for i in 0..100 {
        verts.push_str(&format!("V{i} 0"));
    }
    let mut xml = format!(
        r#"<LightBurnProject FormatVersion="1">
  <Shape Type="Path" VertID="1" PrimID="1">
    <VertList>{verts}</VertList>
    <PrimList>LineClosed</PrimList>
  </Shape>"#
    );
    for _ in 0..14 {
        xml.push_str(r#"<Shape Type="Path" VertID="1" PrimID="1"/>"#);
    }
    xml.push_str("</LightBurnProject>");

    let limits = ParseLimits {
        max_instantiated_verts: 1000,
        ..ParseLimits::default()
    };

    let err = parse_lbrn(xml.as_bytes(), &limits).expect_err("amplification bomb must fail");
    assert_eq!(
        err,
        LbrnError::LimitExceeded {
            kind: LimitKind::InstantiatedVerts,
            limit: 1000,
        }
    );
}

#[test]
fn hostile_xml_depth_exceeds_64() {
    let mut xml = String::from("<LightBurnProject>");
    for _ in 0..65 {
        xml.push_str("<A>");
    }
    for _ in 0..65 {
        xml.push_str("</A>");
    }
    xml.push_str("</LightBurnProject>");

    let err = parse_lbrn(xml.as_bytes(), &ParseLimits::default()).expect_err("depth > 64 must fail");
    assert_eq!(
        err,
        LbrnError::LimitExceeded {
            kind: LimitKind::XmlDepth,
            limit: 64,
        }
    );
}

#[test]
fn hostile_group_depth_exceeds_32() {
    // 33 nested <Shape Type="Group"> directly (XML depth = 34 <= 64, Group depth = 33 > 32).
    let mut xml = String::from(r#"<LightBurnProject FormatVersion="1">"#);
    for _ in 0..33 {
        xml.push_str(r#"<Shape Type="Group">"#);
    }
    xml.push_str(r#"<Shape Type="Rect" W="5" H="5"/>"#);
    for _ in 0..33 {
        xml.push_str("</Shape>");
    }
    xml.push_str("</LightBurnProject>");

    let err =
        parse_lbrn(xml.as_bytes(), &ParseLimits::default()).expect_err("group depth > 32 must fail");
    assert_eq!(
        err,
        LbrnError::LimitExceeded {
            kind: LimitKind::GroupDepth,
            limit: 32,
        }
    );
}

#[test]
fn hostile_nan_and_inf_in_xform_and_vert_list_rejected() {
    let nan_xform = r#"<LightBurnProject>
  <Shape Type="Rect" W="10" H="10">
    <XForm>1 0 0 1 NaN 0</XForm>
  </Shape>
</LightBurnProject>"#;
    assert!(matches!(
        parse_lbrn(nan_xform.as_bytes(), &ParseLimits::default()),
        Err(LbrnError::InvalidNumber { .. })
    ));

    let inf_xform = r#"<LightBurnProject>
  <Shape Type="Rect" W="10" H="10">
    <XForm>1 0 0 Inf 0 0</XForm>
  </Shape>
</LightBurnProject>"#;
    assert!(matches!(
        parse_lbrn(inf_xform.as_bytes(), &ParseLimits::default()),
        Err(LbrnError::InvalidNumber { .. })
    ));

    let nan_vert = r#"<LightBurnProject>
  <Shape Type="Path">
    <VertList>VNaN 0V10 0</VertList>
    <PrimList>L0 1</PrimList>
  </Shape>
</LightBurnProject>"#;
    assert!(matches!(
        parse_lbrn(nan_vert.as_bytes(), &ParseLimits::default()),
        Err(LbrnError::InvalidNumber { .. })
    ));

    let inf_vert = r#"<LightBurnProject>
  <Shape Type="Path">
    <VertList>V0 -InfV10 0</VertList>
    <PrimList>L0 1</PrimList>
  </Shape>
</LightBurnProject>"#;
    assert!(matches!(
        parse_lbrn(inf_vert.as_bytes(), &ParseLimits::default()),
        Err(LbrnError::InvalidNumber { .. })
    ));
}

#[test]
fn hostile_out_of_bounds_prim_index_and_malformed_xml() {
    let oob_prim = r#"<LightBurnProject>
  <Shape Type="Path">
    <VertList>V0 0V10 0</VertList>
    <PrimList>L0 5</PrimList>
  </Shape>
</LightBurnProject>"#;
    assert_eq!(
        parse_lbrn(oob_prim.as_bytes(), &ParseLimits::default()),
        Err(LbrnError::InvalidVertexIndex {
            index: 5,
            vert_count: 2,
        })
    );

    let malformed = b"<LightBurnProject><Shape Type=\"Rect\"></LightBurnProject>";
    assert!(matches!(
        parse_lbrn(malformed, &ParseLimits::default()),
        Err(LbrnError::InvalidXml { .. })
    ));
}
