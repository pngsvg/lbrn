// ES module Web Worker for multi-format WASM preflight (.lbrn, .lbrn2, .svg, .dxf),
// explicit user unit-scale override, zero-copy display-list transfer, and clean SVG export.

let wasmModule = null;
let cachedInitMs = null;
let cachedFileBytes = null;
let cachedFileName = "design.lbrn2";

async function ensureWasmReady() {
  if (wasmModule !== null) {
    return { wasm: wasmModule, initMs: cachedInitMs };
  }

  const initStart = performance.now();
  const mod = await import("./pkg/lbrn_wasm.js");
  await mod.default();
  cachedInitMs = performance.now() - initStart;
  wasmModule = mod;

  return { wasm: wasmModule, initMs: cachedInitMs };
}

function toOwnedFloat32(arr) {
  if (
    arr instanceof Float32Array &&
    arr.byteOffset === 0 &&
    arr.byteLength === arr.buffer.byteLength
  ) {
    return arr;
  }
  return new Float32Array(arr);
}

function toOwnedUint8(arr) {
  if (
    arr instanceof Uint8Array &&
    arr.byteOffset === 0 &&
    arr.byteLength === arr.buffer.byteLength
  ) {
    return arr;
  }
  return new Uint8Array(arr);
}

function toOwnedUint32(arr) {
  if (
    arr instanceof Uint32Array &&
    arr.byteOffset === 0 &&
    arr.byteLength === arr.buffer.byteLength
  ) {
    return arr;
  }
  return new Uint32Array(arr);
}

async function handleBoot() {
  const { wasm, initMs } = await ensureWasmReady();
  self.postMessage({
    type: "ready",
    wasmVersion: wasm.version(),
    initMs,
  });
}

async function runPreflightOnCached(source, unitOverride) {
  const { wasm, initMs } = await ensureWasmReady();
  if (!cachedFileBytes) {
    throw new Error("No file is loaded yet.");
  }

  const normalizedOverride = String(unitOverride || "").trim().toLowerCase();
  const workerStart = performance.now();
  let scene = null;
  try {
    if (
      normalizedOverride &&
      normalizedOverride !== "auto" &&
      typeof wasm.preflight_bytes_with_scale === "function"
    ) {
      scene = wasm.preflight_bytes_with_scale(
        cachedFileName,
        cachedFileBytes,
        normalizedOverride
      );
    } else if (typeof wasm.preflight_bytes === "function") {
      scene = wasm.preflight_bytes(cachedFileName, cachedFileBytes);
    } else {
      scene = wasm.parse_lbrn_bytes(cachedFileBytes);
    }

    const coords = toOwnedFloat32(scene.take_coords());
    const ops = toOwnedUint8(scene.take_ops());
    const entitySpans = toOwnedUint32(scene.take_entity_spans());
    const entityAabbs = toOwnedFloat32(scene.take_entity_aabbs());
    const metaJson = scene.take_meta_json();
    const totalWorkerMs = performance.now() - workerStart;
    const wasmVersion = wasm.version();

    const sentEpochMs = performance.timeOrigin + performance.now();

    self.postMessage(
      {
        type: "preflight-result",
        name: cachedFileName,
        source: source || "file",
        unitOverride: normalizedOverride || "auto",
        byteLength: cachedFileBytes.byteLength,
        wasmVersion,
        initMs,
        totalWorkerMs,
        sentEpochMs,
        metaJson,
        coordsBuffer: coords.buffer,
        opsBuffer: ops.buffer,
        entitySpansBuffer: entitySpans.buffer,
        entityAabbsBuffer: entityAabbs.buffer,
      },
      [coords.buffer, ops.buffer, entitySpans.buffer, entityAabbs.buffer]
    );
  } finally {
    if (scene && typeof scene.free === "function") {
      scene.free();
    }
  }
}

async function handlePreflightBytes(buffer, name, source, unitOverride) {
  cachedFileBytes = new Uint8Array(buffer);
  cachedFileName = String(name || "untitled.lbrn2");
  await runPreflightOnCached(source, unitOverride);
}

async function handleExportSvg(visibleLayers) {
  const { wasm } = await ensureWasmReady();
  if (!cachedFileBytes) {
    throw new Error("No LightBurn file is loaded for SVG export.");
  }

  const layersArray = new Uint8Array(Array.isArray(visibleLayers) ? visibleLayers : []);
  const start = performance.now();
  const svg = wasm.export_lbrn_svg(cachedFileBytes, layersArray);
  const exportMs = performance.now() - start;

  const baseName = cachedFileName.replace(/\.(lbrn2?|xml)$/i, "");
  self.postMessage({
    type: "svg-result",
    svg,
    fileName: `${baseName || "lbrn-export"}.svg`,
    exportMs,
  });
}

self.addEventListener("message", async (event) => {
  const message = event.data;
  if (!message || typeof message !== "object") {
    return;
  }

  try {
    if (message.type === "boot") {
      await handleBoot();
      return;
    }

    if (message.type === "preflight-bytes" || message.type === "parse-bytes") {
      await handlePreflightBytes(
        message.buffer,
        message.name,
        message.source,
        message.unitOverride
      );
      return;
    }

    if (message.type === "rerun-with-scale") {
      await runPreflightOnCached("scale-override", message.unitOverride);
      return;
    }

    if (message.type === "export-svg") {
      await handleExportSvg(message.visibleLayers);
      return;
    }
  } catch (err) {
    const detail = err instanceof Error ? err.message : String(err);
    self.postMessage({
      type: "error",
      action: message.type,
      message: detail,
    });
  }
});
