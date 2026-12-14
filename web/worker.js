// ES module Web Worker for LBRN WASM execution and zero-copy buffer transfer.

let wasmModule = null;
let cachedInitMs = null;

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

async function runSmokeTest() {
  const { wasm, initMs } = await ensureWasmReady();

  const parseStart = performance.now();
  const rawPoints = wasm.smoke_test_box();
  const wasmVersion = wasm.version();
  const parseMs = performance.now() - parseStart;

  // Ensure we own a standalone ArrayBuffer so transferring never detaches WASM memory.
  const ownedPoints =
    rawPoints instanceof Float32Array &&
    rawPoints.byteOffset === 0 &&
    rawPoints.byteLength === rawPoints.buffer.byteLength
      ? rawPoints
      : new Float32Array(rawPoints);

  const byteLength = ownedPoints.byteLength;
  const vertexCount = Math.floor(ownedPoints.length / 2);
  const transferBuffer = ownedPoints.buffer;

  self.postMessage(
    {
      type: "smoke-result",
      buffer: transferBuffer,
      byteLength,
      vertexCount,
      wasmVersion,
      initMs,
      parseMs,
    },
    [transferBuffer]
  );
}

self.addEventListener("message", async (event) => {
  const message = event.data;
  if (!message || typeof message !== "object") {
    return;
  }

  try {
    if (message.type === "boot" || message.type === "run-smoke-test") {
      await runSmokeTest();
      return;
    }

    if (message.type === "inspect-file") {
      self.postMessage({
        type: "file-inspected",
        name: String(message.name || "untitled.lbrn2"),
        size: Number(message.size || 0),
      });
    }
  } catch (err) {
    const detail = err instanceof Error ? err.message : String(err);
    self.postMessage({
      type: "error",
      message: `Failed to initialize ./pkg/lbrn_wasm.js: ${detail}`,
    });
  }
});
