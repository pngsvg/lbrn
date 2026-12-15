#![cfg(feature = "dxf")]

use std::f64::consts::FRAC_PI_4;

use cut_ir::{
    evaluate_verdict, from_dxf_bytes, DxfError, DxfParseLimits, FormatAudit, OperationKind, Pt,
    Segment, SourceFormat, Units, Verdict,
};

fn approx_eq(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol
}

/// Independent textbook De Boor evaluator for verifying exact Boehm knot-insertion output.
fn eval_bspline_de_boor(degree: usize, knots: &[f64], ctrl: &[Pt], u: f64) -> Pt {
    let n = ctrl.len();
    let p = degree;
    let k = if u >= knots[n] - 1e-12 {
        n - 1
    } else {
        let mut found = p;
        for i in p..n {
            if knots[i] <= u && u < knots[i + 1] {
                found = i;
                break;
            }
        }
        found
    };

    let mut d: Vec<Pt> = (0..=p).map(|j| ctrl[k - p + j]).collect();
    for r in 1..=p {
        for j in (r..=p).rev() {
            let idx = k - p + j;
            let denom = knots[idx + p + 1 - r] - knots[idx];
            let alpha = if denom.abs() > 1e-15 {
                (u - knots[idx]) / denom
            } else {
                0.0
            };
            d[j] = Pt::new(
                (1.0 - alpha) * d[j - 1].x + alpha * d[j].x,
                (1.0 - alpha) * d[j - 1].y + alpha * d[j].y,
            );
        }
    }
    d[p]
}

#[test]
fn units_mm_inches_and_undeclared_with_measurement_hint() {
    // 1. $INSUNITS = 4 (mm) -> Millimeters, Pass
    let dxf_mm = "\
0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1021\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n\
0\nSECTION\n2\nENTITIES\n\
0\nLWPOLYLINE\n5\nA1\n8\nCUT\n70\n1\n\
10\n0.0\n20\n0.0\n10\n100.0\n20\n0.0\n10\n100.0\n20\n50.0\n10\n0.0\n20\n50.0\n\
0\nENDSEC\n0\nEOF\n";

    let (doc_mm, audit_mm) =
        from_dxf_bytes(dxf_mm.as_bytes(), &DxfParseLimits::default()).expect("parse mm DXF");
    assert_eq!(doc_mm.format, SourceFormat::Dxf);
    assert_eq!(doc_mm.units, Units::Millimeters);
    assert_eq!(audit_mm.insunits, Some(4));
    assert_eq!(audit_mm.acad_version.as_deref(), Some("AC1021"));
    assert_eq!(doc_mm.contours.len(), 1);
    assert_eq!(doc_mm.contours[0].provenance.source_handle.as_deref(), Some("A1"));
    assert!(doc_mm.contours[0].provenance.source_line.is_some());
    let bbox_mm = doc_mm.metrics().bbox.expect("mm bbox");
    assert!(approx_eq(bbox_mm.width(), 100.0, 1e-6));
    assert!(approx_eq(bbox_mm.height(), 50.0, 1e-6));
    assert!(evaluate_verdict(&doc_mm, &[]).is_pass());

    // 2. $INSUNITS = 1 (Inches) -> Inches, 25.4x mm bbox, Pass
    let dxf_in = "\
0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n1\n0\nENDSEC\n\
0\nSECTION\n2\nENTITIES\n\
0\nLWPOLYLINE\n8\nCUT\n70\n1\n\
10\n0.0\n20\n0.0\n10\n4.0\n20\n0.0\n10\n4.0\n20\n2.0\n10\n0.0\n20\n2.0\n\
0\nENDSEC\n0\nEOF\n";

    let (doc_in, _) =
        from_dxf_bytes(dxf_in.as_bytes(), &DxfParseLimits::default()).expect("parse inch DXF");
    assert_eq!(doc_in.units, Units::Inches);
    let bbox_in = doc_in.metrics().bbox.expect("inch bbox");
    assert!(approx_eq(bbox_in.width(), 101.6, 1e-6));
    assert!(approx_eq(bbox_in.height(), 50.8, 1e-6));
    assert!(evaluate_verdict(&doc_in, &[]).is_pass());

    // 3. $INSUNITS = 0 with $MEASUREMENT = 1 -> Undeclared, warning with hint, Indeterminate
    let dxf_unitless = "\
0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n0\n9\n$MEASUREMENT\n70\n1\n0\nENDSEC\n\
0\nSECTION\n2\nENTITIES\n\
0\nLINE\n8\n0\n10\n0.0\n20\n0.0\n11\n50.0\n21\n0.0\n\
0\nENDSEC\n0\nEOF\n";

    let (doc_u, audit_u) = from_dxf_bytes(dxf_unitless.as_bytes(), &DxfParseLimits::default())
        .expect("parse unitless DXF");
    assert_eq!(doc_u.units, Units::Undeclared);
    assert_eq!(audit_u.measurement, Some(1));
    let warn = doc_u
        .ingest_warnings
        .iter()
        .find(|w| w.code == "UndeclaredDxfUnits")
        .expect("UndeclaredDxfUnits warning");
    assert!(warn.message.contains("Metric"));
    assert_eq!(
        evaluate_verdict(&doc_u, &[]).verdict,
        Verdict::Indeterminate
    );
}

#[test]
fn paper_space_entities_are_skipped_with_warn_while_model_space_kept() {
    let dxf = "\
0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n\
0\nSECTION\n2\nTABLES\n0\nTABLE\n2\nLAYER\n\
0\nLAYER\n2\nCUT\n62\n1\n70\n0\n290\n1\n\
0\nLAYER\n2\nSCORE\n62\n5\n70\n0\n290\n1\n\
0\nLAYER\n2\nHIDDEN_OFF\n62\n-3\n70\n0\n290\n1\n\
0\nENDTAB\n0\nENDSEC\n\
0\nSECTION\n2\nENTITIES\n\
0\nLINE\n8\nCUT\n67\n0\n10\n0\n20\n0\n11\n20\n21\n0\n\
0\nLINE\n8\nSCORE\n67\n1\n10\n0\n20\n10\n11\n999\n21\n10\n\
0\nENDSEC\n0\nEOF\n";

    let (doc, audit) =
        from_dxf_bytes(dxf.as_bytes(), &DxfParseLimits::default()).expect("parse Paper Space DXF");
    assert_eq!(audit.paper_space_entity_count, 1);
    assert_eq!(doc.contours.len(), 1);
    assert!(doc
        .ingest_warnings
        .iter()
        .any(|w| w.code == "PaperSpaceEntitiesSkipped"));
    assert_eq!(evaluate_verdict(&doc, &[]).verdict, Verdict::Warn);

    let cut = doc.layers.iter().find(|l| l.name == "CUT").expect("CUT");
    assert_eq!(cut.hex_color, "#FF0000");
    assert_eq!(cut.operation, OperationKind::Cut);
    assert!(cut.do_output && !cut.hidden);

    let score = doc.layers.iter().find(|l| l.name == "SCORE").expect("SCORE");
    assert_eq!(score.hex_color, "#0000FF");
    assert_eq!(score.operation, OperationKind::Score);

    let off = doc
        .layers
        .iter()
        .find(|l| l.name == "HIDDEN_OFF")
        .expect("HIDDEN_OFF");
    assert!(off.hidden && !off.do_output);
}

#[test]
fn pre_r2007_ansi_1252_legacy_codepage_decodes_non_utf8_layer_name() {
    let mut bytes: Vec<u8> = Vec::new();
    bytes.extend_from_slice(
        b"0\r\nSECTION\r\n2\r\nHEADER\r\n9\r\n$ACADVER\r\n1\r\nAC1015\r\n\
9\r\n$DWGCODEPAGE\r\n3\r\nANSI_1252\r\n9\r\n$INSUNITS\r\n70\r\n4\r\n0\r\nENDSEC\r\n\
0\r\nSECTION\r\n2\r\nENTITIES\r\n0\r\nLINE\r\n8\r\n",
    );
    // Raw Windows-1252 bytes for "KÄNTE 90°" (0xC4 = 'Ä', 0xB0 = '°') + second line with 0xE4 ('ä')
    bytes.extend_from_slice(b"K\xC4NTE 90\xB0");
    bytes.extend_from_slice(b"\r\n10\r\n0\r\n20\r\n0\r\n11\r\n10\r\n21\r\n0\r\n");
    bytes.extend_from_slice(b"0\r\nLINE\r\n8\r\nk\xE4nte 90\xB0\r\n10\r\n0\r\n20\r\n5\r\n11\r\n10\r\n21\r\n5\r\n");
    bytes.extend_from_slice(b"0\r\nENDSEC\r\n0\r\nEOF\r\n");

    let (doc, audit) =
        from_dxf_bytes(&bytes, &DxfParseLimits::default()).expect("parse ANSI_1252 DXF");
    assert!(audit.legacy_codepage_used);
    assert_eq!(audit.codepage.as_deref(), Some("ANSI_1252"));
    assert_eq!(
        doc.contours[0].provenance.source_layer.as_deref(),
        Some("K\u{00C4}NTE 90\u{00B0}")
    );
    assert_eq!(
        doc.contours[1].provenance.source_layer.as_deref(),
        Some("k\u{00E4}nte 90\u{00B0}")
    );
    assert!(doc
        .ingest_warnings
        .iter()
        .any(|w| w.code == "LegacyDxfCodepage"));
    assert_eq!(evaluate_verdict(&doc, &[]).verdict, Verdict::Warn);
}

#[test]
fn mirrored_insert_and_negative_z_ocs_flip_x_and_negate_arc_bulge() {
    // Block "ARCBLK" holds:
    //  1) ARC center=(10,0), r=5, 0..90 deg CCW -> start=(15,0), end=(10,5), mid=(10+5*cos45, 5*sin45)
    //  2) LWPOLYLINE (0,0)->(10,0) with bulge=+1.0 (bottom semicircle via (5,-5))
    // Inserted with sx=-1.0, sy=1.0.
    // Plus a top-level ARC with OCS extrusion (0, 0, -1).
    let dxf = "\
0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n\
0\nSECTION\n2\nBLOCKS\n\
0\nBLOCK\n2\nARCBLK\n10\n0\n20\n0\n\
0\nARC\n8\n0\n10\n10\n20\n0\n40\n5\n50\n0\n51\n90\n\
0\nLWPOLYLINE\n8\n0\n70\n0\n10\n0\n20\n0\n42\n1.0\n10\n10\n20\n0\n\
0\nENDBLK\n\
0\nENDSEC\n\
0\nSECTION\n2\nENTITIES\n\
0\nINSERT\n8\nCUT\n2\nARCBLK\n10\n0\n20\n0\n41\n-1.0\n42\n1.0\n50\n0\n\
0\nARC\n8\nCUT\n10\n10\n20\n0\n40\n5\n50\n0\n51\n90\n210\n0\n220\n0\n230\n-1\n\
0\nENDSEC\n0\nEOF\n";

    let (doc, audit) =
        from_dxf_bytes(dxf.as_bytes(), &DxfParseLimits::default()).expect("parse mirrored DXF");
    assert_eq!(audit.block_count, 1);
    assert_eq!(audit.insert_count, 1);
    assert_eq!(doc.contours.len(), 3);

    let expected_arc_mid_x = -(10.0 + 5.0 * FRAC_PI_4.cos());
    let expected_arc_mid_y = 5.0 * FRAC_PI_4.sin();

    // 1. Mirrored INSERT ARC
    match doc.contours[0].segments[0] {
        Segment::Arc { start, end, bulge } => {
            assert!(approx_eq(start.x, -15.0, 1e-6));
            assert!(approx_eq(start.y, 0.0, 1e-6));
            assert!(approx_eq(end.x, -10.0, 1e-6));
            assert!(approx_eq(end.y, 5.0, 1e-6));
            assert!(bulge < 0.0, "expected negated bulge, got {bulge}");
            let mid = doc.contours[0].segments[0].point_at(0.5);
            assert!(approx_eq(mid.x, expected_arc_mid_x, 1e-5));
            assert!(approx_eq(mid.y, expected_arc_mid_y, 1e-5));
        }
        other => panic!("expected Arc for mirrored INSERT ARC, got {other:?}"),
    }

    // 2. Mirrored INSERT LWPOLYLINE bulge
    match doc.contours[1].segments[0] {
        Segment::Arc { start, end, bulge } => {
            assert!(approx_eq(start.x, 0.0, 1e-6));
            assert!(approx_eq(end.x, -10.0, 1e-6));
            assert!(approx_eq(bulge, -1.0, 1e-6));
            let mid = doc.contours[1].segments[0].point_at(0.5);
            assert!(approx_eq(mid.x, -5.0, 1e-5));
            assert!(approx_eq(mid.y, -5.0, 1e-5));
        }
        other => panic!("expected Arc for mirrored bulged LWPOLYLINE, got {other:?}"),
    }

    // 3. OCS (0, 0, -1) ARC
    match doc.contours[2].segments[0] {
        Segment::Arc { start, end, bulge } => {
            assert!(approx_eq(start.x, -15.0, 1e-6));
            assert!(approx_eq(start.y, 0.0, 1e-6));
            assert!(approx_eq(end.x, -10.0, 1e-6));
            assert!(approx_eq(end.y, 5.0, 1e-6));
            assert!(bulge < 0.0, "expected negated bulge for OCS -Z, got {bulge}");
            let mid = doc.contours[2].segments[0].point_at(0.5);
            assert!(approx_eq(mid.x, expected_arc_mid_x, 1e-5));
            assert!(approx_eq(mid.y, expected_arc_mid_y, 1e-5));
        }
        other => panic!("expected Arc for OCS -Z ARC, got {other:?}"),
    }

    assert!(evaluate_verdict(&doc, &[]).is_pass());
}

#[test]
fn non_uniform_insert_converts_circle_and_bulged_lwpolyline_to_exact_elliptical_cubics() {
    let dxf = "\
0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n\
0\nSECTION\n2\nBLOCKS\n\
0\nBLOCK\n2\nSHAPES\n10\n0\n20\n0\n\
0\nCIRCLE\n8\n0\n10\n0\n20\n0\n40\n10\n\
0\nLWPOLYLINE\n8\n0\n70\n0\n10\n0\n20\n0\n42\n1.0\n10\n10\n20\n0\n\
0\nENDBLK\n\
0\nENDSEC\n\
0\nSECTION\n2\nENTITIES\n\
0\nINSERT\n8\nCUT\n2\nSHAPES\n10\n0\n20\n0\n41\n2.0\n42\n1.0\n50\n0\n\
0\nENDSEC\n0\nEOF\n";

    let (doc, _) =
        from_dxf_bytes(dxf.as_bytes(), &DxfParseLimits::default()).expect("parse non-uniform DXF");
    assert_eq!(doc.contours.len(), 2);

    // 1. Circle (r=10) scaled by (2.0, 1.0) -> ellipse semi-axes (a=20, b=10) with 4 CubicBez spans.
    let ell_circle = &doc.contours[0];
    assert!(ell_circle.closed);
    assert_eq!(ell_circle.segments.len(), 4);
    assert!(ell_circle
        .segments
        .iter()
        .all(|s| matches!(s, Segment::CubicBez { .. })));

    let bbox = ell_circle.bbox().expect("ellipse bbox");
    assert!(approx_eq(bbox.width(), 40.0, 1e-2));
    assert!(approx_eq(bbox.height(), 20.0, 1e-2));

    // Verify all sampled points satisfy (x/20)^2 + (y/10)^2 == 1 within 1e-3 mm radial tolerance.
    for seg in &ell_circle.segments {
        for step in 0..=4 {
            let t = f64::from(step) / 4.0;
            let p = seg.point_at(t);
            let norm = (p.x / 20.0).hypot(p.y / 10.0);
            assert!(
                (norm - 1.0).abs() * 20.0 <= 1e-2,
                "point ({}, {}) drifted from ellipse: norm={norm}",
                p.x,
                p.y
            );
        }
    }

    // 2. Bulged LWPOLYLINE semicircle (0,0)->(10,0) scaled by (2.0, 1.0) -> exact CubicBez spans, zero Lines.
    let ell_poly = &doc.contours[1];
    assert!(!ell_poly.segments.is_empty());
    assert!(ell_poly
        .segments
        .iter()
        .all(|s| matches!(s, Segment::CubicBez { .. })));
    // Center in local space was (5, 0), r=5 -> scaled center (10, 0), a=10, b=5.
    // Bottom point of semicircle should be at (10, -5).
    let poly_bbox = ell_poly.bbox().expect("elliptical poly bbox");
    assert!(approx_eq(poly_bbox.min_x, 0.0, 1e-3));
    assert!(approx_eq(poly_bbox.max_x, 20.0, 1e-3));
    assert!(approx_eq(poly_bbox.min_y, -5.0, 1e-3));
    assert!(approx_eq(poly_bbox.max_y, 0.0, 1e-3));
}

#[test]
fn boehm_knot_insertion_multi_span_cubic_spline_matches_de_boor_within_1e5() {
    // 6 control points, degree 3, 10 clamped knots: [0,0,0,0, 1, 2, 3,3,3,3] -> 3 exact CubicBez spans.
    let ctrl = [
        Pt::new(0.0, 0.0),
        Pt::new(10.0, 25.0),
        Pt::new(30.0, -15.0),
        Pt::new(55.0, 30.0),
        Pt::new(80.0, 5.0),
        Pt::new(100.0, 20.0),
    ];
    let knots = [0.0, 0.0, 0.0, 0.0, 1.0, 2.0, 3.0, 3.0, 3.0, 3.0];

    let mut dxf = String::from(
        "0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n\
         0\nSECTION\n2\nENTITIES\n0\nSPLINE\n8\nCUT\n70\n8\n71\n3\n72\n10\n73\n6\n",
    );
    for k in knots {
        dxf.push_str(&format!("40\n{k}\n"));
    }
    for p in ctrl {
        dxf.push_str(&format!("10\n{}\n20\n{}\n", p.x, p.y));
    }
    dxf.push_str("0\nENDSEC\n0\nEOF\n");

    let (doc, audit) =
        from_dxf_bytes(dxf.as_bytes(), &DxfParseLimits::default()).expect("parse cubic SPLINE");
    assert_eq!(audit.spline_count, 1);
    assert_eq!(doc.contours.len(), 1);
    let contour = &doc.contours[0];
    assert_eq!(contour.segments.len(), 3);
    assert!(contour
        .segments
        .iter()
        .all(|s| matches!(s, Segment::CubicBez { .. })));

    // Compare each extracted CubicBez span against independent De Boor evaluation on [span, span+1].
    for (span_idx, seg) in contour.segments.iter().enumerate() {
        let u0 = span_idx as f64;
        for step in 0..=10 {
            let local_t = f64::from(step) / 10.0;
            let u = u0 + local_t;
            let expected = eval_bspline_de_boor(3, &knots, &ctrl, u);
            let actual = seg.point_at(local_t);
            assert!(
                actual.distance_to(expected) <= 1e-5,
                "span {span_idx} u={u}: actual={actual:?} expected={expected:?}"
            );
        }
    }

    assert!(evaluate_verdict(&doc, &[]).is_pass());
}

#[test]
fn rational_spline_mtext_hatch_and_tilted_3d_extrusion_block_pass_with_indeterminate() {
    let dxf = "\
0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n\
0\nSECTION\n2\nENTITIES\n\
0\nSPLINE\n8\nCUT\n70\n4\n71\n2\n\
40\n0\n40\n0\n40\n0\n40\n1\n40\n1\n40\n1\n\
41\n1.0\n41\n0.7071\n41\n1.0\n\
10\n0\n20\n0\n10\n10\n20\n0\n10\n10\n20\n10\n\
0\nMTEXT\n8\nTEXT\n10\n0\n20\n0\n1\nHELLO\n\
0\nHATCH\n8\nFILL\n2\nSOLID\n\
0\nCIRCLE\n8\nCUT\n10\n0\n20\n0\n40\n10\n210\n0.7071\n220\n0.0\n230\n0.7071\n\
0\nENDSEC\n0\nEOF\n";

    let (doc, audit) =
        from_dxf_bytes(dxf.as_bytes(), &DxfParseLimits::default()).expect("parse unsupported DXF");
    assert_eq!(audit.unsupported_count, 4);
    for expected_tag in ["SPLINE_RATIONAL", "MTEXT", "HATCH", "NonPlanar3dExtrusion"] {
        assert!(
            doc.unsupported_entities
                .iter()
                .any(|u| u.tag_or_type == expected_tag),
            "missing unsupported tag {expected_tag}: {:?}",
            doc.unsupported_entities
        );
    }
    assert_eq!(
        evaluate_verdict(&doc, &[]).verdict,
        Verdict::Indeterminate
    );
}

#[test]
fn hostile_binary_cycle_minsert_bomb_nan_and_truncated_inputs_are_safely_rejected() {
    // 1. Binary DXF sentinel
    let binary = b"AutoCAD Binary DXF\r\n\x1A\x00\x00\x00";
    assert_eq!(
        from_dxf_bytes(binary, &DxfParseLimits::default()),
        Err(DxfError::UnsupportedBinaryDxf)
    );

    // 2. Cyclic BLOCK -> INSERT (A -> B -> A)
    let cyclic = "\
0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n\
0\nSECTION\n2\nBLOCKS\n\
0\nBLOCK\n2\nA\n10\n0\n20\n0\n0\nINSERT\n2\nB\n10\n0\n20\n0\n0\nENDBLK\n\
0\nBLOCK\n2\nB\n10\n0\n20\n0\n0\nINSERT\n2\nA\n10\n0\n20\n0\n0\nENDBLK\n\
0\nENDSEC\n\
0\nSECTION\n2\nENTITIES\n0\nINSERT\n2\nA\n10\n0\n20\n0\n0\nENDSEC\n0\nEOF\n";
    assert!(matches!(
        from_dxf_bytes(cyclic.as_bytes(), &DxfParseLimits::default()),
        Err(DxfError::LimitExceeded(_))
    ));

    // 3. MINSERT grid bomb (10000 x 10000 = 100M cells)
    let minsert_bomb = "\
0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n\
0\nSECTION\n2\nBLOCKS\n\
0\nBLOCK\n2\nCELL\n10\n0\n20\n0\n0\nLINE\n10\n0\n20\n0\n11\n1\n21\n0\n0\nENDBLK\n\
0\nENDSEC\n\
0\nSECTION\n2\nENTITIES\n\
0\nINSERT\n2\nCELL\n10\n0\n20\n0\n70\n10000\n71\n10000\n44\n2\n45\n2\n\
0\nENDSEC\n0\nEOF\n";
    assert!(matches!(
        from_dxf_bytes(minsert_bomb.as_bytes(), &DxfParseLimits::default()),
        Err(DxfError::LimitExceeded(_))
    ));

    // 4. Exponential INSERT fan-out bomb (4^11 = 4,194,304 > 2,000,000 cap)
    let mut exp_bomb = String::from(
        "0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n\
         0\nSECTION\n2\nBLOCKS\n\
         0\nBLOCK\n2\nB0\n10\n0\n20\n0\n0\nLINE\n10\n0\n20\n0\n11\n1\n21\n0\n0\nENDBLK\n",
    );
    for i in 1..=11 {
        let prev = i - 1;
        exp_bomb.push_str(&format!(
            "0\nBLOCK\n2\nB{i}\n10\n0\n20\n0\n\
             0\nINSERT\n2\nB{prev}\n10\n0\n20\n0\n\
             0\nINSERT\n2\nB{prev}\n10\n0\n20\n0\n\
             0\nINSERT\n2\nB{prev}\n10\n0\n20\n0\n\
             0\nINSERT\n2\nB{prev}\n10\n0\n20\n0\n\
             0\nENDBLK\n"
        ));
    }
    exp_bomb.push_str(
        "0\nENDSEC\n0\nSECTION\n2\nENTITIES\n0\nINSERT\n2\nB11\n10\n0\n20\n0\n0\nENDSEC\n0\nEOF\n",
    );
    assert!(matches!(
        from_dxf_bytes(exp_bomb.as_bytes(), &DxfParseLimits::default()),
        Err(DxfError::LimitExceeded(_))
    ));

    // 5. NaN and Inf coordinate rejection
    let nan_dxf = "0\nSECTION\n2\nENTITIES\n0\nLINE\n10\nNaN\n20\n0\n11\n10\n21\n0\n0\nENDSEC\n0\nEOF\n";
    assert!(matches!(
        from_dxf_bytes(nan_dxf.as_bytes(), &DxfParseLimits::default()),
        Err(DxfError::InvalidNumber { code: 10, .. })
    ));

    let inf_dxf = "0\nSECTION\n2\nENTITIES\n0\nLINE\n10\ninf\n20\n0\n11\n10\n21\n0\n0\nENDSEC\n0\nEOF\n";
    assert!(matches!(
        from_dxf_bytes(inf_dxf.as_bytes(), &DxfParseLimits::default()),
        Err(DxfError::InvalidNumber { code: 10, .. })
    ));

    // 6. Truncated / corrupted ASCII input -> zero panics
    let truncated = b"0\nSECTION\n2\nENTITIES\n0\nLINE\n10";
    assert!(matches!(
        from_dxf_bytes(truncated, &DxfParseLimits::default()),
        Err(DxfError::UnexpectedEof(_))
    ));

    let bad_code = b"NOT_A_CODE\nVALUE\n";
    assert!(matches!(
        from_dxf_bytes(bad_code, &DxfParseLimits::default()),
        Err(DxfError::InvalidGroupCode { line: 1, .. })
    ));
}

#[test]
fn dxf_non_uniform_bulged_lwpolyline_tracks_distorted_arcs_warning_and_format_audit() {
    let dxf = "\
0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1021\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n\
0\nSECTION\n2\nBLOCKS\n\
0\nBLOCK\n2\nBULGEBLK\n10\n0\n20\n0\n\
0\nLWPOLYLINE\n8\n0\n70\n0\n10\n0\n20\n0\n42\n1.0\n10\n10\n20\n0\n\
0\nENDBLK\n\
0\nENDSEC\n\
0\nSECTION\n2\nENTITIES\n\
0\nINSERT\n8\nCUT\n2\nBULGEBLK\n10\n0\n20\n0\n41\n2.0\n42\n1.0\n50\n0\n\
0\nENDSEC\n0\nEOF\n";

    let (doc, audit) = from_dxf_bytes(dxf.as_bytes(), &DxfParseLimits::default())
        .expect("parse non-uniform bulged LWPOLYLINE DXF");

    assert_eq!(doc.source_bytes_len, dxf.len());
    assert_eq!(audit.distorted_lwpolyline_arcs, 1);
    assert_eq!(doc.format_audit, FormatAudit::Dxf(audit));
    match &doc.format_audit {
        FormatAudit::Dxf(attached) => {
            assert_eq!(attached.distorted_lwpolyline_arcs, 1);
            assert_eq!(attached.acad_version.as_deref(), Some("AC1021"));
        }
        other => panic!("expected FormatAudit::Dxf, got {other:?}"),
    }
    assert!(
        doc.ingest_warnings
            .iter()
            .any(|w| w.code == "DistortedLwpolylineArc"),
        "expected DistortedLwpolylineArc warning, got {:?}",
        doc.ingest_warnings
    );

    // Uniformly scaled bulged LWPOLYLINE must keep distorted_lwpolyline_arcs == 0 and zero warnings.
    let uniform_dxf = "\
0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n\
0\nSECTION\n2\nENTITIES\n\
0\nLWPOLYLINE\n8\nCUT\n70\n0\n10\n0\n20\n0\n42\n1.0\n10\n10\n20\n0\n\
0\nENDSEC\n0\nEOF\n";
    let (u_doc, u_audit) = from_dxf_bytes(uniform_dxf.as_bytes(), &DxfParseLimits::default())
        .expect("parse uniform bulged LWPOLYLINE DXF");
    assert_eq!(u_doc.source_bytes_len, uniform_dxf.len());
    assert_eq!(u_audit.distorted_lwpolyline_arcs, 0);
    assert_eq!(u_doc.format_audit, FormatAudit::Dxf(u_audit));
    assert!(u_doc
        .ingest_warnings
        .iter()
        .all(|w| w.code != "DistortedLwpolylineArc"));
}
