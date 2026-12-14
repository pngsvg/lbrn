// Main-thread controller for LBRN CAM multi-format WASM preflight, 60 FPS Canvas 2D renderer,
// truthful Verdict panel, grouped plain-English diagnostics, and click-to-zoom defect pins.

const OP_MOVE_TO = 0;
const OP_LINE_TO = 1;
const OP_CUBIC_TO = 2;
const OP_CLOSE_PATH = 3;

const FLAG_IS_TOOL_LAYER = 1 << 0;
const FLAG_IS_BITMAP = 1 << 1;
const FLAG_DO_OUTPUT_FALSE = 1 << 2;

const IMPLICIT_TOOLTIP = "Implicit default (not saved in LightBurn file)";
const MAX_ZOOM_SCALE = 10000;

const DEFECT_LABELS = {
  MicroGap: "Micro-Gap",
  MicroKink: "Micro-Kink (Minor)",
  DuplicateOverlap: "Duplicate Cut Line",
  PartialOverlap: "Overlapping Cut Line",
  SelfIntersection: "Self-Intersecting Loop",
  CrossingSegments: "Crossing Cut Lines",
  OpenContour: "Open Path",
  TinyStrayContour: "Tiny Stray Speck",
  ZeroLengthSegment: "Zero-Length Segment",
  MicroSegment: "Micro-Segment",
  NarrowBridge: "Narrow Bridge",
  SmallHole: "Small Hole",
  NestedWindingError: "Nested Winding Error",
  UndeclaredUnits: "Missing Physical Units",
  UnsupportedEntity: "Unsupported Feature",
  MissingBackupPath: "Missing Text Outline",
  OutOfBounds: "Out of Bounds",
  Other: "Geometry Issue",
};

const PIN_COLORS = {
  fail: { fill: "rgba(248, 113, 113, 0.28)", stroke: "#f87171", core: "#fee2e2" },
  warn: { fill: "rgba(251, 191, 36, 0.26)", stroke: "#fbbf24", core: "#fef3c7" },
  unsupported: { fill: "rgba(167, 139, 250, 0.28)", stroke: "#a78bfa", core: "#ede9fe" },
};

const canvas = document.getElementById("viewport");
const ctx = canvas.getContext("2d");

const ui = {
  dropzone: document.getElementById("dropzone"),
  dropzoneLabel: document.getElementById("dropzone-label"),
  fileInput: document.getElementById("file-input"),
  btnLoadDemo: document.getElementById("btn-load-demo"),
  btnBenchmark: document.getElementById("btn-benchmark"),
  btnFitView: document.getElementById("btn-fit-view"),
  btnExportSvg: document.getElementById("btn-export-svg"),
  btnTogglePins: document.getElementById("btn-toggle-pins"),
  hudUnits: document.getElementById("hud-units"),
  hudAxisState: document.getElementById("hud-axis-state"),
  viewportToast: document.getElementById("viewport-toast"),
  errorOverlay: document.getElementById("viewport-error"),
  errorTitle: document.getElementById("viewport-error-title"),
  errorMessage: document.getElementById("viewport-error-message"),
  verdictCard: document.getElementById("verdict-card"),
  verdictBadge: document.getElementById("verdict-badge"),
  verdictFormat: document.getElementById("verdict-format"),
  verdictUnits: document.getElementById("verdict-units"),
  verdictSummary: document.getElementById("verdict-summary"),
  verdictCounts: document.getElementById("verdict-counts"),
  diagCount: document.getElementById("diag-count"),
  diagGroups: document.getElementById("diag-groups"),
  layerCountMeta: document.getElementById("layer-count-meta"),
  layerThead: document.getElementById("layer-thead"),
  layerTbody: document.getElementById("layer-tbody"),
  diagVersion: document.getElementById("diag-version"),
  metricActiveLen: document.getElementById("metric-active-len"),
  metricNonOutputLen: document.getElementById("metric-non-output-len"),
  metricBounds: document.getElementById("metric-bounds"),
  metricEntities: document.getElementById("metric-entities"),
  metricParseMs: document.getElementById("metric-parse-ms"),
  metricLintMs: document.getElementById("metric-lint-ms"),
  metricTransferMs: document.getElementById("metric-transfer-ms"),
  metricFirstRenderMs: document.getElementById("metric-first-render-ms"),
  statusState: document.getElementById("status-state"),
  statusParseMs: document.getElementById("status-parse-ms"),
  statusLintMs: document.getElementById("status-lint-ms"),
  statusTransferMs: document.getElementById("status-transfer-ms"),
  statusFirstRenderMs: document.getElementById("status-first-render-ms"),
  statusZoom: document.getElementById("status-zoom"),
  statusCursor: document.getElementById("status-cursor"),
};

const state = {
  coords: null,
  ops: null,
  entitySpans: null,
  entityAabbs: null,
  meta: null,
  layerColors: new Map(),
  layerCodes: new Map(),
  visibleLayers: new Set(),
  yUp: true,
  showPins: true,
  pins: [],
  selectedPinId: null,
  diagElementByPinId: new Map(),
  cssWidth: 1,
  cssHeight: 1,
  dpr: window.devicePixelRatio || 1,
  scale: 4,
  baseScale: 4,
  panX: 0,
  panY: 0,
  userMovedCamera: false,
  isPanning: false,
  didDrag: false,
  panStartX: 0,
  panStartY: 0,
  panOriginX: 0,
  panOriginY: 0,
  cameraAnim: null,
  rafId: null,
  needsRender: false,
  pendingFirstRender: false,
  drawnEntities: 0,
  toastTimer: null,
};

function formatMs(ms) {
  if (!Number.isFinite(ms)) return "—";
  return `${Number(ms).toFixed(2)} ms`;
}

function formatLengthMm(mm) {
  if (!Number.isFinite(mm)) return "0.0 mm";
  if (mm >= 1000) {
    return `${(mm / 1000).toFixed(2)} m`;
  }
  return `${mm.toFixed(1)} mm`;
}

function formatNumber(val, decimals = 1) {
  if (!Number.isFinite(val)) return "—";
  const rounded = Number(val.toFixed(decimals));
  return String(rounded);
}

function formatCoord(val) {
  if (!Number.isFinite(val)) return "0.0";
  const abs = Math.abs(val);
  if (abs > 0 && abs < 0.05) return val.toFixed(4);
  return val.toFixed(2);
}

function humanDefectLabel(code) {
  if (!code) return "Geometry Issue";
  return DEFECT_LABELS[code] || String(code).replace(/([a-z])([A-Z])/g, "$1 $2");
}

function canvasStrokeForHex(hex) {
  if (typeof hex !== "string") return "#e2e8f0";
  const lower = hex.toLowerCase();
  if (lower === "#000000") return "#e2e8f0";
  if (lower === "#0000ff") return "#3b82f6";
  if (lower === "#0000a0") return "#60a5fa";
  return hex;
}

function showToast(text) {
  ui.viewportToast.textContent = text;
  ui.viewportToast.classList.add("is-visible");
  if (state.toastTimer !== null) {
    clearTimeout(state.toastTimer);
  }
  state.toastTimer = setTimeout(() => {
    ui.viewportToast.classList.remove("is-visible");
    state.toastTimer = null;
  }, 2600);
}

function showError(title, message) {
  ui.errorTitle.textContent = title;
  ui.errorMessage.textContent = message;
  ui.errorOverlay.classList.add("is-visible");
  ui.statusState.textContent = "Error";
  ui.statusState.className = "status-value status-state-error";
}

function clearError() {
  ui.errorOverlay.classList.remove("is-visible");
  ui.errorMessage.textContent = "";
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
    if (!state.visibleLayers.has(layerIdx)) {
      continue;
    }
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
  const bounds = computeVisibleBounds() || {
    min_x: 0,
    min_y: 0,
    max_x: 160,
    max_y: 100,
  };

  const minDim = Math.min(state.cssWidth, state.cssHeight);
  const padding = Math.min(88, Math.max(40, Math.round(minDim * 0.1)));
  const availW = Math.max(60, state.cssWidth - padding * 2);
  const availH = Math.max(60, state.cssHeight - padding * 2);

  const w = Math.max(1, bounds.max_x - bounds.min_x);
  const h = Math.max(1, bounds.max_y - bounds.min_y);
  const fitScale = Math.min(availW / w, availH / h);

  state.scale = fitScale;
  state.baseScale = fitScale;

  const cx = (bounds.min_x + bounds.max_x) / 2;
  const cy = (bounds.min_y + bounds.max_y) / 2;
  state.panX = state.cssWidth / 2 - cx * state.scale;
  state.panY = state.cssHeight / 2 - cy * ySign() * state.scale;

  updateZoomLabel();
}

function focusCameraOnPin(pin) {
  if (!pin || !Array.isArray(pin.coord)) return;
  const [wx, wy] = pin.coord;
  if (!Number.isFinite(wx) || !Number.isFinite(wy)) return;

  // Auto-frame view window from measured defect extent_mm when available:
  // clamp(extent_mm * 8.0, 0.4, 15.0) mm; fallback to 1.0 mm for MicroGap, 10.0 mm otherwise.
  let targetWindowMm;
  if (Number.isFinite(pin.extentMm) && pin.extentMm > 0) {
    targetWindowMm = Math.min(15.0, Math.max(0.4, pin.extentMm * 8.0));
  } else {
    targetWindowMm = pin.code === "MicroGap" ? 1.0 : 10.0;
  }
  const minViewportDim = Math.max(120, Math.min(state.cssWidth, state.cssHeight));
  const targetScale = Math.min(
    MAX_ZOOM_SCALE,
    Math.max(state.baseScale * 1.5, minViewportDim / targetWindowMm)
  );
  const targetPanX = state.cssWidth / 2 - wx * targetScale;
  const targetPanY = state.cssHeight / 2 - wy * ySign() * targetScale;

  state.userMovedCamera = true;
  const prefersReduced =
    typeof window.matchMedia === "function" &&
    window.matchMedia("(prefers-reduced-motion: reduce)").matches;

  if (prefersReduced) {
    state.cameraAnim = null;
    state.scale = targetScale;
    state.panX = targetPanX;
    state.panY = targetPanY;
    updateZoomLabel();
    scheduleRender();
    return;
  }

  state.cameraAnim = {
    startTime: performance.now(),
    durationMs: 220,
    fromScale: state.scale,
    toScale: targetScale,
    fromPanX: state.panX,
    toPanX: targetPanX,
    fromPanY: state.panY,
    toPanY: targetPanY,
  };
  scheduleRender();
}

function updateZoomLabel() {
  const pct = Math.round((state.scale / Math.max(1e-6, state.baseScale)) * 100);
  ui.statusZoom.textContent = `Zoom ${pct.toLocaleString()}%`;
}

function scheduleRender() {
  state.needsRender = true;
  if (state.rafId === null) {
    state.rafId = requestAnimationFrame(renderFrame);
  }
}

function chooseGridStep(scale) {
  const targetPx = 28;
  const rawStep = targetPx / scale;
  const steps = [0.001, 0.002, 0.005, 0.01, 0.02, 0.05, 0.1, 0.2, 0.5, 1, 2, 5, 10, 20, 50, 100, 200, 500, 1000];
  for (const step of steps) {
    if (step >= rawStep) return step;
  }
  return 1000;
}

function drawGrid() {
  const step = chooseGridStep(state.scale);
  const majorStep = step * 5;
  const sign = ySign();

  const pTL = screenToWorld(0, 0);
  const pBR = screenToWorld(state.cssWidth, state.cssHeight);

  const minX = Math.min(pTL.x, pBR.x);
  const maxX = Math.max(pTL.x, pBR.x);
  const minY = Math.min(pTL.y, pBR.y);
  const maxY = Math.max(pTL.y, pBR.y);

  const startX = Math.floor(minX / step) * step;
  const endX = Math.ceil(maxX / step) * step;
  const startY = Math.floor(minY / step) * step;
  const endY = Math.ceil(maxY / step) * step;

  ctx.lineWidth = 1;
  ctx.setLineDash([]);

  for (let x = startX; x <= endX + step * 0.1; x += step) {
    const sx = Math.round(state.panX + x * state.scale) + 0.5;
    const rem = Math.abs(x / majorStep - Math.round(x / majorStep));
    const isMajor = rem < 1e-4;
    ctx.strokeStyle = isMajor ? "rgba(148, 163, 184, 0.14)" : "rgba(148, 163, 184, 0.05)";
    ctx.beginPath();
    ctx.moveTo(sx, 0);
    ctx.lineTo(sx, state.cssHeight);
    ctx.stroke();
  }

  for (let y = startY; y <= endY + step * 0.1; y += step) {
    const sy = Math.round(state.panY + y * sign * state.scale) + 0.5;
    const rem = Math.abs(y / majorStep - Math.round(y / majorStep));
    const isMajor = rem < 1e-4;
    ctx.strokeStyle = isMajor ? "rgba(148, 163, 184, 0.14)" : "rgba(148, 163, 184, 0.05)";
    ctx.beginPath();
    ctx.moveTo(0, sy);
    ctx.lineTo(state.cssWidth, sy);
    ctx.stroke();
  }

  const ox = Math.round(state.panX) + 0.5;
  const oy = Math.round(state.panY) + 0.5;

  if (oy >= -1 && oy <= state.cssHeight + 1) {
    ctx.strokeStyle = "rgba(248, 113, 113, 0.30)";
    ctx.beginPath();
    ctx.moveTo(0, oy);
    ctx.lineTo(state.cssWidth, oy);
    ctx.stroke();
  }
  if (ox >= -1 && ox <= state.cssWidth + 1) {
    ctx.strokeStyle = "rgba(74, 222, 128, 0.30)";
    ctx.beginPath();
    ctx.moveTo(ox, 0);
    ctx.lineTo(ox, state.cssHeight);
    ctx.stroke();
  }

  if (ox >= 0 && ox <= state.cssWidth - 32 && oy >= 14 && oy <= state.cssHeight) {
    ctx.fillStyle = "#6c7d94";
    ctx.font = '500 11px ui-monospace, SFMono-Regular, Menlo, monospace';
    ctx.fillText("0,0", ox + 5, oy - 5);
  }
}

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
  const hairline = 1.35 / state.scale;
  const dashPattern = [6 / state.scale, 4 / state.scale];
  // At deep zoom (> 40 px/mm), cull/clip individual segments to the viewport so huge enclosing
  // frames (e.g. dashed tool boundaries) never force Canvas2D to rasterize 100k+ off-screen dashes.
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
    if (!state.visibleLayers.has(layerIdx)) {
      continue;
    }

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
    const styleKey = `${layerIdx}|${isDashed ? 1 : 0}|${isDisabled ? 1 : 0}`;

    if (styleKey !== activeStyleKey) {
      if (drawn > 0 && activeStyleKey !== "") {
        ctx.stroke();
      }
      const hex = state.layerColors.get(layerIdx) || "#e2e8f0";
      ctx.strokeStyle = canvasStrokeForHex(hex);
      ctx.globalAlpha = isDisabled ? 0.48 : 1.0;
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

function drawDefectPins() {
  if (!state.showPins || state.pins.length === 0) {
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
    drawSinglePin(pin, false);
  }

  if (selectedPin !== null) {
    drawSinglePin(selectedPin, true);
  }

  ctx.restore();
}

function drawSinglePin(pin, isSelected) {
  const screen = worldToScreen(pin.coord[0], pin.coord[1]);
  if (
    screen.x < -28 ||
    screen.x > state.cssWidth + 28 ||
    screen.y < -28 ||
    screen.y > state.cssHeight + 28
  ) {
    return;
  }

  const palette = PIN_COLORS[pin.kind] || PIN_COLORS.fail;

  // Constant screen-space halo (7 px radius) + crisp center dot
  ctx.beginPath();
  ctx.arc(screen.x, screen.y, 7, 0, Math.PI * 2);
  ctx.fillStyle = palette.fill;
  ctx.fill();
  ctx.lineWidth = 1.6;
  ctx.strokeStyle = palette.stroke;
  ctx.stroke();

  ctx.beginPath();
  ctx.arc(screen.x, screen.y, 2.6, 0, Math.PI * 2);
  ctx.fillStyle = palette.core;
  ctx.fill();

  if (isSelected) {
    // High-contrast selection ring + 4-tick precision crosshair
    ctx.beginPath();
    ctx.arc(screen.x, screen.y, 13.5, 0, Math.PI * 2);
    ctx.lineWidth = 2;
    ctx.strokeStyle = "#38bdf8";
    ctx.stroke();

    ctx.beginPath();
    ctx.arc(screen.x, screen.y, 16.5, 0, Math.PI * 2);
    ctx.lineWidth = 1;
    ctx.strokeStyle = "rgba(255, 255, 255, 0.72)";
    ctx.stroke();

    ctx.beginPath();
    ctx.moveTo(screen.x - 21, screen.y);
    ctx.lineTo(screen.x - 10, screen.y);
    ctx.moveTo(screen.x + 10, screen.y);
    ctx.lineTo(screen.x + 21, screen.y);
    ctx.moveTo(screen.x, screen.y - 21);
    ctx.lineTo(screen.x, screen.y - 10);
    ctx.moveTo(screen.x, screen.y + 10);
    ctx.lineTo(screen.x, screen.y + 21);
    ctx.lineWidth = 1.2;
    ctx.strokeStyle = "#e0f2fe";
    ctx.stroke();
  }
}

function findPinAtScreen(sx, sy, hitRadiusPx = 12) {
  if (!state.showPins || state.pins.length === 0) return null;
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

  if (state.cameraAnim !== null) {
    const anim = state.cameraAnim;
    const elapsed = performance.now() - anim.startTime;
    const rawT = Math.min(1, Math.max(0, elapsed / anim.durationMs));
    // Smooth ease-out cubic settling curve
    const t = 1 - Math.pow(1 - rawT, 3);

    state.scale = anim.fromScale + (anim.toScale - anim.fromScale) * t;
    state.panX = anim.fromPanX + (anim.toPanX - anim.fromPanX) * t;
    state.panY = anim.fromPanY + (anim.toPanY - anim.fromPanY) * t;
    updateZoomLabel();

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

  const start = performance.now();

  ctx.setTransform(state.dpr, 0, 0, state.dpr, 0, 0);
  ctx.fillStyle = "#0c0f14";
  ctx.fillRect(0, 0, state.cssWidth, state.cssHeight);

  drawGrid();
  drawSceneGeometry();
  drawDefectPins();

  const renderMs = performance.now() - start;
  const totalEntities = state.entitySpans ? state.entitySpans.length / 6 : 0;
  ui.metricEntities.textContent = `${state.drawnEntities.toLocaleString()} / ${totalEntities.toLocaleString()}`;

  if (state.pendingFirstRender) {
    state.pendingFirstRender = false;
    const formatted = formatMs(renderMs);
    ui.statusFirstRenderMs.textContent = formatted;
    ui.metricFirstRenderMs.textContent = formatted;
  }

  if (state.cameraAnim !== null && state.rafId === null) {
    state.rafId = requestAnimationFrame(renderFrame);
  }
}

function resizeCanvas() {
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

function updateDynamicMetrics() {
  const meta = state.meta;
  if (!meta) {
    ui.metricActiveLen.textContent = "—";
    ui.metricNonOutputLen.textContent = "—";
    ui.metricBounds.textContent = "—";
    return;
  }

  let visibleActiveLen = 0;
  let visibleNonOutputLen = 0;

  for (const layer of meta.layers || []) {
    if (!state.visibleLayers.has(layer.index)) {
      continue;
    }
    const isNonOutput = layer.is_tool_layer || !layer.do_output || layer.operation === "Image";
    if (isNonOutput) {
      visibleNonOutputLen += layer.cut_length_mm || 0;
    } else {
      visibleActiveLen += layer.cut_length_mm || 0;
    }
  }

  ui.metricActiveLen.textContent = formatLengthMm(visibleActiveLen);
  ui.metricNonOutputLen.textContent = formatLengthMm(visibleNonOutputLen);

  const bounds = computeVisibleBounds();
  if (bounds) {
    const w = Math.max(0, bounds.max_x - bounds.min_x);
    const h = Math.max(0, bounds.max_y - bounds.min_y);
    ui.metricBounds.textContent = `${w.toFixed(1)} × ${h.toFixed(1)} mm`;
  } else {
    ui.metricBounds.textContent = "—";
  }
}

function renderVerdictCard() {
  const meta = state.meta;
  if (!meta) return;

  // Verdict string comes authoritatively from Rust `cut_ir::Verdict::as_str()` — never recomputed in JS.
  const verdict = String(meta.verdict || "INDETERMINATE");
  const counts = meta.verdict_counts || {
    fail: 0,
    warn: 0,
    unsupported: 0,
    ingest_warnings: 0,
    suppressed_findings: 0,
  };

  ui.verdictCard.setAttribute("data-verdict", verdict);
  ui.verdictBadge.textContent = verdict;
  ui.verdictFormat.textContent = String(meta.format || "unknown").toUpperCase();

  if (meta.units === "undeclared") {
    ui.verdictUnits.textContent = "Undeclared units";
    ui.verdictUnits.className = "verdict-units-warn";
  } else {
    ui.verdictUnits.textContent = `Units: ${meta.units}`;
    ui.verdictUnits.className = "";
  }

  let summary = "";
  if (verdict === "PASS") {
    summary = "Clean — no cut defects found";
  } else if (verdict === "FAIL") {
    const n = counts.fail;
    summary = `${n} geometry defect${n === 1 ? "" : "s"} need attention`;
  } else if (verdict === "INDETERMINATE") {
    if (meta.units === "undeclared" && counts.unsupported > 0) {
      summary = `Cannot verify — missing physical units and ${counts.unsupported} unsupported item${counts.unsupported === 1 ? "" : "s"}`;
    } else if (meta.units === "undeclared") {
      summary = "Cannot verify — file does not declare physical units";
    } else {
      summary = `Cannot verify — ${counts.unsupported} unsupported item${counts.unsupported === 1 ? "" : "s"} skipped`;
    }
  } else {
    const totalWarn = counts.warn + counts.ingest_warnings;
    summary = `${totalWarn} warning${totalWarn === 1 ? "" : "s"} to review before cutting`;
  }
  ui.verdictSummary.textContent = summary;

  const totalWarnings = counts.warn + counts.ingest_warnings;
  const parts = [
    `${counts.fail} defect${counts.fail === 1 ? "" : "s"}`,
    `${counts.unsupported} unsupported`,
    `${totalWarnings} warning${totalWarnings === 1 ? "" : "s"}`,
  ];
  ui.verdictCounts.textContent = parts.join(" · ");

  // Mirror authoritative verdict in status bar
  ui.statusState.textContent = `Verdict: ${verdict}`;
  if (verdict === "PASS") {
    ui.statusState.className = "status-value status-state-ok";
  } else if (verdict === "FAIL") {
    ui.statusState.className = "status-value status-state-error";
  } else if (verdict === "INDETERMINATE") {
    ui.statusState.className = "status-value status-state-indeterminate";
  } else {
    ui.statusState.className = "status-value status-state-warn";
  }
}

function selectPin(pinId, options = { zoom: false, scrollSidebar: false }) {
  state.selectedPinId = pinId;

  for (const [id, el] of state.diagElementByPinId.entries()) {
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

  if (options.scrollSidebar) {
    const el = state.diagElementByPinId.get(pinId);
    if (el && typeof el.scrollIntoView === "function") {
      el.scrollIntoView({ behavior: "smooth", block: "nearest" });
    }
  }
}

function buildDiagnosticEntry(entry, styleClass) {
  const li = document.createElement("li");
  const hasPin = Array.isArray(entry.coord) && entry.coord.length === 2;
  const el = document.createElement(hasPin ? "button" : "div");
  if (hasPin) {
    el.type = "button";
  }
  el.className = `diag-item ${styleClass}${hasPin ? " is-clickable" : ""}`;
  if (hasPin && entry.pinId === state.selectedPinId) {
    el.classList.add("is-selected");
  }

  const top = document.createElement("div");
  top.className = "diag-row-top";

  const title = document.createElement("span");
  title.className = "diag-title";
  const layerSuffix = entry.layerLabel ? ` · ${entry.layerLabel}` : "";
  title.textContent = `${entry.title}${layerSuffix}`;
  top.appendChild(title);

  if (hasPin) {
    const coordSpan = document.createElement("span");
    coordSpan.className = "diag-coords";
    coordSpan.textContent = `(${formatCoord(entry.coord[0])}, ${formatCoord(entry.coord[1])}) mm`;
    top.appendChild(coordSpan);
  }

  el.appendChild(top);

  const detail = document.createElement("div");
  detail.className = "diag-detail";
  detail.textContent = entry.detail;
  el.appendChild(detail);

  if (hasPin) {
    el.dataset.pinId = entry.pinId;
    el.addEventListener("click", () => {
      selectPin(entry.pinId, { zoom: true, scrollSidebar: false });
    });
    state.diagElementByPinId.set(entry.pinId, el);
  }

  li.appendChild(el);
  return li;
}

function renderDiagnostics() {
  const meta = state.meta;
  ui.diagGroups.textContent = "";
  state.pins = [];
  state.diagElementByPinId.clear();

  if (!meta) {
    ui.diagCount.textContent = "0 items";
    const p = document.createElement("p");
    p.className = "empty-note";
    p.textContent = "No defects or warnings.";
    ui.diagGroups.appendChild(p);
    return;
  }

  const failEntries = [];
  const blockerEntries = [];
  const warnEntries = [];

  for (const f of meta.findings || []) {
    const isFail = f.severity === "Fail";
    const pinId = `finding-${f.id}`;
    const coord = Array.isArray(f.pin) && f.pin.length === 2 ? f.pin : null;
    const layerLabel =
      f.layer_index !== null && f.layer_index !== undefined
        ? state.layerCodes.get(f.layer_index) || `L${f.layer_index}`
        : "";

    if (coord) {
      state.pins.push({
        id: pinId,
        kind: isFail ? "fail" : "warn",
        code: f.code,
        coord,
        extentMm: Number.isFinite(f.extent_mm) ? f.extent_mm : null,
        label: humanDefectLabel(f.code),
      });
    }

    const entry = {
      pinId,
      title: humanDefectLabel(f.code),
      layerLabel,
      detail: f.message,
      coord,
    };

    if (isFail) {
      failEntries.push(entry);
    } else {
      warnEntries.push(entry);
    }
  }

  if (meta.units === "undeclared") {
    blockerEntries.push({
      pinId: "blocker-units",
      title: "Missing Physical Units",
      layerLabel: "",
      detail:
        "This file does not specify millimeters or inches. Set explicit units before laser cutting to avoid scale errors.",
      coord: null,
    });
  }

  for (const u of meta.unsupported_entities || []) {
    const pinId = `unsupported-${u.id}`;
    const coord = Array.isArray(u.location) && u.location.length === 2 ? u.location : null;
    if (coord) {
      state.pins.push({
        id: pinId,
        kind: "unsupported",
        code: "UnsupportedEntity",
        coord,
        label: u.tag_or_type,
      });
    }
    blockerEntries.push({
      pinId,
      title: `Unsupported: ${u.tag_or_type}`,
      layerLabel: u.entity_id !== null && u.entity_id !== undefined ? `#${u.entity_id}` : "",
      detail: u.reason,
      coord,
    });
  }

  for (const w of meta.ingest_warnings || []) {
    const pinId = `warning-${w.id}`;
    const coord = Array.isArray(w.location) && w.location.length === 2 ? w.location : null;
    if (coord) {
      state.pins.push({
        id: pinId,
        kind: "warn",
        code: w.code,
        coord,
        label: humanDefectLabel(w.code),
      });
    }
    warnEntries.push({
      pinId,
      title: humanDefectLabel(w.code),
      layerLabel: w.entity_id !== null && w.entity_id !== undefined ? `#${w.entity_id}` : "",
      detail: w.message,
      coord,
    });
  }

  const total = failEntries.length + blockerEntries.length + warnEntries.length;
  ui.diagCount.textContent = `${total} item${total === 1 ? "" : "s"}`;

  if (total === 0) {
    const p = document.createElement("p");
    p.className = "empty-note";
    p.textContent = "Clean geometry — zero defects, blockers, or warnings.";
    ui.diagGroups.appendChild(p);
    return;
  }

  const sections = [
    {
      label: `Cut Defects (${failEntries.length})`,
      headerClass: "is-fail",
      itemClass: "is-fail",
      entries: failEntries,
    },
    {
      label: `Unsupported & Blockers (${blockerEntries.length})`,
      headerClass: "is-indeterminate",
      itemClass: "is-indeterminate",
      entries: blockerEntries,
    },
    {
      label: `Warnings (${warnEntries.length})`,
      headerClass: "is-warn",
      itemClass: "is-warn",
      entries: warnEntries,
    },
  ];

  for (const sec of sections) {
    if (sec.entries.length === 0) continue;

    const wrap = document.createElement("div");
    const heading = document.createElement("h3");
    heading.className = `diag-group-header ${sec.headerClass}`;
    heading.textContent = sec.label;
    wrap.appendChild(heading);

    const list = document.createElement("ul");
    list.className = "diag-feed";
    for (const entry of sec.entries) {
      list.appendChild(buildDiagnosticEntry(entry, sec.itemClass));
    }
    wrap.appendChild(list);
    ui.diagGroups.appendChild(wrap);
  }

  const suppressed = meta.verdict_counts ? meta.verdict_counts.suppressed_findings : 0;
  if (suppressed > 0) {
    const note = document.createElement("p");
    note.className = "diag-suppressed";
    note.textContent = `+${suppressed.toLocaleString()} additional findings capped per category`;
    ui.diagGroups.appendChild(note);
  }
}

function createValueCell(resolvedField, formatter, extraClass = "") {
  const td = document.createElement("td");
  if (extraClass) {
    td.className = extraClass;
  }
  const text = formatter(resolvedField.value);
  if (resolvedField.source === "ImplicitDefault") {
    const span = document.createElement("span");
    span.className = "val-implicit";
    span.title = IMPLICIT_TOOLTIP;
    span.textContent = text;
    td.appendChild(span);
  } else {
    td.textContent = text;
  }
  return td;
}

function createEyeIcon(visible) {
  const svgNS = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(svgNS, "svg");
  svg.setAttribute("width", "15");
  svg.setAttribute("height", "15");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("fill", "none");
  svg.setAttribute("stroke", "currentColor");
  svg.setAttribute("stroke-width", "2");
  svg.setAttribute("stroke-linecap", "round");
  svg.setAttribute("stroke-linejoin", "round");
  svg.setAttribute("aria-hidden", "true");

  const path = document.createElementNS(svgNS, "path");
  path.setAttribute("d", "M2 12s3.5-7 10-7 10 7 10 7-3.5 7-10 7-10-7-10-7Z");
  svg.appendChild(path);

  const circle = document.createElementNS(svgNS, "circle");
  circle.setAttribute("cx", "12");
  circle.setAttribute("cy", "12");
  circle.setAttribute("r", "3");
  svg.appendChild(circle);

  if (!visible) {
    const slash = document.createElementNS(svgNS, "path");
    slash.setAttribute("d", "M3 3l18 18");
    svg.appendChild(slash);
  }
  return svg;
}

function renderLayerTable() {
  const meta = state.meta;
  ui.layerTbody.textContent = "";

  const isLbrn = meta && (meta.format === "lbrn" || meta.format === "lbrn2");

  // Adapt table header cleanly between LightBurn (full cut settings) and SVG/DXF (operation + contours + length).
  ui.layerThead.textContent = "";
  const headTr = document.createElement("tr");
  const cols = isLbrn
    ? [
        { text: "Vis", num: false },
        { text: "Layer", num: false },
        { text: "Name", num: false },
        { text: "Mode", num: false },
        { text: "Spd", num: true },
        { text: "Pwr", num: true },
        { text: "Pass", num: true },
        { text: "Kerf", num: true },
        { text: "Len", num: true },
      ]
    : [
        { text: "Vis", num: false },
        { text: "Layer", num: false },
        { text: "Name", num: false },
        { text: "Op", num: false },
        { text: "Paths", num: true },
        { text: "Len", num: true },
      ];
  for (const col of cols) {
    const th = document.createElement("th");
    th.scope = "col";
    if (col.num) th.className = "num";
    th.textContent = col.text;
    headTr.appendChild(th);
  }
  ui.layerThead.appendChild(headTr);

  if (!meta || !meta.layers || meta.layers.length === 0) {
    ui.layerCountMeta.textContent = "0 layers";
    const tr = document.createElement("tr");
    const td = document.createElement("td");
    td.colSpan = cols.length;
    td.className = "empty-note";
    td.textContent = "No cut or tool layers found.";
    tr.appendChild(td);
    ui.layerTbody.appendChild(tr);
    return;
  }

  ui.layerCountMeta.textContent = `${meta.layers.length} layer${meta.layers.length === 1 ? "" : "s"}`;

  for (const layer of meta.layers) {
    const isVisible = state.visibleLayers.has(layer.index);
    const resolved = layer.resolved || null;
    const isNoOutput = !layer.is_tool_layer && layer.do_output === false;

    const tr = document.createElement("tr");
    tr.className = "layer-row";
    if (!isVisible) tr.classList.add("is-hidden");
    if (isNoOutput) tr.classList.add("is-no-output");

    // Visibility Eye Toggle
    const visTd = document.createElement("td");
    const eyeBtn = document.createElement("button");
    eyeBtn.type = "button";
    eyeBtn.className = "eye-btn";
    eyeBtn.setAttribute("aria-pressed", String(isVisible));
    eyeBtn.setAttribute(
      "aria-label",
      `${isVisible ? "Hide" : "Show"} layer ${layer.code} ${layer.name}`
    );
    eyeBtn.title = isVisible ? `Hide ${layer.code}` : `Show ${layer.code}`;
    eyeBtn.appendChild(createEyeIcon(isVisible));
    eyeBtn.addEventListener("click", () => {
      if (state.visibleLayers.has(layer.index)) {
        state.visibleLayers.delete(layer.index);
      } else {
        state.visibleLayers.add(layer.index);
      }
      renderLayerTable();
      updateDynamicMetrics();
      scheduleRender();
    });
    visTd.appendChild(eyeBtn);
    tr.appendChild(visTd);

    // Swatch + Code
    const codeTd = document.createElement("td");
    const idWrap = document.createElement("span");
    idWrap.className = "layer-id-wrap";
    const swatch = document.createElement("span");
    swatch.className = "layer-swatch";
    swatch.style.backgroundColor = layer.hex_color;
    swatch.title = `${layer.code} (${layer.hex_color})`;
    const codeSpan = document.createElement("span");
    codeSpan.className = "layer-code";
    codeSpan.textContent = layer.code;
    idWrap.appendChild(swatch);
    idWrap.appendChild(codeSpan);
    codeTd.appendChild(idWrap);
    tr.appendChild(codeTd);

    if (isLbrn && resolved) {
      const nameTd = createValueCell(resolved.name, (v) => String(v), "layer-name-cell");
      nameTd.title =
        resolved.name.source === "ImplicitDefault"
          ? `${resolved.name.value} — ${IMPLICIT_TOOLTIP}`
          : resolved.name.value;
      tr.appendChild(nameTd);

      tr.appendChild(createValueCell(resolved.mode, (v) => String(v), "layer-mode"));

      if (layer.is_tool_layer) {
        for (let k = 0; k < 4; k += 1) {
          const dashTd = document.createElement("td");
          dashTd.className = "num";
          dashTd.textContent = "—";
          tr.appendChild(dashTd);
        }
      } else {
        tr.appendChild(createValueCell(resolved.speed, (v) => formatNumber(v, 0), "num"));
        tr.appendChild(createValueCell(resolved.max_power, (v) => `${formatNumber(v, 0)}%`, "num"));
        tr.appendChild(createValueCell(resolved.num_passes, (v) => String(v), "num"));
        tr.appendChild(createValueCell(resolved.kerf, (v) => formatNumber(v, 2), "num"));
      }
    } else {
      const nameTd = document.createElement("td");
      nameTd.className = "layer-name-cell";
      nameTd.textContent = layer.name;
      nameTd.title = layer.name;
      tr.appendChild(nameTd);

      const opTd = document.createElement("td");
      opTd.className = "layer-mode";
      opTd.textContent = layer.is_tool_layer ? "Tool" : String(layer.operation || "Cut");
      tr.appendChild(opTd);

      const cntTd = document.createElement("td");
      cntTd.className = "num";
      cntTd.textContent = String(layer.contour_count || 0);
      tr.appendChild(cntTd);
    }

    const lenTd = document.createElement("td");
    lenTd.className = "num";
    lenTd.textContent = layer.cut_length_mm > 0 ? formatLengthMm(layer.cut_length_mm) : "—";
    tr.appendChild(lenTd);

    ui.layerTbody.appendChild(tr);

    if (isLbrn && Array.isArray(layer.sub_layers) && layer.sub_layers.length > 0) {
      layer.sub_layers.forEach((sub, idx) => {
        const subTr = document.createElement("tr");
        subTr.className = "sublayer-row";
        if (!isVisible) subTr.classList.add("is-hidden");

        subTr.appendChild(document.createElement("td"));

        const subCode = document.createElement("td");
        subCode.colSpan = 2;
        const labelSpan = document.createElement("span");
        labelSpan.className = "sublayer-label";
        labelSpan.textContent = sub.name ? `↳ Sub ${idx} · ${sub.name}` : `↳ Sub ${idx}`;
        subCode.appendChild(labelSpan);
        subTr.appendChild(subCode);

        const subMode = document.createElement("td");
        subMode.textContent = sub.mode || sub.cut_type || "SubLayer";
        subTr.appendChild(subMode);

        const subSpeed = document.createElement("td");
        subSpeed.className = "num";
        subSpeed.textContent =
          sub.speed !== null && sub.speed !== undefined ? formatNumber(sub.speed, 0) : "—";
        subTr.appendChild(subSpeed);

        const subPower = document.createElement("td");
        subPower.className = "num";
        subPower.textContent =
          sub.max_power !== null && sub.max_power !== undefined
            ? `${formatNumber(sub.max_power, 0)}%`
            : "—";
        subTr.appendChild(subPower);

        const subPasses = document.createElement("td");
        subPasses.className = "num";
        subPasses.textContent =
          sub.num_passes !== null && sub.num_passes !== undefined ? String(sub.num_passes) : "—";
        subTr.appendChild(subPasses);

        const subKerf = document.createElement("td");
        subKerf.className = "num";
        subKerf.textContent =
          sub.kerf !== null && sub.kerf !== undefined ? formatNumber(sub.kerf, 2) : "—";
        subTr.appendChild(subKerf);

        const subLen = document.createElement("td");
        subLen.className = "num";
        subLen.textContent = "—";
        subTr.appendChild(subLen);

        ui.layerTbody.appendChild(subTr);
      });
    }
  }
}

// Built-in rich multi-layer workshop demo .lbrn2 fixture (upright in Y-up coordinates,
// with intentional preflight findings so click-to-zoom pins are testable out of the box).
function buildDemoLbrn2() {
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

// Generates a valid 50,000-node .lbrn2 XML document locally in JS (250 paths x 200 nodes = 50,000 nodes).
function build50kNodeBenchmarkLbrn2() {
  const cols = 25;
  const rows = 10;
  const nodesPerPath = 200;
  const cellW = 18;
  const cellH = 18;
  const layerCycle = [0, 1, 2, 5];

  const parts = [
    '<?xml version="1.0" encoding="UTF-8"?>\n',
    '<LightBurnProject AppVersion="1.6.00" FormatVersion="1">\n',
    '  <CutSetting type="Cut"><index Value="0"/><name Value="Profile A"/><speed Value="22"/><maxPower Value="80"/></CutSetting>\n',
    '  <CutSetting type="Cut"><index Value="1"/><name Value="Profile B"/><speed Value="35"/><maxPower Value="65"/></CutSetting>\n',
    '  <CutSetting type="Cut"><index Value="2"/><name Value="Score Pass"/><speed Value="95"/><maxPower Value="25"/></CutSetting>\n',
    '  <CutSetting type="Cut"><index Value="5"/><name Value="Fast Mark"/><speed Value="160"/><maxPower Value="20"/></CutSetting>\n',
    '  <CutSetting type="Tool"><index Value="30"/><name Value="Sheet Frame"/></CutSetting>\n',
    `  <Shape Type="Rect" CutIndex="30" W="${cols * cellW + 12}" H="${rows * cellH + 12}" Cr="0"><XForm>1 0 0 1 ${(cols * cellW) / 2} ${(rows * cellH) / 2}</XForm></Shape>\n`,
  ];

  const primChunks = [];
  for (let i = 0; i < nodesPerPath; i += 1) {
    primChunks.push(`L${i} ${(i + 1) % nodesPerPath}`);
  }
  const sharedPrimList = primChunks.join("");

  const vertChunks = [];
  for (let i = 0; i < nodesPerPath; i += 1) {
    const theta = (Math.PI * 2 * i) / nodesPerPath;
    const r = 6.2 + 0.9 * Math.sin(theta * 10);
    const vx = (r * Math.cos(theta)).toFixed(2);
    const vy = (r * Math.sin(theta)).toFixed(2);
    vertChunks.push(`V${vx} ${vy}`);
  }
  const sharedVertList = vertChunks.join("");

  let shapeIdx = 0;
  for (let r = 0; r < rows; r += 1) {
    for (let c = 0; c < cols; c += 1) {
      const cutIndex = layerCycle[shapeIdx % layerCycle.length];
      const cx = (c + 0.5) * cellW;
      const cy = (r + 0.5) * cellH;
      parts.push(
        `  <Shape Type="Path" CutIndex="${cutIndex}"><XForm>1 0 0 1 ${cx.toFixed(1)} ${cy.toFixed(1)}</XForm><VertList>${sharedVertList}</VertList><PrimList>${sharedPrimList}</PrimList></Shape>\n`
      );
      shapeIdx += 1;
    }
  }

  parts.push("</LightBurnProject>\n");
  return parts.join("");
}

function sendBytesToWorker(uint8Array, name, source) {
  clearError();
  ui.statusState.textContent = source === "benchmark" ? "Running 50k benchmark…" : "Preflighting…";
  ui.statusState.className = "status-value";

  const copy = uint8Array.slice();
  worker.postMessage(
    {
      type: "preflight-bytes",
      buffer: copy.buffer,
      name,
      source,
    },
    [copy.buffer]
  );
}

function loadDemoFile() {
  const xml = buildDemoLbrn2();
  const bytes = new TextEncoder().encode(xml);
  sendBytesToWorker(bytes, "workshop-demo.lbrn2", "demo");
}

function run50kBenchmark() {
  const xml = build50kNodeBenchmarkLbrn2();
  const bytes = new TextEncoder().encode(xml);
  sendBytesToWorker(bytes, "benchmark-50k-nodes.lbrn2", "benchmark");
}

// Boot ES module Web Worker
const worker = new Worker("./worker.js", { type: "module" });

worker.addEventListener("message", (event) => {
  const msg = event.data;
  if (!msg || typeof msg !== "object") {
    return;
  }

  if (msg.type === "ready") {
    ui.diagVersion.textContent = `lbrn v${msg.wasmVersion}`;
    ui.statusState.textContent = "WASM Ready";
    ui.statusState.className = "status-value status-state-ok";
    loadDemoFile();
    return;
  }

  if (msg.type === "preflight-result" || msg.type === "parse-result") {
    const receivedEpochMs = performance.timeOrigin + performance.now();
    const transferMs = Math.max(0, receivedEpochMs - Number(msg.sentEpochMs || receivedEpochMs));

    clearError();
    state.coords = new Float32Array(msg.coordsBuffer);
    state.ops = new Uint8Array(msg.opsBuffer);
    state.entitySpans = new Uint32Array(msg.entitySpansBuffer);
    state.entityAabbs = new Float32Array(msg.entityAabbsBuffer);
    state.meta = JSON.parse(msg.metaJson);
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
    ui.hudAxisState.textContent = state.yUp ? "Y-axis: up" : "Y-axis: down (SVG)";
    ui.hudUnits.textContent =
      state.meta.units === "undeclared"
        ? "Units: undeclared"
        : `Units: ${state.meta.units || "mm"}`;

    const kb = (msg.byteLength / 1024).toFixed(1);
    ui.dropzoneLabel.textContent = `${msg.name} (${kb} KB)`;

    const canExportLbrnSvg = state.meta.format === "lbrn" || state.meta.format === "lbrn2";
    ui.btnExportSvg.disabled = !canExportLbrnSvg;
    ui.btnExportSvg.title = canExportLbrnSvg
      ? "Export visible LightBurn layers to deterministic SVG"
      : "Clean SVG export is available for LightBurn (.lbrn / .lbrn2) files";

    const parseMs =
      state.meta.metrics && Number.isFinite(state.meta.metrics.parse_ms)
        ? state.meta.metrics.parse_ms
        : Number(msg.totalWorkerMs || 0);
    const lintMs =
      state.meta.metrics && Number.isFinite(state.meta.metrics.lint_ms)
        ? state.meta.metrics.lint_ms
        : 0;

    const parseStr = formatMs(parseMs);
    const lintStr = formatMs(lintMs);
    const transferStr = formatMs(transferMs);

    ui.statusParseMs.textContent = parseStr;
    ui.statusLintMs.textContent = lintStr;
    ui.statusTransferMs.textContent = transferStr;
    ui.metricParseMs.textContent = parseStr;
    ui.metricLintMs.textContent = lintStr;
    ui.metricTransferMs.textContent = transferStr;
    ui.diagVersion.textContent = `lbrn v${msg.wasmVersion}`;

    renderVerdictCard();
    renderDiagnostics();
    renderLayerTable();
    updateDynamicMetrics();

    state.userMovedCamera = false;
    state.pendingFirstRender = true;
    fitViewToBounds();
    scheduleRender();

    if (msg.source === "benchmark") {
      showToast(`50k Benchmark: Parse ${parseStr} · Lint ${lintStr} · Transfer ${transferStr}`);
    }
    return;
  }

  if (msg.type === "svg-result") {
    const blob = new Blob([msg.svg], { type: "image/svg+xml;charset=utf-8" });
    const url = URL.createObjectURL(blob);
    const link = document.createElement("a");
    link.href = url;
    link.download = msg.fileName || "export.svg";
    document.body.appendChild(link);
    link.click();
    link.remove();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
    showToast(`Exported ${msg.fileName} (${formatMs(msg.exportMs)})`);
    return;
  }

  if (msg.type === "error") {
    const title = msg.action === "export-svg" ? "SVG Export Error" : "Preflight / Worker Error";
    showError(title, msg.message || "Unknown worker error.");
  }
});

worker.addEventListener("error", (event) => {
  showError("Worker Fault", event.message || "Unhandled Web Worker error.");
});

// Toolbar actions
ui.btnLoadDemo.addEventListener("click", loadDemoFile);
ui.btnBenchmark.addEventListener("click", run50kBenchmark);

ui.btnFitView.addEventListener("click", () => {
  state.userMovedCamera = false;
  fitViewToBounds();
  scheduleRender();
});

ui.btnTogglePins.addEventListener("click", () => {
  state.showPins = !state.showPins;
  ui.btnTogglePins.setAttribute("aria-pressed", String(state.showPins));
  scheduleRender();
});

ui.btnExportSvg.addEventListener("click", () => {
  if (!state.meta) return;
  const visibleLayers = Array.from(state.visibleLayers).sort((a, b) => a - b);
  worker.postMessage({
    type: "export-svg",
    visibleLayers,
  });
});

// File dropzone & file picker
async function handleSelectedFile(file) {
  if (!file) return;
  try {
    const buffer = await file.arrayBuffer();
    sendBytesToWorker(new Uint8Array(buffer), file.name, "file");
  } catch (err) {
    showError("File Read Error", err instanceof Error ? err.message : String(err));
  }
}

ui.fileInput.addEventListener("change", () => {
  handleSelectedFile(ui.fileInput.files?.[0] || null);
  ui.fileInput.value = "";
});

["dragenter", "dragover"].forEach((evt) => {
  ui.dropzone.addEventListener(evt, (e) => {
    e.preventDefault();
    ui.dropzone.classList.add("is-dragover");
  });
});

["dragleave", "drop"].forEach((evt) => {
  ui.dropzone.addEventListener(evt, (e) => {
    e.preventDefault();
    ui.dropzone.classList.remove("is-dragover");
  });
});

ui.dropzone.addEventListener("drop", (e) => {
  const file = e.dataTransfer?.files?.[0] || null;
  handleSelectedFile(file);
});

// Pan, zoom, and direct canvas pin click-to-select interactions
canvas.addEventListener("pointerdown", (e) => {
  state.cameraAnim = null;
  state.isPanning = true;
  state.didDrag = false;
  state.panStartX = e.clientX;
  state.panStartY = e.clientY;
  state.panOriginX = state.panX;
  state.panOriginY = state.panY;
  canvas.classList.add("is-panning");
  canvas.setPointerCapture(e.pointerId);
});

canvas.addEventListener("pointermove", (e) => {
  const rect = canvas.getBoundingClientRect();
  const sx = e.clientX - rect.left;
  const sy = e.clientY - rect.top;
  const world = screenToWorld(sx, sy);
  const decimals = state.scale >= 200 ? 4 : state.scale >= 20 ? 3 : 1;
  ui.statusCursor.textContent = `X ${world.x.toFixed(decimals)} mm · Y ${world.y.toFixed(decimals)} mm`;

  if (!state.isPanning) {
    const hoveredPin = findPinAtScreen(sx, sy, 12);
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

function endPan(e) {
  if (!state.isPanning) return;
  const wasClick = !state.didDrag;
  state.isPanning = false;
  canvas.classList.remove("is-panning");
  if (canvas.hasPointerCapture(e.pointerId)) {
    canvas.releasePointerCapture(e.pointerId);
  }

  if (wasClick && e.type === "pointerup") {
    const rect = canvas.getBoundingClientRect();
    const sx = e.clientX - rect.left;
    const sy = e.clientY - rect.top;
    const hit = findPinAtScreen(sx, sy, 13);
    if (hit) {
      selectPin(hit.id, { zoom: false, scrollSidebar: true });
    }
  }
}

canvas.addEventListener("pointerup", endPan);
canvas.addEventListener("pointercancel", endPan);

canvas.addEventListener(
  "wheel",
  (e) => {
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

    updateZoomLabel();
    scheduleRender();
  },
  { passive: false }
);

const resizeObserver = new ResizeObserver(() => resizeCanvas());
resizeObserver.observe(canvas);
resizeCanvas();

worker.postMessage({ type: "boot" });
