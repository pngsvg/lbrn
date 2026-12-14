use crate::geom::Pt;
use crate::model::CutDocument;

/// Severity level for a CAM inspection finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Severity {
    Info,
    Warn,
    Fail,
}

/// Structured classification of geometric or ingest defects reported by analyzers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum DefectCode {
    OpenContour,
    MicroGap,
    MicroKink,
    TinyStrayContour,
    SelfIntersection,
    CrossingSegments,
    DuplicateOverlap,
    PartialOverlap,
    ZeroLengthSegment,
    MicroSegment,
    NarrowBridge,
    SmallHole,
    NestedWindingError,
    UndeclaredUnits,
    UnsupportedEntity,
    MissingBackupPath,
    OutOfBounds,
    Other,
}

/// Actionable inspection finding tied to an optional world-space pin, entity, layer, and measured size.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Finding {
    pub code: DefectCode,
    pub severity: Severity,
    pub message: String,
    pub pin: Option<Pt>,
    pub entity_id: Option<u32>,
    pub layer_index: Option<u16>,
    #[cfg_attr(feature = "serde", serde(default, skip_serializing_if = "Option::is_none"))]
    pub extent_mm: Option<f64>,
}

/// Unforgeable proof token witnessing that a `CutDocument` satisfied every `Verdict::Pass`
/// invariant inside `evaluate_verdict`.
///
/// The inner `()` field is private and `PassProof` intentionally does NOT implement
/// `Default` or `serde::Deserialize`, guaranteeing at compile time that no external code
/// can forge a `Verdict::Pass`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PassProof(());

#[cfg(feature = "serde")]
impl serde::Serialize for PassProof {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_unit()
    }
}

/// Type-enforced CAM readiness verdict.
///
/// `Verdict::Pass(PassProof)` can only be constructed by [`evaluate_verdict`] after proving:
/// - zero `Severity::Fail` findings
/// - zero `unsupported_entities`
/// - explicitly declared physical units (`doc.units.is_declared()`)
/// - zero `Severity::Warn` findings and zero `ingest_warnings`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Pass(PassProof),
    Warn,
    Fail,
    Indeterminate,
}

impl Verdict {
    /// Canonical string label for this verdict (`"Pass"`, `"Warn"`, `"Fail"`, `"Indeterminate"`).
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Pass(_) => "Pass",
            Self::Warn => "Warn",
            Self::Fail => "Fail",
            Self::Indeterminate => "Indeterminate",
        }
    }

    /// Returns `true` if and only if this verdict is `Verdict::Pass(_)`.
    pub const fn is_pass(&self) -> bool {
        matches!(self, Self::Pass(_))
    }
}

#[cfg(feature = "serde")]
impl serde::Serialize for Verdict {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(self.as_str())
    }
}

/// Complete audit result produced by [`evaluate_verdict`].
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct VerdictReport {
    pub verdict: Verdict,
    pub findings: Vec<Finding>,
    pub fail_count: usize,
    pub warn_count: usize,
    pub unsupported_count: usize,
    pub ingest_warning_count: usize,
    pub units_declared: bool,
}

impl VerdictReport {
    /// Returns `true` if the evaluated verdict is `Verdict::Pass(_)`.
    pub const fn is_pass(&self) -> bool {
        self.verdict.is_pass()
    }
}

/// Evaluates a `CutDocument` and analyzer `findings` into a sound [`VerdictReport`].
///
/// Precedence (strictly enforced):
/// 1. Any `Severity::Fail` finding -> `Verdict::Fail`
/// 2. Any `unsupported_entities` OR undeclared `units` -> `Verdict::Indeterminate`
/// 3. Any `Severity::Warn` finding OR any `ingest_warnings` -> `Verdict::Warn`
/// 4. Otherwise -> `Verdict::Pass(PassProof(()))`
pub fn evaluate_verdict(doc: &CutDocument, findings: &[Finding]) -> VerdictReport {
    let mut fail_count = 0usize;
    let mut warn_count = 0usize;

    for finding in findings {
        match finding.severity {
            Severity::Fail => fail_count += 1,
            Severity::Warn => warn_count += 1,
            Severity::Info => {}
        }
    }

    let unsupported_count = doc.unsupported_entities.len();
    let ingest_warning_count = doc.ingest_warnings.len();
    let units_declared = doc.units.is_declared();

    let verdict = if fail_count > 0 {
        Verdict::Fail
    } else if unsupported_count > 0 || !units_declared {
        Verdict::Indeterminate
    } else if warn_count > 0 || ingest_warning_count > 0 {
        Verdict::Warn
    } else {
        Verdict::Pass(PassProof(()))
    };

    VerdictReport {
        verdict,
        findings: findings.to_vec(),
        fail_count,
        warn_count,
        unsupported_count,
        ingest_warning_count,
        units_declared,
    }
}
