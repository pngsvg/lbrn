/// Operation mode of a LightBurn cut or tool layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum CutType {
    Cut,
    Scan,
    Image,
    OffsetFill,
    Tool,
}

impl CutType {
    /// Parses a `.lbrn2` `<CutSetting type="...">` attribute value.
    pub fn from_type_attr(raw: &str) -> Option<Self> {
        match raw {
            "Cut" => Some(Self::Cut),
            "Scan" => Some(Self::Scan),
            "Image" | "Img" => Some(Self::Image),
            "OffsetFill" => Some(Self::OffsetFill),
            "Tool" => Some(Self::Tool),
            _ => None,
        }
    }

    /// Parses a legacy v1 `<CutSetting_*>` element tag name.
    pub fn from_legacy_tag(tag: &str) -> Option<Self> {
        match tag {
            "CutSetting_Cut" => Some(Self::Cut),
            "CutSetting_Scan" => Some(Self::Scan),
            "CutSetting_Img" | "CutSetting_Image" => Some(Self::Image),
            "CutSetting_OffsetFill" => Some(Self::OffsetFill),
            "CutSetting_Tool" => Some(Self::Tool),
            _ => None,
        }
    }
}

/// Returns the canonical LightBurn layer label (`C00`–`C29`, `T1`, `T2`).
pub fn layer_label(index: u8) -> String {
    match index {
        0..=29 => format!("C{index:02}"),
        30 => "T1".to_string(),
        31 => "T2".to_string(),
        other => format!("L{other}"),
    }
}

/// Returns `true` for LightBurn tool layers `T1` (`30`) and `T2` (`31`).
pub fn is_tool_layer(index: u8) -> bool {
    index == 30 || index == 31
}

/// Raw parsed `<SubLayer>` fields stored strictly as `Option<T>` to distinguish explicit
/// values from omitted defaults.
#[derive(Debug, Clone, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SubLayerRaw {
    pub cut_type: Option<CutType>,
    pub index: Option<u8>,
    pub name: Option<String>,
    pub speed: Option<f64>,
    pub max_power: Option<f64>,
    pub min_power: Option<f64>,
    pub interval: Option<f64>,
    pub num_passes: Option<u32>,
    pub kerf: Option<f64>,
    pub do_output: Option<bool>,
    pub hide: Option<bool>,
    pub priority: Option<u32>,
    pub mode: Option<String>,
}

/// Raw parsed `<CutSetting>` fields stored strictly as `Option<T>`.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct CutSettingRaw {
    pub cut_type: CutType,
    pub index: u8,
    pub name: Option<String>,
    pub speed: Option<f64>,
    pub max_power: Option<f64>,
    pub min_power: Option<f64>,
    pub interval: Option<f64>,
    pub num_passes: Option<u32>,
    pub kerf: Option<f64>,
    pub do_output: Option<bool>,
    pub hide: Option<bool>,
    pub priority: Option<u32>,
    pub mode: Option<String>,
    pub sub_layers: Vec<SubLayerRaw>,
}

/// Provenance of a resolved cut setting field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum ValueSource {
    Explicit,
    ImplicitDefault,
}

/// A resolved cut-setting value paired with whether it was explicitly present in the XML
/// or filled from factory defaults.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ResolvedValue<T> {
    pub value: T,
    pub source: ValueSource,
}

impl<T> ResolvedValue<T> {
    fn from_option(raw: Option<T>, default: T) -> Self {
        match raw {
            Some(value) => Self {
                value,
                source: ValueSource::Explicit,
            },
            None => Self {
                value: default,
                source: ValueSource::ImplicitDefault,
            },
        }
    }
}

/// Fully resolved cut setting with explicit vs. implicit-default provenance per field.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ResolvedCutSetting {
    pub cut_type: CutType,
    pub index: u8,
    pub name: ResolvedValue<String>,
    pub speed: ResolvedValue<f64>,
    pub max_power: ResolvedValue<f64>,
    pub min_power: ResolvedValue<f64>,
    pub interval: ResolvedValue<f64>,
    pub num_passes: ResolvedValue<u32>,
    pub kerf: ResolvedValue<f64>,
    pub do_output: ResolvedValue<bool>,
    pub hide: ResolvedValue<bool>,
    pub priority: ResolvedValue<u32>,
    pub mode: ResolvedValue<String>,
}

struct CutDefaults {
    speed: f64,
    max_power: f64,
    min_power: f64,
    interval: f64,
    num_passes: u32,
    kerf: f64,
    do_output: bool,
    hide: bool,
    mode: &'static str,
}

fn factory_defaults(cut_type: CutType) -> CutDefaults {
    match cut_type {
        CutType::Cut => CutDefaults {
            speed: 20.0,
            max_power: 20.0,
            min_power: 10.0,
            interval: 0.1,
            num_passes: 1,
            kerf: 0.0,
            do_output: true,
            hide: false,
            mode: "Line",
        },
        CutType::Scan => CutDefaults {
            speed: 100.0,
            max_power: 20.0,
            min_power: 10.0,
            interval: 0.1,
            num_passes: 1,
            kerf: 0.0,
            do_output: true,
            hide: false,
            mode: "Fill",
        },
        CutType::Image => CutDefaults {
            speed: 100.0,
            max_power: 20.0,
            min_power: 10.0,
            interval: 0.1,
            num_passes: 1,
            kerf: 0.0,
            do_output: true,
            hide: false,
            mode: "Image",
        },
        CutType::OffsetFill => CutDefaults {
            speed: 100.0,
            max_power: 20.0,
            min_power: 10.0,
            interval: 0.1,
            num_passes: 1,
            kerf: 0.0,
            do_output: true,
            hide: false,
            mode: "OffsetFill",
        },
        CutType::Tool => CutDefaults {
            speed: 0.0,
            max_power: 0.0,
            min_power: 0.0,
            interval: 0.0,
            num_passes: 0,
            kerf: 0.0,
            do_output: false,
            hide: false,
            mode: "Tool",
        },
    }
}

/// Resolves a `CutSettingRaw` by filling omitted attributes from factory defaults keyed by
/// `CutType`, tracking provenance (`Explicit` vs. `ImplicitDefault`) for every field.
pub fn resolve_cut_setting(raw: &CutSettingRaw) -> ResolvedCutSetting {
    let defaults = factory_defaults(raw.cut_type);
    let default_name = layer_label(raw.index);
    let default_priority = u32::from(raw.index);

    ResolvedCutSetting {
        cut_type: raw.cut_type,
        index: raw.index,
        name: ResolvedValue::from_option(raw.name.clone(), default_name),
        speed: ResolvedValue::from_option(raw.speed, defaults.speed),
        max_power: ResolvedValue::from_option(raw.max_power, defaults.max_power),
        min_power: ResolvedValue::from_option(raw.min_power, defaults.min_power),
        interval: ResolvedValue::from_option(raw.interval, defaults.interval),
        num_passes: ResolvedValue::from_option(raw.num_passes, defaults.num_passes),
        kerf: ResolvedValue::from_option(raw.kerf, defaults.kerf),
        do_output: ResolvedValue::from_option(raw.do_output, defaults.do_output),
        hide: ResolvedValue::from_option(raw.hide, defaults.hide),
        priority: ResolvedValue::from_option(raw.priority, default_priority),
        mode: ResolvedValue::from_option(raw.mode.clone(), defaults.mode.to_string()),
    }
}
