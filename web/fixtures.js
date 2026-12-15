// Pure ES module containing built-in sample fixtures (covering .lbrn2, .svg, .dxf and
// all 4 verdicts: FAIL, PASS, WARN, INDETERMINATE) plus 5th-grade plain-English copy
// and pure display/formatting helpers. Zero em-dashes and zero exclamation marks.

export const SAMPLE_FIXTURES = [
  {
    id: "demo-fail-lbrn2",
    label: "Demo File (.lbrn2 - Needs Fix)",
    filename: "workshop-demo.lbrn2",
    build: buildDemoPreflightLbrn2,
  },
  {
    id: "clean-coaster-lbrn2",
    label: "Clean Coaster (.lbrn2 - Ready)",
    filename: "clean-coaster.lbrn2",
    build: buildCleanCoasterLbrn2,
  },
  {
    id: "microkink-specks-svg",
    label: "Tiny Bend and Specks (.svg - Check)",
    filename: "microkink-and-specks.svg",
    build: buildMicroKinkSpecksSvg,
  },
  {
    id: "unitless-svg",
    label: "Missing Size (.svg - Unchecked)",
    filename: "unitless-drawing.svg",
    build: buildUnitlessDrawingSvg,
  },
  {
    id: "cad-bracket-dxf",
    label: "Metal Bracket (.dxf - Ready)",
    filename: "cad-bracket.dxf",
    build: buildCadBracketDxf,
  },
];

// 1. Demo file (.lbrn2 - FAIL) with tiny gap, self-crossing lines, and un-outlined text
export function buildDemoPreflightLbrn2() {
  return `<?xml version="1.0" encoding="UTF-8"?>
<LightBurnProject AppVersion="1.6.00" FormatVersion="1" MirrorX="False" MirrorY="False">
  <CutSetting type="Cut">
    <index Value="0"/>
    <name Value="Outer Profile"/>
    <speed Value="16"/>
    <maxPower Value="85"/>
    <numPasses Value="2"/>
    <kerf Value="0.12"/>
    <doOutput Value="1"/>
    <SubLayer type="Cut" index="0">
      <name Value="Clean Pass"/>
      <speed Value="45"/>
      <maxPower Value="30"/>
      <numPasses Value="1"/>
      <kerf Value="0.05"/>
    </SubLayer>
    <SubLayer type="Cut" index="1">
      <name Value="Through Cut"/>
      <speed Value="16"/>
      <maxPower Value="85"/>
      <numPasses Value="2"/>
      <kerf Value="0.12"/>
    </SubLayer>
  </CutSetting>
  <CutSetting type="Scan">
    <index Value="1"/>
    <name Value="Panel Engraving"/>
    <speed Value="220"/>
    <maxPower Value="35"/>
  </CutSetting>
  <CutSetting type="Cut">
    <index Value="2"/>
    <name Value="Disabled Layout"/>
    <speed Value="80"/>
    <doOutput Value="0"/>
  </CutSetting>
  <CutSetting type="Cut">
    <index Value="3"/>
    <name Value="Hidden Jig Holes"/>
    <speed Value="40"/>
    <maxPower Value="60"/>
    <hide Value="1"/>
  </CutSetting>
  <CutSetting type="Tool">
    <index Value="30"/>
    <name Value="Stock Boundary"/>
  </CutSetting>
  <Shape Type="Rect" CutIndex="30" W="190" H="126" Cr="0">
    <XForm>1 0 0 1 95 63</XForm>
  </Shape>
  <Shape Type="Rect" CutIndex="0" W="166" H="102" Cr="12">
    <XForm>1 0 0 1 95 63</XForm>
  </Shape>
  <Shape Type="Path" CutIndex="0">
    <XForm>1 0 0 1 28 38</XForm>
    <VertList>V0 24c0x0c0y38c1x0c1y10V30 50c0x46c0y50c1x14c1y50V60 24c0x60c0y10c1x60c1y38V30 0c0x14c0y0c1x46c1y0</VertList>
    <PrimList>B0 1B1 2B2 3B3 0</PrimList>
  </Shape>
  <Shape Type="Ellipse" CutIndex="0" Rx="11" Ry="11">
    <XForm>1 0 0 1 58 63</XForm>
  </Shape>
  <Shape Type="Path" CutIndex="0">
    <XForm>1 0 0 1 112 24</XForm>
    <VertList>V0 0V24 0V24 18V0 18V0 0.002</VertList>
    <PrimList>L0 1L1 2L2 3L3 4</PrimList>
  </Shape>
  <Shape Type="Path" CutIndex="0">
    <XForm>1 0 0 1 142 24</XForm>
    <VertList>V0 0V18 18V0 18V18 0</VertList>
    <PrimList>L0 1L2 3</PrimList>
  </Shape>
  <Shape Type="Polygon" CutIndex="2" W="24" H="24" N="6">
    <XForm>1 0 0 1 158 58</XForm>
  </Shape>
  <Shape Type="Text" CutIndex="1" Str="LBRN">
    <XForm>1 0 0 1 104 82</XForm>
    <BackupPath>
      <Shape Type="Group" CutIndex="1">
        <XForm>1 0 0 1 104 82</XForm>
        <Children>
          <Shape Type="Path" CutIndex="1">
            <XForm>1 0 0 1 0 0</XForm>
            <VertList>V0 18V0 0V11 0</VertList>
            <PrimList>L0 1L1 2</PrimList>
          </Shape>
          <Shape Type="Path" CutIndex="1">
            <XForm>1 0 0 1 16 0</XForm>
            <VertList>V0 0V0 18V10 18V10 9V0 9V11 9V11 0V0 0</VertList>
            <PrimList>L0 1L1 2L2 3L3 4L4 5L5 6L6 7</PrimList>
          </Shape>
          <Shape Type="Path" CutIndex="1">
            <XForm>1 0 0 1 33 0</XForm>
            <VertList>V0 0V0 18V10 18V10 9V0 9V11 0</VertList>
            <PrimList>L0 1L1 2L2 3L3 4L4 5</PrimList>
          </Shape>
          <Shape Type="Path" CutIndex="1">
            <XForm>1 0 0 1 50 0</XForm>
            <VertList>V0 0V0 18V11 0V11 18</VertList>
            <PrimList>L0 1L1 2L2 3</PrimList>
          </Shape>
        </Children>
      </Shape>
    </BackupPath>
  </Shape>
  <Shape Type="Text" CutIndex="2" Str="SERIAL #A-042 (NO BACKUP)">
    <XForm>1 0 0 1 104 104</XForm>
  </Shape>
  <Shape Type="Bitmap" CutIndex="1" W="28" H="20" Data="AAAA">
    <XForm>1 0 0 1 118 58</XForm>
  </Shape>
  <Shape Type="Ellipse" CutIndex="3" Rx="4" Ry="4">
    <XForm>1 0 0 1 24 24</XForm>
  </Shape>
  <Shape Type="Ellipse" CutIndex="3" Rx="4" Ry="4">
    <XForm>1 0 0 1 166 24</XForm>
  </Shape>
  <Shape Type="Ellipse" CutIndex="3" Rx="4" Ry="4">
    <XForm>1 0 0 1 24 102</XForm>
  </Shape>
  <Shape Type="Ellipse" CutIndex="3" Rx="4" Ry="4">
    <XForm>1 0 0 1 166 102</XForm>
  </Shape>
</LightBurnProject>`;
}

// 2. Clean Coaster (.lbrn2 - PASS): closed paths, engraving rings, and blank material frame
export function buildCleanCoasterLbrn2() {
  return `<?xml version="1.0" encoding="UTF-8"?>
<LightBurnProject AppVersion="1.6.00" FormatVersion="1" MirrorX="False" MirrorY="False">
  <CutSetting type="Cut">
    <index Value="0"/>
    <name Value="Coaster Cut"/>
    <speed Value="18"/>
    <maxPower Value="80"/>
    <numPasses Value="1"/>
    <kerf Value="0.15"/>
    <doOutput Value="1"/>
  </CutSetting>
  <CutSetting type="Scan">
    <index Value="1"/>
    <name Value="Inlay Border"/>
    <speed Value="240"/>
    <maxPower Value="30"/>
    <doOutput Value="1"/>
  </CutSetting>
  <CutSetting type="Tool">
    <index Value="30"/>
    <name Value="Blank Material"/>
  </CutSetting>
  <Shape Type="Rect" CutIndex="30" W="110" H="110" Cr="0">
    <XForm>1 0 0 1 55 55</XForm>
  </Shape>
  <Shape Type="Rect" CutIndex="0" W="96" H="96" Cr="14">
    <XForm>1 0 0 1 55 55</XForm>
  </Shape>
  <Shape Type="Ellipse" CutIndex="1" Rx="36" Ry="36">
    <XForm>1 0 0 1 55 55</XForm>
  </Shape>
  <Shape Type="Polygon" CutIndex="1" W="52" H="52" N="6">
    <XForm>1 0 0 1 55 55</XForm>
  </Shape>
  <Shape Type="Ellipse" CutIndex="1" Rx="14" Ry="14">
    <XForm>1 0 0 1 55 55</XForm>
  </Shape>
</LightBurnProject>`;
}

// 3. Tiny Bend and Specks (.svg - WARN): explicit mm units, ~0.093 mm micro-kink + two stray specks
export function buildMicroKinkSpecksSvg() {
  return `<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="80mm" height="80mm" viewBox="0 0 80 80">
  <path d="M 10 10 L 35 10 C 35.375 10.25 34.875 10.25 35.25 10 L 70 10 L 70 70 L 10 70 Z" fill="none" stroke="#000000" stroke-width="0.25"/>
  <circle cx="40" cy="40" r="14" fill="none" stroke="#0000FF" stroke-width="0.25"/>
  <rect x="20" y="20" width="0.12" height="0.12" fill="none" stroke="#FF0000" stroke-width="0.15"/>
  <rect x="61" y="59" width="0.10" height="0.10" fill="none" stroke="#FF0000" stroke-width="0.15"/>
</svg>`;
}

// 4. Missing Size (.svg - INDETERMINATE): clean shapes without saved mm/in units so manual scale picker upgrades to PASS
export function buildUnitlessDrawingSvg() {
  return `<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 120 80">
  <rect x="8" y="8" width="104" height="64" rx="6" fill="none" stroke="#000000" stroke-width="0.5"/>
  <circle cx="22" cy="22" r="4" fill="none" stroke="#FF0000" stroke-width="0.5"/>
  <circle cx="98" cy="22" r="4" fill="none" stroke="#FF0000" stroke-width="0.5"/>
  <circle cx="22" cy="58" r="4" fill="none" stroke="#FF0000" stroke-width="0.5"/>
  <circle cx="98" cy="58" r="4" fill="none" stroke="#FF0000" stroke-width="0.5"/>
  <circle cx="60" cy="40" r="14" fill="none" stroke="#0000FF" stroke-width="0.5"/>
</svg>`;
}

// 5. Metal Bracket (.dxf - PASS): $INSUNITS=4 (mm), closed LWPOLYLINE with 90-degree corner fillets + CIRCLE holes
export function buildCadBracketDxf() {
  const b = "0.41421356237309503";
  return [
    "0", "SECTION",
    "2", "HEADER",
    "9", "$INSUNITS",
    "70", "4",
    "0", "ENDSEC",
    "0", "SECTION",
    "2", "ENTITIES",
    "0", "LWPOLYLINE",
    "8", "OUTER_CUT",
    "90", "8",
    "70", "1",
    "10", "8.0", "20", "0.0", "42", "0.0",
    "10", "92.0", "20", "0.0", "42", b,
    "10", "100.0", "20", "8.0", "42", "0.0",
    "10", "100.0", "20", "52.0", "42", b,
    "10", "92.0", "20", "60.0", "42", "0.0",
    "10", "8.0", "20", "60.0", "42", b,
    "10", "0.0", "20", "52.0", "42", "0.0",
    "10", "0.0", "20", "8.0", "42", b,
    "0", "CIRCLE", "8", "MOUNT_HOLES", "10", "14.0", "20", "14.0", "40", "3.0",
    "0", "CIRCLE", "8", "MOUNT_HOLES", "10", "86.0", "20", "14.0", "40", "3.0",
    "0", "CIRCLE", "8", "MOUNT_HOLES", "10", "14.0", "20", "46.0", "40", "3.0",
    "0", "CIRCLE", "8", "MOUNT_HOLES", "10", "86.0", "20", "46.0", "40", "3.0",
    "0", "CIRCLE", "8", "CENTER_BORE", "10", "50.0", "20", "30.0", "40", "12.0",
    "0", "ENDSEC",
    "0", "EOF",
    "",
  ].join("\n");
}

// Plain-English Verdict Copy (5th-grade reading level, zero em-dashes, zero exclamation marks)

export const VERDICT_COPY = {
  FAIL: {
    headline: "Fix before cutting",
    code: "FAIL",
    kind: "fail",
  },
  WARN: {
    headline: "Worth a look",
    code: "WARN",
    kind: "warn",
  },
  INDETERMINATE: {
    headline: "Cannot fully check",
    code: "INDETERMINATE",
    kind: "indet",
  },
  PASS: {
    headline: "Ready to cut",
    code: "PASS",
    kind: "pass",
  },
};

export const GROUP_ORDER = [
  { id: "crossings", title: "Lines that cross or overlap" },
  { id: "gaps", title: "Gaps or open shapes" },
  { id: "kinks", title: "Tiny sharp bends" },
  { id: "unchecked", title: "Items that could not be checked" },
  { id: "units_specks", title: "Missing size and stray specks" },
];

export const DEFECT_INFO = {
  CrossingSegments: {
    group: "crossings",
    label: "Crossing cut lines",
    why: "Two cut lines cross over each other, which can burn corners or cut your part in two.",
    fix: "In LightBurn or Inkscape, move the lines apart or join the two shapes with Weld or Union.",
  },
  SelfIntersection: {
    group: "crossings",
    label: "Self-crossing loop",
    why: "One shape loops back across itself, so the cutter passes the same spot twice.",
    fix: "Open the Node Editor, zoom in on the loop, and drag or delete the extra point so the line stays smooth.",
  },
  DuplicateOverlap: {
    group: "crossings",
    label: "Double cut line",
    why: "Two lines sit right on top of each other, making the laser burn the same edge twice.",
    fix: "In LightBurn, click Edit > Delete Duplicates. In Illustrator or Inkscape, delete the extra copy.",
  },
  PartialOverlap: {
    group: "crossings",
    label: "Overlapping cut line",
    why: "Part of one line runs on top of another line and can over-burn that edge.",
    fix: "Move the shapes apart slightly or remove the shared line segment in your drawing editor.",
  },
  MicroGap: {
    group: "gaps",
    label: "Tiny gap",
    why: "Two line ends almost meet, leaving a small bridge so the piece may not pop out.",
    fix: "In LightBurn, select the shape and click Edit > Close Path, or snap the two end nodes together.",
  },
  OpenContour: {
    group: "gaps",
    label: "Open path",
    why: "The start and end of this shape do not meet, so it is not a closed cut loop.",
    fix: "Select the open line and join its ends with Edit > Auto-Join Selected Shapes or Close Path.",
  },
  MicroKink: {
    group: "kinks",
    label: "Tiny sharp bend (minor)",
    why: "Usually hidden by a laser beam, but it can snag a vinyl blade or break CNC offsets.",
    fix: "In Node Edit mode, remove the tiny folded point or run Optimize Selected Shapes.",
  },
  TinyStrayContour: {
    group: "units_specks",
    label: "Stray speck",
    why: "A tiny leftover dot from tracing can cause an unwanted burn mark on your material.",
    fix: "Zoom to the pin, select the tiny dot, and press Delete.",
  },
  ZeroLengthSegment: {
    group: "units_specks",
    label: "Zero-length dot",
    why: "A point with zero length can make the laser pause and leave a dark spot.",
    fix: "Delete the stray point or run Optimize Selected Shapes in LightBurn.",
  },
  MicroSegment: {
    group: "units_specks",
    label: "Very short line",
    why: "Many tiny segments in a row can slow down your cutter on curves.",
    fix: "Use Simplify or Optimize Selected Shapes to replace tiny steps with smooth curves.",
  },
  UndeclaredUnits: {
    group: "units_specks",
    label: "Missing file size",
    why: "This file does not say if its numbers are millimeters or inches, so the real cut size is unknown.",
    fix: "Pick a unit above to check now, or re-save the file from your editor with mm or inch size turned on.",
  },
  UnsupportedEntity: {
    group: "unchecked",
    label: "Unsupported item",
    why: "This item is not a plain 2D cut line and could not be checked.",
    fix: "Convert text, masks, hatches, or 3D objects into simple 2D paths before saving again.",
  },
  MissingBackupPath: {
    group: "unchecked",
    label: "Un-outlined text",
    why: "This text was saved without vector outlines, so its letters cannot be checked or cut reliably.",
    fix: "In LightBurn, select the text and click Edit > Convert to Path, then save your file again.",
  },
};

export function getDefectMeta(code) {
  if (code && DEFECT_INFO[code]) {
    return DEFECT_INFO[code];
  }
  const readable = code
    ? String(code).replace(/([a-z])([A-Z])/g, "$1 $2")
    : "Shape issue";
  return {
    group: "units_specks",
    label: readable,
    why: "This spot may cause a cut mistake on your machine.",
    fix: "Zoom to the pin and clean up the shape in your drawing editor.",
  };
}

export function buildCalmCountSummary(meta) {
  if (!meta) return "Opening local checker...";
  const vc = meta.verdict_counts || {};
  const failCount = Number(vc.fail || 0);
  const warnCount = Number(vc.warn || 0) + Number(vc.ingest_warnings || 0);
  const uncheckedCount =
    Number(vc.unsupported || 0) + (meta.units === "undeclared" ? 1 : 0);

  const parts = [];
  if (failCount > 0) parts.push(`${failCount} to fix`);
  if (warnCount > 0) parts.push(`${warnCount} to look at`);
  if (uncheckedCount > 0) parts.push(`${uncheckedCount} unchecked`);

  if (parts.length === 0) {
    return "0 to fix · 0 to look at · 0 unchecked";
  }
  return parts.join(" · ");
}

/**
 * Display-only contrast boost for very light or bright yellow strokes on light paper.
 * Never changes the underlying file data.
 */
export function resolveStrokeColor(hex, boostFaint) {
  if (typeof hex !== "string" || !hex.startsWith("#")) return "#1F1F1F";
  if (!boostFaint) return hex;

  let clean = hex.slice(1).trim();
  if (clean.length === 3) {
    clean = clean
      .split("")
      .map((c) => c + c)
      .join("");
  }
  if (clean.length !== 6) return hex;

  const r = parseInt(clean.slice(0, 2), 16);
  const g = parseInt(clean.slice(2, 4), 16);
  const b = parseInt(clean.slice(4, 6), 16);
  if (!Number.isFinite(r) || !Number.isFinite(g) || !Number.isFinite(b)) return hex;

  const lum = (0.2126 * r + 0.7152 * g + 0.0722 * b) / 255;
  if (lum <= 0.62) return hex;

  const factor = lum > 0.88 ? 0.42 : 0.62;
  const dr = Math.round(r * factor);
  const dg = Math.round(g * factor);
  const db = Math.round(b * factor);
  return `rgb(${dr}, ${dg}, ${db})`;
}

export function formatDisplayLength(mm, displayUnit = "mm") {
  if (!Number.isFinite(mm)) return "-";
  if (displayUnit === "in") {
    return `${(mm / 25.4).toFixed(2)} in`;
  }
  if (mm >= 1000) {
    return `${(mm / 1000).toFixed(2)} m`;
  }
  return `${mm.toFixed(1)} mm`;
}

export function formatDisplayExtent(mm, displayUnit = "mm") {
  if (!Number.isFinite(mm)) return "";
  if (displayUnit === "in") {
    const inches = mm / 25.4;
    const dec = inches < 0.01 ? 4 : 3;
    return `${inches.toFixed(dec)} in`;
  }
  const dec = mm < 0.05 ? 4 : 3;
  return `${mm.toFixed(dec)} mm`;
}

export function formatDisplayCoord(valMm, displayUnit = "mm", scalePxPerMm = 4) {
  if (!Number.isFinite(valMm)) return "0.0";
  const val = displayUnit === "in" ? valMm / 25.4 : valMm;
  const dec = scalePxPerMm >= 200 ? 4 : scalePxPerMm >= 20 ? 3 : displayUnit === "in" ? 2 : 1;
  return val.toFixed(dec);
}

export function computeAutoZoomWindowMm(pin) {
  if (pin && Number.isFinite(pin.extentMm) && pin.extentMm > 0) {
    return Math.min(15.0, Math.max(0.4, pin.extentMm * 8.0));
  }
  return pin && pin.code === "MicroGap" ? 1.0 : 10.0;
}

export function computeSheetBounds(bounds) {
  if (!bounds) {
    return { min_x: -10, min_y: -10, max_x: 170, max_y: 110 };
  }
  const w = Math.max(1, bounds.max_x - bounds.min_x);
  const h = Math.max(1, bounds.max_y - bounds.min_y);
  const pad = Math.min(20, Math.max(4, Math.max(w, h) * 0.06));
  return {
    min_x: bounds.min_x - pad,
    min_y: bounds.min_y - pad,
    max_x: bounds.max_x + pad,
    max_y: bounds.max_y + pad,
  };
}

export function chooseGridStepMm(scalePxPerMm, displayUnit = "mm", minPx = 12) {
  const safeMinPx = Math.max(8, minPx);
  if (displayUnit === "in") {
    const pxPerIn = scalePxPerMm * 25.4;
    const rawIn = safeMinPx / Math.max(1e-6, pxPerIn);
    const stepsIn = [0.001, 0.002, 0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1, 2, 5, 10, 20, 50];
    for (const s of stepsIn) {
      if (s >= rawIn) return s * 25.4;
    }
    return 50 * 25.4;
  }
  const rawMm = safeMinPx / Math.max(1e-6, scalePxPerMm);
  const stepsMm = [0.001, 0.002, 0.005, 0.01, 0.025, 0.05, 0.1, 0.2, 0.5, 1, 2, 5, 10, 20, 50, 100, 200, 500, 1000];
  for (const s of stepsMm) {
    if (s >= rawMm) return s;
  }
  return 1000;
}
