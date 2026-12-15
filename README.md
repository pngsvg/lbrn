# lbrn / cutlint

`lbrn / cutlint` is a free, browser-based laser and CNC cut-file checker and viewer for LightBurn (`.lbrn`, `.lbrn2`), `.svg`, and ASCII `.dxf` files. The core libraries are written in safe Rust (with `forbid(unsafe_code)` enabled at compile time) and compiled to WebAssembly.

## Live Browser Tool and Privacy Promise

Open the live tool at [https://pngsvg.github.io/lbrn/](https://pngsvg.github.io/lbrn/).

All file parsing, geometry checks, unit scale calibration, HTML and JSON report downloads, and `.lbrn`/`.lbrn2` to `.svg` exports run locally inside your browser. Zero file bytes are uploaded to any server, and the page makes zero third-party network requests.

## Workspace Crates

| Path | Role |
| --- | --- |
| `crates/lbrn` | LightBurn `.lbrn` and `.lbrn2` XML parser, 2D CAM model, render pack builder, and millimeter `.svg` exporter. |
| `crates/cut-ir` | Canonical 2D cut-geometry representation (Lines, Bulge Arcs, Cubic Beziers), `.lbrn`/`.svg`/ASCII `.dxf` ingestion, and type-enforced `PassProof` verdict invariants. |
| `crates/cutlint` | Spatial `rstar`-indexed geometric preflight linter operating directly on exact `cut-ir` curves with calibrated tolerances and world-mm defect pins. |
| `crates/lbrn-wasm` | WebAssembly bindings exposing multi-format preflight, explicit user unit-scale override, zero-copy display lists, and `.lbrn`/`.lbrn2` to `.svg` export. |
| `web/` | Static, zero-CDN browser workbench with a Home landing page, a zero-CLS fixed Studio overlay, Drafting Paper Light/Dark themes, and offline report downloads. |

## What It Checks (Exact Calibrated Rules)

- **Truthful verdict engine (`PASS`, `WARN`, `FAIL`, `INDETERMINATE`):** Backed by a Rust `PassProof` type so files with missing physical units or unsupported items can never produce a false `PASS`.
- **Tiny gaps and open paths:** Detects near-closed gaps from `0.002 mm` to `1.0 mm` and open cut paths, including multi-segment loop stitching for ASCII DXF drawings.
- **Duplicate and partial overlaps:** Checks lines, circular bulge arcs, and cubic curves at a `0.025 mm` tolerance to catch stacked cut lines that would burn an edge twice.
- **Crossings and 3-tier self-intersection grading:** Ignores sub-`0.025 mm` curve noise, flags `0.025 mm` to `0.25 mm` sharp micro-kinks as `WARN`, flags loops and crossings `>= 0.25 mm` as `FAIL`, and excludes single-line `Score`/`Engrave` T-junctions.
- **Stray specks and zero-length dots:** Flags tiny contours (`<= 0.25 mm`), zero-length segments (`<= 0.0001 mm`), and deduplicates clustered defect pins within `0.05 mm`.
- **Unit calibration and local reports:** Provides explicit manual scale calibration (`mm`, `in`, `96 DPI`, `72 DPI`) for unitless `.svg` and `.dxf` files, plus offline `.html` and `.json` preflight report downloads.

## Supported Formats and Honest Boundaries

### Supported Inputs

- LightBurn `.lbrn` and `.lbrn2` files (viewing, preflight checks, and clean millimeter `.svg` export).
- `.svg` files (viewing, preflight checks, and explicit scale override when physical units are missing).
- ASCII `.dxf` files (viewing, preflight checks, spline decomposition, loop stitching, and explicit scale override when `$INSUNITS` is unset).

### What This Tool Does Not Do

- **Read-only verifier:** It inspects geometry and reports exact problem coordinates, and it does not edit, modify, or auto-repair your paths.
- **No machine CAM settings:** It does not calculate or validate laser power, cutting speed, material thickness, kerf compensation, bed size, or G-code.
- **ASCII DXF only:** Binary DXF files are rejected explicitly instead of being partially read.
- **No silent guessing on unsupported items:** 3D DXF entities, masks, hatches, and live text saved without vector outlines are flagged as `INDETERMINATE` rather than guessing missing fonts or flattening 3D shapes.
- **No raster analysis:** Embedded raster bitmaps are excluded from vector cut-path checks.

## Build, Test, and Rust Git Dependency

Run the Rust test suite and lint checks across the workspace:

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

Build the WebAssembly package for the browser viewer:

```bash
wasm-pack build crates/lbrn-wasm --target web
```

Crates in this repository keep `publish = false` and can be consumed directly from a Git release tag in your `Cargo.toml`:

```toml
[dependencies]
lbrn = { git = "https://github.com/pngsvg/lbrn", tag = "v0.2.1" }
cut-ir = { git = "https://github.com/pngsvg/lbrn", tag = "v0.2.1", features = ["lbrn", "svg", "dxf"] }
cutlint = { git = "https://github.com/pngsvg/lbrn", tag = "v0.2.1" }
```

## License

Dual-licensed under either of:

- MIT License ([LICENSE-MIT](LICENSE-MIT))
- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))

at your option.
