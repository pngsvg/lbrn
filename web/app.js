// Main-thread controller for LBRN CAM Gate Zero test bench.

const canvas = document.getElementById("viewport");
const ctx = canvas.getContext("2d");

const ui = {
  dropzone: document.getElementById("dropzone"),
  dropzoneLabel: document.getElementById("dropzone-label"),
  fileInput: document.getElementById("file-input"),
  btnResetView: document.getElementById("btn-reset-view"),
  btnRunSmoke: document.getElementById("btn-run-smoke"),
  errorOverlay: document.getElementById("viewport-error"),
  errorMessage: document.getElementById("viewport-error-message"),
  layerVisible: document.getElementById("layer-visible"),
  layerColor: document.getElementById("layer-color"),
  strokeWidth: document.getElementById("stroke-width"),
  strokeWidthVal: document.getElementById("stroke-width-val"),
  toggleGrid: document.getElementById("toggle-grid"),
  toggleDims: document.getElementById("toggle-dims"),
  toggleVertices: document.getElementById("toggle-vertices"),
  diagVersion: document.getElementById("diag-version"),
  diagInitMs: document.getElementById("diag-init-ms"),
  diagParseMs: document.getElementById("diag-parse-ms"),
  diagRenderMs: document.getElementById("diag-render-ms"),
  diagTransfer: document.getElementById("diag-transfer"),
  diagBytes: document.getElementById("diag-bytes"),
  diagVertices: document.getElementById("diag-vertices"),
  diagBounds: document.getElementById("diag-bounds"),
  diagDpr: document.getElementById("diag-dpr"),
  diagFileNote: document.getElementById("diag-file-note"),
  statusState: document.getElementById("status-state"),
  statusVersion: document.getElementById("status-version"),
  statusParseMs: document.getElementById("status-parse-ms"),
  statusRenderMs: document.getElementById("status-render-ms"),
  statusZoom: document.getElementById("status-zoom"),
  statusCursor: document.getElementById("status-cursor"),
};

const state = {
  points: null,
  bounds: null,
  cssWidth: 1,
  cssHeight: 1,
  dpr: window.devicePixelRatio || 1,
  // Camera transforms world mm -> screen CSS px: sx = panX + wx * scale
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
  layerVisible: true,
  layerColor: "#f59e0b",
  strokeWidth: 2,
  showGrid: true,
  showDimensions: true,
  showVertices: true,
};

function formatMs(ms) {
  return `${ms.toFixed(2)} ms`;
}

function computeBounds(points) {
  if (!points || points.length < 2) {
    return null;
  }
  let minX = Infinity;
  let minY = Infinity;
  let maxX = -Infinity;
  let maxY = -Infinity;

  for (let i = 0; i < points.length; i += 2) {
    const x = points[i];
    const y = points[i + 1];
    if (x < minX) minX = x;
    if (y < minY) minY = y;
    if (x > maxX) maxX = x;
    if (y > maxY) maxY = y;
  }

  return {
    minX,
    minY,
    maxX,
    maxY,
    width: maxX - minX,
    height: maxY - minY,
  };
}

function worldToScreen(wx, wy) {
  return {
    x: state.panX + wx * state.scale,
    y: state.panY + wy * state.scale,
  };
}

function screenToWorld(sx, sy) {
  return {
    x: (sx - state.panX) / state.scale,
    y: (sy - state.panY) / state.scale,
  };
}

function fitViewToBounds() {
  const minDim = Math.min(state.cssWidth, state.cssHeight);
  const padding = Math.min(104, Math.max(52, Math.round(minDim * 0.14)));
  const availW = Math.max(80, state.cssWidth - padding * 2);
  const availH = Math.max(80, state.cssHeight - padding * 2);

  const bounds = state.bounds || {
    minX: 0,
    minY: 0,
    maxX: 100,
    maxY: 60,
    width: 100,
    height: 60,
  };

  const w = Math.max(1, bounds.width);
  const h = Math.max(1, bounds.height);
  const fitScale = Math.min(availW / w, availH / h);

  state.scale = fitScale;
  state.baseScale = fitScale;
  const cx = bounds.minX + bounds.width / 2;
  const cy = bounds.minY + bounds.height / 2;
  state.panX = state.cssWidth / 2 - cx * state.scale;
  state.panY = state.cssHeight / 2 - cy * state.scale;

  updateZoomLabel();
}

function updateZoomLabel() {
  const pct = Math.round((state.scale / state.baseScale) * 100);
  ui.statusZoom.textContent = `Zoom ${pct}%`;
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

  ui.diagDpr.textContent = `${dpr.toFixed(2)}×`;

  if (!state.userMovedCamera && state.cssWidth > 1 && state.cssHeight > 1) {
    fitViewToBounds();
  }
  renderViewport();
}

function chooseGridStep(scale) {
  const targetPx = 28;
  const rawStep = targetPx / scale;
  const steps = [1, 2, 5, 10, 20, 50, 100, 200, 500];
  for (const s of steps) {
    if (s >= rawStep) {
      return s;
    }
  }
  return 500;
}

function drawGrid() {
  const step = chooseGridStep(state.scale);
  const majorStep = step * 5;

  const topLeft = screenToWorld(0, 0);
  const bottomRight = screenToWorld(state.cssWidth, state.cssHeight);

  const startX = Math.floor(topLeft.x / step) * step;
  const endX = Math.ceil(bottomRight.x / step) * step;
  const startY = Math.floor(topLeft.y / step) * step;
  const endY = Math.ceil(bottomRight.y / step) * step;

  ctx.lineWidth = 1;

  for (let x = startX; x <= endX; x += step) {
    const sx = Math.round(state.panX + x * state.scale) + 0.5;
    const isMajor = Math.abs(x % majorStep) < 1e-4;
    ctx.strokeStyle = isMajor ? "rgba(148, 163, 184, 0.16)" : "rgba(148, 163, 184, 0.06)";
    ctx.beginPath();
    ctx.moveTo(sx, 0);
    ctx.lineTo(sx, state.cssHeight);
    ctx.stroke();
  }

  for (let y = startY; y <= endY; y += step) {
    const sy = Math.round(state.panY + y * state.scale) + 0.5;
    const isMajor = Math.abs(y % majorStep) < 1e-4;
    ctx.strokeStyle = isMajor ? "rgba(148, 163, 184, 0.16)" : "rgba(148, 163, 184, 0.06)";
    ctx.beginPath();
    ctx.moveTo(0, sy);
    ctx.lineTo(state.cssWidth, sy);
    ctx.stroke();
  }

  // Origin axes
  const ox = Math.round(state.panX) + 0.5;
  const oy = Math.round(state.panY) + 0.5;

  ctx.strokeStyle = "rgba(248, 113, 113, 0.35)";
  ctx.beginPath();
  ctx.moveTo(0, oy);
  ctx.lineTo(state.cssWidth, oy);
  ctx.stroke();

  ctx.strokeStyle = "rgba(74, 222, 128, 0.35)";
  ctx.beginPath();
  ctx.moveTo(ox, 0);
  ctx.lineTo(ox, state.cssHeight);
  ctx.stroke();

  // Origin label
  ctx.fillStyle = "#64748b";
  ctx.font = '500 11px "JetBrains Mono", monospace';
  ctx.fillText("0,0", ox + 6, oy - 6);
}

function drawGeometry() {
  const pts = state.points;
  if (!pts || pts.length < 4 || !state.layerVisible) {
    return;
  }

  ctx.save();
  ctx.beginPath();
  const p0 = worldToScreen(pts[0], pts[1]);
  ctx.moveTo(p0.x, p0.y);
  for (let i = 2; i < pts.length; i += 2) {
    const p = worldToScreen(pts[i], pts[i + 1]);
    ctx.lineTo(p.x, p.y);
  }
  ctx.closePath();

  // Subtle translucent fill + crisp CAD stroke
  ctx.fillStyle = `${state.layerColor}18`;
  ctx.fill();
  ctx.lineWidth = state.strokeWidth;
  ctx.lineJoin = "miter";
  ctx.strokeStyle = state.layerColor;
  ctx.stroke();

  if (state.showVertices) {
    for (let i = 0; i < pts.length; i += 2) {
      const p = worldToScreen(pts[i], pts[i + 1]);
      ctx.fillStyle = "#0c0f14";
      ctx.strokeStyle = state.layerColor;
      ctx.lineWidth = 1.5;
      ctx.beginPath();
      ctx.arc(p.x, p.y, 4, 0, Math.PI * 2);
      ctx.fill();
      ctx.stroke();
    }
  }

  if (state.showDimensions && state.bounds) {
    const { minX, minY, maxX, maxY, width, height } = state.bounds;
    const topMid = worldToScreen((minX + maxX) / 2, minY);
    const rightMid = worldToScreen(maxX, (minY + maxY) / 2);

    ctx.font = '500 12px "JetBrains Mono", monospace';
    ctx.fillStyle = "#cbd5e1";
    ctx.textAlign = "center";
    ctx.textBaseline = "bottom";
    ctx.fillText(`${width.toFixed(1)} mm`, topMid.x, topMid.y - 10);

    ctx.textAlign = "left";
    ctx.textBaseline = "middle";
    ctx.fillText(`${height.toFixed(1)} mm`, rightMid.x + 12, rightMid.y);
  }

  ctx.restore();
}

function renderViewport() {
  const start = performance.now();

  ctx.setTransform(state.dpr, 0, 0, state.dpr, 0, 0);
  ctx.fillStyle = "#0c0f14";
  ctx.fillRect(0, 0, state.cssWidth, state.cssHeight);

  if (state.showGrid) {
    drawGrid();
  }

  drawGeometry();

  const renderMs = performance.now() - start;
  const formatted = formatMs(renderMs);
  ui.statusRenderMs.textContent = formatted;
  ui.diagRenderMs.textContent = formatted;
}

function showError(message) {
  ui.errorMessage.textContent = message;
  ui.errorOverlay.classList.add("is-visible");
  ui.statusState.textContent = "Worker error";
  ui.statusState.className = "status-value status-state-error";
}

function clearError() {
  ui.errorOverlay.classList.remove("is-visible");
  ui.errorMessage.textContent = "";
}

// Boot ES module Web Worker
const worker = new Worker("./worker.js", { type: "module" });

worker.addEventListener("message", (event) => {
  const msg = event.data;
  if (!msg || typeof msg !== "object") {
    return;
  }

  if (msg.type === "smoke-result") {
    clearError();
    const receivedPoints = new Float32Array(msg.buffer);
    state.points = receivedPoints;
    state.bounds = computeBounds(receivedPoints);

    ui.statusState.textContent = "Ready";
    ui.statusState.className = "status-value status-state-ok";
    ui.statusVersion.textContent = `v${msg.wasmVersion}`;
    ui.statusParseMs.textContent = formatMs(msg.parseMs);

    ui.diagVersion.textContent = `v${msg.wasmVersion}`;
    ui.diagInitMs.textContent = formatMs(msg.initMs);
    ui.diagParseMs.textContent = formatMs(msg.parseMs);
    ui.diagTransfer.textContent = "Zero-copy";
    ui.diagBytes.textContent = `${msg.byteLength} B`;
    ui.diagVertices.textContent = `${msg.vertexCount}`;
    ui.diagBounds.textContent = state.bounds
      ? `${state.bounds.width.toFixed(1)} × ${state.bounds.height.toFixed(1)} mm`
      : "—";

    if (!state.userMovedCamera) {
      fitViewToBounds();
    }
    renderViewport();
    return;
  }

  if (msg.type === "file-inspected") {
    const kb = (msg.size / 1024).toFixed(1);
    ui.dropzoneLabel.textContent = `${msg.name} (${kb} KB)`;
    ui.diagFileNote.textContent = `Loaded "${msg.name}" (${kb} KB). XML geometry parsing arrives in Gate 1; viewport continues displaying the Gate 0 WASM smoke-test box.`;
    return;
  }

  if (msg.type === "error") {
    showError(msg.message);
  }
});

worker.addEventListener("error", (event) => {
  showError(event.message || "Unhandled Web Worker error.");
});

// Controls wiring
ui.btnRunSmoke.addEventListener("click", () => {
  ui.statusState.textContent = "Running smoke test…";
  ui.statusState.className = "status-value";
  worker.postMessage({ type: "run-smoke-test" });
});

ui.btnResetView.addEventListener("click", () => {
  state.userMovedCamera = false;
  fitViewToBounds();
  renderViewport();
});

ui.layerVisible.addEventListener("change", () => {
  state.layerVisible = ui.layerVisible.checked;
  renderViewport();
});

ui.layerColor.addEventListener("input", () => {
  state.layerColor = ui.layerColor.value;
  renderViewport();
});

ui.strokeWidth.addEventListener("input", () => {
  state.strokeWidth = Number(ui.strokeWidth.value);
  ui.strokeWidthVal.textContent = state.strokeWidth.toFixed(1);
  renderViewport();
});

ui.toggleGrid.addEventListener("change", () => {
  state.showGrid = ui.toggleGrid.checked;
  renderViewport();
});

ui.toggleDims.addEventListener("change", () => {
  state.showDimensions = ui.toggleDims.checked;
  renderViewport();
});

ui.toggleVertices.addEventListener("change", () => {
  state.showVertices = ui.toggleVertices.checked;
  renderViewport();
});

// Drop zone & file input
function handleSelectedFile(file) {
  if (!file) return;
  worker.postMessage({
    type: "inspect-file",
    name: file.name,
    size: file.size,
  });
}

ui.fileInput.addEventListener("change", () => {
  handleSelectedFile(ui.fileInput.files?.[0] || null);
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

// Pan & zoom pointer interaction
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
  renderViewport();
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

    const factor = e.deltaY < 0 ? 1.12 : 1 / 1.12;
    const nextScale = Math.min(80, Math.max(0.25, state.scale * factor));
    state.userMovedCamera = true;
    state.scale = nextScale;
    state.panX = sx - before.x * state.scale;
    state.panY = sy - before.y * state.scale;

    updateZoomLabel();
    renderViewport();
  },
  { passive: false }
);

// Observe viewport resizes for crisp HiDPI rendering
const resizeObserver = new ResizeObserver(() => resizeCanvas());
resizeObserver.observe(canvas);
resizeCanvas();

// Trigger initial WASM smoke test
worker.postMessage({ type: "boot" });
