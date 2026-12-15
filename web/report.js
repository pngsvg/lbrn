// Pure ES module generating a self-contained, offline HTML preflight report.
// Strictly HTML-escapes all file-derived strings and uses zero em-dashes or exclamation marks.

import {
  VERDICT_COPY,
  buildCalmCountSummary,
  formatDisplayExtent,
  formatDisplayLength,
  getDefectMeta,
} from "./fixtures.js";

export function escapeHtml(value) {
  return String(value ?? "")
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#39;");
}

function formatDimensions(bounds, displayUnit) {
  if (!Array.isArray(bounds) || bounds.length !== 4) return "Not available";
  const wMm = Math.max(0, Number(bounds[2]) - Number(bounds[0]));
  const hMm = Math.max(0, Number(bounds[3]) - Number(bounds[1]));
  if (displayUnit === "in") {
    return `${(wMm / 25.4).toFixed(2)} x ${(hMm / 25.4).toFixed(2)} in (${wMm.toFixed(1)} x ${hMm.toFixed(1)} mm)`;
  }
  return `${wMm.toFixed(1)} x ${hMm.toFixed(1)} mm (${(wMm / 25.4).toFixed(2)} x ${(hMm / 25.4).toFixed(2)} in)`;
}

export function buildPreflightHtmlReport({
  filename,
  meta,
  timestampIso = new Date().toISOString(),
  displayUnit = "mm",
}) {
  const safeName = escapeHtml(filename || "untitled");
  const verdictKey = String(meta?.verdict || "INDETERMINATE").toUpperCase();
  const verdictInfo = VERDICT_COPY[verdictKey] || VERDICT_COPY.INDETERMINATE;
  const summary = buildCalmCountSummary(meta);

  const unitSource = meta?.unit_source === "user_override"
    ? `User Scale (${meta.unit_override_label || meta.units || "custom"})`
    : meta?.units === "undeclared"
      ? "Missing in file (no saved mm or inch size)"
      : `Saved in file (${meta?.units || "mm"})`;

  const bounds = meta?.metrics?.bounds || null;
  const dimsText = formatDimensions(bounds, displayUnit);
  const activeCut = formatDisplayLength(meta?.metrics?.active_cut_length_mm ?? 0, displayUnit);
  const nonOutputCut = formatDisplayLength(meta?.metrics?.non_output_length_mm ?? 0, displayUnit);

  const layerMap = new Map();
  for (const layer of meta?.layers || []) {
    layerMap.set(layer.index, layer.code || `L${layer.index}`);
  }

  const findingRows = [];
  for (const f of meta?.findings || []) {
    const info = getDefectMeta(f.code);
    const sev = f.severity === "Fail" ? "Fix" : "Check";
    const layerCode =
      f.layer_index !== null && f.layer_index !== undefined
        ? layerMap.get(f.layer_index) || `L${f.layer_index}`
        : "-";
    const sizeText = Number.isFinite(f.extent_mm)
      ? formatDisplayExtent(f.extent_mm, displayUnit)
      : "-";
    const pinText =
      Array.isArray(f.pin) && f.pin.length === 2
        ? `(${Number(f.pin[0]).toFixed(3)}, ${Number(f.pin[1]).toFixed(3)}) mm`
        : "-";
    findingRows.push(`
      <tr>
        <td><span class="tag tag-${f.severity === "Fail" ? "fail" : "warn"}">${escapeHtml(sev)}</span></td>
        <td><strong>${escapeHtml(info.label)}</strong><br/><span class="muted">${escapeHtml(f.code)}</span></td>
        <td>${escapeHtml(layerCode)}</td>
        <td class="mono">${escapeHtml(sizeText)}</td>
        <td class="mono">${escapeHtml(pinText)}</td>
        <td>
          <div><strong>Why it matters:</strong> ${escapeHtml(info.why)}</div>
          <div style="margin-top:4px;"><strong>How to fix:</strong> ${escapeHtml(info.fix)}</div>
        </td>
      </tr>`);
  }

  if (meta?.units === "undeclared") {
    const info = getDefectMeta("UndeclaredUnits");
    findingRows.push(`
      <tr>
        <td><span class="tag tag-indet">Unchecked</span></td>
        <td><strong>${escapeHtml(info.label)}</strong><br/><span class="muted">UndeclaredUnits</span></td>
        <td>-</td>
        <td class="mono">-</td>
        <td class="mono">-</td>
        <td>
          <div><strong>Why it matters:</strong> ${escapeHtml(info.why)}</div>
          <div style="margin-top:4px;"><strong>How to fix:</strong> ${escapeHtml(info.fix)}</div>
        </td>
      </tr>`);
  }

  for (const u of meta?.unsupported_entities || []) {
    const info = getDefectMeta("UnsupportedEntity");
    findingRows.push(`
      <tr>
        <td><span class="tag tag-indet">Unchecked</span></td>
        <td><strong>Unsupported ${escapeHtml(u.tag_or_type)}</strong><br/><span class="muted">UnsupportedEntity</span></td>
        <td>-</td>
        <td class="mono">-</td>
        <td class="mono">-</td>
        <td>
          <div><strong>Why it matters:</strong> ${escapeHtml(info.why)}</div>
          <div style="margin-top:4px;"><strong>How to fix:</strong> ${escapeHtml(info.fix)}</div>
        </td>
      </tr>`);
  }

  for (const w of meta?.ingest_warnings || []) {
    const code = w.code || "MissingBackupPath";
    if (code === "UndeclaredSvgUnits" || code === "UndeclaredDxfUnits") continue;
    const info = getDefectMeta(code);
    findingRows.push(`
      <tr>
        <td><span class="tag tag-warn">Check</span></td>
        <td><strong>${escapeHtml(info.label)}</strong><br/><span class="muted">${escapeHtml(code)}</span></td>
        <td>-</td>
        <td class="mono">-</td>
        <td class="mono">-</td>
        <td>
          <div><strong>Why it matters:</strong> ${escapeHtml(info.why)}</div>
          <div style="margin-top:4px;"><strong>How to fix:</strong> ${escapeHtml(info.fix)}</div>
        </td>
      </tr>`);
  }

  const layerRows = (meta?.layers || [])
    .map((layer) => {
      const hex = /^#[0-9a-f]{3,6}$/i.test(String(layer.hex_color || "")) ? layer.hex_color : "#1F1F1F";
      const cutLen = formatDisplayLength(layer.cut_length_mm ?? 0, displayUnit);
      const outputLabel = layer.is_tool_layer
        ? "Tool guide"
        : layer.do_output === false
          ? "Output off"
          : "Active cut";
      return `
      <tr>
        <td class="mono"><span class="swatch" style="background:${escapeHtml(hex)}"></span> ${escapeHtml(layer.code)}</td>
        <td>${escapeHtml(layer.name)}</td>
        <td>${escapeHtml(outputLabel)}</td>
        <td class="mono">${escapeHtml(String(layer.contour_count ?? 0))}</td>
        <td class="mono">${escapeHtml(cutLen)}</td>
      </tr>`;
    })
    .join("");

  const verdictColor =
    verdictInfo.kind === "fail"
      ? "#CB1E21"
      : verdictInfo.kind === "warn"
        ? "#B07015"
        : verdictInfo.kind === "pass"
          ? "#0E8E59"
          : "#6F41C1";

  const findingsHtml = findingRows.length
    ? `<table>
        <thead>
          <tr>
            <th>Status</th>
            <th>Issue</th>
            <th>Layer</th>
            <th>Size</th>
            <th>Location</th>
            <th>Guidance</th>
          </tr>
        </thead>
        <tbody>${findingRows.join("")}</tbody>
      </table>`
    : `<p class="clean-note">No shape problems were found. All checked lines are closed, clear of overlaps, and have a known size.</p>`;

  const layersHtml = layerRows
    ? `<table>
        <thead>
          <tr>
            <th>Code</th>
            <th>Name</th>
            <th>Role</th>
            <th>Paths</th>
            <th>Cut Length</th>
          </tr>
        </thead>
        <tbody>${layerRows}</tbody>
      </table>`
    : `<p class="clean-note">No layers were found in this file.</p>`;

  return `<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="UTF-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1.0" />
  <title>Cut File Check Report - ${safeName}</title>
  <style>
    * { box-sizing: border-box; }
    body { margin: 0; padding: 28px 20px; background: #E9E9E9; color: #1F1F1F; font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", system-ui, Roboto, Arial, sans-serif; font-size: 14px; line-height: 1.5; }
    .page { max-width: 920px; margin: 0 auto; background: #FFFFFF; border: 1px solid #D7D7D7; border-radius: 8px; padding: 28px; }
    h1 { margin: 0 0 6px; font-size: 22px; }
    h2 { margin: 26px 0 10px; font-size: 16px; border-bottom: 1px solid #D7D7D7; padding-bottom: 6px; }
    .meta-line { color: #555555; font-size: 13px; margin: 0 0 18px; }
    .verdict-box { border: 1px solid #D7D7D7; border-left: 5px solid ${verdictColor}; background: #F8F8F8; border-radius: 6px; padding: 14px 16px; margin-bottom: 18px; }
    .verdict-top { display: flex; justify-content: space-between; align-items: center; gap: 12px; }
    .verdict-title { font-size: 18px; font-weight: 700; margin: 0; }
    .verdict-code { font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace; font-weight: 700; color: ${verdictColor}; font-size: 13px; }
    .verdict-counts { margin: 6px 0 4px; color: #555555; font-size: 13px; }
    .verdict-note { margin: 0; color: #555555; font-size: 12px; }
    .kv-grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(210px, 1fr)); gap: 10px; margin-bottom: 18px; }
    .kv { background: #F8F8F8; border: 1px solid #D7D7D7; border-radius: 6px; padding: 10px 12px; }
    .kv-label { font-size: 11.5px; color: #555555; margin-bottom: 2px; }
    .kv-val { font-weight: 600; font-size: 13px; }
    table { width: 100%; border-collapse: collapse; font-size: 13px; }
    th, td { text-align: left; padding: 9px 10px; border-bottom: 1px solid #D7D7D7; vertical-align: top; }
    th { background: #F3F3F3; font-size: 12px; color: #555555; }
    .mono { font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace; font-variant-numeric: tabular-nums; white-space: nowrap; }
    .muted { color: #555555; font-size: 11.5px; font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace; }
    .swatch { display: inline-block; width: 11px; height: 11px; border-radius: 2px; border: 1px solid rgba(0,0,0,0.25); vertical-align: middle; margin-right: 4px; }
    .tag { display: inline-block; padding: 2px 7px; border-radius: 4px; font-size: 11.5px; font-weight: 700; color: #FFFFFF; }
    .tag-fail { background: #CB1E21; }
    .tag-warn { background: #B07015; }
    .tag-indet { background: #6F41C1; }
    .clean-note { padding: 12px 14px; background: #F8F8F8; border: 1px solid #D7D7D7; border-radius: 6px; color: #555555; }
    .footer { margin-top: 24px; padding-top: 12px; border-top: 1px solid #D7D7D7; font-size: 12px; color: #555555; }
  </style>
</head>
<body>
  <div class="page">
    <h1>Cut File Check Report</h1>
    <p class="meta-line">File: <strong>${safeName}</strong> · Checked locally on ${escapeHtml(timestampIso)}</p>

    <div class="verdict-box">
      <div class="verdict-top">
        <p class="verdict-title">${escapeHtml(verdictInfo.headline)}</p>
        <span class="verdict-code">${escapeHtml(verdictInfo.code)}</span>
      </div>
      <p class="verdict-counts">${escapeHtml(summary)}</p>
      <p class="verdict-note">Checks shape geometry only. Also check laser power, speed, material, and bed size.</p>
    </div>

    <div class="kv-grid">
      <div class="kv">
        <div class="kv-label">File Format</div>
        <div class="kv-val mono">.${escapeHtml(meta?.format || "unknown")}</div>
      </div>
      <div class="kv">
        <div class="kv-label">Scale Source</div>
        <div class="kv-val">${escapeHtml(unitSource)}</div>
      </div>
      <div class="kv">
        <div class="kv-label">Drawing Size</div>
        <div class="kv-val mono">${escapeHtml(dimsText)}</div>
      </div>
      <div class="kv">
        <div class="kv-label">Active / Non-Output Length</div>
        <div class="kv-val mono">${escapeHtml(activeCut)} / ${escapeHtml(nonOutputCut)}</div>
      </div>
    </div>

    <h2>Findings</h2>
    ${findingsHtml}

    <h2>Layers</h2>
    ${layersHtml}

    <p class="footer">Generated locally in your browser by lbrn / cutlint. Your original file was not uploaded or modified.</p>
  </div>
</body>
</html>
`;
}
