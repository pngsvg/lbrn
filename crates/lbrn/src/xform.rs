use crate::error::LbrnError;

/// A 2D point in millimeter coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Point2 {
    pub x: f64,
    pub y: f64,
}

impl Point2 {
    /// Creates a new `Point2`, rejecting `NaN` or `Inf` coordinates.
    pub fn new(x: f64, y: f64, context: &str) -> Result<Self, LbrnError> {
        if !x.is_finite() {
            return Err(LbrnError::InvalidNumber {
                context: context.to_string(),
                raw: x.to_string(),
            });
        }
        if !y.is_finite() {
            return Err(LbrnError::InvalidNumber {
                context: context.to_string(),
                raw: y.to_string(),
            });
        }
        Ok(Self { x, y })
    }
}

/// 2D affine transform stored in LightBurn's 6-element `<XForm>` format:
/// `m11 m12 m21 m22 m31 m32`.
///
/// Transforms a point `(x, y)` via:
/// - `x' = m11 * x + m21 * y + m31`
/// - `y' = m12 * x + m22 * y + m32`
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct XForm {
    pub m11: f64,
    pub m12: f64,
    pub m21: f64,
    pub m22: f64,
    pub m31: f64,
    pub m32: f64,
}

impl XForm {
    /// Identity 2D affine transformation.
    pub const IDENTITY: Self = Self {
        m11: 1.0,
        m12: 0.0,
        m21: 0.0,
        m22: 1.0,
        m31: 0.0,
        m32: 0.0,
    };

    /// Constructs a validated `XForm`, rejecting any `NaN` or `Inf` component.
    pub fn new(
        m11: f64,
        m12: f64,
        m21: f64,
        m22: f64,
        m31: f64,
        m32: f64,
    ) -> Result<Self, LbrnError> {
        for v in [m11, m12, m21, m22, m31, m32] {
            if !v.is_finite() {
                return Err(LbrnError::InvalidNumber {
                    context: "XForm".to_string(),
                    raw: v.to_string(),
                });
            }
        }
        Ok(Self {
            m11,
            m12,
            m21,
            m22,
            m31,
            m32,
        })
    }

    /// Parses a whitespace-separated `<XForm>` text payload (`m11 m12 m21 m22 m31 m32`).
    pub fn parse(raw: &str) -> Result<Self, LbrnError> {
        let mut values = [0.0_f64; 6];
        let mut count = 0usize;

        for token in raw.split_ascii_whitespace() {
            if count >= 6 {
                return Err(LbrnError::InvalidNumber {
                    context: "XForm".to_string(),
                    raw: raw.trim().to_string(),
                });
            }
            let val: f64 = token.parse().map_err(|_| LbrnError::InvalidNumber {
                context: "XForm".to_string(),
                raw: token.to_string(),
            })?;
            if !val.is_finite() {
                return Err(LbrnError::InvalidNumber {
                    context: "XForm".to_string(),
                    raw: token.to_string(),
                });
            }
            values[count] = val;
            count += 1;
        }

        if count != 6 {
            return Err(LbrnError::InvalidNumber {
                context: "XForm".to_string(),
                raw: raw.trim().to_string(),
            });
        }

        Ok(Self {
            m11: values[0],
            m12: values[1],
            m21: values[2],
            m22: values[3],
            m31: values[4],
            m32: values[5],
        })
    }

    /// Applies this affine transform to a 2D point.
    pub fn transform_point(&self, p: Point2) -> Point2 {
        Point2 {
            x: self.m11 * p.x + self.m21 * p.y + self.m31,
            y: self.m12 * p.x + self.m22 * p.y + self.m32,
        }
    }

    /// Composes `parent` after `child` so `compose(parent, child).transform_point(p)`
    /// equals `parent.transform_point(child.transform_point(p))`.
    pub fn compose(parent: &XForm, child: &XForm) -> XForm {
        XForm {
            m11: parent.m11 * child.m11 + parent.m21 * child.m12,
            m12: parent.m12 * child.m11 + parent.m22 * child.m12,
            m21: parent.m11 * child.m21 + parent.m21 * child.m22,
            m22: parent.m12 * child.m21 + parent.m22 * child.m22,
            m31: parent.m11 * child.m31 + parent.m21 * child.m32 + parent.m31,
            m32: parent.m12 * child.m31 + parent.m22 * child.m32 + parent.m32,
        }
    }
}

impl Default for XForm {
    fn default() -> Self {
        Self::IDENTITY
    }
}
