use cut_ir::{
    from_dxf_bytes, from_lbrn_document, from_svg_bytes, Contour, ContourState, CutDocument,
    DefectCode, DxfParseLimits, FormatAudit, LayerMeta, OperationKind, Pt, Segment, Severity,
    SourceFormat, SourceProvenance, SvgParseLimits, Units, Verdict,
};
use cutlint::{lint_document, LintConfig};

fn make_layer(index: u16, code: &str, do_output: bool, is_tool_layer: bool) -> LayerMeta {
    LayerMeta {
        index,
        code: code.to_string(),
        name: code.to_string(),
        hex_color: "#000000".to_string(),
        operation: if is_tool_layer {
            OperationKind::Tool
        } else {
            OperationKind::Cut
        },
        do_output,
        is_tool_layer,
        hidden: false,
        kerf_mm: None,
        sublayer_kerfs_mm: Vec::new(),
    }
}

fn make_contour(
    id: u32,
    layer_index: u16,
    segments: Vec<Segment>,
    closed: bool,
) -> Contour {
    Contour {
        id,
        layer_index,
        segments,
        closed,
        state: if closed {
            ContourState::Closed
        } else {
            ContourState::Open
        },
        provenance: SourceProvenance {
            entity_id: id,
            format: SourceFormat::Dxf,
            source_layer: Some(format!("L{layer_index}")),
            source_handle: None,
            source_line: None,
        },
    }
}

fn make_doc(layers: Vec<LayerMeta>, contours: Vec<Contour>) -> CutDocument {
    let raw_path_count = contours.len();
    CutDocument {
        format: SourceFormat::Dxf,
        units: Units::Millimeters,
        layers,
        contours,
        unsupported_entities: Vec::new(),
        ingest_warnings: Vec::new(),
        raw_path_count,
        source_bytes_len: 0,
        format_audit: FormatAudit::None,
    }
}

fn closed_rect_contour(id: u32, layer_index: u16, x: f64, y: f64, w: f64, h: f64) -> Contour {
    make_contour(
        id,
        layer_index,
        vec![
            Segment::Line {
                start: Pt::new(x, y),
                end: Pt::new(x + w, y),
            },
            Segment::Line {
                start: Pt::new(x + w, y),
                end: Pt::new(x + w, y + h),
            },
            Segment::Line {
                start: Pt::new(x + w, y + h),
                end: Pt::new(x, y + h),
            },
            Segment::Line {
                start: Pt::new(x, y + h),
                end: Pt::new(x, y),
            },
        ],
        true,
    )
}

fn assert_pin_near(actual: Option<Pt>, expected: Pt, tol: f64, label: &str) {
    let pt = actual.unwrap_or_else(|| panic!("{label}: expected Some(pin), got None"));
    let dist = pt.distance_to(expected);
    assert!(
        dist <= tol,
        "{label}: pin ({:.6}, {:.6}) expected within {tol} mm of ({:.6}, {:.6}), dist = {dist:.6}",
        pt.x,
        pt.y,
        expected.x,
        expected.y
    );
}

#[test]
fn micro_gap_single_contour_and_four_line_dxf() {
    // 1. Single open contour with a 0.002 mm gap between (0, 0) and (0, 0.002)
    let open_square = make_contour(
        1,
        0,
        vec![
            Segment::Line {
                start: Pt::new(0.0, 0.0),
                end: Pt::new(50.0, 0.0),
            },
            Segment::Line {
                start: Pt::new(50.0, 0.0),
                end: Pt::new(50.0, 50.0),
            },
            Segment::Line {
                start: Pt::new(50.0, 50.0),
                end: Pt::new(0.0, 50.0),
            },
            Segment::Line {
                start: Pt::new(0.0, 50.0),
                end: Pt::new(0.0, 0.002),
            },
        ],
        false,
    );
    let doc = make_doc(vec![make_layer(0, "C00", true, false)], vec![open_square]);
    let report = lint_document(&doc, &LintConfig::default());

    assert_eq!(report.verdict_report.verdict, Verdict::Fail);
    assert_eq!(report.stats.micro_gap_count, 1);
    assert_eq!(report.stats.open_contour_count, 0);
    let mg = report
        .findings
        .iter()
        .find(|f| f.code == DefectCode::MicroGap)
        .expect("MicroGap finding expected");
    assert_eq!(mg.severity, Severity::Fail);
    assert_pin_near(mg.pin, Pt::new(0.0, 0.001), 0.005, "single-contour micro-gap");

    // 2. Four separate DXF LINE entities forming a 100x100 square with one 0.002 mm corner gap
    let dxf = "\
0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n\
0\nSECTION\n2\nENTITIES\n\
0\nLINE\n8\nCUT\n10\n0.0\n20\n0.0\n11\n100.0\n21\n0.0\n\
0\nLINE\n8\nCUT\n10\n100.0\n20\n0.0\n11\n100.0\n21\n100.0\n\
0\nLINE\n8\nCUT\n10\n100.0\n20\n100.0\n11\n0.0\n21\n100.0\n\
0\nLINE\n8\nCUT\n10\n0.0\n20\n100.0\n11\n0.0\n21\n0.002\n\
0\nENDSEC\n0\nEOF\n";

    let (dxf_doc, _) =
        from_dxf_bytes(dxf.as_bytes(), &DxfParseLimits::default()).expect("parse DXF");
    let dxf_report = lint_document(&dxf_doc, &LintConfig::default());

    assert_eq!(dxf_report.verdict_report.verdict, Verdict::Fail);
    assert_eq!(dxf_report.stats.micro_gap_count, 1);
    assert_eq!(dxf_report.stats.open_contour_count, 0);
    let dxf_mg = dxf_report
        .findings
        .iter()
        .find(|f| f.code == DefectCode::MicroGap)
        .expect("DXF MicroGap finding expected");
    assert_eq!(dxf_mg.severity, Severity::Fail);
    assert_pin_near(dxf_mg.pin, Pt::new(0.0, 0.001), 0.005, "4-LINE DXF micro-gap");
}

#[test]
fn watertight_four_line_dxf_square_passes() {
    let dxf = "\
0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n\
0\nSECTION\n2\nENTITIES\n\
0\nLINE\n8\nCUT\n10\n0.0\n20\n0.0\n11\n100.0\n21\n0.0\n\
0\nLINE\n8\nCUT\n10\n100.0\n20\n0.0\n11\n100.0\n21\n100.0\n\
0\nLINE\n8\nCUT\n10\n100.0\n20\n100.0\n11\n0.0\n21\n100.0\n\
0\nLINE\n8\nCUT\n10\n0.0\n20\n100.0\n11\n0.0\n21\n0.0\n\
0\nENDSEC\n0\nEOF\n";

    let (doc, _) = from_dxf_bytes(dxf.as_bytes(), &DxfParseLimits::default()).expect("parse DXF");
    let report = lint_document(&doc, &LintConfig::default());

    assert!(
        report.findings.is_empty(),
        "expected 0 findings on watertight 4-LINE DXF square, got {:?}",
        report.findings
    );
    assert!(report.verdict_report.is_pass());
    assert_eq!(report.stats.segments_checked, 4);
}

#[test]
fn partial_and_duplicate_collinear_line_overlaps_not_double_reported() {
    let c1 = make_contour(
        1,
        0,
        vec![Segment::Line {
            start: Pt::new(0.0, 0.0),
            end: Pt::new(100.0, 0.0),
        }],
        false,
    );
    let c2 = make_contour(
        2,
        0,
        vec![Segment::Line {
            start: Pt::new(50.0, 0.0),
            end: Pt::new(150.0, 0.0),
        }],
        false,
    );

    let doc = make_doc(vec![make_layer(0, "C00", true, false)], vec![c1, c2]);
    let report = lint_document(&doc, &LintConfig::default());

    assert_eq!(report.verdict_report.verdict, Verdict::Fail);
    assert_eq!(report.stats.partial_overlap_count, 1);
    assert_eq!(report.stats.crossing_segments_count, 0);
    assert_eq!(report.stats.self_intersection_count, 0);

    let overlap = report
        .findings
        .iter()
        .find(|f| f.code == DefectCode::PartialOverlap)
        .expect("PartialOverlap expected");
    assert_eq!(overlap.severity, Severity::Fail);
    assert_pin_near(overlap.pin, Pt::new(75.0, 0.0), 0.01, "partial line overlap pin");

    // Full reversed duplicate line overlap
    let d1 = make_contour(
        3,
        0,
        vec![Segment::Line {
            start: Pt::new(0.0, 20.0),
            end: Pt::new(60.0, 20.0),
        }],
        false,
    );
    let d2 = make_contour(
        4,
        0,
        vec![Segment::Line {
            start: Pt::new(60.0, 20.0),
            end: Pt::new(0.0, 20.0),
        }],
        false,
    );
    let dup_doc = make_doc(vec![make_layer(0, "C00", true, false)], vec![d1, d2]);
    let dup_report = lint_document(&dup_doc, &LintConfig::default());
    assert_eq!(dup_report.stats.duplicate_overlap_count, 1);
    assert_eq!(dup_report.stats.crossing_segments_count, 0);
    let dup = dup_report
        .findings
        .iter()
        .find(|f| f.code == DefectCode::DuplicateOverlap)
        .expect("DuplicateOverlap expected");
    assert_pin_near(dup.pin, Pt::new(30.0, 20.0), 0.01, "duplicate line overlap pin");
}

#[test]
fn partial_concentric_arc_overlap_60_deg() {
    let r = 50.0_f64;
    let bulge_90 = (std::f64::consts::FRAC_PI_2 / 4.0).tan();

    // Arc A: 0 deg to 90 deg CCW
    let a_start = Pt::new(r, 0.0);
    let a_end = Pt::new(0.0, r);

    // Arc B: 30 deg to 120 deg CCW (overlaps Arc A across 30 deg..90 deg = 60 deg)
    let deg30 = 30.0_f64.to_radians();
    let deg120 = 120.0_f64.to_radians();
    let b_start = Pt::new(r * deg30.cos(), r * deg30.sin());
    let b_end = Pt::new(r * deg120.cos(), r * deg120.sin());

    let doc = make_doc(
        vec![make_layer(0, "C00", true, false)],
        vec![
            make_contour(
                1,
                0,
                vec![Segment::Arc {
                    start: a_start,
                    end: a_end,
                    bulge: bulge_90,
                }],
                false,
            ),
            make_contour(
                2,
                0,
                vec![Segment::Arc {
                    start: b_start,
                    end: b_end,
                    bulge: bulge_90,
                }],
                false,
            ),
        ],
    );

    let report = lint_document(&doc, &LintConfig::default());
    assert_eq!(report.verdict_report.verdict, Verdict::Fail);
    assert_eq!(report.stats.partial_overlap_count, 1);
    assert_eq!(report.stats.crossing_segments_count, 0);

    let deg60 = 60.0_f64.to_radians();
    let expected_pin = Pt::new(r * deg60.cos(), r * deg60.sin());
    let hit = report
        .findings
        .iter()
        .find(|f| f.code == DefectCode::PartialOverlap)
        .expect("PartialOverlap expected for concentric arcs");
    assert_eq!(hit.severity, Severity::Fail);
    assert_pin_near(hit.pin, expected_pin, 0.01, "60 deg concentric arc overlap pin");
}

#[test]
fn exact_intersections_and_single_cubic_self_loop() {
    let layers = vec![make_layer(0, "C00", true, false)];

    // 1. Line-Line X crossing at (5, 5)
    let ll_doc = make_doc(
        layers.clone(),
        vec![
            make_contour(
                1,
                0,
                vec![Segment::Line {
                    start: Pt::new(0.0, 0.0),
                    end: Pt::new(10.0, 10.0),
                }],
                false,
            ),
            make_contour(
                2,
                0,
                vec![Segment::Line {
                    start: Pt::new(0.0, 10.0),
                    end: Pt::new(10.0, 0.0),
                }],
                false,
            ),
        ],
    );
    let ll_rep = lint_document(&ll_doc, &LintConfig::default());
    assert_eq!(ll_rep.verdict_report.verdict, Verdict::Fail);
    assert_eq!(ll_rep.stats.crossing_segments_count, 1);
    let ll_hit = ll_rep
        .findings
        .iter()
        .find(|f| f.code == DefectCode::CrossingSegments)
        .expect("Line-Line CrossingSegments");
    assert_pin_near(ll_hit.pin, Pt::new(5.0, 5.0), 0.01, "Line-Line X");

    // 2. Line-Arc crossing at (0, 10)
    let la_doc = make_doc(
        layers.clone(),
        vec![
            make_contour(
                1,
                0,
                vec![Segment::Arc {
                    start: Pt::new(10.0, 0.0),
                    end: Pt::new(-10.0, 0.0),
                    bulge: 1.0,
                }],
                false,
            ),
            make_contour(
                2,
                0,
                vec![Segment::Line {
                    start: Pt::new(0.0, 0.0),
                    end: Pt::new(0.0, 20.0),
                }],
                false,
            ),
        ],
    );
    let la_rep = lint_document(&la_doc, &LintConfig::default());
    assert_eq!(la_rep.verdict_report.verdict, Verdict::Fail);
    assert_eq!(la_rep.stats.crossing_segments_count, 1);
    let la_hit = la_rep
        .findings
        .iter()
        .find(|f| f.code == DefectCode::CrossingSegments)
        .expect("Line-Arc CrossingSegments");
    assert_pin_near(la_hit.pin, Pt::new(0.0, 10.0), 0.01, "Line-Arc");

    // 3. Arc-Arc crossing at (5, 5*sqrt(3))
    let aa_doc = make_doc(
        layers.clone(),
        vec![
            make_contour(
                1,
                0,
                vec![Segment::Arc {
                    start: Pt::new(10.0, 0.0),
                    end: Pt::new(-10.0, 0.0),
                    bulge: 1.0,
                }],
                false,
            ),
            make_contour(
                2,
                0,
                vec![Segment::Arc {
                    start: Pt::new(20.0, 0.0),
                    end: Pt::new(0.0, 0.0),
                    bulge: 1.0,
                }],
                false,
            ),
        ],
    );
    let aa_rep = lint_document(&aa_doc, &LintConfig::default());
    assert_eq!(aa_rep.verdict_report.verdict, Verdict::Fail);
    assert_eq!(aa_rep.stats.crossing_segments_count, 1);
    let aa_hit = aa_rep
        .findings
        .iter()
        .find(|f| f.code == DefectCode::CrossingSegments)
        .expect("Arc-Arc CrossingSegments");
    assert_pin_near(
        aa_hit.pin,
        Pt::new(5.0, 5.0 * 3.0_f64.sqrt()),
        0.01,
        "Arc-Arc",
    );

    // 4. Cubic-Cubic crossing at (5, 5)
    let cc_doc = make_doc(
        layers.clone(),
        vec![
            make_contour(
                1,
                0,
                vec![Segment::CubicBez {
                    p0: Pt::new(0.0, 0.0),
                    p1: Pt::new(3.0, 0.0),
                    p2: Pt::new(7.0, 10.0),
                    p3: Pt::new(10.0, 10.0),
                }],
                false,
            ),
            make_contour(
                2,
                0,
                vec![Segment::CubicBez {
                    p0: Pt::new(0.0, 10.0),
                    p1: Pt::new(3.0, 10.0),
                    p2: Pt::new(7.0, 0.0),
                    p3: Pt::new(10.0, 0.0),
                }],
                false,
            ),
        ],
    );
    let cc_rep = lint_document(&cc_doc, &LintConfig::default());
    assert_eq!(cc_rep.verdict_report.verdict, Verdict::Fail);
    assert_eq!(cc_rep.stats.crossing_segments_count, 1);
    let cc_hit = cc_rep
        .findings
        .iter()
        .find(|f| f.code == DefectCode::CrossingSegments)
        .expect("Cubic-Cubic CrossingSegments");
    assert_pin_near(cc_hit.pin, Pt::new(5.0, 5.0), 0.01, "Cubic-Cubic");

    // 5. Single-cubic self-intersection loop at exact (5.0, 30.0 / 7.0)
    let loop_doc = make_doc(
        layers,
        vec![make_contour(
            1,
            0,
            vec![Segment::CubicBez {
                p0: Pt::new(0.0, 0.0),
                p1: Pt::new(15.0, 10.0),
                p2: Pt::new(-5.0, 10.0),
                p3: Pt::new(10.0, 0.0),
            }],
            false,
        )],
    );
    let loop_rep = lint_document(&loop_doc, &LintConfig::default());
    assert_eq!(loop_rep.verdict_report.verdict, Verdict::Fail);
    assert_eq!(loop_rep.stats.self_intersection_count, 1);
    let loop_hit = loop_rep
        .findings
        .iter()
        .find(|f| f.code == DefectCode::SelfIntersection)
        .expect("Single-cubic SelfIntersection");
    assert_eq!(loop_hit.severity, Severity::Fail);
    assert_pin_near(
        loop_hit.pin,
        Pt::new(5.0, 30.0 / 7.0),
        0.01,
        "Single-cubic self-loop",
    );
}

#[test]
fn non_output_and_tool_layers_are_excluded_by_default() {
    let layers = vec![
        make_layer(0, "C00", true, false),
        make_layer(1, "C01", false, false),
        make_layer(30, "T1", true, true),
    ];

    let contours = vec![
        // Clean active closed cut square on C00
        closed_rect_contour(1, 0, 0.0, 0.0, 80.0, 40.0),
        // Deliberate X-crossing on do_output=false layer C01
        make_contour(
            2,
            1,
            vec![Segment::Line {
                start: Pt::new(0.0, 0.0),
                end: Pt::new(20.0, 20.0),
            }],
            false,
        ),
        make_contour(
            3,
            1,
            vec![Segment::Line {
                start: Pt::new(0.0, 20.0),
                end: Pt::new(20.0, 0.0),
            }],
            false,
        ),
        // Deliberate duplicate overlap on tool layer T1
        make_contour(
            4,
            30,
            vec![Segment::Line {
                start: Pt::new(0.0, 0.0),
                end: Pt::new(100.0, 0.0),
            }],
            false,
        ),
        make_contour(
            5,
            30,
            vec![Segment::Line {
                start: Pt::new(0.0, 0.0),
                end: Pt::new(100.0, 0.0),
            }],
            false,
        ),
    ];

    let doc = make_doc(layers, contours);

    // Default config ignores non-output & tool layers -> Pass with 0 findings
    let report_default = lint_document(&doc, &LintConfig::default());
    assert!(report_default.findings.is_empty());
    assert!(report_default.verdict_report.is_pass());
    assert_eq!(report_default.stats.active_contours, 1);

    // Opting in checks all layers -> Fail
    let cfg_all = LintConfig {
        ignore_non_output_layers: false,
        ..LintConfig::default()
    };
    let report_all = lint_document(&doc, &cfg_all);
    assert_eq!(report_all.verdict_report.verdict, Verdict::Fail);
    assert!(report_all.stats.crossing_segments_count >= 1);
    assert!(report_all.stats.duplicate_overlap_count >= 1);
}

#[test]
fn end_to_end_three_format_preflight_pipeline() {
    // 1. Unitless SVG -> Indeterminate
    let unitless_svg = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">
  <rect x="10" y="10" width="80" height="80" fill="none" stroke="#000000" stroke-width="1"/>
</svg>"##;
    let (svg_unitless_doc, _) =
        from_svg_bytes(unitless_svg, &SvgParseLimits::default()).expect("parse unitless SVG");
    let svg_unitless_rep = lint_document(&svg_unitless_doc, &LintConfig::default());
    assert_eq!(
        svg_unitless_rep.verdict_report.verdict,
        Verdict::Indeterminate
    );

    // 2. Defective mm SVG (two crossing lines) -> Fail
    let defective_svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
  <line x1="10" y1="10" x2="90" y2="90" stroke="#FF0000" stroke-width="0.2"/>
  <line x1="10" y1="90" x2="90" y2="10" stroke="#FF0000" stroke-width="0.2"/>
</svg>"##;
    let (svg_bad_doc, _) =
        from_svg_bytes(defective_svg, &SvgParseLimits::default()).expect("parse defective SVG");
    let svg_bad_rep = lint_document(&svg_bad_doc, &LintConfig::default());
    assert_eq!(svg_bad_rep.verdict_report.verdict, Verdict::Fail);
    assert_eq!(svg_bad_rep.stats.crossing_segments_count, 1);

    // 3. Clean mm DXF -> Pass
    let clean_dxf = "\
0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n\
0\nSECTION\n2\nENTITIES\n\
0\nLWPOLYLINE\n8\nCUT\n70\n1\n\
10\n0.0\n20\n0.0\n10\n80.0\n20\n0.0\n10\n80.0\n20\n40.0\n10\n0.0\n20\n40.0\n\
0\nENDSEC\n0\nEOF\n";
    let (dxf_clean_doc, _) =
        from_dxf_bytes(clean_dxf.as_bytes(), &DxfParseLimits::default()).expect("parse clean DXF");
    let dxf_clean_rep = lint_document(&dxf_clean_doc, &LintConfig::default());
    assert!(dxf_clean_rep.verdict_report.is_pass());
    assert!(dxf_clean_rep.findings.is_empty());

    // 4. Clean .lbrn2 -> Pass (including disabled/tool layers ignored cleanly)
    let clean_lbrn2 = r##"<?xml version="1.0" encoding="UTF-8"?>
<LightBurnProject AppVersion="1.6.00" FormatVersion="1">
  <CutSetting type="Cut">
    <index Value="0"/>
    <name Value="Outer Cut"/>
    <doOutput Value="1"/>
  </CutSetting>
  <CutSetting type="Tool">
    <index Value="30"/>
    <name Value="Frame"/>
  </CutSetting>
  <Shape Type="Rect" CutIndex="0" W="100" H="60" Cr="5">
    <XForm>1 0 0 1 50 30</XForm>
  </Shape>
  <Shape Type="Rect" CutIndex="30" W="120" H="80" Cr="0">
    <XForm>1 0 0 1 60 40</XForm>
  </Shape>
</LightBurnProject>"##;
    let parsed_lbrn =
        lbrn::parse_lbrn(clean_lbrn2.as_bytes(), &lbrn::ParseLimits::default())
            .expect("parse .lbrn2");
    let lbrn_cut_doc = from_lbrn_document(&parsed_lbrn);
    let lbrn_rep = lint_document(&lbrn_cut_doc, &LintConfig::default());
    assert!(
        lbrn_rep.verdict_report.is_pass(),
        "expected clean .lbrn2 to Pass, got {:?}",
        lbrn_rep.findings
    );
}

#[test]
fn scale_rtree_5000_non_overlapping_grid_segments_passes() {
    // 50 x 25 = 1,250 disjoint closed rectangles -> 5,000 active line segments
    let mut contours = Vec::with_capacity(1_250);
    let mut id = 1u32;
    for row in 0..25 {
        for col in 0..50 {
            let x = (col as f64) * 10.0;
            let y = (row as f64) * 10.0;
            contours.push(closed_rect_contour(id, 0, x, y, 5.0, 5.0));
            id += 1;
        }
    }

    let doc = make_doc(vec![make_layer(0, "C00", true, false)], contours);
    let report = lint_document(&doc, &LintConfig::default());

    assert_eq!(report.stats.segments_checked, 5_000);
    assert_eq!(report.stats.active_contours, 1_250);
    assert!(report.findings.is_empty());
    assert!(report.verdict_report.is_pass());
}

#[test]
fn zero_length_tiny_stray_and_max_findings_cap() {
    let mut contours = Vec::new();
    // 1. Tiny closed stray dust speck (0.1 x 0.1 mm -> diag = 0.1414 mm <= 0.25 mm)
    contours.push(closed_rect_contour(1, 0, 10.0, 10.0, 0.1, 0.1));

    // 2. Contour containing 10 zero-length segments
    let mut zero_segs = Vec::new();
    for i in 0..10 {
        let x = 20.0 + (i as f64);
        zero_segs.push(Segment::Line {
            start: Pt::new(x, 0.0),
            end: Pt::new(x, 0.0),
        });
    }
    contours.push(make_contour(2, 0, zero_segs, true));

    let doc = make_doc(vec![make_layer(0, "C00", true, false)], contours);
    let cfg = LintConfig {
        max_findings_per_code: 3,
        ..LintConfig::default()
    };
    let report = lint_document(&doc, &cfg);

    assert_eq!(report.verdict_report.verdict, Verdict::Warn);
    assert_eq!(report.stats.tiny_stray_count, 1);
    assert_eq!(report.stats.zero_length_count, 3);
    assert_eq!(report.stats.suppressed_findings, 7);

    let stray = report
        .findings
        .iter()
        .find(|f| f.code == DefectCode::TinyStrayContour)
        .expect("TinyStrayContour expected");
    assert!(stray.extent_mm.is_some_and(|e| (e - 0.14142).abs() < 0.005));
}

fn closed_square_with_cubic_loop(scale: f64) -> Contour {
    let x0 = 20.0;
    let x3 = x0 + 10.0 * scale;
    make_contour(
        1,
        0,
        vec![
            Segment::Line {
                start: Pt::new(0.0, 0.0),
                end: Pt::new(x0, 0.0),
            },
            Segment::CubicBez {
                p0: Pt::new(x0, 0.0),
                p1: Pt::new(x0 + 15.0 * scale, 10.0 * scale),
                p2: Pt::new(x0 - 5.0 * scale, 10.0 * scale),
                p3: Pt::new(x3, 0.0),
            },
            Segment::Line {
                start: Pt::new(x3, 0.0),
                end: Pt::new(50.0, 0.0),
            },
            Segment::Line {
                start: Pt::new(50.0, 0.0),
                end: Pt::new(50.0, 50.0),
            },
            Segment::Line {
                start: Pt::new(50.0, 50.0),
                end: Pt::new(0.0, 50.0),
            },
            Segment::Line {
                start: Pt::new(0.0, 50.0),
                end: Pt::new(0.0, 0.0),
            },
        ],
        true,
    )
}

#[test]
fn three_tier_self_intersection_calibration_cubic_and_pairwise() {
    let layers = vec![make_layer(0, "C00", true, false)];

    // Tier 1: < 0.025 mm tiny cubic foldback (~0.015 mm loop diag) -> ignored, Verdict::Pass
    let tiny_doc = make_doc(layers.clone(), vec![closed_square_with_cubic_loop(0.004)]);
    let tiny_rep = lint_document(&tiny_doc, &LintConfig::default());
    assert!(
        tiny_rep.findings.is_empty(),
        "expected sub-0.025 mm cubic foldback to be ignored, got {:?}",
        tiny_rep.findings
    );
    assert!(tiny_rep.verdict_report.is_pass());

    // Tier 2a: ~0.093 mm cubic micro-kink -> DefectCode::MicroKink (Warn), extent_mm in 0.025..0.25
    let kink_cubic_doc = make_doc(layers.clone(), vec![closed_square_with_cubic_loop(0.025)]);
    let kink_cubic_rep = lint_document(&kink_cubic_doc, &LintConfig::default());
    assert_eq!(kink_cubic_rep.verdict_report.verdict, Verdict::Warn);
    assert_eq!(kink_cubic_rep.stats.micro_kink_count, 1);
    assert_eq!(kink_cubic_rep.stats.self_intersection_count, 0);
    let kc = kink_cubic_rep
        .findings
        .iter()
        .find(|f| f.code == DefectCode::MicroKink)
        .expect("MicroKink finding expected for ~0.093 mm cubic loop");
    assert_eq!(kc.severity, Severity::Warn);
    let kc_ext = kc.extent_mm.expect("MicroKink must populate extent_mm");
    assert!((0.025..0.25).contains(&kc_ext), "got extent_mm={kc_ext}");

    // Tier 2b: ~0.067 mm pairwise bowtie micro-kink on closed 50x50 square -> MicroKink (Warn)
    let bowtie_small = make_contour(
        2,
        0,
        vec![
            Segment::Line {
                start: Pt::new(0.0, 0.0),
                end: Pt::new(20.0, 0.0),
            },
            Segment::Line {
                start: Pt::new(20.0, 0.0),
                end: Pt::new(20.10, 0.08),
            },
            Segment::Line {
                start: Pt::new(20.10, 0.08),
                end: Pt::new(20.04, 0.08),
            },
            Segment::Line {
                start: Pt::new(20.04, 0.08),
                end: Pt::new(20.10, 0.0),
            },
            Segment::Line {
                start: Pt::new(20.10, 0.0),
                end: Pt::new(50.0, 0.0),
            },
            Segment::Line {
                start: Pt::new(50.0, 0.0),
                end: Pt::new(50.0, 50.0),
            },
            Segment::Line {
                start: Pt::new(50.0, 50.0),
                end: Pt::new(0.0, 50.0),
            },
            Segment::Line {
                start: Pt::new(0.0, 50.0),
                end: Pt::new(0.0, 0.0),
            },
        ],
        true,
    );
    let kink_pair_doc = make_doc(layers.clone(), vec![bowtie_small]);
    let kink_pair_rep = lint_document(&kink_pair_doc, &LintConfig::default());
    assert_eq!(kink_pair_rep.verdict_report.verdict, Verdict::Warn);
    assert_eq!(kink_pair_rep.stats.micro_kink_count, 1);
    assert_eq!(kink_pair_rep.stats.self_intersection_count, 0);
    let kp = kink_pair_rep
        .findings
        .iter()
        .find(|f| f.code == DefectCode::MicroKink)
        .expect("MicroKink expected for ~0.067 mm pairwise loop");
    assert_eq!(kp.severity, Severity::Warn);
    let kp_ext = kp.extent_mm.expect("pairwise MicroKink must populate extent_mm");
    assert!((0.025..0.25).contains(&kp_ext), "got extent_mm={kp_ext}");

    // Tier 3: >= 0.25 mm self-loop (~0.746 mm cubic loop) -> SelfIntersection (Fail)
    let large_doc = make_doc(layers, vec![closed_square_with_cubic_loop(0.2)]);
    let large_rep = lint_document(&large_doc, &LintConfig::default());
    assert_eq!(large_rep.verdict_report.verdict, Verdict::Fail);
    assert_eq!(large_rep.stats.self_intersection_count, 1);
    assert_eq!(large_rep.stats.micro_kink_count, 0);
    let lg = large_rep
        .findings
        .iter()
        .find(|f| f.code == DefectCode::SelfIntersection)
        .expect("SelfIntersection expected for >= 0.25 mm loop");
    assert_eq!(lg.severity, Severity::Fail);
    assert!(lg.extent_mm.is_some_and(|e| e >= 0.25));
}

#[test]
fn score_layer_single_line_t_junctions_are_excluded_while_true_crossings_fail() {
    let score_layer = LayerMeta {
        index: 0,
        code: "C00".to_string(),
        name: "Score Text".to_string(),
        hex_color: "#0000FF".to_string(),
        operation: OperationKind::Score,
        do_output: true,
        is_tool_layer: false,
        hidden: false,
        kerf_mm: None,
        sublayer_kerfs_mm: Vec::new(),
    };

    // Single-line letter 'R': vertical stem + loop returning to stem midpoint + diagonal leg T-junction
    let r_glyph = make_contour(
        1,
        0,
        vec![
            Segment::Line {
                start: Pt::new(0.0, 0.0),
                end: Pt::new(0.0, 18.0),
            },
            Segment::Line {
                start: Pt::new(0.0, 18.0),
                end: Pt::new(10.0, 18.0),
            },
            Segment::Line {
                start: Pt::new(10.0, 18.0),
                end: Pt::new(10.0, 9.0),
            },
            Segment::Line {
                start: Pt::new(10.0, 9.0),
                end: Pt::new(0.0, 9.0),
            },
        ],
        false,
    );
    let r_leg = make_contour(
        2,
        0,
        vec![Segment::Line {
            start: Pt::new(5.0, 9.0),
            end: Pt::new(11.0, 0.0),
        }],
        false,
    );

    let score_doc = make_doc(vec![score_layer.clone()], vec![r_glyph, r_leg]);
    let score_rep = lint_document(&score_doc, &LintConfig::default());
    assert_eq!(score_rep.stats.self_intersection_count, 0);
    assert_eq!(score_rep.stats.crossing_segments_count, 0);
    assert_eq!(score_rep.stats.micro_kink_count, 0);

    // True cross-through X on a Score layer MUST still fail.
    let x_doc = make_doc(
        vec![score_layer],
        vec![
            make_contour(
                10,
                0,
                vec![Segment::Line {
                    start: Pt::new(0.0, 0.0),
                    end: Pt::new(10.0, 10.0),
                }],
                false,
            ),
            make_contour(
                11,
                0,
                vec![Segment::Line {
                    start: Pt::new(0.0, 10.0),
                    end: Pt::new(10.0, 0.0),
                }],
                false,
            ),
        ],
    );
    let x_rep = lint_document(&x_doc, &LintConfig::default());
    assert_eq!(x_rep.verdict_report.verdict, Verdict::Fail);
    assert_eq!(x_rep.stats.crossing_segments_count, 1);

    // T-junction on a Cut layer MUST still fail as CrossingSegments.
    let cut_t_doc = make_doc(
        vec![make_layer(0, "C00", true, false)],
        vec![
            make_contour(
                20,
                0,
                vec![Segment::Line {
                    start: Pt::new(0.0, 0.0),
                    end: Pt::new(0.0, 20.0),
                }],
                false,
            ),
            make_contour(
                21,
                0,
                vec![Segment::Line {
                    start: Pt::new(0.0, 10.0),
                    end: Pt::new(15.0, 10.0),
                }],
                false,
            ),
        ],
    );
    let cut_t_rep = lint_document(&cut_t_doc, &LintConfig::default());
    assert_eq!(cut_t_rep.verdict_report.verdict, Verdict::Fail);
    assert_eq!(cut_t_rep.stats.crossing_segments_count, 1);
}

#[test]
fn spatial_pin_deduplication_collapses_coincident_hits_within_tolerance() {
    // Three lines crossing within 0.02 mm of (10, 10) generate 3 raw pairwise CrossingSegments
    // hits; 0.05 mm pin deduplication collapses them into a single finding.
    let doc = make_doc(
        vec![make_layer(0, "C00", true, false)],
        vec![
            make_contour(
                1,
                0,
                vec![Segment::Line {
                    start: Pt::new(0.0, 0.0),
                    end: Pt::new(20.0, 20.0),
                }],
                false,
            ),
            make_contour(
                2,
                0,
                vec![Segment::Line {
                    start: Pt::new(0.0, 20.0),
                    end: Pt::new(20.0, 0.0),
                }],
                false,
            ),
            make_contour(
                3,
                0,
                vec![Segment::Line {
                    start: Pt::new(10.01, 0.0),
                    end: Pt::new(10.01, 20.0),
                }],
                false,
            ),
        ],
    );

    let rep = lint_document(&doc, &LintConfig::default());
    assert_eq!(rep.verdict_report.verdict, Verdict::Fail);
    assert_eq!(
        rep.stats.crossing_segments_count, 1,
        "coincident crossings within 0.05 mm must collapse to 1 pin"
    );
    let hit = rep
        .findings
        .iter()
        .find(|f| f.code == DefectCode::CrossingSegments)
        .expect("single deduplicated CrossingSegments expected");
    assert_pin_near(hit.pin, Pt::new(10.0, 10.0), 0.03, "deduplicated crossing pin");
}
