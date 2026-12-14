// Main-thread controller for LBRN CAM PR #1B 60 FPS Canvas 2D & WASM workshop bench.

const OP_MOVE_TO = 0;
const OP_LINE_TO = 1;
const OP_CUBIC_TO = 2;
const OP_CLOSE_PATH = 3;

const FLAG_IS_TOOL_LAYER = 1 << 0;
const FLAG_IS_BITMAP = 1 << 1;
const FLAG_DO_OUTPUT_FALSE = 1 << 2;

const IMPLICIT_TOOLTIP = "Implicit default (not saved in LightBurn file)";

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
  hudMirrorState: document.getElementById("hud-mirror-state"),
  viewportToast: document.getElementById("viewport-toast"),
  errorOverlay: document.getElementById("viewport-error"),
  errorTitle: document.getElementById("viewport-error-title"),
  errorMessage: document.getElementById("viewport-error-message"),
  layerCountMeta: document.getElementById("layer-count-meta"),
  layerTbody: document.getElementById("layer-tbody"),
  diagVersion: document.getElementById("diag-version"),
  metricActiveLen: document.getElementById("metric-active-len"),
  metricNonOutputLen: document.getElementById("metric-non-output-len"),
  metricBounds: document.getElementById("metric-bounds"),
  metricEntities: document.getElementById("metric-entities"),
  metricParseMs: document.getElementById("metric-parse-ms"),
  metricTransferMs: document.getElementById("metric-transfer-ms"),
  metricFirstRenderMs: document.getElementById("metric-first-render-ms"),
  metricNodes: document.getElementById("metric-nodes"),
  diagCount: document.getElementById("diag-count"),
  diagFeed: document.getElementById("diag-feed"),
  statusState: document.getElementById("status-state"),
  statusParseMs: document.getElementById("status-parse-ms"),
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
  visibleLayers: new Set(),
  mirrorY: false,
  cssWidth: 1,
  cssHeight: 1,
  dpr: window.devicePixelRatio || 1,
  scale: 4,
  baseScale: 4,
  panX: 0,
  panY: 0,
  userMovedCamera: false,
  isPanning: false,
  panStartX: 0,
  panStartY: 0,
  panOriginX: 0,
  panOriginY: 0,
  rafId: null,
  needsRender: false,
  pendingFirstRender: false,
  drawnEntities: 0,
  toastTimer: null,
};

function formatMs(ms) {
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

function canvasStrokeForHex(hex) {
  // Preserve canonical LightBurn hex in swatches and SVG, while lifting near-black/deep-blue
  // layers on the dark #0c0f14 viewport for crisp workshop readability.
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
  return state.mirrorY ? -1 : 1;
}

function screenToWorld(sx, sy) {
  return {
    x: (sx - state.panX) / state.scale,
    y: ((sy - state.panY) / state.scale) * ySign(),
  };
}

function computeVisibleBounds() {
  const spans = state.entitySpans;
  const aabbs = state.entityAabbs;
  if (!spans || !aabbs || spans.length === 0) {
    return state.meta && state.meta.bounds ? state.meta.bounds : null;
  }

  let minX = Infinity;
  let minY = Infinity;
  let maxX = -Infinity;
  let maxY = -Infinity;
  let found = false;

  const count = spans.length / 6;
  for (let i = 0; i < count; i += 1) {
    const cutIndex = spans[i * 6 + 1];
    if (!state.visibleLayers.has(cutIndex)) {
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
    return state.meta && state.meta.bounds ? state.meta.bounds : null;
  }

  return { min_x: minX, min_y: minY, max_x: maxX, max_y: maxY };
}

function fitViewToBounds() {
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

function updateZoomLabel() {
  const pct = Math.round((state.scale / Math.max(1e-6, state.baseScale)) * 100);
  ui.statusZoom.textContent = `Zoom ${pct}%`;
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
  const steps = [0.5, 1, 2, 5, 10, 20, 50, 100, 200, 500, 1000];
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

  for (let x = startX; x <= endX; x += step) {
    const sx = Math.round(state.panX + x * state.scale) + 0.5;
    const isMajor = Math.abs(x % majorStep) < 1e-4;
    ctx.strokeStyle = isMajor ? "rgba(148, 163, 184, 0.14)" : "rgba(148, 163, 184, 0.05)";
    ctx.beginPath();
    ctx.moveTo(sx, 0);
    ctx.lineTo(sx, state.cssHeight);
    ctx.stroke();
  }

  for (let y = startY; y <= endY; y += step) {
    const sy = Math.round(state.panY + y * sign * state.scale) + 0.5;
    const isMajor = Math.abs(y % majorStep) < 1e-4;
    ctx.strokeStyle = isMajor ? "rgba(148, 163, 184, 0.14)" : "rgba(148, 163, 184, 0.05)";
    ctx.beginPath();
    ctx.moveTo(0, sy);
    ctx.lineTo(state.cssWidth, sy);
    ctx.stroke();
  }

  const ox = Math.round(state.panX) + 0.5;
  const oy = Math.round(state.panY) + 0.5;

  if (oy >= -1 && oy <= state.cssHeight + 1) {
    ctx.strokeStyle = "rgba(248, 113, 113, 0.32)";
    ctx.beginPath();
    ctx.moveTo(0, oy);
    ctx.lineTo(state.cssWidth, oy);
    ctx.stroke();
  }
  if (ox >= -1 && ox <= state.cssWidth + 1) {
    ctx.strokeStyle = "rgba(74, 222, 128, 0.32)";
    ctx.beginPath();
    ctx.moveTo(ox, 0);
    ctx.lineTo(ox, state.cssHeight);
    ctx.stroke();
  }

  if (ox >= 0 && ox <= state.cssWidth - 32 && oy >= 14 && oy <= state.cssHeight) {
    ctx.fillStyle = "#697a91";
    ctx.font = '500 11px ui-monospace, SFMono-Regular, Menlo, monospace';
    ctx.fillText("0,0", ox + 5, oy - 5);
  }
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
  const hairline = 1.25 / state.scale;
  const dashPattern = [6 / state.scale, 4 / state.scale];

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
    const cutIndex = spans[sp + 1];
    if (!state.visibleLayers.has(cutIndex)) {
      continue;
    }

    // Frustum culling against entity world AABB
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
    const styleKey = `${cutIndex}|${isDashed ? 1 : 0}|${isDisabled ? 1 : 0}`;

    if (styleKey !== activeStyleKey) {
      if (drawn > 0 && activeStyleKey !== "") {
        ctx.stroke();
      }
      const hex = state.layerColors.get(cutIndex) || "#e2e8f0";
      ctx.strokeStyle = canvasStrokeForHex(hex);
      ctx.globalAlpha = isDisabled ? 0.5 : 1.0;
      ctx.setLineDash(isDashed ? dashPattern : []);
      ctx.beginPath();
      activeStyleKey = styleKey;
    }

    const opEnd = opStart + opLen;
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

    drawn += 1;
  }

  if (drawn > 0 && activeStyleKey !== "") {
    ctx.stroke();
  }

  ctx.restore();
  state.drawnEntities = drawn;
}

function renderFrame() {
  state.rafId = null;
  if (!state.needsRender) {
    return;
  }
  state.needsRender = false;

  const start = performance.now();

  ctx.setTransform(state.dpr, 0, 0, state.dpr, 0, 0);
  ctx.fillStyle = "#0c0f14";
  ctx.fillRect(0, 0, state.cssWidth, state.cssHeight);

  drawGrid();
  drawSceneGeometry();

  const renderMs = performance.now() - start;
  const totalEntities = state.entitySpans ? state.entitySpans.length / 6 : 0;
  ui.metricEntities.textContent = `${state.drawnEntities.toLocaleString()} / ${totalEntities.toLocaleString()}`;

  if (state.pendingFirstRender) {
    state.pendingFirstRender = false;
    const formatted = formatMs(renderMs);
    ui.statusFirstRenderMs.textContent = formatted;
    ui.metricFirstRenderMs.textContent = formatted;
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

  for (const layer of meta.layers) {
    if (!state.visibleLayers.has(layer.cut_index)) {
      continue;
    }
    const doOutput = layer.resolved && layer.resolved.do_output ? layer.resolved.do_output.value : true;
    if (layer.is_tool_layer || !doOutput) {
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

  if (!meta || !meta.layers || meta.layers.length === 0) {
    ui.layerCountMeta.textContent = "0 layers";
    const tr = document.createElement("tr");
    const td = document.createElement("td");
    td.colSpan = 9;
    td.className = "empty-note";
    td.textContent = "No cut or tool layers found.";
    tr.appendChild(td);
    ui.layerTbody.appendChild(tr);
    return;
  }

  ui.layerCountMeta.textContent = `${meta.layers.length} layer${meta.layers.length === 1 ? "" : "s"}`;

  for (const layer of meta.layers) {
    const isVisible = state.visibleLayers.has(layer.cut_index);
    const resolved = layer.resolved;
    const isNoOutput = !layer.is_tool_layer && resolved.do_output && resolved.do_output.value === false;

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
      `${isVisible ? "Hide" : "Show"} layer ${layer.code} ${resolved.name.value}`
    );
    eyeBtn.title = isVisible ? `Hide ${layer.code}` : `Show ${layer.code}`;
    eyeBtn.appendChild(createEyeIcon(isVisible));
    eyeBtn.addEventListener("click", () => {
      if (state.visibleLayers.has(layer.cut_index)) {
        state.visibleLayers.delete(layer.cut_index);
      } else {
        state.visibleLayers.add(layer.cut_index);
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

    // Name
    const nameTd = createValueCell(resolved.name, (v) => String(v), "layer-name-cell");
    nameTd.title = resolved.name.source === "ImplicitDefault"
      ? `${resolved.name.value} — ${IMPLICIT_TOOLTIP}`
      : resolved.name.value;
    tr.appendChild(nameTd);

    // Mode
    tr.appendChild(createValueCell(resolved.mode, (v) => String(v), "layer-mode"));

    // Speed, Power, Passes, Kerf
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

    // Cut Length
    const lenTd = document.createElement("td");
    lenTd.className = "num";
    lenTd.textContent = layer.cut_length_mm > 0 ? formatLengthMm(layer.cut_length_mm) : "—";
    tr.appendChild(lenTd);

    ui.layerTbody.appendChild(tr);

    // Nested <SubLayer> rows
    if (Array.isArray(layer.sub_layers) && layer.sub_layers.length > 0) {
      layer.sub_layers.forEach((sub, idx) => {
        const subTr = document.createElement("tr");
        subTr.className = "sublayer-row";
        if (!isVisible) subTr.classList.add("is-hidden");

        const emptyVis = document.createElement("td");
        subTr.appendChild(emptyVis);

        const subCode = document.createElement("td");
        subCode.colSpan = 2;
        const labelSpan = document.createElement("span");
        labelSpan.className = "sublayer-label";
        const subTitle = sub.name ? `↳ Sub ${idx} · ${sub.name}` : `↳ Sub ${idx}`;
        labelSpan.textContent = subTitle;
        subCode.appendChild(labelSpan);
        subTr.appendChild(subCode);

        const subMode = document.createElement("td");
        subMode.textContent = sub.mode || sub.cut_type || "SubLayer";
        subTr.appendChild(subMode);

        const subSpeed = document.createElement("td");
        subSpeed.className = "num";
        subSpeed.textContent = sub.speed !== null && sub.speed !== undefined ? formatNumber(sub.speed, 0) : "—";
        subTr.appendChild(subSpeed);

        const subPower = document.createElement("td");
        subPower.className = "num";
        subPower.textContent =
          sub.max_power !== null && sub.max_power !== undefined ? `${formatNumber(sub.max_power, 0)}%` : "—";
        subTr.appendChild(subPower);

        const subPasses = document.createElement("td");
        subPasses.className = "num";
        subPasses.textContent =
          sub.num_passes !== null && sub.num_passes !== undefined ? String(sub.num_passes) : "—";
        subTr.appendChild(subPasses);

        const subKerf = document.createElement("td");
        subKerf.className = "num";
        subKerf.textContent = sub.kerf !== null && sub.kerf !== undefined ? formatNumber(sub.kerf, 2) : "—";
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

function renderDiagnostics() {
  const meta = state.meta;
  ui.diagFeed.textContent = "";

  const warnings = meta && Array.isArray(meta.warnings) ? meta.warnings : [];
  const unsupported = meta && Array.isArray(meta.unsupported_features) ? meta.unsupported_features : [];
  const total = warnings.length + unsupported.length;

  ui.diagCount.textContent = `${total} item${total === 1 ? "" : "s"}`;

  if (total === 0) {
    const li = document.createElement("li");
    li.className = "empty-note";
    li.textContent = "No warnings or unsupported features.";
    ui.diagFeed.appendChild(li);
    return;
  }

  for (const w of warnings) {
    const li = document.createElement("li");
    li.className = "diag-entry";

    const title = document.createElement("div");
    title.className = "diag-entry-title";
    title.textContent = `${w.kind} · Entity #${w.entity_id}`;
    li.appendChild(title);

    const detail = document.createElement("div");
    detail.className = "diag-entry-detail";
    detail.textContent = w.message;
    li.appendChild(detail);

    ui.diagFeed.appendChild(li);
  }

  for (const u of unsupported) {
    const li = document.createElement("li");
    li.className = "diag-entry is-unsupported";

    const title = document.createElement("div");
    title.className = "diag-entry-title";
    const entitySuffix = u.entity_id !== null && u.entity_id !== undefined ? ` · Entity #${u.entity_id}` : "";
    title.textContent = `UnsupportedFeature · ${u.tag_or_type}${entitySuffix}`;
    li.appendChild(title);

    const detail = document.createElement("div");
    detail.className = "diag-entry-detail";
    detail.textContent = u.reason;
    li.appendChild(detail);

    ui.diagFeed.appendChild(li);
  }
}

// Built-in rich multi-layer workshop demo .lbrn2 fixture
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
    <VertList>V0 24c0x0c0y10c1x0c1y38V30 50c0x14c0y50c1x46c1y50V60 24c0x60c0y38c1x60c1y10V30 0c0x46c0y0c1x14c1y0</VertList>
    <PrimList>B0 1B1 2B2 3B3 0</PrimList>
  </Shape>
  <Shape Type="Ellipse" CutIndex="0" Rx="11" Ry="11">
    <XForm>1 0 0 1 58 63</XForm>
  </Shape>
  <Shape Type="Polygon" CutIndex="2" W="28" H="28" N="6">
    <XForm>1 0 0 1 154 84</XForm>
  </Shape>
  <Shape Type="Text" CutIndex="1" Str="LBRN">
    <XForm>1 0 0 1 104 28</XForm>
    <BackupPath>
      <Shape Type="Group" CutIndex="1">
        <XForm>1 0 0 1 104 28</XForm>
        <Children>
          <Shape Type="Path" CutIndex="1">
            <XForm>1 0 0 1 0 0</XForm>
            <VertList>V0 0V0 18V11 18</VertList>
            <PrimList>L0 1L1 2</PrimList>
          </Shape>
          <Shape Type="Path" CutIndex="1">
            <XForm>1 0 0 1 16 0</XForm>
            <VertList>V0 18V0 0V10 0V10 9V0 9V11 9V11 18V0 18</VertList>
            <PrimList>L0 1L1 2L2 3L3 4L4 5L5 6L6 7</PrimList>
          </Shape>
          <Shape Type="Path" CutIndex="1">
            <XForm>1 0 0 1 33 0</XForm>
            <VertList>V0 18V0 0V10 0V10 9V0 9V11 18</VertList>
            <PrimList>L0 1L1 2L2 3L3 4L4 5</PrimList>
          </Shape>
          <Shape Type="Path" CutIndex="1">
            <XForm>1 0 0 1 50 0</XForm>
            <VertList>V0 18V0 0V11 18V11 0</VertList>
            <PrimList>L0 1L1 2L2 3</PrimList>
          </Shape>
        </Children>
      </Shape>
    </BackupPath>
  </Shape>
  <Shape Type="Text" CutIndex="2" Str="SERIAL #A-042 (NO BACKUP)">
    <XForm>1 0 0 1 104 102</XForm>
  </Shape>
  <Shape Type="Bitmap" CutIndex="1" W="28" H="20" Data="AAAA">
    <XForm>1 0 0 1 118 84</XForm>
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
  <Shape Type="SplinePreview" CutIndex="0">
    <XForm>1 0 0 1 95 63</XForm>
  </Shape>
</LightBurnProject>`;
}

// Generates a valid 50,000-node .lbrn2 XML document locally in JS (250 paths x 200 nodes = 50,000 nodes).
function build50kNodeBenchmarkLbrn2() {
  const cols = 25;
  const rows = 10;
  const nodesPerPath = 200; // 25 * 10 * 200 = 50,000 vertices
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

  // Build reusable PrimList for a 200-node closed ring
  const primChunks = [];
  for (let i = 0; i < nodesPerPath; i += 1) {
    primChunks.push(`L${i} ${(i + 1) % nodesPerPath}`);
  }
  const sharedPrimList = primChunks.join("");

  // Build reusable 200-node toothed gear VertList centered around (0, 0)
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
  ui.statusState.textContent = source === "benchmark" ? "Running 50k benchmark…" : "Parsing…";
  ui.statusState.className = "status-value";

  const copy = uint8Array.slice();
  worker.postMessage(
    {
      type: "parse-bytes",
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

  if (msg.type === "parse-result") {
    const receivedEpochMs = performance.timeOrigin + performance.now();
    const transferMs = Math.max(0, receivedEpochMs - Number(msg.sentEpochMs || receivedEpochMs));

    clearError();
    state.coords = new Float32Array(msg.coordsBuffer);
    state.ops = new Uint8Array(msg.opsBuffer);
    state.entitySpans = new Uint32Array(msg.entitySpansBuffer);
    state.entityAabbs = new Float32Array(msg.entityAabbsBuffer);
    state.meta = JSON.parse(msg.metaJson);

    state.layerColors.clear();
    state.visibleLayers.clear();
    for (const layer of state.meta.layers || []) {
      state.layerColors.set(layer.cut_index, layer.hex_color);
      const isHidden = layer.resolved && layer.resolved.hide && layer.resolved.hide.value === true;
      if (!isHidden) {
        state.visibleLayers.add(layer.cut_index);
      }
    }

    state.mirrorY = Boolean(state.meta.project_meta && state.meta.project_meta.mirror_y);
    ui.hudMirrorState.textContent = state.mirrorY ? "Y-axis: mirrored" : "Y-axis: standard";

    const kb = (msg.byteLength / 1024).toFixed(1);
    ui.dropzoneLabel.textContent = `${msg.name} (${kb} KB)`;
    ui.btnExportSvg.disabled = false;

    const parseStr = formatMs(msg.parseMs);
    const transferStr = formatMs(transferMs);
    ui.statusParseMs.textContent = parseStr;
    ui.statusTransferMs.textContent = transferStr;
    ui.metricParseMs.textContent = parseStr;
    ui.metricTransferMs.textContent = transferStr;
    ui.diagVersion.textContent = `lbrn v${msg.wasmVersion}`;

    const nodesCount = state.meta.stats ? state.meta.stats.instantiated_verts : 0;
    ui.metricNodes.textContent = nodesCount.toLocaleString();

    ui.statusState.textContent = msg.source === "benchmark" ? "50k Benchmark Complete" : "Loaded";
    ui.statusState.className = "status-value status-state-ok";

    renderLayerTable();
    renderDiagnostics();
    updateDynamicMetrics();

    state.userMovedCamera = false;
    state.pendingFirstRender = true;
    fitViewToBounds();
    scheduleRender();

    if (msg.source === "benchmark") {
      showToast(`50k Benchmark: Parse ${parseStr} · Transfer ${transferStr}`);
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
    const title = msg.action === "export-svg" ? "SVG Export Error" : "Parse / Worker Error";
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

// Pan & zoom pointer interactions
canvas.addEventListener("pointerdown", (e) => {
  state.isPanning = true;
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
  ui.statusCursor.textContent = `X ${world.x.toFixed(1)} mm · Y ${world.y.toFixed(1)} mm`;

  if (!state.isPanning) return;
  state.userMovedCamera = true;
  state.panX = state.panOriginX + (e.clientX - state.panStartX);
  state.panY = state.panOriginY + (e.clientY - state.panStartY);
  scheduleRender();
});

function endPan(e) {
  if (!state.isPanning) return;
  state.isPanning = false;
  canvas.classList.remove("is-panning");
  if (canvas.hasPointerCapture(e.pointerId)) {
    canvas.releasePointerCapture(e.pointerId);
  }
}

canvas.addEventListener("pointerup", endPan);
canvas.addEventListener("pointercancel", endPan);

canvas.addEventListener(
  "wheel",
  (e) => {
    e.preventDefault();
    const rect = canvas.getBoundingClientRect();
    const sx = e.clientX - rect.left;
    const sy = e.clientY - rect.top;
    const before = screenToWorld(sx, sy);

    const factor = e.deltaY < 0 ? 1.14 : 1 / 1.14;
    const nextScale = Math.min(250, Math.max(0.05, state.scale * factor));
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
