#![cfg(feature = "svg")]

use cut_ir::{
    evaluate_verdict, from_svg_bytes, ContourState, FormatAudit, OperationKind, Segment,
    SourceFormat, SvgError, SvgParseLimits, Units, Verdict,
};

fn approx_eq(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol
}

#[test]
fn physical_mm_svg_normalizes_to_exact_mm_bbox_and_passes_verdict() {
    let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="50mm" viewBox="0 0 100 50">
        <rect id="outer_plate" x="0" y="0" width="100" height="50" fill="none" stroke="#FF0000" stroke-width="0.2"/>
    </svg>"##;

    let (doc, audit) = from_svg_bytes(svg, &SvgParseLimits::default()).expect("parse mm SVG");
    assert_eq!(doc.format, SourceFormat::Svg);
    assert_eq!(doc.units, Units::Millimeters);
    assert!(audit.has_physical_units);
    assert_eq!(audit.raw_path_count, 1);
    assert_eq!(doc.raw_path_count, 1);
    assert_eq!(doc.contours.len(), 1);
    assert!(doc.contours[0].closed);
    assert_eq!(doc.contours[0].state, ContourState::Closed);
    assert_eq!(
        doc.contours[0].provenance.source_handle.as_deref(),
        Some("outer_plate")
    );
    assert_eq!(doc.layers.len(), 1);
    assert_eq!(doc.layers[0].hex_color, "#FF0000");
    assert_eq!(doc.layers[0].operation, OperationKind::Cut);

    let metrics = doc.metrics();
    let bbox = metrics.bbox.expect("rect bbox");
    assert!(approx_eq(bbox.width(), 100.0, 1e-3), "width={}", bbox.width());
    assert!(approx_eq(bbox.height(), 50.0, 1e-3), "height={}", bbox.height());

    let report = evaluate_verdict(&doc, &[]);
    assert!(report.is_pass(), "expected Pass, got {:?}", report.verdict);
}

#[test]
fn imperial_inch_svg_scales_to_mm_and_passes_verdict() {
    let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="4in" height="2in" viewBox="0 0 4 2">
        <rect x="0" y="0" width="4" height="2" fill="none" stroke="#0000FF" stroke-width="0.01"/>
    </svg>"##;

    let (doc, audit) = from_svg_bytes(svg, &SvgParseLimits::default()).expect("parse inch SVG");
    assert_eq!(doc.units, Units::Inches);
    assert!(audit.has_physical_units);
    assert_eq!(doc.layers[0].hex_color, "#0000FF");
    assert_eq!(doc.layers[0].operation, OperationKind::Score);

    let bbox = doc.metrics().bbox.expect("inch rect bbox");
    assert!(approx_eq(bbox.width(), 101.6, 1e-3), "width={}", bbox.width());
    assert!(approx_eq(bbox.height(), 50.8, 1e-3), "height={}", bbox.height());

    let report = evaluate_verdict(&doc, &[]);
    assert!(report.is_pass());
}

#[test]
fn unitless_width_height_and_viewbox_only_are_undeclared_and_indeterminate() {
    let unitless_svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="50" viewBox="0 0 100 50">
        <rect x="0" y="0" width="100" height="50" fill="none" stroke="#000000"/>
    </svg>"##;

    let (doc1, audit1) =
        from_svg_bytes(unitless_svg, &SvgParseLimits::default()).expect("parse unitless SVG");
    assert_eq!(doc1.units, Units::Undeclared);
    assert!(!audit1.has_physical_units);
    assert!(doc1
        .ingest_warnings
        .iter()
        .any(|w| w.code == "UndeclaredSvgUnits"));
    assert_eq!(
        evaluate_verdict(&doc1, &[]).verdict,
        Verdict::Indeterminate
    );

    let viewbox_only_svg = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 50">
        <rect x="0" y="0" width="100" height="50" fill="none" stroke="#000000"/>
    </svg>"##;

    let (doc2, audit2) = from_svg_bytes(viewbox_only_svg, &SvgParseLimits::default())
        .expect("parse viewBox-only SVG");
    assert_eq!(doc2.units, Units::Undeclared);
    assert!(!audit2.has_physical_units);
    assert!(doc2
        .ingest_warnings
        .iter()
        .any(|w| w.code == "UndeclaredSvgUnits"));
    assert_eq!(
        evaluate_verdict(&doc2, &[]).verdict,
        Verdict::Indeterminate
    );
}

#[test]
fn exact_curves_preserved_without_polyline_explosion() {
    let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">
        <circle id="hole" cx="25" cy="25" r="10" fill="none" stroke="#FF0000"/>
        <path id="quad_curve" d="M 10 60 Q 50 90 90 60" fill="none" stroke="#0000FF"/>
        <path id="cubic_curve" d="M 10 80 C 30 95 70 65 90 80" fill="none" stroke="#000000"/>
    </svg>"##;

    let (doc, audit) = from_svg_bytes(svg, &SvgParseLimits::default()).expect("parse curves SVG");
    assert_eq!(audit.raw_path_count, 3);
    assert_eq!(doc.contours.len(), 3);

    // Circle -> 4 exact cubic Beziers (no polyline flattening).
    let circle = &doc.contours[0];
    assert!(circle.closed);
    assert_eq!(circle.segments.len(), 4);
    assert!(circle
        .segments
        .iter()
        .all(|seg| matches!(seg, Segment::CubicBez { .. })));
    let circle_bbox = circle.bbox().expect("circle bbox");
    assert!(approx_eq(circle_bbox.width(), 20.0, 1e-2));
    assert!(approx_eq(circle_bbox.height(), 20.0, 1e-2));

    // Quadratic Q -> exact degree-elevated single CubicBez.
    let quad = &doc.contours[1];
    assert!(!quad.closed);
    assert_eq!(quad.segments.len(), 1);
    match quad.segments[0] {
        Segment::CubicBez { p0, p1, p2, p3 } => {
            assert!(approx_eq(p0.x, 10.0, 1e-3));
            assert!(approx_eq(p0.y, 60.0, 1e-3));
            assert!(approx_eq(p3.x, 90.0, 1e-3));
            assert!(approx_eq(p3.y, 60.0, 1e-3));
            // Degree-elevated control points: p0 + 2/3*(q1 - p0) and p2 + 2/3*(q1 - p2)
            assert!(approx_eq(p1.x, 10.0 + (2.0 / 3.0) * 40.0, 1e-3));
            assert!(approx_eq(p1.y, 60.0 + (2.0 / 3.0) * 30.0, 1e-3));
            assert!(approx_eq(p2.x, 90.0 - (2.0 / 3.0) * 40.0, 1e-3));
            assert!(approx_eq(p2.y, 60.0 + (2.0 / 3.0) * 30.0, 1e-3));
            // Midpoint at t = 0.5 matches quadratic midpoint (50, 75).
            let mid = quad.segments[0].point_at(0.5);
            assert!(approx_eq(mid.x, 50.0, 1e-3));
            assert!(approx_eq(mid.y, 75.0, 1e-3));
        }
        other => panic!("expected CubicBez for degree-elevated QuadTo, got {other:?}"),
    }

    // Cubic C -> preserved directly as single CubicBez.
    let cubic = &doc.contours[2];
    assert_eq!(cubic.segments.len(), 1);
    assert!(matches!(cubic.segments[0], Segment::CubicBez { .. }));
}

#[test]
fn stage0_raw_audit_blocks_text_clip_mask_filter_and_image_with_indeterminate() {
    let cases: [(&str, &str); 5] = [
        (
            "text",
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="50mm" height="20mm" viewBox="0 0 50 20">
                <text x="5" y="15">UNOUTLINED</text>
            </svg>"##,
        ),
        (
            "clipPath",
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="50mm" height="20mm" viewBox="0 0 50 20">
                <defs><clipPath id="c"><rect x="0" y="0" width="20" height="20"/></clipPath></defs>
                <rect x="0" y="0" width="50" height="20" clip-path="url(#c)" stroke="#FF0000" fill="none"/>
            </svg>"##,
        ),
        (
            "mask",
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="50mm" height="20mm" viewBox="0 0 50 20">
                <defs><mask id="m"><rect x="0" y="0" width="20" height="20" fill="#FFFFFF"/></mask></defs>
                <rect x="0" y="0" width="50" height="20" mask="url(#m)" stroke="#FF0000" fill="none"/>
            </svg>"##,
        ),
        (
            "filter",
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="50mm" height="20mm" viewBox="0 0 50 20">
                <defs><filter id="f"><feGaussianBlur stdDeviation="1"/></filter></defs>
                <rect x="0" y="0" width="50" height="20" filter="url(#f)" stroke="#FF0000" fill="none"/>
            </svg>"##,
        ),
        (
            "image",
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="50mm" height="20mm" viewBox="0 0 50 20">
                <image href="data:image/png;base64,iVBORw0KGgo=" x="0" y="0" width="10" height="10"/>
            </svg>"##,
        ),
    ];

    for (expected_tag, xml) in cases {
        let (doc, audit) = from_svg_bytes(xml.as_bytes(), &SvgParseLimits::default())
            .unwrap_or_else(|e| panic!("failed to parse case {expected_tag}: {e}"));
        assert!(
            doc.unsupported_entities
                .iter()
                .any(|u| u.tag_or_type == expected_tag),
            "case {expected_tag} missing unsupported_entities entry: {:?}",
            doc.unsupported_entities
        );
        match expected_tag {
            "text" => assert_eq!(audit.text_count, 1),
            "clipPath" => assert!(audit.clip_path_count >= 1),
            "mask" => assert!(audit.mask_count >= 1),
            "filter" => assert!(audit.filter_count >= 1),
            "image" => assert_eq!(audit.image_count, 1),
            _ => unreachable!(),
        }
        assert_eq!(
            evaluate_verdict(&doc, &[]).verdict,
            Verdict::Indeterminate,
            "case {expected_tag} must never pass"
        );
    }
}

#[test]
fn non_blocking_warnings_evenodd_gradient_and_style_downgrade_to_warn() {
    let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="40mm" viewBox="0 0 60 40">
        <style>.cut { stroke: #FF0000; fill: none; }</style>
        <defs>
            <linearGradient id="grad">
                <stop offset="0%" stop-color="#000000"/>
                <stop offset="100%" stop-color="#FF0000"/>
            </linearGradient>
        </defs>
        <path class="cut" fill-rule="evenodd" d="M 0 0 L 60 0 L 60 40 L 0 40 Z M 10 10 L 50 10 L 50 30 L 10 30 Z"/>
    </svg>"##;

    let (doc, audit) = from_svg_bytes(svg, &SvgParseLimits::default()).expect("parse warn SVG");
    assert_eq!(audit.even_odd_count, 1);
    assert_eq!(audit.gradient_or_pattern_count, 1);
    assert_eq!(audit.style_tag_count, 1);
    assert!(doc.unsupported_entities.is_empty());
    assert!(doc
        .ingest_warnings
        .iter()
        .any(|w| w.code == "EvenOddFillRule"));
    assert!(doc
        .ingest_warnings
        .iter()
        .any(|w| w.code == "SvgGradientOrPattern"));
    assert!(doc
        .ingest_warnings
        .iter()
        .any(|w| w.code == "CssStyleClasses"));

    assert_eq!(evaluate_verdict(&doc, &[]).verdict, Verdict::Warn);
}

#[test]
fn raw_path_count_accurately_counts_5005_lines() {
    let mut svg = String::from(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">"##,
    );
    for i in 0_u32..5005 {
        let y = f64::from(i) * 0.01;
        svg.push_str(&format!(
            r##"<line x1="0" y1="{y:.2}" x2="10" y2="{y:.2}" stroke="#000000"/>"##
        ));
    }
    svg.push_str("</svg>");

    let (doc, audit) = from_svg_bytes(svg.as_bytes(), &SvgParseLimits::default())
        .expect("parse 5005 lines SVG");
    assert_eq!(audit.raw_path_count, 5005);
    assert_eq!(doc.raw_path_count, 5005);
    assert_eq!(doc.contours.len(), 5005);
}

#[test]
fn hostile_dtd_billion_laughs_is_rejected() {
    let dtd_svg = br##"<?xml version="1.0"?>
    <!DOCTYPE svg [
      <!ENTITY a "aaaaaaaaaa">
      <!ENTITY b "&a;&a;&a;&a;&a;&a;&a;&a;&a;&a;">
    ]>
    <svg xmlns="http://www.w3.org/2000/svg" width="10mm" height="10mm">&b;</svg>"##;

    let res = from_svg_bytes(dtd_svg, &SvgParseLimits::default());
    assert!(
        matches!(res, Err(SvgError::InvalidXml(_))),
        "expected InvalidXml for DTD bomb, got {res:?}"
    );
}

#[test]
fn hostile_deep_xml_nesting_exceeding_64_is_rejected() {
    let mut xml = String::from(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="10mm" height="10mm" viewBox="0 0 10 10">"##,
    );
    for _ in 0..70 {
        xml.push_str("<g>");
    }
    xml.push_str(r##"<rect width="5" height="5"/>"##);
    for _ in 0..70 {
        xml.push_str("</g>");
    }
    xml.push_str("</svg>");

    let res = from_svg_bytes(xml.as_bytes(), &SvgParseLimits::default());
    assert!(
        matches!(res, Err(SvgError::LimitExceeded(_))),
        "expected LimitExceeded for XML depth > 64, got {res:?}"
    );
}

#[test]
fn hostile_recursive_and_deep_use_chains_are_rejected_before_usvg() {
    // Direct cycle: a -> b -> a
    let cycle_svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="10mm" height="10mm" viewBox="0 0 10 10">
        <defs>
            <g id="a"><use href="#b"/></g>
            <g id="b"><use href="#a"/></g>
        </defs>
        <use href="#a"/>
    </svg>"##;

    let cycle_res = from_svg_bytes(cycle_svg, &SvgParseLimits::default());
    assert!(
        matches!(cycle_res, Err(SvgError::LimitExceeded(_))),
        "expected LimitExceeded for <use> cycle, got {cycle_res:?}"
    );

    // Deep chain: 18 nested <use> hops (> default cap 16)
    let mut deep_use = String::from(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="10mm" height="10mm" viewBox="0 0 10 10"><defs><g id="g0"><rect width="2" height="2"/></g>"##,
    );
    for i in 1..=17 {
        let prev = i - 1;
        deep_use.push_str(&format!(r##"<g id="g{i}"><use href="#g{prev}"/></g>"##));
    }
    deep_use.push_str(r##"</defs><use href="#g17"/></svg>"##);

    let deep_res = from_svg_bytes(deep_use.as_bytes(), &SvgParseLimits::default());
    assert!(
        matches!(deep_res, Err(SvgError::LimitExceeded(_))),
        "expected LimitExceeded for deep <use> chain, got {deep_res:?}"
    );

    // Exponential <use> fan-out bomb within depth <= 16 (4^8 = 65,536 > max_use_elements 10,000)
    let mut bomb_use = String::from(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="10mm" height="10mm" viewBox="0 0 10 10"><defs><g id="b0"><rect width="1" height="1"/></g>"##,
    );
    for i in 1..=8 {
        let prev = i - 1;
        bomb_use.push_str(&format!(
            r##"<g id="b{i}"><use href="#b{prev}"/><use href="#b{prev}"/><use href="#b{prev}"/><use href="#b{prev}"/></g>"##
        ));
    }
    bomb_use.push_str(r##"</defs><use href="#b8"/></svg>"##);

    let bomb_res = from_svg_bytes(bomb_use.as_bytes(), &SvgParseLimits::default());
    assert!(
        matches!(bomb_res, Err(SvgError::LimitExceeded(_))),
        "expected LimitExceeded for exponential <use> bomb, got {bomb_res:?}"
    );
}

#[test]
fn malformed_xml_and_non_svg_root_return_err_without_panicking() {
    let malformed = br##"<svg xmlns="http://www.w3.org/2000/svg"><rect width="10""##;
    assert!(matches!(
        from_svg_bytes(malformed, &SvgParseLimits::default()),
        Err(SvgError::InvalidXml(_))
    ));

    let wrong_root = br##"<html><body>not an svg</body></html>"##;
    assert!(matches!(
        from_svg_bytes(wrong_root, &SvgParseLimits::default()),
        Err(SvgError::InvalidSvg(_))
    ));

    let bad_utf8: &[u8] = &[0xFF, 0xFE, 0x00, 0x01];
    assert!(matches!(
        from_svg_bytes(bad_utf8, &SvgParseLimits::default()),
        Err(SvgError::InvalidUtf8(_))
    ));
}

#[test]
fn svg_document_attaches_source_bytes_len_and_format_audit() {
    let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="80mm" height="40mm" viewBox="0 0 80 40">
        <style>.cut { stroke: #FF0000; fill: none; }</style>
        <rect class="cut" x="0" y="0" width="80" height="40"/>
    </svg>"##;

    let (doc, audit) = from_svg_bytes(svg, &SvgParseLimits::default()).expect("parse SVG");
    assert_eq!(doc.source_bytes_len, svg.len());
    assert_eq!(doc.format_audit, FormatAudit::Svg(audit));
    match &doc.format_audit {
        FormatAudit::Svg(attached) => {
            assert_eq!(attached.raw_path_count, 1);
            assert_eq!(attached.style_tag_count, 1);
            assert!(attached.has_physical_units);
        }
        other => panic!("expected FormatAudit::Svg, got {other:?}"),
    }
}
