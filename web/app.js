// Main-thread controller for lbrn / cutlint:
// State 1 Home Landing Page + State 2 Zero-CLS Fixed Studio Overlay (position: fixed; inset: 0),
// browser Back-button history support, zero-copy WASM Web Worker preflight, explicit unit-scale
// calibrator, Canvas 2D Light-Paper / Neutral Charcoal Dark drafting sheet, Liang-Barsky deep-zoom
// clipping, triple-encoded pins, actionable plain-English guidance, local HTML report export,
// and Mobile snap bottom sheet.

import {
  SAMPLE_FIXTURES,
  VERDICT_COPY,
  GROUP_ORDER,
  getDefectMeta,
  buildCalmCountSummary,
  resolveStrokeColor,
  formatDisplayLength,
  formatDisplayExtent,
  formatDisplayCoord,
  computeAutoZoomWindowMm,
  computeSheetBounds,
  chooseGridStepMm,
} from "./fixtures.js";
import { buildPreflightHtmlReport } from "./report.js";

const OP_MOVE_TO = 0;
const OP_LINE_TO = 1;
const OP_CUBIC_TO = 2;
const OP_CLOSE_PATH = 3;

const FLAG_IS_TOOL_LAYER = 1 << 0;
const FLAG_IS_BITMAP = 1 << 1;
const FLAG_DO_OUTPUT_FALSE = 1 << 2;

const MAX_ZOOM_SCALE = 10000;
const MOBILE_BP = 768;
const PIN_HIT_RADIUS_PX = 22; // 44px diameter touch target

const canvas = document.getElementById("viewport");
const ctx = canvas.getContext("2d");

const ui = {
  homeView: document.getElementById("home-view"),
  btnHomeChoose: document.getElementById("btn-home-choose"),
  homeSampleButtons: document.getElementById("home-sample-buttons"),
  studioOverlay: document.getElementById("studio-overlay"),
  btnBackHome: document.getElementById("btn-back-home"),
  themeToggleButtons: Array.from(document.querySelectorAll('[data-theme-toggle="true"]')),

  fileName: document.getElementById("file-name"),
  fileFormat: document.getElementById("file-format"),
  fileDims: document.getElementById("file-dims"),
  sampleSelect: document.getElementById("sample-select"),
  mobileSampleSelect: document.getElementById("mobile-sample-select"),
  fileInput: document.getElementById("file-input"),
  btnOpenFile: document.getElementById("btn-open-file"),
  dropOverlay: document.getElementById("drop-overlay"),

  btnZoomOut: document.getElementById("btn-zoom-out"),
  btnZoomIn: document.getElementById("btn-zoom-in"),
  zoomReadout: document.getElementById("zoom-readout"),
  btnFitView: document.getElementById("btn-fit-view"),
  btnToggleGrid: document.getElementById("btn-toggle-grid"),
  btnTogglePins: document.getElementById("btn-toggle-pins"),
  btnMZoomIn: document.getElementById("btn-m-zoom-in"),
  btnMZoomOut: document.getElementById("btn-m-zoom-out"),
  btnMFit: document.getElementById("btn-m-fit"),

  cursorReadout: document.getElementById("cursor-readout"),
  btnUnitMm: document.getElementById("btn-unit-mm"),
  btnUnitIn: document.getElementById("btn-unit-in"),
  axisReadout: document.getElementById("axis-readout"),
  timingReadout: document.getElementById("timing-readout"),
  viewportToast: document.getElementById("viewport-toast"),
  errorOverlay: document.getElementById("viewport-error"),
  errorTitle: document.getElementById("viewport-error-title"),
  errorMessage: document.getElementById("viewport-error-message"),

  inspectorSheet: document.getElementById("inspector-sheet"),
  sheetHandle: document.getElementById("sheet-handle"),
  peekVerdictIcon: document.getElementById("peek-verdict-icon"),
  peekVerdictHeadline: document.getElementById("peek-verdict-headline"),
  peekVerdictCounts: document.getElementById("peek-verdict-counts"),
  btnPinPrev: document.getElementById("btn-pin-prev"),
  btnPinNext: document.getElementById("btn-pin-next"),

  tabPreflight: document.getElementById("tab-preflight"),
  tabJson: document.getElementById("tab-json"),
  panelPreflight: document.getElementById("panel-preflight"),
  panelJson: document.getElementById("panel-json"),

  verdictCard: document.getElementById("verdict-card"),
  verdictIcon: document.getElementById("verdict-icon"),
  verdictHeadline: document.getElementById("verdict-headline"),
  verdictBadge: document.getElementById("verdict-badge"),
  verdictCounts: document.getElementById("verdict-counts"),
  btnShowFirst: document.getElementById("btn-show-first"),

  calibratorBanner: document.getElementById("calibrator-banner"),
  calibratorText: document.getElementById("calibrator-text"),
  scaleButtons: Array.from(document.querySelectorAll(".scale-btn[data-scale-override]")),
  calibratorResetRow: document.getElementById("calibrator-reset-row"),
  btnResetScale: document.getElementById("btn-reset-scale"),

  findingsCount: document.getElementById("findings-count"),
  findingGroups: document.getElementById("finding-groups"),

  layerCountMeta: document.getElementById("layer-count-meta"),
  chkBoostFaint: document.getElementById("chk-boost-faint"),
  layerList: document.getElementById("layer-list"),
  totalActiveLen: document.getElementById("total-active-len"),
  totalNonOutputLen: document.getElementById("total-non-output-len"),

  btnDownloadReport: document.getElementById("btn-download-report"),
  btnExportSvg: document.getElementById("btn-export-svg"),
  exportNote: document.getElementById("export-note"),

  jsonMeta: document.getElementById("json-meta"),
  btnCopyJson: document.getElementById("btn-copy-json"),
  btnDownloadJson: document.getElementById("btn-download-json"),
  jsonOutput: document.getElementById("json-output"),
};

const state = {
  studioOpen: false,
  coords: null,
  ops: null,
  entitySpans: null,
  entityAabbs: null,
  meta: null,
  prettyJson: "{}",
  activeFilename: "workshop-demo.lbrn2",
  activeUnitOverride: "auto",
  wasmVersion: "",
  layerColors: new Map(),
  layerCodes: new Map(),
  visibleLayers: new Set(),
  yUp: true,
  displayUnit: "mm",
  showGrid: true,
  showPins: true,
  spaceHoldHidePins: false,
  boostFaint: false,
  pins: [],
  selectedPinId: null,
  rowElementByPinId: new Map(),
  lastCursorWorld: { x: 0, y: 0 },
  lastCheckedMs: 0,

  cssWidth: 1,
  cssHeight: 1,
  dpr: window.devicePixelRatio || 1,
  scale: 4,
  baseScale: 4,
  panX: 0,
  panY: 0,
  userMovedCamera: false,
  cameraAnim: null,
  rafId: null,
  needsRender: false,
  drawnEntities: 0,
  toastTimer: null,

  // Multi-touch / pointer pan and pinch state
  activePointers: new Map(),
  isPanning: false,
  didDrag: false,
  panStartX: 0,
  panStartY: 0,
  panOriginX: 0,
  panOriginY: 0,
  pinchStartDist: 0,
  pinchStartScale: 1,
  pinchWorldMid: null,

  // Mobile sheet snap state
  sheetSnap: "peek", // "peek" | "half" | "full"
  dragDepth: 0,
  palette: null,
  sheetBounds: null,
};

// ==========================================================================
// State 1 <-> State 2 Zero-CLS Fixed Studio Overlay and History Back Button
// ==========================================================================
function openStudio(options = { pushHistory: true }) {
  const pushHistory = options.pushHistory !== false;
  if (!state.studioOpen) {
    state.studioOpen = true;
    ui.studioOverlay.hidden = false;
    document.body.classList.add("studio-open");

    if (pushHistory && window.location.hash !== "#studio") {
      try {
        window.history.pushState({ studio: true }, "", "#studio");
      } catch {
        // Ignore restricted history environments
      }
    }

    // Measure canvas right after overlay becomes visible
    resizeCanvas();
    requestAnimationFrame(() => resizeCanvas());
  }
}

function closeStudio(options = { fromPopState: false }) {
  if (!state.studioOpen) return;
  const fromPopState = Boolean(options.fromPopState);

  state.studioOpen = false;
  state.spaceHoldHidePins = false;
  ui.studioOverlay.hidden = true;
  document.body.classList.remove("studio-open");

  if (!fromPopState && window.location.hash === "#studio") {
    try {
      if (window.history.state && window.history.state.studio) {
        window.history.back();
      } else {
        window.history.replaceState(
          null,
          "",
          window.location.pathname + window.location.search
        );
      }
    } catch {
      // Ignore restricted history environments
    }
  }
}

window.addEventListener("popstate", () => {
  if (state.studioOpen && window.location.hash !== "#studio") {
    closeStudio({ fromPopState: true });
  } else if (!state.studioOpen && window.location.hash === "#studio" && state.meta) {
    openStudio({ pushHistory: false });
  }
});

ui.btnBackHome.addEventListener("click", () => {
  closeStudio({ fromPopState: false });
});

// ==========================================================================
// Theme and Live CSS Token Reading (Synced Across Home and Studio)
// ==========================================================================
function readPaletteFromCss() {
  const cs = getComputedStyle(document.documentElement);
  const get = (v, fb) => (cs.getPropertyValue(v) || "").trim() || fb;
  const isDark = document.documentElement.dataset.theme === "dark";
  return {
    isDark,
    bench: get("--c-bench", isDark ? "#151515" : "#E9E9E9"),
    sheet: get("--c-sheet", isDark ? "#E6E6E6" : "#F8F8F8"),
    surface: get("--c-surface", isDark ? "#202020" : "#FFFFFF"),
    border: get("--c-border", isDark ? "#383838" : "#D7D7D7"),
    borderStrong: get("--c-border-strong", isDark ? "#717171" : "#868686"),
    text: get("--c-text", isDark ? "#EBEBEB" : "#1F1F1F"),
    accent: get("--c-accent", isDark ? "#87C3D1" : "#2A5762"),
    onAccent: get("--c-on-accent", isDark ? "#151515" : "#FFFFFF"),
    fail: get("--c-fail", isDark ? "#FF655A" : "#CB1E21"),
    warn: get("--c-warn", isDark ? "#F2B036" : "#B07015"),
    pass: get("--c-pass", isDark ? "#48CD8C" : "#0E8E59"),
    indet: get("--c-indet", isDark ? "#AC8FF8" : "#6F41C1"),
  };
}

function syncThemeUi() {
  const isDark = document.documentElement.dataset.theme === "dark";
  for (const btn of ui.themeToggleButtons) {
    const labelEl = btn.querySelector(".theme-toggle-label");
    const sunEl = btn.querySelector(".icon-theme-sun");
    const moonEl = btn.querySelector(".icon-theme-moon");
    if (labelEl) labelEl.textContent = isDark ? "Light Paper" : "Dark Room";
    if (sunEl) sunEl.toggleAttribute("hidden", !isDark);
    if (moonEl) moonEl.toggleAttribute("hidden", isDark);
    btn.setAttribute(
      "aria-label",
      isDark ? "Switch to Light Paper theme" : "Switch to Dark Room theme"
    );
  }
  state.palette = readPaletteFromCss();
  if (state.studioOpen) {
    scheduleRender();
  }
}

function toggleTheme() {
  const nextDark = document.documentElement.dataset.theme !== "dark";
  if (nextDark) {
    document.documentElement.dataset.theme = "dark";
  } else {
    delete document.documentElement.dataset.theme;
  }
  try {
    localStorage.setItem("lbrn_theme", nextDark ? "dark" : "light");
  } catch {
    // Ignore storage quota or privacy restrictions
  }
  syncThemeUi();
}

for (const btn of ui.themeToggleButtons) {
  btn.addEventListener("click", toggleTheme);
}

// ==========================================================================
// Inline SVG Silhouette Icons (Verdict and Triple-Encoded Symbols)
// ==========================================================================
function createSvgEl(tag, attrs = {}) {
  const el = document.createElementNS("http://www.w3.org/2000/svg", tag);
  for (const [k, v] of Object.entries(attrs)) {
    el.setAttribute(k, String(v));
  }
  return el;
}

function buildVerdictSvg(kind, size = 20) {
  const svg = createSvgEl("svg", {
    width: size,
    height: size,
    viewBox: "0 0 20 20",
    fill: "none",
    "aria-hidden": "true",
  });
  if (kind === "fail") {
    svg.appendChild(
      createSvgEl("polygon", {
        points: "6.5,2 13.5,2 18,6.5 18,13.5 13.5,18 6.5,18 2,13.5 2,6.5",
        fill: "currentColor",
      })
    );
    svg.appendChild(
      createSvgEl("path", {
        d: "M7 7l6 6M13 7l-6 6",
        stroke: "var(--c-surface)",
        "stroke-width": "2",
        "stroke-linecap": "round",
      })
    );
  } else if (kind === "warn") {
    svg.appendChild(
      createSvgEl("polygon", {
        points: "10,2 18.5,17 1.5,17",
        fill: "currentColor",
      })
    );
    svg.appendChild(
      createSvgEl("path", {
        d: "M10 7.2v4.6",
        stroke: "var(--c-surface)",
        "stroke-width": "2",
        "stroke-linecap": "round",
      })
    );
    svg.appendChild(
      createSvgEl("circle", {
        cx: "10",
        cy: "14.4",
        r: "1.1",
        fill: "var(--c-surface)",
      })
    );
  } else if (kind === "indet") {
    svg.appendChild(
      createSvgEl("polygon", {
        points: "10,1.5 18.5,10 10,18.5 1.5,10",
        fill: "currentColor",
      })
    );
    svg.appendChild(
      createSvgEl("path", {
        d: "M8.3 8.1a1.8 1.8 0 013.4.7c0 1.1-1.7 1.4-1.7 2.5",
        stroke: "var(--c-surface)",
        "stroke-width": "1.8",
        "stroke-linecap": "round",
        fill: "none",
      })
    );
    svg.appendChild(
      createSvgEl("circle", {
        cx: "10",
        cy: "14.1",
        r: "1",
        fill: "var(--c-surface)",
      })
    );
  } else {
    svg.appendChild(
      createSvgEl("circle", {
        cx: "10",
        cy: "10",
        r: "8",
        fill: "currentColor",
      })
    );
    svg.appendChild(
      createSvgEl("path", {
        d: "M6.5 10.2l2.3 2.3 4.7-5",
        stroke: "var(--c-surface)",
        "stroke-width": "2",
        "stroke-linecap": "round",
        "stroke-linejoin": "round",
      })
    );
  }
  return svg;
}

// ==========================================================================
// Notifications and Error Overlay
// ==========================================================================
function showToast(text) {
  ui.viewportToast.textContent = text;
  ui.viewportToast.classList.add("is-visible");
  if (state.toastTimer !== null) {
    clearTimeout(state.toastTimer);
  }
  state.toastTimer = setTimeout(() => {
    ui.viewportToast.classList.remove("is-visible");
    state.toastTimer = null;
  }, 2400);
}

function showError(title, message) {
  ui.errorTitle.textContent = title;
  ui.errorMessage.textContent = message;
  ui.errorOverlay.classList.add("is-visible");
}

function clearError() {
  ui.errorOverlay.classList.remove("is-visible");
  ui.errorMessage.textContent = "";
}

// ==========================================================================
// Coordinate and Camera Math (Mobile Bottom-Sheet Aware)
// ==========================================================================
function isMobileViewport() {
  return window.innerWidth < MOBILE_BP;
}

function getActiveSheetHeightPx() {
  if (!isMobileViewport()) return 0;
  const vh = window.innerHeight || state.cssHeight;
  if (state.sheetSnap === "full") return Math.round(vh * 0.88);
  if (state.sheetSnap === "half") return Math.round(vh * 0.5);
  return 96;
}

function getVisibleCanvasCenter() {
  const sheetH = getActiveSheetHeightPx();
  const availH = Math.max(120, state.cssHeight - sheetH);
  return {
    cx: state.cssWidth / 2,
    cy: availH / 2,
    availW: state.cssWidth,
    availH,
  };
}

function ySign() {
  return state.yUp ? -1 : 1;
}

function screenToWorld(sx, sy) {
  return {
    x: (sx - state.panX) / state.scale,
    y: ((sy - state.panY) / state.scale) * ySign(),
  };
}

function worldToScreen(wx, wy) {
  return {
    x: state.panX + wx * state.scale,
    y: state.panY + wy * ySign() * state.scale,
  };
}

function computeVisibleBounds() {
  const spans = state.entitySpans;
  const aabbs = state.entityAabbs;
  if (!spans || !aabbs || spans.length === 0) {
    const b = state.meta && state.meta.metrics ? state.meta.metrics.bounds : null;
    if (Array.isArray(b) && b.length === 4) {
      return { min_x: b[0], min_y: b[1], max_x: b[2], max_y: b[3] };
    }
    return null;
  }

  let minX = Infinity;
  let minY = Infinity;
  let maxX = -Infinity;
  let maxY = -Infinity;
  let found = false;

  const count = spans.length / 6;
  for (let i = 0; i < count; i += 1) {
    const layerIdx = spans[i * 6 + 1];
    if (!state.visibleLayers.has(layerIdx)) continue;
    const ab = i * 4;
    const x0 = aabbs[ab];
    const y0 = aabbs[ab + 1];
    const x1 = aabbs[ab + 2];
    const y1 = aabbs[ab + 3];
    if (x0 < minX) minX = x0;
    if (y0 < minY) minY = y0;
    if (x1 > maxX) maxX = x1;
    if (y1 > maxY) maxY = y1;
    found = true;
  }

  if (!found) {
    const b = state.meta && state.meta.metrics ? state.meta.metrics.bounds : null;
    if (Array.isArray(b) && b.length === 4) {
      return { min_x: b[0], min_y: b[1], max_x: b[2], max_y: b[3] };
    }
    return null;
  }

  return { min_x: minX, min_y: minY, max_x: maxX, max_y: maxY };
}

function fitViewToBounds() {
  state.cameraAnim = null;
  const docBounds = computeVisibleBounds();
  const sheet = computeSheetBounds(docBounds);
  const { cx: viewCx, cy: viewCy, availW, availH } = getVisibleCanvasCenter();

  const pad = isMobileViewport() ? 24 : 52;
  const fitW = Math.max(80, availW - pad * 2);
  const fitH = Math.max(80, availH - pad * 2);

  const w = Math.max(1, sheet.max_x - sheet.min_x);
  const h = Math.max(1, sheet.max_y - sheet.min_y);
  const fitScale = Math.min(fitW / w, fitH / h);

  state.scale = fitScale;
  state.baseScale = fitScale;

  const worldCx = (sheet.min_x + sheet.max_x) / 2;
  const worldCy = (sheet.min_y + sheet.max_y) / 2;
  state.panX = viewCx - worldCx * state.scale;
  state.panY = viewCy - worldCy * ySign() * state.scale;

  updateZoomReadout();
}

function zoomByFactor(factor) {
  state.cameraAnim = null;
  const { cx, cy } = getVisibleCanvasCenter();
  const before = screenToWorld(cx, cy);
  const nextScale = Math.min(MAX_ZOOM_SCALE, Math.max(0.05, state.scale * factor));
  state.userMovedCamera = true;
  state.scale = nextScale;
  state.panX = cx - before.x * state.scale;
  state.panY = cy - before.y * ySign() * state.scale;
  updateZoomReadout();
  scheduleRender();
}

function focusCameraOnPin(pin) {
  if (!pin || !Array.isArray(pin.coord)) return;
  const [wx, wy] = pin.coord;
  if (!Number.isFinite(wx) || !Number.isFinite(wy)) return;

  const targetWindowMm = computeAutoZoomWindowMm(pin);
  const { cx: viewCx, cy: viewCy, availW, availH } = getVisibleCanvasCenter();
  const minViewportDim = Math.max(120, Math.min(availW, availH));
  const targetScale = Math.min(
    MAX_ZOOM_SCALE,
    Math.max(state.baseScale * 1.5, minViewportDim / targetWindowMm)
  );
  const targetPanX = viewCx - wx * targetScale;
  const targetPanY = viewCy - wy * ySign() * targetScale;

  state.userMovedCamera = true;
  const prefersReduced =
    typeof window.matchMedia === "function" &&
    window.matchMedia("(prefers-reduced-motion: reduce)").matches;

  if (prefersReduced) {
    state.cameraAnim = null;
    state.scale = targetScale;
    state.panX = targetPanX;
    state.panY = targetPanY;
    updateZoomReadout();
    scheduleRender();
    return;
  }

  state.cameraAnim = {
    startTime: performance.now(),
    durationMs: 200,
    fromScale: state.scale,
    toScale: targetScale,
    fromPanX: state.panX,
    toPanX: targetPanX,
    fromPanY: state.panY,
    toPanY: targetPanY,
  };
  scheduleRender();
}

function updateZoomReadout() {
  const pct = Math.round((state.scale / Math.max(1e-6, state.baseScale)) * 100);
  ui.zoomReadout.textContent = `${pct.toLocaleString()}%`;
}

function updateCursorReadout() {
  const { x, y } = state.lastCursorWorld;
  const fx = formatDisplayCoord(x, state.displayUnit, state.scale);
  const fy = formatDisplayCoord(y, state.displayUnit, state.scale);
  ui.cursorReadout.textContent = `X ${fx} · Y ${fy} ${state.displayUnit}`;
}

function scheduleRender() {
  state.needsRender = true;
  if (state.rafId === null) {
    state.rafId = requestAnimationFrame(renderFrame);
  }
}

// ==========================================================================
// Canvas 2D Drafting Renderer (Framed Sheet, Dynamic Grid, Liang-Barsky, Triple-Encoded Pins)
// ==========================================================================
function clipLineToBox(x0, y0, x1, y1, minX, minY, maxX, maxY) {
  let t0 = 0;
  let t1 = 1;
  const dx = x1 - x0;
  const dy = y1 - y0;
  const checks = [
    [-dx, x0 - minX],
    [dx, maxX - x0],
    [-dy, y0 - minY],
    [dy, maxY - y0],
  ];
  for (let i = 0; i < 4; i += 1) {
    const p = checks[i][0];
    const q = checks[i][1];
    if (p === 0) {
      if (q < 0) return null;
    } else {
      const r = q / p;
      if (p < 0) {
        if (r > t1) return null;
        if (r > t0) t0 = r;
      } else {
        if (r < t0) return null;
        if (r < t1) t1 = r;
      }
    }
  }
  return [x0 + t0 * dx, y0 + t0 * dy, x0 + t1 * dx, y0 + t1 * dy];
}

function isWorldPointOnSheet(wx, wy) {
  const sheet = state.sheetBounds;
  if (!sheet) return false;
  return (
    wx >= sheet.min_x &&
    wx <= sheet.max_x &&
    wy >= sheet.min_y &&
    wy <= sheet.max_y
  );
}

function drawDraftingSheetAndGrid(pal) {
  const docBounds = computeVisibleBounds();
  const sheet = computeSheetBounds(docBounds);
  state.sheetBounds = sheet;
  const tl = worldToScreen(sheet.min_x, state.yUp ? sheet.max_y : sheet.min_y);
  const br = worldToScreen(sheet.max_x, state.yUp ? sheet.min_y : sheet.max_y);

  const sx = Math.min(tl.x, br.x);
  const sy = Math.min(tl.y, br.y);
  const sw = Math.abs(br.x - tl.x);
  const sh = Math.abs(br.y - tl.y);

  const visX = Math.max(-2, sx);
  const visY = Math.max(-2, sy);
  const visR = Math.min(state.cssWidth + 2, sx + sw);
  const visB = Math.min(state.cssHeight + 2, sy + sh);
  const visW = Math.max(0, visR - visX);
  const visH = Math.max(0, visB - visY);

  ctx.save();
  ctx.setTransform(state.dpr, 0, 0, state.dpr, 0, 0);

  if (visW > 0 && visH > 0) {
    ctx.fillStyle = pal.sheet;
    ctx.fillRect(visX, visY, visW, visH);

    ctx.save();
    ctx.beginPath();
    ctx.rect(visX, visY, visW, visH);
    ctx.clip();

    if (state.showGrid) {
      const step = chooseGridStepMm(state.scale, state.displayUnit, 14);
      const majorStep = step * 5;
      const sign = ySign();

      const pTL = screenToWorld(visX, visY);
      const pBR = screenToWorld(visR, visB);
      const minX = Math.max(sheet.min_x, Math.min(pTL.x, pBR.x));
      const maxX = Math.min(sheet.max_x, Math.max(pTL.x, pBR.x));
      const minY = Math.max(sheet.min_y, Math.min(pTL.y, pBR.y));
      const maxY = Math.min(sheet.max_y, Math.max(pTL.y, pBR.y));

      const startX = Math.floor(minX / step) * step;
      const endX = Math.ceil(maxX / step) * step;
      const startY = Math.floor(minY / step) * step;
      const endY = Math.ceil(maxY / step) * step;

      const minorStroke = pal.isDark ? "rgba(0, 0, 0, 0.065)" : "rgba(0, 0, 0, 0.055)";
      const majorStroke = pal.isDark ? "rgba(0, 0, 0, 0.14)" : "rgba(0, 0, 0, 0.12)";

      ctx.lineWidth = 1;
      ctx.setLineDash([]);

      for (let x = startX; x <= endX + step * 0.1; x += step) {
        const px = Math.round(state.panX + x * state.scale) + 0.5;
        const rem = Math.abs(x / majorStep - Math.round(x / majorStep));
        ctx.strokeStyle = rem < 1e-4 ? majorStroke : minorStroke;
        ctx.beginPath();
        ctx.moveTo(px, visY);
        ctx.lineTo(px, visB);
        ctx.stroke();
      }

      for (let y = startY; y <= endY + step * 0.1; y += step) {
        const py = Math.round(state.panY + y * sign * state.scale) + 0.5;
        const rem = Math.abs(y / majorStep - Math.round(y / majorStep));
        ctx.strokeStyle = rem < 1e-4 ? majorStroke : minorStroke;
        ctx.beginPath();
        ctx.moveTo(visX, py);
        ctx.lineTo(visR, py);
        ctx.stroke();
      }
    }

    const ox = Math.round(state.panX) + 0.5;
    const oy = Math.round(state.panY) + 0.5;
    if (ox >= visX - 16 && ox <= visR + 16 && oy >= visY - 16 && oy <= visB + 16) {
      ctx.strokeStyle = "rgba(42, 87, 98, 0.42)";
      ctx.lineWidth = 1;
      ctx.beginPath();
      ctx.moveTo(ox - 10, oy);
      ctx.lineTo(ox + 10, oy);
      ctx.moveTo(ox, oy - 10);
      ctx.lineTo(ox, oy + 10);
      ctx.stroke();

      ctx.fillStyle = "rgba(31, 31, 31, 0.56)";
      ctx.font = "500 10.5px ui-monospace, SFMono-Regular, Menlo, monospace";
      ctx.fillText("0,0", ox + 5, state.yUp ? oy - 4 : oy + 12);
    }

    ctx.restore();

    ctx.strokeStyle = pal.isDark ? "rgba(255, 255, 255, 0.16)" : "rgba(0, 0, 0, 0.18)";
    ctx.lineWidth = 1;
    ctx.strokeRect(
      Math.round(sx) + 0.5,
      Math.round(sy) + 0.5,
      Math.round(sw),
      Math.round(sh)
    );
  }

  ctx.restore();
}

function drawSceneGeometry() {
  const coords = state.coords;
  const ops = state.ops;
  const spans = state.entitySpans;
  const aabbs = state.entityAabbs;

  if (!coords || !ops || !spans || !aabbs || spans.length === 0) {
    state.drawnEntities = 0;
    return;
  }

  const sign = ySign();
  const pTL = screenToWorld(0, 0);
  const pBR = screenToWorld(state.cssWidth, state.cssHeight);
  const viewMinX = Math.min(pTL.x, pBR.x);
  const viewMaxX = Math.max(pTL.x, pBR.x);
  const viewMinY = Math.min(pTL.y, pBR.y);
  const viewMaxY = Math.max(pTL.y, pBR.y);

  const entityCount = spans.length / 6;
  const hairline = 1.4 / state.scale;
  const dashPattern = [6 / state.scale, 4 / state.scale];
  const deepZoomClip = state.scale > 40;
  const clipPad = deepZoomClip ? 16 / state.scale : 0;
  const cMinX = viewMinX - clipPad;
  const cMaxX = viewMaxX + clipPad;
  const cMinY = viewMinY - clipPad;
  const cMaxY = viewMaxY + clipPad;

  ctx.save();
  ctx.setTransform(
    state.dpr * state.scale,
    0,
    0,
    state.dpr * state.scale * sign,
    state.dpr * state.panX,
    state.dpr * state.panY
  );
  ctx.lineWidth = hairline;
  ctx.lineCap = "round";
  ctx.lineJoin = "round";

  let drawn = 0;
  let activeStyleKey = "";

  for (let i = 0; i < entityCount; i += 1) {
    const sp = i * 6;
    const layerIdx = spans[sp + 1];
    if (!state.visibleLayers.has(layerIdx)) continue;

    const ab = i * 4;
    if (
      aabbs[ab + 2] < viewMinX ||
      aabbs[ab] > viewMaxX ||
      aabbs[ab + 3] < viewMinY ||
      aabbs[ab + 1] > viewMaxY
    ) {
      continue;
    }

    const opStart = spans[sp + 2];
    const opLen = spans[sp + 3];
    let cIdx = spans[sp + 4];
    const flags = spans[sp + 5];

    const isDashed = (flags & (FLAG_IS_TOOL_LAYER | FLAG_IS_BITMAP)) !== 0;
    const isDisabled = (flags & FLAG_DO_OUTPUT_FALSE) !== 0;
    const styleKey = `${layerIdx}|${isDashed ? 1 : 0}|${isDisabled ? 1 : 0}|${state.boostFaint ? 1 : 0}`;

    if (styleKey !== activeStyleKey) {
      if (drawn > 0 && activeStyleKey !== "") {
        ctx.stroke();
      }
      const rawHex = state.layerColors.get(layerIdx) || "#1F1F1F";
      ctx.strokeStyle = resolveStrokeColor(rawHex, state.boostFaint);
      ctx.globalAlpha = isDisabled ? 0.45 : 1.0;
      ctx.setLineDash(isDashed ? dashPattern : []);
      ctx.beginPath();
      activeStyleKey = styleKey;
    }

    const opEnd = opStart + opLen;
    if (!deepZoomClip) {
      for (let o = opStart; o < opEnd; o += 1) {
        const op = ops[o];
        if (op === OP_MOVE_TO) {
          ctx.moveTo(coords[cIdx], coords[cIdx + 1]);
          cIdx += 2;
        } else if (op === OP_LINE_TO) {
          ctx.lineTo(coords[cIdx], coords[cIdx + 1]);
          cIdx += 2;
        } else if (op === OP_CUBIC_TO) {
          ctx.bezierCurveTo(
            coords[cIdx],
            coords[cIdx + 1],
            coords[cIdx + 2],
            coords[cIdx + 3],
            coords[cIdx + 4],
            coords[cIdx + 5]
          );
          cIdx += 6;
        } else if (op === OP_CLOSE_PATH) {
          ctx.closePath();
        }
      }
    } else {
      let curX = 0;
      let curY = 0;
      let subStartX = 0;
      let subStartY = 0;
      let hasPen = false;
      let penX = NaN;
      let penY = NaN;

      for (let o = opStart; o < opEnd; o += 1) {
        const op = ops[o];
        if (op === OP_MOVE_TO) {
          curX = coords[cIdx];
          curY = coords[cIdx + 1];
          subStartX = curX;
          subStartY = curY;
          hasPen = true;
          cIdx += 2;
        } else if (op === OP_LINE_TO || op === OP_CLOSE_PATH) {
          const nx = op === OP_LINE_TO ? coords[cIdx] : subStartX;
          const ny = op === OP_LINE_TO ? coords[cIdx + 1] : subStartY;
          if (op === OP_LINE_TO) cIdx += 2;
          if (hasPen) {
            const clipped = clipLineToBox(curX, curY, nx, ny, cMinX, cMinY, cMaxX, cMaxY);
            if (clipped !== null) {
              if (penX !== clipped[0] || penY !== clipped[1]) {
                ctx.moveTo(clipped[0], clipped[1]);
              }
              ctx.lineTo(clipped[2], clipped[3]);
              penX = clipped[2];
              penY = clipped[3];
            }
          }
          curX = nx;
          curY = ny;
        } else if (op === OP_CUBIC_TO) {
          const x1 = coords[cIdx];
          const y1 = coords[cIdx + 1];
          const x2 = coords[cIdx + 2];
          const y2 = coords[cIdx + 3];
          const x3 = coords[cIdx + 4];
          const y3 = coords[cIdx + 5];
          cIdx += 6;
          if (hasPen) {
            const minX = Math.min(curX, x1, x2, x3);
            const maxX = Math.max(curX, x1, x2, x3);
            const minY = Math.min(curY, y1, y2, y3);
            const maxY = Math.max(curY, y1, y2, y3);
            if (!(maxX < cMinX || minX > cMaxX || maxY < cMinY || minY > cMaxY)) {
              if (penX !== curX || penY !== curY) {
                ctx.moveTo(curX, curY);
              }
              ctx.bezierCurveTo(x1, y1, x2, y2, x3, y3);
              penX = x3;
              penY = y3;
            }
          }
          curX = x3;
          curY = y3;
        }
      }
    }

    drawn += 1;
  }

  if (drawn > 0 && activeStyleKey !== "") {
    ctx.stroke();
  }

  ctx.restore();
  state.drawnEntities = drawn;
}

function traceOctagon(cx, cy, r) {
  const k = r * 0.41421356237;
  ctx.beginPath();
  ctx.moveTo(cx - k, cy - r);
  ctx.lineTo(cx + k, cy - r);
  ctx.lineTo(cx + r, cy - k);
  ctx.lineTo(cx + r, cy + k);
  ctx.lineTo(cx + k, cy + r);
  ctx.lineTo(cx - k, cy + r);
  ctx.lineTo(cx - r, cy + k);
  ctx.lineTo(cx - r, cy - k);
  ctx.closePath();
}

function traceTriangle(cx, cy, r) {
  const h = r * 1.05;
  ctx.beginPath();
  ctx.moveTo(cx, cy - h);
  ctx.lineTo(cx + r * 1.04, cy + h * 0.82);
  ctx.lineTo(cx - r * 1.04, cy + h * 0.82);
  ctx.closePath();
}

function traceDiamond(cx, cy, r) {
  ctx.beginPath();
  ctx.moveTo(cx, cy - r * 1.08);
  ctx.lineTo(cx + r * 1.08, cy);
  ctx.lineTo(cx, cy + r * 1.08);
  ctx.lineTo(cx - r * 1.08, cy);
  ctx.closePath();
}

function drawSinglePin(pin, isSelected, pal) {
  const screen = worldToScreen(pin.coord[0], pin.coord[1]);
  if (
    screen.x < -40 ||
    screen.x > state.cssWidth + 40 ||
    screen.y < -40 ||
    screen.y > state.cssHeight + 40
  ) {
    return;
  }

  const fillColor =
    pin.kind === "fail" ? pal.fail : pin.kind === "warn" ? pal.warn : pal.indet;
  const glyphColor = pal.isDark ? "#151515" : "#FFFFFF";
  const r = isSelected ? 12 : 7.5; // 24px diameter selected, 15px diameter unselected

  if (isSelected) {
    ctx.beginPath();
    ctx.arc(screen.x, screen.y, r + 5.5, 0, Math.PI * 2);
    ctx.lineWidth = 2;
    ctx.strokeStyle = pal.accent;
    ctx.stroke();

    ctx.beginPath();
    ctx.moveTo(screen.x - (r + 12), screen.y);
    ctx.lineTo(screen.x - (r + 3), screen.y);
    ctx.moveTo(screen.x + (r + 3), screen.y);
    ctx.lineTo(screen.x + (r + 12), screen.y);
    ctx.moveTo(screen.x, screen.y - (r + 12));
    ctx.lineTo(screen.x, screen.y - (r + 3));
    ctx.moveTo(screen.x, screen.y + (r + 3));
    ctx.lineTo(screen.x, screen.y + (r + 12));
    ctx.lineWidth = 1.4;
    ctx.strokeStyle = pal.accent;
    ctx.stroke();
  }

  if (pin.kind === "fail") {
    traceOctagon(screen.x, screen.y, r);
  } else if (pin.kind === "warn") {
    traceTriangle(screen.x, screen.y, r);
  } else {
    traceDiamond(screen.x, screen.y, r);
  }

  ctx.lineJoin = "round";
  ctx.lineWidth = 4;
  ctx.strokeStyle = pal.sheet;
  ctx.stroke();
  ctx.fillStyle = fillColor;
  ctx.fill();

  ctx.strokeStyle = glyphColor;
  ctx.fillStyle = glyphColor;
  ctx.lineCap = "round";

  if (pin.kind === "fail") {
    const d = r * 0.42;
    ctx.lineWidth = isSelected ? 2.2 : 1.6;
    ctx.beginPath();
    ctx.moveTo(screen.x - d, screen.y - d);
    ctx.lineTo(screen.x + d, screen.y + d);
    ctx.moveTo(screen.x + d, screen.y - d);
    ctx.lineTo(screen.x - d, screen.y + d);
    ctx.stroke();
  } else if (pin.kind === "warn") {
    ctx.lineWidth = isSelected ? 2.2 : 1.6;
    ctx.beginPath();
    ctx.moveTo(screen.x, screen.y - r * 0.38);
    ctx.lineTo(screen.x, screen.y + r * 0.14);
    ctx.stroke();
    ctx.beginPath();
    ctx.arc(screen.x, screen.y + r * 0.44, isSelected ? 1.3 : 1.0, 0, Math.PI * 2);
    ctx.fill();
  } else {
    ctx.font = `700 ${isSelected ? 13 : 9.5}px ui-monospace, SFMono-Regular, Menlo, monospace`;
    ctx.textAlign = "center";
    ctx.textBaseline = "middle";
    ctx.fillText("?", screen.x, screen.y + 0.5);
  }

  if (isSelected && pin.num) {
    const tag = `#${pin.num}`;
    ctx.font = "700 11px ui-monospace, SFMono-Regular, Menlo, monospace";
    const tw = ctx.measureText(tag).width;
    const bw = Math.max(24, tw + 10);
    const bh = 18;
    const bx = screen.x + r + 7;
    const by = screen.y - bh / 2;

    ctx.fillStyle = pal.surface;
    ctx.strokeStyle = pal.accent;
    ctx.lineWidth = 1.4;
    ctx.beginPath();
    ctx.roundRect(bx, by, bw, bh, 4);
    ctx.fill();
    ctx.stroke();

    ctx.fillStyle = pal.text;
    ctx.textAlign = "center";
    ctx.textBaseline = "middle";
    ctx.fillText(tag, bx + bw / 2, by + bh / 2 + 0.5);
  }
}

function drawDefectPins(pal) {
  if (!state.showPins || state.spaceHoldHidePins || state.pins.length === 0) {
    return;
  }

  ctx.save();
  ctx.setTransform(state.dpr, 0, 0, state.dpr, 0, 0);
  ctx.setLineDash([]);

  let selectedPin = null;
  for (const pin of state.pins) {
    if (pin.id === state.selectedPinId) {
      selectedPin = pin;
      continue;
    }
    drawSinglePin(pin, false, pal);
  }
  if (selectedPin !== null) {
    drawSinglePin(selectedPin, true, pal);
  }
  ctx.restore();
}

function findPinAtScreen(sx, sy, hitRadiusPx = PIN_HIT_RADIUS_PX) {
  if (!state.showPins || state.spaceHoldHidePins || state.pins.length === 0) return null;
  let best = null;
  let bestDistSq = hitRadiusPx * hitRadiusPx;
  for (const pin of state.pins) {
    const pos = worldToScreen(pin.coord[0], pin.coord[1]);
    const dx = pos.x - sx;
    const dy = pos.y - sy;
    const d2 = dx * dx + dy * dy;
    if (d2 <= bestDistSq) {
      bestDistSq = d2;
      best = pin;
    }
  }
  return best;
}

function renderFrame() {
  state.rafId = null;

  if (!state.studioOpen) {
    state.needsRender = false;
    return;
  }

  if (state.cameraAnim !== null) {
    const anim = state.cameraAnim;
    const elapsed = performance.now() - anim.startTime;
    const rawT = Math.min(1, Math.max(0, elapsed / anim.durationMs));
    const t = 1 - Math.pow(1 - rawT, 3);

    state.scale = anim.fromScale + (anim.toScale - anim.fromScale) * t;
    state.panX = anim.fromPanX + (anim.toPanX - anim.fromPanX) * t;
    state.panY = anim.fromPanY + (anim.toPanY - anim.fromPanY) * t;
    updateZoomReadout();

    if (rawT >= 1) {
      state.cameraAnim = null;
    } else {
      state.needsRender = true;
    }
  }

  if (!state.needsRender && state.cameraAnim === null) {
    return;
  }
  state.needsRender = false;

  const pal = state.palette || readPaletteFromCss();
  state.palette = pal;

  ctx.setTransform(state.dpr, 0, 0, state.dpr, 0, 0);
  ctx.fillStyle = pal.bench;
  ctx.fillRect(0, 0, state.cssWidth, state.cssHeight);

  drawDraftingSheetAndGrid(pal);
  drawSceneGeometry();
  drawDefectPins(pal);

  if (state.cameraAnim !== null && state.rafId === null) {
    state.rafId = requestAnimationFrame(renderFrame);
  }
}

function resizeCanvas() {
  if (!state.studioOpen) return;
  const rect = canvas.getBoundingClientRect();
  const dpr = window.devicePixelRatio || 1;
  state.cssWidth = Math.max(1, rect.width);
  state.cssHeight = Math.max(1, rect.height);
  state.dpr = dpr;

  const targetW = Math.round(state.cssWidth * dpr);
  const targetH = Math.round(state.cssHeight * dpr);
  if (canvas.width !== targetW || canvas.height !== targetH) {
    canvas.width = targetW;
    canvas.height = targetH;
  }

  if (!state.userMovedCamera && state.cssWidth > 1 && state.cssHeight > 1) {
    fitViewToBounds();
  }
  scheduleRender();
}

// ==========================================================================
// Pin Selection and Stepping (N / P / Mobile Prev and Next)
// ==========================================================================
function selectPin(pinId, options = { zoom: false, scrollInspector: false }) {
  state.selectedPinId = pinId;

  for (const [id, el] of state.rowElementByPinId.entries()) {
    el.classList.toggle("is-selected", id === pinId);
  }

  const targetPin = state.pins.find((p) => p.id === pinId) || null;
  if (targetPin && options.zoom) {
    if (!state.showPins) {
      state.showPins = true;
      ui.btnTogglePins.setAttribute("aria-pressed", "true");
    }
    focusCameraOnPin(targetPin);
  } else {
    scheduleRender();
  }

  if (options.scrollInspector) {
    const el = state.rowElementByPinId.get(pinId);
    if (el && typeof el.scrollIntoView === "function") {
      el.scrollIntoView({ behavior: "smooth", block: "nearest" });
    }
  }
}

function stepPin(delta) {
  if (state.pins.length === 0) return;
  const curIdx = state.pins.findIndex((p) => p.id === state.selectedPinId);
  let nextIdx;
  if (curIdx === -1) {
    nextIdx = delta >= 0 ? 0 : state.pins.length - 1;
  } else {
    nextIdx = (curIdx + delta + state.pins.length) % state.pins.length;
  }
  const pin = state.pins[nextIdx];
  selectPin(pin.id, { zoom: true, scrollInspector: true });
}

// ==========================================================================
// Inspector Rendering (Header, Verdict, Calibrator, Actionable Findings, Layers, JSON)
// ==========================================================================
function updateHeaderMeta() {
  const meta = state.meta;
  ui.fileName.textContent = state.activeFilename;
  ui.fileName.title = state.activeFilename;

  const fmt = meta && meta.format ? `.${meta.format}` : "-";
  ui.fileFormat.textContent = fmt;

  const bounds = computeVisibleBounds();
  if (bounds) {
    const wMm = Math.max(0, bounds.max_x - bounds.min_x);
    const hMm = Math.max(0, bounds.max_y - bounds.min_y);
    const dimCore =
      state.displayUnit === "in"
        ? `${(wMm / 25.4).toFixed(2)} x ${(hMm / 25.4).toFixed(2)} in`
        : `${wMm.toFixed(1)} x ${hMm.toFixed(1)} mm`;
    const suffix =
      meta && meta.unit_source === "user_override" ? " (User Scale)" : "";
    ui.fileDims.textContent = `${dimCore}${suffix}`;
  } else {
    ui.fileDims.textContent = "-";
  }
}

function renderVerdictAndPeek() {
  const meta = state.meta;
  if (!meta) return;

  // Authoritative verdict string from Rust `cut_ir::Verdict::as_str()` - never recomputed in JS.
  const verdict = String(meta.verdict || "INDETERMINATE").toUpperCase();
  const copy = VERDICT_COPY[verdict] || VERDICT_COPY.INDETERMINATE;
  const summary = buildCalmCountSummary(meta);

  ui.verdictCard.dataset.verdict = verdict;
  ui.verdictBadge.textContent = verdict;
  ui.verdictHeadline.textContent = copy.headline;
  ui.verdictCounts.textContent = summary;

  ui.verdictIcon.textContent = "";
  ui.verdictIcon.appendChild(buildVerdictSvg(copy.kind, 20));

  ui.peekVerdictIcon.textContent = "";
  const peekIcon = buildVerdictSvg(copy.kind, 16);
  peekIcon.style.color =
    copy.kind === "fail"
      ? "var(--c-fail)"
      : copy.kind === "warn"
        ? "var(--c-warn)"
        : copy.kind === "pass"
          ? "var(--c-pass)"
          : "var(--c-indet)";
  ui.peekVerdictIcon.appendChild(peekIcon);
  ui.peekVerdictHeadline.textContent = copy.headline;
  ui.peekVerdictCounts.textContent = summary;
}

function renderCalibratorBanner() {
  const meta = state.meta;
  if (!meta) {
    ui.calibratorBanner.hidden = true;
    return;
  }

  const isUndeclared = meta.units === "undeclared";
  const isOverride = meta.unit_source === "user_override";
  const shouldShow = isUndeclared || isOverride;

  ui.calibratorBanner.hidden = !shouldShow;
  if (!shouldShow) return;

  ui.calibratorBanner.classList.toggle("is-override", isOverride);

  if (isOverride) {
    const label = meta.unit_override_label || meta.units || "custom scale";
    ui.calibratorText.textContent = `Checked using ${label} scale. Your original file is unchanged.`;
    ui.calibratorResetRow.hidden = false;
  } else {
    ui.calibratorText.textContent =
      "This file has no saved size. Pick the unit used when it was drawn to re-run the check:";
    ui.calibratorResetRow.hidden = true;
  }

  for (const btn of ui.scaleButtons) {
    const key = btn.dataset.scaleOverride || "";
    const active = isOverride && key === state.activeUnitOverride;
    btn.classList.toggle("is-active", active);
    btn.setAttribute("aria-pressed", String(active));
  }
}

function renderGroupedFindings() {
  const meta = state.meta;
  ui.findingGroups.textContent = "";
  state.pins = [];
  state.rowElementByPinId.clear();

  if (!meta) {
    ui.findingsCount.textContent = "0 items";
    ui.btnShowFirst.hidden = true;
    ui.btnPinPrev.disabled = true;
    ui.btnPinNext.disabled = true;
    return;
  }

  const buckets = new Map();
  for (const g of GROUP_ORDER) {
    buckets.set(g.id, []);
  }

  let pinCounter = 0;

  // 1. Geometric findings from cutlint
  for (const f of meta.findings || []) {
    const info = getDefectMeta(f.code);
    const kind = f.severity === "Fail" ? "fail" : "warn";
    const coord = Array.isArray(f.pin) && f.pin.length === 2 ? f.pin : null;
    const extentMm = Number.isFinite(f.extent_mm) ? f.extent_mm : null;
    const pinId = `finding-${f.id}`;
    let pinNum = null;

    if (coord) {
      pinCounter += 1;
      pinNum = pinCounter;
      state.pins.push({
        id: pinId,
        num: pinNum,
        kind,
        code: f.code,
        coord,
        extentMm,
        label: info.label,
      });
    }

    const layerCode =
      f.layer_index !== null && f.layer_index !== undefined
        ? state.layerCodes.get(f.layer_index) || `L${f.layer_index}`
        : "";

    buckets.get(info.group).push({
      pinId,
      pinNum,
      kind,
      code: f.code,
      label: info.label,
      why: info.why,
      fix: info.fix,
      rawMessage: f.message,
      layerCode,
      coord,
      extentMm,
    });
  }

  // 2. Missing physical units blocker
  if (meta.units === "undeclared") {
    const info = getDefectMeta("UndeclaredUnits");
    buckets.get(info.group).push({
      pinId: "blocker-units",
      pinNum: null,
      kind: "indet",
      code: "UndeclaredUnits",
      label: info.label,
      why: info.why,
      fix: info.fix,
      rawMessage: "No saved millimeter or inch unit found in file header.",
      layerCode: "",
      coord: null,
      extentMm: null,
    });
  }

  // 3. Unsupported entities
  for (const u of meta.unsupported_entities || []) {
    const info = getDefectMeta("UnsupportedEntity");
    const coord = Array.isArray(u.location) && u.location.length === 2 ? u.location : null;
    const pinId = `unsupported-${u.id}`;
    let pinNum = null;
    if (coord) {
      pinCounter += 1;
      pinNum = pinCounter;
      state.pins.push({
        id: pinId,
        num: pinNum,
        kind: "indet",
        code: "UnsupportedEntity",
        coord,
        extentMm: null,
        label: `Unsupported ${u.tag_or_type}`,
      });
    }
    buckets.get("unchecked").push({
      pinId,
      pinNum,
      kind: "indet",
      code: "UnsupportedEntity",
      label: `Unsupported ${u.tag_or_type}`,
      why: info.why,
      fix: info.fix,
      rawMessage: u.reason,
      layerCode: u.entity_id !== null && u.entity_id !== undefined ? `#${u.entity_id}` : "",
      coord,
      extentMm: null,
    });
  }

  // 4. Ingestion warnings (skip duplicate unit warnings already shown above)
  for (const w of meta.ingest_warnings || []) {
    if (w.code === "UndeclaredSvgUnits" || w.code === "UndeclaredDxfUnits") {
      continue;
    }
    const info = getDefectMeta(w.code);
    const coord = Array.isArray(w.location) && w.location.length === 2 ? w.location : null;
    const pinId = `warning-${w.id}`;
    let pinNum = null;
    if (coord) {
      pinCounter += 1;
      pinNum = pinCounter;
      state.pins.push({
        id: pinId,
        num: pinNum,
        kind: "warn",
        code: w.code,
        coord,
        extentMm: null,
        label: info.label,
      });
    }
    buckets.get(info.group).push({
      pinId,
      pinNum,
      kind: "warn",
      code: w.code,
      label: info.label,
      why: info.why,
      fix: info.fix,
      rawMessage: w.message,
      layerCode: w.entity_id !== null && w.entity_id !== undefined ? `#${w.entity_id}` : "",
      coord,
      extentMm: null,
    });
  }

  let totalItems = 0;
  for (const list of buckets.values()) {
    totalItems += list.length;
  }

  ui.findingsCount.textContent = `${totalItems} item${totalItems === 1 ? "" : "s"}`;

  const hasPins = state.pins.length > 0;
  ui.btnShowFirst.hidden = !hasPins;
  ui.btnPinPrev.disabled = !hasPins;
  ui.btnPinNext.disabled = !hasPins;

  if (totalItems === 0) {
    const p = document.createElement("p");
    p.className = "empty-state";
    p.textContent =
      "No shape problems found. All checked lines are closed, clear of overlaps, and have a known size.";
    ui.findingGroups.appendChild(p);
    return;
  }

  for (const group of GROUP_ORDER) {
    const items = buckets.get(group.id);
    if (!items || items.length === 0) continue;

    const wrap = document.createElement("div");
    const heading = document.createElement("h4");
    heading.className = "finding-group-title";
    heading.textContent = group.title;
    const countSpan = document.createElement("span");
    countSpan.className = "mono";
    countSpan.setAttribute("translate", "no");
    countSpan.textContent = String(items.length);
    heading.appendChild(countSpan);
    wrap.appendChild(heading);

    const ul = document.createElement("ul");
    ul.className = "finding-list";

    for (const item of items) {
      const li = document.createElement("li");
      li.className = `finding-row is-${item.kind}`;
      if (item.pinId === state.selectedPinId) {
        li.classList.add("is-selected");
      }

      // Top line: #N pin badge + plain title + measured size
      const top = document.createElement("div");
      top.className = "finding-row-top";

      const titleGroup = document.createElement("div");
      titleGroup.className = "finding-title-group";

      if (item.pinNum !== null) {
        const badge = document.createElement("span");
        badge.className = "pin-num-badge";
        badge.setAttribute("translate", "no");
        badge.textContent = `#${item.pinNum}`;
        titleGroup.appendChild(badge);
      }

      const labelSpan = document.createElement("span");
      labelSpan.className = "finding-label";
      labelSpan.textContent = item.layerCode
        ? `${item.label} · ${item.layerCode}`
        : item.label;
      titleGroup.appendChild(labelSpan);
      top.appendChild(titleGroup);

      if (item.extentMm !== null) {
        const extSpan = document.createElement("span");
        extSpan.className = "finding-extent";
        extSpan.setAttribute("translate", "no");
        extSpan.textContent = formatDisplayExtent(item.extentMm, state.displayUnit);
        top.appendChild(extSpan);
      }

      li.appendChild(top);

      // Plain-English Why it matters
      const whyP = document.createElement("p");
      whyP.className = "finding-impact";
      const whyStrong = document.createElement("strong");
      whyStrong.textContent = "Why it matters: ";
      whyP.appendChild(whyStrong);
      whyP.appendChild(document.createTextNode(item.why));
      li.appendChild(whyP);

      // Plain-English How to fix
      const fixP = document.createElement("p");
      fixP.className = "finding-fix";
      const fixStrong = document.createElement("strong");
      fixStrong.textContent = "How to fix: ";
      fixP.appendChild(fixStrong);
      fixP.appendChild(document.createTextNode(item.fix));
      li.appendChild(fixP);

      // Proportional size bar for small extents (<= 0.25 mm blade/kerf reference)
      if (item.extentMm !== null && item.extentMm > 0 && item.extentMm <= 0.25) {
        const barWrap = document.createElement("div");
        barWrap.className = "kink-bar-wrap";
        barWrap.setAttribute("translate", "no");

        const track = document.createElement("div");
        track.className = "kink-bar-track";
        const fill = document.createElement("div");
        fill.className = "kink-bar-fill";
        const pct = Math.min(100, Math.max(6, (item.extentMm / 0.25) * 100));
        fill.style.width = `${pct.toFixed(1)}%`;
        track.appendChild(fill);

        const cap = document.createElement("span");
        cap.textContent = `${item.extentMm.toFixed(3)} / 0.25 mm`;
        barWrap.appendChild(track);
        barWrap.appendChild(cap);
        li.appendChild(barWrap);
      }

      // Footer row: collapsed Technical details + Zoom button
      const foot = document.createElement("div");
      foot.className = "finding-row-foot";

      const details = document.createElement("details");
      details.className = "finding-details";
      const summary = document.createElement("summary");
      summary.textContent = "Technical details";
      details.appendChild(summary);

      const tech = document.createElement("div");
      tech.className = "finding-tech";
      tech.setAttribute("translate", "no");
      const coordText = item.coord
        ? ` · (${item.coord[0].toFixed(3)}, ${item.coord[1].toFixed(3)}) mm`
        : "";
      const extText =
        item.extentMm !== null ? ` · size ${item.extentMm.toFixed(4)} mm` : "";
      tech.textContent = `${item.code}${coordText}${extText}`;
      details.appendChild(tech);
      foot.appendChild(details);

      if (item.coord) {
        const zoomBtn = document.createElement("button");
        zoomBtn.type = "button";
        zoomBtn.className = "btn btn-sm";
        zoomBtn.textContent = "Zoom";
        zoomBtn.setAttribute("aria-label", `Zoom to issue #${item.pinNum} ${item.label}`);
        zoomBtn.addEventListener("click", () => {
          selectPin(item.pinId, { zoom: true, scrollInspector: false });
        });
        foot.appendChild(zoomBtn);
        state.rowElementByPinId.set(item.pinId, li);
      }

      li.appendChild(foot);
      ul.appendChild(li);
    }

    wrap.appendChild(ul);
    ui.findingGroups.appendChild(wrap);
  }

  const suppressed = meta.verdict_counts ? Number(meta.verdict_counts.suppressed_findings || 0) : 0;
  if (suppressed > 0) {
    const note = document.createElement("p");
    note.className = "empty-state";
    note.setAttribute("translate", "no");
    note.textContent = `+${suppressed.toLocaleString()} extra items hidden to keep the list fast.`;
    ui.findingGroups.appendChild(note);
  }
}

function renderLayersPanel() {
  const meta = state.meta;
  ui.layerList.textContent = "";

  if (!meta || !Array.isArray(meta.layers) || meta.layers.length === 0) {
    ui.layerCountMeta.textContent = "0 layers";
    ui.totalActiveLen.textContent = "-";
    ui.totalNonOutputLen.textContent = "-";
    return;
  }

  ui.layerCountMeta.textContent = `${meta.layers.length} layer${meta.layers.length === 1 ? "" : "s"}`;

  let visibleActive = 0;
  let visibleNonOutput = 0;

  for (const layer of meta.layers) {
    const idx = layer.index !== undefined ? layer.index : layer.cut_index;
    const isVisible = state.visibleLayers.has(idx);
    const isNonOutput =
      layer.is_tool_layer || layer.do_output === false || layer.operation === "Image";
    const lenMm = Number(layer.cut_length_mm || 0);

    if (isVisible) {
      if (isNonOutput) visibleNonOutput += lenMm;
      else visibleActive += lenMm;
    }

    const li = document.createElement("li");
    li.className = "layer-item";
    if (!isVisible) li.classList.add("is-hidden-layer");

    const left = document.createElement("div");
    left.className = "layer-item-left";

    const cb = document.createElement("input");
    cb.type = "checkbox";
    cb.className = "layer-vis-check";
    cb.checked = isVisible;
    cb.setAttribute("aria-label", `Toggle layer ${layer.code} ${layer.name}`);
    cb.addEventListener("change", () => {
      if (cb.checked) state.visibleLayers.add(idx);
      else state.visibleLayers.delete(idx);
      renderLayersPanel();
      updateHeaderMeta();
      scheduleRender();
    });

    const swatch = document.createElement("span");
    swatch.className = "layer-swatch";
    swatch.style.backgroundColor = resolveStrokeColor(layer.hex_color, state.boostFaint);
    swatch.title = `${layer.code} (${layer.hex_color})`;

    const code = document.createElement("span");
    code.className = "layer-code";
    code.setAttribute("translate", "no");
    code.textContent = layer.code;

    const name = document.createElement("span");
    name.className = "layer-item-name";
    name.textContent = layer.name;
    name.title = layer.name;

    left.appendChild(cb);
    left.appendChild(swatch);
    left.appendChild(code);
    left.appendChild(name);

    const right = document.createElement("div");
    right.className = "layer-item-right";
    right.setAttribute("translate", "no");
    const countText = `${Number(layer.contour_count || 0)} paths`;
    const lenText = lenMm > 0 ? formatDisplayLength(lenMm, state.displayUnit) : "-";
    right.textContent = `${countText} · ${lenText}`;

    li.appendChild(left);
    li.appendChild(right);
    ui.layerList.appendChild(li);
  }

  ui.totalActiveLen.textContent = formatDisplayLength(visibleActive, state.displayUnit);
  ui.totalNonOutputLen.textContent = formatDisplayLength(visibleNonOutput, state.displayUnit);
}

function renderJsonPanel() {
  if (!state.meta) {
    state.prettyJson = "{}";
    ui.jsonOutput.textContent = "{}";
    return;
  }
  state.prettyJson = JSON.stringify(state.meta, null, 2);
  ui.jsonOutput.textContent = state.prettyJson;
  const ver = state.wasmVersion ? `lbrn v${state.wasmVersion}` : "WASM";
  const fnName =
    state.meta.unit_source === "user_override"
      ? "preflight_bytes_with_scale()"
      : "preflight_bytes()";
  ui.jsonMeta.textContent = `${fnName} · ${ver}`;
}

function updateDisplayUnitUi() {
  ui.btnUnitMm.setAttribute("aria-pressed", String(state.displayUnit === "mm"));
  ui.btnUnitIn.setAttribute("aria-pressed", String(state.displayUnit === "in"));
  updateHeaderMeta();
  updateCursorReadout();
  renderGroupedFindings();
  renderLayersPanel();
  scheduleRender();
}

// ==========================================================================
// Dual-Tab Inspector Switching
// ==========================================================================
function setInspectorTab(tabName) {
  const isPreflight = tabName === "preflight";
  ui.tabPreflight.setAttribute("aria-selected", String(isPreflight));
  ui.tabJson.setAttribute("aria-selected", String(!isPreflight));
  ui.panelPreflight.hidden = !isPreflight;
  ui.panelJson.hidden = isPreflight;
}

ui.tabPreflight.addEventListener("click", () => setInspectorTab("preflight"));
ui.tabJson.addEventListener("click", () => setInspectorTab("json"));

[ui.tabPreflight, ui.tabJson].forEach((tabBtn) => {
  tabBtn.addEventListener("keydown", (e) => {
    if (e.key === "ArrowLeft" || e.key === "ArrowRight") {
      e.preventDefault();
      const next = tabBtn === ui.tabPreflight ? "json" : "preflight";
      setInspectorTab(next);
      (next === "preflight" ? ui.tabPreflight : ui.tabJson).focus();
    }
  });
});

// ==========================================================================
// Mobile Snap Bottom Sheet (Peek 96px / Half 50dvh / Full 88dvh via translateY)
// ==========================================================================
function setSheetSnap(snap) {
  state.sheetSnap = snap;
  ui.inspectorSheet.dataset.snap = snap;
  ui.inspectorSheet.style.transform = "";
  ui.sheetHandle.setAttribute("aria-expanded", String(snap !== "peek"));
  if (isMobileViewport() && state.studioOpen) {
    const activePin = state.selectedPinId
      ? state.pins.find((p) => p.id === state.selectedPinId)
      : null;
    if (activePin && snap !== "full") {
      focusCameraOnPin(activePin);
    } else if (!state.userMovedCamera) {
      fitViewToBounds();
      scheduleRender();
    }
  }
}

function initMobileSheetDrag() {
  let dragging = false;
  let startY = 0;
  let startTranslate = 0;
  let moved = false;
  let suppressNextClick = false;

  const cycleSheetSnap = () => {
    const next =
      state.sheetSnap === "peek"
        ? "half"
        : state.sheetSnap === "half"
          ? "full"
          : "peek";
    setSheetSnap(next);
  };

  const currentSnapTranslatePx = () => {
    const vh = window.innerHeight || 844;
    const sheetH = vh * 0.88;
    if (state.sheetSnap === "full") return 0;
    if (state.sheetSnap === "half") return sheetH - vh * 0.5;
    return sheetH - 96;
  };

  ui.sheetHandle.addEventListener("pointerdown", (e) => {
    if (!isMobileViewport()) return;
    dragging = true;
    moved = false;
    startY = e.clientY;
    startTranslate = currentSnapTranslatePx();
    ui.inspectorSheet.classList.add("is-dragging");
    if (typeof ui.sheetHandle.setPointerCapture === "function") {
      ui.sheetHandle.setPointerCapture(e.pointerId);
    }
  });

  ui.sheetHandle.addEventListener("pointermove", (e) => {
    if (!dragging) return;
    const dy = e.clientY - startY;
    if (Math.abs(dy) > 6) moved = true;
    const vh = window.innerHeight || 844;
    const maxT = vh * 0.88 - 96;
    const nextT = Math.max(0, Math.min(maxT, startTranslate + dy));
    ui.inspectorSheet.style.transform = `translateY(${nextT}px)`;
  });

  const endDrag = (e) => {
    if (!dragging) return;
    dragging = false;
    suppressNextClick = true;
    setTimeout(() => {
      suppressNextClick = false;
    }, 300);
    ui.inspectorSheet.classList.remove("is-dragging");
    if (
      typeof ui.sheetHandle.hasPointerCapture === "function" &&
      ui.sheetHandle.hasPointerCapture(e.pointerId)
    ) {
      ui.sheetHandle.releasePointerCapture(e.pointerId);
    }

    if (!moved) {
      cycleSheetSnap();
      return;
    }

    const vh = window.innerHeight || 844;
    const sheetH = vh * 0.88;
    const dy = e.clientY - startY;
    const finalT = Math.max(0, Math.min(sheetH - 96, startTranslate + dy));
    const snaps = [
      { name: "full", y: 0 },
      { name: "half", y: sheetH - vh * 0.5 },
      { name: "peek", y: sheetH - 96 },
    ];
    snaps.sort((a, b) => Math.abs(a.y - finalT) - Math.abs(b.y - finalT));
    setSheetSnap(snaps[0].name);
  };

  ui.sheetHandle.addEventListener("pointerup", endDrag);
  ui.sheetHandle.addEventListener("pointercancel", endDrag);

  ui.sheetHandle.addEventListener("click", () => {
    if (!isMobileViewport()) return;
    if (suppressNextClick) {
      suppressNextClick = false;
      return;
    }
    cycleSheetSnap();
  });

  const peekInfo = document.querySelector(".sheet-peek-info");
  if (peekInfo) {
    peekInfo.addEventListener("click", () => {
      if (!isMobileViewport()) return;
      setSheetSnap(state.sheetSnap === "peek" ? "half" : "peek");
    });
  }
}

// ==========================================================================
// Built-In Sample Switcher and Web Worker Preflight Wiring
// ==========================================================================
function populateSampleSelectors() {
  for (const sel of [ui.sampleSelect, ui.mobileSampleSelect]) {
    sel.textContent = "";
    for (const fixture of SAMPLE_FIXTURES) {
      const opt = document.createElement("option");
      opt.value = fixture.id;
      opt.textContent = fixture.label;
      sel.appendChild(opt);
    }
  }
}

const worker = new Worker("./worker.js", { type: "module" });

function sendBytesToWorker(uint8Array, name, source) {
  clearError();
  state.activeFilename = name;
  state.activeUnitOverride = "auto";
  ui.fileName.textContent = name;
  ui.timingReadout.textContent = "Checking... · 0 bytes uploaded";
  ui.btnDownloadReport.disabled = true;
  ui.btnExportSvg.disabled = true;

  const copy = uint8Array.slice();
  worker.postMessage(
    {
      type: "preflight-bytes",
      buffer: copy.buffer,
      name,
      source,
      unitOverride: "auto",
    },
    [copy.buffer]
  );
}

function rerunWithUnitScale(overrideKey) {
  clearError();
  state.activeUnitOverride = overrideKey || "auto";
  ui.timingReadout.textContent = "Checking with chosen scale... · 0 bytes uploaded";
  worker.postMessage({
    type: "rerun-with-scale",
    unitOverride: state.activeUnitOverride,
  });
}

function loadSampleById(sampleId, shouldOpenStudio = false) {
  const fixture = SAMPLE_FIXTURES.find((f) => f.id === sampleId) || SAMPLE_FIXTURES[0];
  ui.sampleSelect.value = fixture.id;
  ui.mobileSampleSelect.value = fixture.id;
  if (shouldOpenStudio) {
    openStudio({ pushHistory: true });
    setInspectorTab("preflight");
    if (isMobileViewport()) {
      setSheetSnap("peek");
    }
  }
  const content = fixture.build();
  const bytes = new TextEncoder().encode(content);
  sendBytesToWorker(bytes, fixture.filename, "sample");
}

worker.addEventListener("message", (event) => {
  const msg = event.data;
  if (!msg || typeof msg !== "object") return;

  if (msg.type === "ready") {
    state.wasmVersion = msg.wasmVersion || "";
    return;
  }

  if (msg.type === "preflight-result" || msg.type === "parse-result") {
    clearError();
    state.coords = new Float32Array(msg.coordsBuffer);
    state.ops = new Uint8Array(msg.opsBuffer);
    state.entitySpans = new Uint32Array(msg.entitySpansBuffer);
    state.entityAabbs = new Float32Array(msg.entityAabbsBuffer);
    state.meta = JSON.parse(msg.metaJson);
    state.wasmVersion = msg.wasmVersion || state.wasmVersion;
    state.activeFilename = msg.name || state.activeFilename;
    if (msg.unitOverride) {
      state.activeUnitOverride = msg.unitOverride;
    }
    state.selectedPinId = null;

    state.layerColors.clear();
    state.layerCodes.clear();
    state.visibleLayers.clear();
    for (const layer of state.meta.layers || []) {
      const idx = layer.index !== undefined ? layer.index : layer.cut_index;
      state.layerColors.set(idx, layer.hex_color);
      state.layerCodes.set(idx, layer.code);
      if (!layer.hidden) {
        state.visibleLayers.add(idx);
      }
    }

    state.yUp = state.meta.y_up !== undefined ? Boolean(state.meta.y_up) : true;
    ui.axisReadout.textContent = state.yUp ? "Y-up" : "Y-down SVG";

    const parseMs =
      state.meta.metrics && Number.isFinite(state.meta.metrics.parse_ms)
        ? state.meta.metrics.parse_ms
        : Number(msg.totalWorkerMs || 0);
    const lintMs =
      state.meta.metrics && Number.isFinite(state.meta.metrics.lint_ms)
        ? state.meta.metrics.lint_ms
        : 0;
    state.lastCheckedMs = parseMs + lintMs;
    const msLabel =
      state.lastCheckedMs < 10
        ? state.lastCheckedMs.toFixed(1)
        : Math.round(state.lastCheckedMs);
    ui.timingReadout.textContent = `Checked in ${msLabel} ms · 0 bytes uploaded`;

    ui.btnDownloadReport.disabled = false;

    const canExportLbrnSvg = state.meta.format === "lbrn" || state.meta.format === "lbrn2";
    ui.btnExportSvg.disabled = !canExportLbrnSvg;
    ui.btnExportSvg.title = canExportLbrnSvg
      ? "Save visible LightBurn layers as a clean millimeter .svg file"
      : "Only LightBurn (.lbrn and .lbrn2) files can be exported to clean .svg";
    ui.exportNote.textContent = canExportLbrnSvg
      ? "Creates new local files on your computer. Your original file is unchanged."
      : "Download Report works for all files. Clean .svg export is for LightBurn (.lbrn and .lbrn2) files.";

    updateHeaderMeta();
    renderVerdictAndPeek();
    renderCalibratorBanner();
    renderGroupedFindings();
    renderLayersPanel();
    renderJsonPanel();

    state.userMovedCamera = false;
    fitViewToBounds();
    scheduleRender();

    if (msg.source === "scale-override") {
      if (state.meta.unit_source === "user_override") {
        showToast(`Re-checked using ${state.meta.unit_override_label || state.meta.units}`);
      } else {
        showToast("Reset to original file units");
      }
    }
    return;
  }

  if (msg.type === "svg-result") {
    const blob = new Blob([msg.svg], { type: "image/svg+xml;charset=utf-8" });
    const url = URL.createObjectURL(blob);
    const link = document.createElement("a");
    link.href = url;
    link.download = msg.fileName || "clean-export.svg";
    document.body.appendChild(link);
    link.click();
    link.remove();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
    showToast(`Saved ${msg.fileName}`);
    return;
  }

  if (msg.type === "error") {
    const title = msg.action === "export-svg" ? "SVG export error" : "Could not read file";
    showError(title, msg.message || "Unknown file reader error.");
  }
});

worker.addEventListener("error", (event) => {
  showError("File reader error", event.message || "Could not start the local file checker.");
});

// ==========================================================================
// Home Page Interactive Input Window Wiring
// ==========================================================================
ui.btnHomeChoose.addEventListener("click", () => ui.fileInput.click());

if (ui.homeSampleButtons) {
  ui.homeSampleButtons.addEventListener("click", (e) => {
    const btn = e.target.closest("button[data-sample-id]");
    if (!btn) return;
    const sampleId = btn.dataset.sampleId;
    if (sampleId) {
      loadSampleById(sampleId, true);
    }
  });
}

// ==========================================================================
// Studio Control Handlers (Toolbar, Calibrator, Canvas Controls, Export, JSON, File Drop)
// ==========================================================================
ui.sampleSelect.addEventListener("change", () => loadSampleById(ui.sampleSelect.value, false));
ui.mobileSampleSelect.addEventListener("change", () =>
  loadSampleById(ui.mobileSampleSelect.value, false)
);

ui.btnOpenFile.addEventListener("click", () => ui.fileInput.click());

for (const btn of ui.scaleButtons) {
  btn.addEventListener("click", () => {
    const overrideKey = btn.dataset.scaleOverride || "";
    if (!overrideKey) return;
    rerunWithUnitScale(overrideKey);
  });
}

ui.btnResetScale.addEventListener("click", () => {
  rerunWithUnitScale("auto");
});

ui.btnZoomIn.addEventListener("click", () => zoomByFactor(1.25));
ui.btnZoomOut.addEventListener("click", () => zoomByFactor(1 / 1.25));
ui.btnMZoomIn.addEventListener("click", () => zoomByFactor(1.25));
ui.btnMZoomOut.addEventListener("click", () => zoomByFactor(1 / 1.25));

const doFit = () => {
  state.userMovedCamera = false;
  fitViewToBounds();
  scheduleRender();
};
ui.btnFitView.addEventListener("click", doFit);
ui.btnMFit.addEventListener("click", doFit);

ui.btnToggleGrid.addEventListener("click", () => {
  state.showGrid = !state.showGrid;
  ui.btnToggleGrid.setAttribute("aria-pressed", String(state.showGrid));
  scheduleRender();
});

ui.btnTogglePins.addEventListener("click", () => {
  state.showPins = !state.showPins;
  ui.btnTogglePins.setAttribute("aria-pressed", String(state.showPins));
  scheduleRender();
});

ui.btnUnitMm.addEventListener("click", () => {
  if (state.displayUnit === "mm") return;
  state.displayUnit = "mm";
  updateDisplayUnitUi();
});

ui.btnUnitIn.addEventListener("click", () => {
  if (state.displayUnit === "in") return;
  state.displayUnit = "in";
  updateDisplayUnitUi();
});

ui.btnShowFirst.addEventListener("click", () => {
  if (state.pins.length > 0) {
    selectPin(state.pins[0].id, { zoom: true, scrollInspector: true });
  }
});

ui.btnPinPrev.addEventListener("click", () => stepPin(-1));
ui.btnPinNext.addEventListener("click", () => stepPin(1));

ui.chkBoostFaint.addEventListener("change", () => {
  state.boostFaint = ui.chkBoostFaint.checked;
  renderLayersPanel();
  scheduleRender();
});

ui.btnDownloadReport.addEventListener("click", () => {
  if (!state.meta) return;
  const stamp = new Date().toISOString().replace("T", " ").slice(0, 19) + " UTC";
  const html = buildPreflightHtmlReport({
    filename: state.activeFilename,
    meta: state.meta,
    timestampIso: stamp,
    displayUnit: state.displayUnit,
  });
  const blob = new Blob([html], { type: "text/html;charset=utf-8" });
  const url = URL.createObjectURL(blob);
  const base = state.activeFilename.replace(/\.[^.]+$/, "") || "cut-file";
  const downloadName = `${base}-check-report.html`;
  const link = document.createElement("a");
  link.href = url;
  link.download = downloadName;
  document.body.appendChild(link);
  link.click();
  link.remove();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
  showToast(`Saved ${downloadName}`);
});

ui.btnExportSvg.addEventListener("click", () => {
  if (!state.meta) return;
  const visibleLayers = Array.from(state.visibleLayers).sort((a, b) => a - b);
  worker.postMessage({ type: "export-svg", visibleLayers });
});

ui.btnCopyJson.addEventListener("click", async () => {
  try {
    if (navigator.clipboard && typeof navigator.clipboard.writeText === "function") {
      await navigator.clipboard.writeText(state.prettyJson);
    } else {
      const ta = document.createElement("textarea");
      ta.value = state.prettyJson;
      ta.style.position = "fixed";
      ta.style.opacity = "0";
      document.body.appendChild(ta);
      ta.select();
      document.execCommand("copy");
      ta.remove();
    }
    showToast("Copied JSON report");
  } catch {
    showToast("Clipboard unavailable");
  }
});

ui.btnDownloadJson.addEventListener("click", () => {
  const blob = new Blob([state.prettyJson], { type: "application/json;charset=utf-8" });
  const url = URL.createObjectURL(blob);
  const base = state.activeFilename.replace(/\.[^.]+$/, "") || "cut-file";
  const link = document.createElement("a");
  link.href = url;
  link.download = `${base}-check.json`;
  document.body.appendChild(link);
  link.click();
  link.remove();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
  showToast(`Saved ${base}-check.json`);
});

// File Picker and Full-Window Drag-and-Drop (Works on Both Home and Studio)
async function handleSelectedFile(file) {
  if (!file) return;
  openStudio({ pushHistory: true });
  setInspectorTab("preflight");
  if (isMobileViewport()) {
    setSheetSnap("peek");
  }
  try {
    const buffer = await file.arrayBuffer();
    sendBytesToWorker(new Uint8Array(buffer), file.name, "file");
  } catch (err) {
    showError("Could not read file", err instanceof Error ? err.message : String(err));
  }
}

ui.fileInput.addEventListener("change", () => {
  handleSelectedFile(ui.fileInput.files?.[0] || null);
  ui.fileInput.value = "";
});

window.addEventListener("dragenter", (e) => {
  if (!e.dataTransfer || !Array.from(e.dataTransfer.types || []).includes("Files")) return;
  e.preventDefault();
  state.dragDepth += 1;
  ui.dropOverlay.classList.add("is-active");
  ui.dropOverlay.setAttribute("aria-hidden", "false");
});

window.addEventListener("dragover", (e) => {
  if (!e.dataTransfer || !Array.from(e.dataTransfer.types || []).includes("Files")) return;
  e.preventDefault();
});

window.addEventListener("dragleave", (e) => {
  if (state.dragDepth <= 0) return;
  e.preventDefault();
  state.dragDepth = Math.max(0, state.dragDepth - 1);
  if (state.dragDepth === 0) {
    ui.dropOverlay.classList.remove("is-active");
    ui.dropOverlay.setAttribute("aria-hidden", "true");
  }
});

window.addEventListener("drop", (e) => {
  e.preventDefault();
  state.dragDepth = 0;
  ui.dropOverlay.classList.remove("is-active");
  ui.dropOverlay.setAttribute("aria-hidden", "true");
  const file = e.dataTransfer?.files?.[0] || null;
  if (file) {
    handleSelectedFile(file);
  }
});

// ==========================================================================
// Keyboard Shortcuts (Active Only While Studio Overlay Is Open)
// ==========================================================================
function isEditableTarget(el) {
  if (!el) return false;
  const tag = el.tagName;
  return tag === "INPUT" || tag === "SELECT" || tag === "TEXTAREA" || el.isContentEditable;
}

window.addEventListener("keydown", (e) => {
  if (!state.studioOpen) return;
  if (isEditableTarget(e.target) || e.metaKey || e.ctrlKey || e.altKey) return;

  if (e.code === "Space") {
    e.preventDefault();
    if (!state.spaceHoldHidePins) {
      state.spaceHoldHidePins = true;
      scheduleRender();
    }
    return;
  }

  if (e.key === "+" || e.key === "=") {
    e.preventDefault();
    zoomByFactor(1.25);
  } else if (e.key === "-" || e.key === "_") {
    e.preventDefault();
    zoomByFactor(1 / 1.25);
  } else if (e.key === "0") {
    e.preventDefault();
    doFit();
  } else if (e.key === "g" || e.key === "G") {
    e.preventDefault();
    state.showGrid = !state.showGrid;
    ui.btnToggleGrid.setAttribute("aria-pressed", String(state.showGrid));
    scheduleRender();
  } else if (e.key === "n" || e.key === "N") {
    e.preventDefault();
    stepPin(1);
  } else if (e.key === "p" || e.key === "P") {
    e.preventDefault();
    stepPin(-1);
  }
});

window.addEventListener("keyup", (e) => {
  if (e.code === "Space" && state.spaceHoldHidePins) {
    state.spaceHoldHidePins = false;
    scheduleRender();
  }
});

window.addEventListener("blur", () => {
  if (state.spaceHoldHidePins) {
    state.spaceHoldHidePins = false;
    scheduleRender();
  }
});

// ==========================================================================
// Canvas Pointer Pan, Pinch-to-Zoom, Wheel Zoom and Pin Click
// ==========================================================================
canvas.addEventListener("pointerdown", (e) => {
  if (!state.studioOpen) return;
  state.cameraAnim = null;
  canvas.setPointerCapture(e.pointerId);
  state.activePointers.set(e.pointerId, { x: e.clientX, y: e.clientY });

  if (state.activePointers.size === 1) {
    state.isPanning = true;
    state.didDrag = false;
    state.panStartX = e.clientX;
    state.panStartY = e.clientY;
    state.panOriginX = state.panX;
    state.panOriginY = state.panY;
    canvas.classList.add("is-panning");
  } else if (state.activePointers.size === 2) {
    const pts = Array.from(state.activePointers.values());
    const rect = canvas.getBoundingClientRect();
    state.isPanning = false;
    state.didDrag = true;
    state.pinchStartDist = Math.max(1, Math.hypot(pts[1].x - pts[0].x, pts[1].y - pts[0].y));
    state.pinchStartScale = state.scale;
    const midX = (pts[0].x + pts[1].x) / 2 - rect.left;
    const midY = (pts[0].y + pts[1].y) / 2 - rect.top;
    state.pinchWorldMid = screenToWorld(midX, midY);
  }
});

canvas.addEventListener("pointermove", (e) => {
  if (!state.studioOpen) return;
  const rect = canvas.getBoundingClientRect();
  const sx = e.clientX - rect.left;
  const sy = e.clientY - rect.top;
  state.lastCursorWorld = screenToWorld(sx, sy);
  updateCursorReadout();
  canvas.classList.toggle(
    "is-on-sheet",
    isWorldPointOnSheet(state.lastCursorWorld.x, state.lastCursorWorld.y)
  );

  if (state.activePointers.has(e.pointerId)) {
    state.activePointers.set(e.pointerId, { x: e.clientX, y: e.clientY });
  }

  if (state.activePointers.size === 2 && state.pinchWorldMid) {
    const pts = Array.from(state.activePointers.values());
    const dist = Math.max(1, Math.hypot(pts[1].x - pts[0].x, pts[1].y - pts[0].y));
    const ratio = dist / state.pinchStartDist;
    const nextScale = Math.min(MAX_ZOOM_SCALE, Math.max(0.05, state.pinchStartScale * ratio));
    const midX = (pts[0].x + pts[1].x) / 2 - rect.left;
    const midY = (pts[0].y + pts[1].y) / 2 - rect.top;

    state.userMovedCamera = true;
    state.scale = nextScale;
    state.panX = midX - state.pinchWorldMid.x * state.scale;
    state.panY = midY - state.pinchWorldMid.y * ySign() * state.scale;
    updateZoomReadout();
    scheduleRender();
    return;
  }

  if (!state.isPanning) {
    const hoveredPin = findPinAtScreen(sx, sy, PIN_HIT_RADIUS_PX);
    canvas.classList.toggle("is-pin-hover", hoveredPin !== null);
    return;
  }

  const dx = e.clientX - state.panStartX;
  const dy = e.clientY - state.panStartY;
  if (Math.hypot(dx, dy) > 4) {
    state.didDrag = true;
  }
  state.userMovedCamera = true;
  state.panX = state.panOriginX + dx;
  state.panY = state.panOriginY + dy;
  scheduleRender();
});

function endPointer(e) {
  state.activePointers.delete(e.pointerId);
  if (canvas.hasPointerCapture(e.pointerId)) {
    canvas.releasePointerCapture(e.pointerId);
  }
  if (state.activePointers.size < 2) {
    state.pinchWorldMid = null;
  }
  if (!state.isPanning) return;

  const wasClick = !state.didDrag;
  state.isPanning = false;
  canvas.classList.remove("is-panning");

  if (wasClick && e.type === "pointerup") {
    const rect = canvas.getBoundingClientRect();
    const sx = e.clientX - rect.left;
    const sy = e.clientY - rect.top;
    const hit = findPinAtScreen(sx, sy, PIN_HIT_RADIUS_PX);
    if (hit) {
      selectPin(hit.id, { zoom: false, scrollInspector: true });
    }
  }
}

canvas.addEventListener("pointerup", endPointer);
canvas.addEventListener("pointercancel", endPointer);
canvas.addEventListener("pointerleave", () => {
  canvas.classList.remove("is-on-sheet", "is-pin-hover");
});

canvas.addEventListener(
  "wheel",
  (e) => {
    if (!state.studioOpen) return;
    e.preventDefault();
    state.cameraAnim = null;
    const rect = canvas.getBoundingClientRect();
    const sx = e.clientX - rect.left;
    const sy = e.clientY - rect.top;
    const before = screenToWorld(sx, sy);

    const factor = e.deltaY < 0 ? 1.15 : 1 / 1.15;
    const nextScale = Math.min(MAX_ZOOM_SCALE, Math.max(0.05, state.scale * factor));
    state.userMovedCamera = true;
    state.scale = nextScale;
    state.panX = sx - before.x * state.scale;
    state.panY = sy - before.y * ySign() * state.scale;

    const after = screenToWorld(sx, sy);
    canvas.classList.toggle("is-on-sheet", isWorldPointOnSheet(after.x, after.y));

    updateZoomReadout();
    scheduleRender();
  },
  { passive: false }
);

// ==========================================================================
// Boot (Starts Quietly on State 1 Home Landing Page)
// ==========================================================================
populateSampleSelectors();
initMobileSheetDrag();
syncThemeUi();

const resizeObserver = new ResizeObserver(() => resizeCanvas());
resizeObserver.observe(canvas);

// Clear stale #studio hash on fresh load so visitors land cleanly on the Home Page
if (window.location.hash === "#studio") {
  try {
    window.history.replaceState(
      null,
      "",
      window.location.pathname + window.location.search
    );
  } catch {
    // Ignore restricted history environments
  }
}

worker.postMessage({ type: "boot" });
