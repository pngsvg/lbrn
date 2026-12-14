use crate::settings::layer_label;

/// Canonical LightBurn hex color palette for cut layers `C00`–`C29`.
const CUT_LAYER_COLORS: [&str; 30] = [
    "#000000", // C00
    "#0000FF", // C01
    "#FF0000", // C02
    "#00E000", // C03
    "#D0D000", // C04
    "#FF8000", // C05
    "#00E0E0", // C06
    "#FF00FF", // C07
    "#B4B4B4", // C08
    "#0000A0", // C09
    "#A00000", // C10
    "#00A000", // C11
    "#A0A000", // C12
    "#C08000", // C13
    "#00A0FF", // C14
    "#A000A0", // C15
    "#808080", // C16
    "#7D87B9", // C17
    "#BB7784", // C18
    "#4A6FE3", // C19
    "#D33F6A", // C20
    "#8CD78C", // C21
    "#F0B98D", // C22
    "#F6C4E1", // C23
    "#FA9ED4", // C24
    "#500A78", // C25
    "#B45A00", // C26
    "#004754", // C27
    "#86FA88", // C28
    "#FFDB66", // C29
];

/// Canonical color for Tool Layer `T1` (`index = 30`).
pub const TOOL_LAYER_T1_COLOR: &str = "#F36926";
/// Canonical color for Tool Layer `T2` (`index = 31`).
pub const TOOL_LAYER_T2_COLOR: &str = "#0077C0";

/// Returns the canonical LightBurn hex color for cut indices `0..=29` (`C00`–`C29`),
/// tool layers `30` (`T1`, `#F36926`) and `31` (`T2`, `#0077C0`), or a neutral fallback.
pub fn layer_hex_color(cut_index: u8) -> &'static str {
    match cut_index {
        0..=29 => CUT_LAYER_COLORS[usize::from(cut_index)],
        30 => TOOL_LAYER_T1_COLOR,
        31 => TOOL_LAYER_T2_COLOR,
        _ => "#94A3B8",
    }
}

/// Returns the canonical LightBurn layer code (`C00`–`C29`, `T1`, `T2`, or `L{n}`).
pub fn layer_code(cut_index: u8) -> String {
    layer_label(cut_index)
}
