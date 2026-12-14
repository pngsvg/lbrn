use wasm_bindgen::prelude::*;

/// Returns 4 corners `[x0, y0, x1, y1, x2, y2, x3, y3]` in millimeters
/// describing a 100x60 mm smoke-test rectangle.
#[wasm_bindgen]
pub fn smoke_test_box() -> Vec<f32> {
    vec![0.0, 0.0, 100.0, 0.0, 100.0, 60.0, 0.0, 60.0]
}

/// Returns the version string of the underlying `lbrn` core crate.
#[wasm_bindgen]
pub fn version() -> String {
    lbrn::crate_version().to_string()
}

#[cfg(test)]
mod tests {
    use super::{smoke_test_box, version};

    #[test]
    fn smoke_test_box_returns_100x60_rectangle() {
        let coords = smoke_test_box();
        assert_eq!(coords, vec![0.0, 0.0, 100.0, 0.0, 100.0, 60.0, 0.0, 60.0]);
    }

    #[test]
    fn version_returns_core_crate_version() {
        assert_eq!(version(), lbrn::crate_version());
    }
}
