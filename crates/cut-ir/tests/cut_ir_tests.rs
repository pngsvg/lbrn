use std::f64::consts::{FRAC_PI_2, PI};

use cut_ir::{
    compute_arc_params, evaluate_verdict, ArcParams, Contour, ContourState, CutDocument,
    DefectCode, Finding, FormatAudit, IngestWarning, LayerMeta, OperationKind, Pt, Segment,
    Severity, SourceFormat, SourceProvenance, Units, UnsupportedEntity, Verdict, Winding,
};

fn assert_approx(actual: f64, expected: f64, tol: f64, label: &str) {
    let diff = (actual - expected).abs();
    assert!(
        diff <= tol,
        "{label}: expected {expected} +/- {tol}, got {actual} (diff {diff})"
    );
}

fn sample_provenance(entity_id: u32) -> SourceProvenance {
    SourceProvenance {
        entity_id,
        format: SourceFormat::Lbrn2,
        source_layer: Some("C00".to_string()),
        source_handle: None,
        source_line: None,
    }
}

fn sample_clean_doc() -> CutDocument {
    let contour = Contour {
        id: 1,
        layer_index: 0,
        segments: vec![
            Segment::Line {
                start: Pt::new(0.0, 0.0),
                end: Pt::new(100.0, 0.0),
            },
            Segment::Line {
                start: Pt::new(100.0, 0.0),
                end: Pt::new(100.0, 50.0),
            },
            Segment::Line {
                start: Pt::new(100.0, 50.0),
                end: Pt::new(0.0, 50.0),
            },
            Segment::Line {
                start: Pt::new(0.0, 50.0),
                end: Pt::new(0.0, 0.0),
            },
        ],
        closed: true,
        state: ContourState::Closed,
        provenance: sample_provenance(1),
    };

    CutDocument {
        format: SourceFormat::Lbrn2,
        units: Units::Millimeters,
        layers: vec![LayerMeta {
            index: 0,
            code: "C00".to_string(),
            name: "Cut".to_string(),
            hex_color: "#000000".to_string(),
            operation: OperationKind::Cut,
            do_output: true,
            is_tool_layer: false,
            hidden: false,
            kerf_mm: Some(0.1),
            sublayer_kerfs_mm: Vec::new(),
        }],
        contours: vec![contour],
        unsupported_entities: Vec::new(),
        ingest_warnings: Vec::new(),
        raw_path_count: 1,
        source_bytes_len: 0,
        format_audit: FormatAudit::None,
    }
}

#[test]
fn verdict_invariants_enforce_strict_precedence() {
    // 1. Clean document + no findings -> Pass
    let clean = sample_clean_doc();
    let report_pass = evaluate_verdict(&clean, &[]);
    assert!(report_pass.is_pass());
    assert_eq!(report_pass.verdict.as_str(), "Pass");
    assert!(matches!(report_pass.verdict, Verdict::Pass(_)));

    // 2. Undeclared units -> Indeterminate (never Pass)
    let mut no_units = sample_clean_doc();
    no_units.units = Units::Undeclared;
    assert!(!no_units.units.is_declared());
    assert_eq!(no_units.units.scale_to_mm(), None);
    let report_units = evaluate_verdict(&no_units, &[]);
    assert!(!report_units.is_pass());
    assert_eq!(report_units.verdict, Verdict::Indeterminate);

    // 3. Non-empty unsupported_entities -> Indeterminate (never Pass)
    let mut with_unsupported = sample_clean_doc();
    with_unsupported.unsupported_entities.push(UnsupportedEntity {
        entity_id: Some(9),
        format: SourceFormat::Dxf,
        tag_or_type: "SPLINE".to_string(),
        reason: "unsupported entity".to_string(),
        location: None,
    });
    let report_unsup = evaluate_verdict(&with_unsupported, &[]);
    assert_eq!(report_unsup.verdict, Verdict::Indeterminate);
    assert_eq!(report_unsup.unsupported_count, 1);

    // 4. Fail finding takes precedence over Indeterminate and Warn
    let fail_finding = Finding {
        code: DefectCode::SelfIntersection,
        severity: Severity::Fail,
        message: "contour crosses itself".to_string(),
        pin: Some(Pt::new(10.0, 10.0)),
        entity_id: Some(1),
        layer_index: Some(0),
        extent_mm: Some(2.5),
    };
    let report_fail = evaluate_verdict(&with_unsupported, &[fail_finding]);
    assert_eq!(report_fail.verdict, Verdict::Fail);
    assert_eq!(report_fail.fail_count, 1);

    // 5. Warn finding -> Warn
    let warn_finding = Finding {
        code: DefectCode::MicroSegment,
        severity: Severity::Warn,
        message: "micro segment below 0.05 mm".to_string(),
        pin: Some(Pt::new(5.0, 0.0)),
        entity_id: Some(1),
        layer_index: Some(0),
        extent_mm: Some(0.03),
    };
    let report_warn = evaluate_verdict(&clean, &[warn_finding]);
    assert_eq!(report_warn.verdict, Verdict::Warn);
    assert_eq!(report_warn.warn_count, 1);

    // 6. Non-empty ingest_warnings -> Warn
    let mut with_ingest_warn = sample_clean_doc();
    with_ingest_warn.ingest_warnings.push(IngestWarning {
        entity_id: Some(2),
        code: "MissingBackupPath".to_string(),
        message: "text has no backup path".to_string(),
        location: None,
    });
    let report_ingest = evaluate_verdict(&with_ingest_warn, &[]);
    assert_eq!(report_ingest.verdict, Verdict::Warn);
    assert_eq!(report_ingest.ingest_warning_count, 1);
}

#[test]
fn segment_arc_and_cubic_exact_geometry_math() {
    // 1. CCW semicircle: (10, 0) -> (-10, 0), bulge = +1.0, radius = 10, apex at (0, 10)
    let ccw_semi = Segment::Arc {
        start: Pt::new(10.0, 0.0),
        end: Pt::new(-10.0, 0.0),
        bulge: 1.0,
    };
    assert_approx(ccw_semi.length(), 10.0 * PI, 1e-6, "ccw semicircle length");
    let mid_ccw = ccw_semi.point_at(0.5);
    assert_approx(mid_ccw.x, 0.0, 1e-6, "ccw semicircle mid x");
    assert_approx(mid_ccw.y, 10.0, 1e-6, "ccw semicircle mid y");
    let bb_ccw = ccw_semi.bbox();
    assert_approx(bb_ccw.min_x, -10.0, 1e-6, "ccw semicircle min_x");
    assert_approx(bb_ccw.min_y, 0.0, 1e-6, "ccw semicircle min_y");
    assert_approx(bb_ccw.max_x, 10.0, 1e-6, "ccw semicircle max_x");
    assert_approx(bb_ccw.max_y, 10.0, 1e-6, "ccw semicircle max_y");

    // 2. CW semicircle: (10, 0) -> (-10, 0), bulge = -1.0, apex at (0, -10)
    let cw_semi = Segment::Arc {
        start: Pt::new(10.0, 0.0),
        end: Pt::new(-10.0, 0.0),
        bulge: -1.0,
    };
    assert_approx(cw_semi.length(), 10.0 * PI, 1e-6, "cw semicircle length");
    let mid_cw = cw_semi.point_at(0.5);
    assert_approx(mid_cw.x, 0.0, 1e-6, "cw semicircle mid x");
    assert_approx(mid_cw.y, -10.0, 1e-6, "cw semicircle mid y");
    let bb_cw = cw_semi.bbox();
    assert_approx(bb_cw.min_x, -10.0, 1e-6, "cw semicircle min_x");
    assert_approx(bb_cw.min_y, -10.0, 1e-6, "cw semicircle min_y");
    assert_approx(bb_cw.max_x, 10.0, 1e-6, "cw semicircle max_x");
    assert_approx(bb_cw.max_y, 0.0, 1e-6, "cw semicircle max_y");

    // 3. CCW quarter-circle: (10, 0) -> (0, 10), bulge = tan(PI / 8)
    let q_bulge = (FRAC_PI_2 / 4.0).tan();
    let ccw_quarter = Segment::Arc {
        start: Pt::new(10.0, 0.0),
        end: Pt::new(0.0, 10.0),
        bulge: q_bulge,
    };
    assert_approx(ccw_quarter.length(), 10.0 * FRAC_PI_2, 1e-6, "quarter arc length");
    let mid_q = ccw_quarter.point_at(0.5);
    let expected_diag = 10.0 * (PI / 4.0).cos();
    assert_approx(mid_q.x, expected_diag, 1e-6, "quarter arc mid x");
    assert_approx(mid_q.y, expected_diag, 1e-6, "quarter arc mid y");
    let bb_q = ccw_quarter.bbox();
    assert_approx(bb_q.min_x, 0.0, 1e-6, "quarter arc min_x");
    assert_approx(bb_q.min_y, 0.0, 1e-6, "quarter arc min_y");
    assert_approx(bb_q.max_x, 10.0, 1e-6, "quarter arc max_x");
    assert_approx(bb_q.max_y, 10.0, 1e-6, "quarter arc max_y");

    // 4. CubicBez curved arch: p0=(0,0), p1=(0,20), p2=(20,20), p3=(20,0) -> max_y = 15.0 at t=0.5
    let arch = Segment::CubicBez {
        p0: Pt::new(0.0, 0.0),
        p1: Pt::new(0.0, 20.0),
        p2: Pt::new(20.0, 20.0),
        p3: Pt::new(20.0, 0.0),
    };
    let bb_arch = arch.bbox();
    assert_approx(bb_arch.min_x, 0.0, 1e-6, "cubic arch min_x");
    assert_approx(bb_arch.max_x, 20.0, 1e-6, "cubic arch max_x");
    assert_approx(bb_arch.min_y, 0.0, 1e-6, "cubic arch min_y");
    assert_approx(bb_arch.max_y, 15.0, 1e-6, "cubic arch max_y");
    assert!(arch.length() > 20.0 && arch.length() < 60.0);
    let mid_arch = arch.point_at(0.5);
    assert_approx(mid_arch.x, 10.0, 1e-6, "cubic arch mid x");
    assert_approx(mid_arch.y, 15.0, 1e-6, "cubic arch mid y");
    assert!(!arch.is_zero_length(1e-6));

    // Zero-length line check
    let zero_line = Segment::Line {
        start: Pt::new(5.0, 5.0),
        end: Pt::new(5.0, 5.0),
    };
    assert!(zero_line.is_zero_length(1e-9));
}

#[test]
fn contour_winding_for_straight_and_arc_bounded_loops() {
    // Straight CCW outer square (100x50 -> area = +5000)
    let ccw_square = sample_clean_doc().contours.remove(0);
    assert_approx(ccw_square.signed_area(), 5000.0, 1e-6, "ccw square area");
    assert_eq!(ccw_square.winding(), Winding::Ccw);

    // Straight CW inner hole (20x20 -> area = -400)
    let cw_hole = Contour {
        id: 2,
        layer_index: 0,
        segments: vec![
            Segment::Line {
                start: Pt::new(10.0, 10.0),
                end: Pt::new(10.0, 30.0),
            },
            Segment::Line {
                start: Pt::new(10.0, 30.0),
                end: Pt::new(30.0, 30.0),
            },
            Segment::Line {
                start: Pt::new(30.0, 30.0),
                end: Pt::new(30.0, 10.0),
            },
            Segment::Line {
                start: Pt::new(30.0, 10.0),
                end: Pt::new(10.0, 10.0),
            },
        ],
        closed: true,
        state: ContourState::Closed,
        provenance: sample_provenance(2),
    };
    assert_approx(cw_hole.signed_area(), -400.0, 1e-6, "cw hole area");
    assert_eq!(cw_hole.winding(), Winding::Cw);

    // Arc-bounded CCW circle (radius 10 -> area = +100*PI)
    let ccw_circle = Contour {
        id: 3,
        layer_index: 0,
        segments: vec![
            Segment::Arc {
                start: Pt::new(10.0, 0.0),
                end: Pt::new(-10.0, 0.0),
                bulge: 1.0,
            },
            Segment::Arc {
                start: Pt::new(-10.0, 0.0),
                end: Pt::new(10.0, 0.0),
                bulge: 1.0,
            },
        ],
        closed: true,
        state: ContourState::Closed,
        provenance: sample_provenance(3),
    };
    assert_approx(ccw_circle.signed_area(), 100.0 * PI, 1e-6, "ccw arc circle area");
    assert_eq!(ccw_circle.winding(), Winding::Ccw);

    // Arc-bounded CW circle hole (radius 10 -> area = -100*PI)
    let cw_circle = Contour {
        id: 4,
        layer_index: 0,
        segments: vec![
            Segment::Arc {
                start: Pt::new(10.0, 0.0),
                end: Pt::new(-10.0, 0.0),
                bulge: -1.0,
            },
            Segment::Arc {
                start: Pt::new(-10.0, 0.0),
                end: Pt::new(10.0, 0.0),
                bulge: -1.0,
            },
        ],
        closed: true,
        state: ContourState::Closed,
        provenance: sample_provenance(4),
    };
    assert_approx(cw_circle.signed_area(), -100.0 * PI, 1e-6, "cw arc circle area");
    assert_eq!(cw_circle.winding(), Winding::Cw);
}

#[cfg(feature = "lbrn")]
#[test]
fn from_lbrn_document_preserves_exact_curves_subpaths_layers_and_verdicts() {
    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<LightBurnProject AppVersion="1.6.00" FormatVersion="1">
  <CutSetting type="Cut">
    <index Value="0"/>
    <name Value="Outer Cut"/>
    <kerf Value="0.12"/>
    <doOutput Value="1"/>
  </CutSetting>
  <CutSetting type="Cut">
    <index Value="1"/>
    <name Value="Disabled Cut"/>
    <doOutput Value="0"/>
  </CutSetting>
  <CutSetting type="Tool">
    <index Value="30"/>
    <name Value="Stock Frame"/>
  </CutSetting>
  <Shape Type="Rect" CutIndex="0" W="100" H="60" Cr="10">
    <XForm>1 0 0 1 50 30</XForm>
  </Shape>
  <Shape Type="Ellipse" CutIndex="0" Rx="20" Ry="20">
    <XForm>1 0 0 1 50 30</XForm>
  </Shape>
  <Shape Type="Path" CutIndex="1">
    <XForm>1 0 0 1 0 0</XForm>
    <VertList>V0 0V10 0V10 10V50 0V60 0V60 10</VertList>
    <PrimList>L0 1L1 2L2 0L3 4L4 5L5 3</PrimList>
  </Shape>
  <Shape Type="Rect" CutIndex="30" W="120" H="80" Cr="0">
    <XForm>1 0 0 1 60 40</XForm>
  </Shape>
</LightBurnProject>"#;

    let lbrn_doc =
        lbrn::parse_lbrn(xml.as_bytes(), &lbrn::ParseLimits::default()).expect("parse should succeed");
    let cut_doc = cut_ir::from_lbrn_document(&lbrn_doc);

    assert_eq!(cut_doc.format, SourceFormat::Lbrn2);
    assert_eq!(cut_doc.units, Units::Millimeters);
    assert_eq!(cut_doc.raw_path_count, 4);
    // 1 rounded rect + 1 ellipse + 2 split subpaths from Path + 1 T1 rect = 5 contours
    assert_eq!(cut_doc.contours.len(), 5);

    // Rounded rect keeps 4 exact CubicBez corners (no polyline flattening)
    let rect_cubics = cut_doc.contours[0]
        .segments
        .iter()
        .filter(|s| matches!(s, Segment::CubicBez { .. }))
        .count();
    assert_eq!(rect_cubics, 4);
    assert!(cut_doc.contours[0].closed);

    // Ellipse keeps exactly 4 CubicBez segments
    assert_eq!(cut_doc.contours[1].segments.len(), 4);
    assert!(cut_doc.contours[1]
        .segments
        .iter()
        .all(|s| matches!(s, Segment::CubicBez { .. })));

    // Multi-subpath Path splits into 2 closed contours sharing provenance.entity_id
    assert_eq!(
        cut_doc.contours[2].provenance.entity_id,
        cut_doc.contours[3].provenance.entity_id
    );
    assert_ne!(cut_doc.contours[2].id, cut_doc.contours[3].id);
    assert!(cut_doc.contours[2].closed);
    assert!(cut_doc.contours[3].closed);

    // Layer metadata flags preserved
    let c00 = cut_doc.layers.iter().find(|l| l.index == 0).expect("C00");
    assert!(c00.do_output);
    assert!(!c00.is_tool_layer);
    assert_eq!(c00.kerf_mm, Some(0.12));

    let c01 = cut_doc.layers.iter().find(|l| l.index == 1).expect("C01");
    assert!(!c01.do_output);
    assert!(!c01.is_tool_layer);

    let t1 = cut_doc.layers.iter().find(|l| l.index == 30).expect("T1");
    assert!(t1.is_tool_layer);
    assert!(!t1.do_output);
    assert_eq!(t1.operation, OperationKind::Tool);

    // Metrics separate active cut length (C00) from non-output length (C01 disabled + T1 tool)
    let metrics = cut_doc.metrics();
    assert_eq!(metrics.contour_count, 5);
    assert_eq!(metrics.closed_contour_count, 5);
    assert_eq!(metrics.open_contour_count, 0);
    let expected_c00 = (2.0 * 80.0 + 2.0 * 40.0 + 2.0 * PI * 10.0) + (2.0 * PI * 20.0);
    assert_approx(metrics.active_cut_length_mm, expected_c00, 0.1, "active cut length");
    let expected_non_output = 2.0 * (10.0 + 10.0 + (10.0_f64).hypot(10.0)) + 400.0;
    assert_approx(
        metrics.non_output_length_mm,
        expected_non_output,
        1e-4,
        "non-output length",
    );

    // Clean document passes verdict evaluation
    let verdict = evaluate_verdict(&cut_doc, &[]);
    assert!(verdict.is_pass());
}

#[cfg(feature = "lbrn")]
#[test]
fn from_lbrn_unsupported_shape_blocks_pass_and_missing_backup_downgrades_to_warn() {
    // 1. Unrecognized shape -> Indeterminate (cannot Pass)
    let xml_unsupported = r#"<?xml version="1.0" encoding="UTF-8"?>
<LightBurnProject AppVersion="1.6.00" FormatVersion="1">
  <Shape Type="Rect" CutIndex="0" W="40" H="20" Cr="0">
    <XForm>1 0 0 1 20 10</XForm>
  </Shape>
  <Shape Type="FutureSpline" CutIndex="0">
    <XForm>1 0 0 1 20 10</XForm>
  </Shape>
</LightBurnProject>"#;

    let doc_u = lbrn::parse_lbrn(xml_unsupported.as_bytes(), &lbrn::ParseLimits::default())
        .expect("parse unsupported");
    let ir_u = cut_ir::from_lbrn_document(&doc_u);
    assert_eq!(ir_u.unsupported_entities.len(), 1);
    assert_eq!(ir_u.unsupported_entities[0].tag_or_type, "FutureSpline");
    let report_u = evaluate_verdict(&ir_u, &[]);
    assert!(!report_u.is_pass());
    assert_eq!(report_u.verdict, Verdict::Indeterminate);

    // 2. Missing <BackupPath> on <Text> -> Warn
    let xml_missing_bp = r#"<?xml version="1.0" encoding="UTF-8"?>
<LightBurnProject AppVersion="1.6.00" FormatVersion="1">
  <Shape Type="Rect" CutIndex="0" W="40" H="20" Cr="0">
    <XForm>1 0 0 1 20 10</XForm>
  </Shape>
  <Shape Type="Text" CutIndex="0" Str="UNBAKED FONT">
    <XForm>1 0 0 1 20 10</XForm>
  </Shape>
</LightBurnProject>"#;

    let doc_w = lbrn::parse_lbrn(xml_missing_bp.as_bytes(), &lbrn::ParseLimits::default())
        .expect("parse missing bp");
    let ir_w = cut_ir::from_lbrn_document(&doc_w);
    assert!(ir_w.unsupported_entities.is_empty());
    assert_eq!(ir_w.ingest_warnings.len(), 1);
    assert_eq!(ir_w.ingest_warnings[0].code, "MissingBackupPath");
    let report_w = evaluate_verdict(&ir_w, &[]);
    assert!(!report_w.is_pass());
    assert_eq!(report_w.verdict, Verdict::Warn);
}

#[test]
fn compute_arc_params_public_api_matches_bulge_geometry() {
    // CCW quarter circle from (10, 0) to (0, 10) -> center (0, 0), radius 10, sweep +PI/2
    let bulge = (FRAC_PI_2 / 4.0).tan();
    let params: ArcParams = compute_arc_params(Pt::new(10.0, 0.0), Pt::new(0.0, 10.0), bulge)
        .expect("quarter-circle bulge must yield Some(ArcParams)");

    assert_approx(params.center.x, 0.0, 1e-6, "arc center x");
    assert_approx(params.center.y, 0.0, 1e-6, "arc center y");
    assert_approx(params.radius, 10.0, 1e-6, "arc radius");
    assert_approx(params.start_angle, 0.0, 1e-6, "arc start_angle");
    assert_approx(params.sweep, FRAC_PI_2, 1e-6, "arc sweep");

    // Straight chord (bulge = 0) and zero-length chord must return None
    assert!(compute_arc_params(Pt::new(0.0, 0.0), Pt::new(10.0, 0.0), 0.0).is_none());
    assert!(compute_arc_params(Pt::new(5.0, 5.0), Pt::new(5.0, 5.0), 1.0).is_none());
}

#[cfg(feature = "lbrn")]
#[test]
fn lbrn_sublayer_kerf_propagates_without_overwriting_top_level_and_sets_source_bytes() {
    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<LightBurnProject AppVersion="1.6.00" FormatVersion="1">
  <CutSetting type="Scan">
    <index Value="0"/>
    <name Value="Fill + Kerf Sublayer"/>
    <kerf Value="0.0"/>
    <SubLayer type="Cut" index="1">
      <kerf Value="0.15"/>
    </SubLayer>
    <SubLayer type="Cut" index="2">
      <kerf Value="0.0"/>
    </SubLayer>
  </CutSetting>
  <CutSetting type="Cut">
    <index Value="1"/>
    <name Value="Zero Kerf Everywhere"/>
    <kerf Value="0.0"/>
    <SubLayer type="Cut" index="1">
      <kerf Value="0.0"/>
    </SubLayer>
  </CutSetting>
  <Shape Type="Rect" CutIndex="0" W="40" H="20" Cr="0">
    <XForm>1 0 0 1 20 10</XForm>
  </Shape>
  <Shape Type="Rect" CutIndex="1" W="10" H="10" Cr="0">
    <XForm>1 0 0 1 50 10</XForm>
  </Shape>
</LightBurnProject>"#;

    let doc = cut_ir::from_lbrn_bytes(xml.as_bytes(), &lbrn::ParseLimits::default())
        .expect("from_lbrn_bytes should succeed");

    assert_eq!(doc.source_bytes_len, xml.len());
    assert_eq!(doc.format_audit, FormatAudit::None);

    let layer0 = doc.layers.iter().find(|l| l.index == 0).expect("C00");
    assert_eq!(layer0.kerf_mm, Some(0.0));
    assert_eq!(layer0.sublayer_kerfs_mm, vec![0.15]);
    assert!(layer0.has_any_kerf());

    let layer1 = doc.layers.iter().find(|l| l.index == 1).expect("C01");
    assert_eq!(layer1.kerf_mm, Some(0.0));
    assert!(layer1.sublayer_kerfs_mm.is_empty());
    assert!(!layer1.has_any_kerf());
}
