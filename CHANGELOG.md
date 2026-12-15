# Changelog

All notable changes to `lbrn / cutlint` are documented in this file.

## [0.2.1] - 2026-12-15

### Additive `cut-ir` API Additions (`crates/cut-ir`)
- Added `FormatAudit` (`None`, `Svg(SvgRawAudit)`, `Dxf(DxfRawAudit)`), `CutDocument.format_audit`, and `CutDocument.source_bytes_len` across SVG, DXF, and LightBurn ingestion (plus thin `from_lbrn_bytes` helper) while keeping existing return signatures unchanged.
- Added `LayerMeta.sublayer_kerfs_mm` and `LayerMeta::has_any_kerf()` to propagate finite non-zero LightBurn `<SubLayer>` kerf offsets without overwriting top-level `LayerMeta.kerf_mm`.
- Added `DxfRawAudit.distorted_lwpolyline_arcs` and a `DistortedLwpolylineArc` `IngestWarning` whenever a non-uniformly scaled DXF `LWPOLYLINE` arc bulge is converted to cubic Bezier curves.
- Exposed `ArcParams` and `compute_arc_params` publicly from `cut_ir` and `cut_ir::geom` for downstream bulge-arc math reuse.

## v0.2.0 - 2026-12-15

### Multi-Format Cut-IR Ingestion (`crates/cut-ir`)
- Added canonical 2D CAM intermediate representation with exact Lines, Bulge Arcs, and Cubic Beziers.
- Added hardened `.svg` ingestion (`usvg` / `svgtypes` / `roxmltree`) with unit preservation, missing-unit detection, and unsupported-item auditing.
- Added streaming, zero-extra-dependency ASCII `.dxf` reader with `$INSUNITS` detection, OCS Arbitrary Axis transforms, exact Boehm spline decomposition, and explicit Binary DXF rejection.
- Added type-enforced `PassProof` verdict evaluation (`PASS`, `WARN`, `FAIL`, `INDETERMINATE`) preventing false passes on missing units or unsupported items.

### Geometric Preflight Linter (`crates/cutlint`)
- Added `rstar`-indexed spatial defect scanner operating directly on exact `cut-ir` curves.
- Calibrated tolerances for micro-gaps (`0.002 mm` to `1.0 mm`), open paths with multi-segment DXF loop stitching, duplicate and partial overlaps (`0.025 mm`), stray specks (`<= 0.25 mm`), and zero-length segments (`<= 0.0001 mm`).
- Added 3-tier self-intersection grading (`MicroKink` warnings from `0.025 mm` to `0.25 mm`, `FAIL` at `>= 0.25 mm`), single-line `Score`/`Engrave` T-junction exclusion, `extent_mm` measurement reporting, and `0.05 mm` spatial pin deduplication.

### WebAssembly API and Browser Workbench (`crates/lbrn-wasm`, `web/`)
- Added `preflight_bytes` and `preflight_bytes_with_scale` (`mm`, `in`, `px96`, `pt72`, `auto`) with `unit_source` and `unit_override_label` metadata.
- Redesigned the static GitHub Pages app into a zero-CDN Home landing page and a zero-CLS fixed Studio overlay with browser Back-button history support.
- Added Light Paper and Neutral Charcoal Dark Room themes, high-contrast adaptive canvas cursors, triple-encoded defect pins, Liang-Barsky deep-zoom clipping, plain-English fix guidance, mobile snap bottom sheet, and offline `.html` / `.json` report export.

## v0.1.0 - 2026-06-01

- Initial release of `crates/lbrn` for parsing LightBurn `.lbrn` and `.lbrn2` XML files with admission limits and millimeter `.svg` export.
- Initial `crates/lbrn-wasm` zero-copy display-list bindings and browser Canvas 2D viewer with layer toggles and pan/zoom controls.
