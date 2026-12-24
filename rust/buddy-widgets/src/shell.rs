//! Optional desktop shell metrics, not a required game layout or theme.
//! Buddy owns window fit and the shared navigation; plugins can use these
//! defaults for matching crown and library geometry or design another layout.
pub const HEADER_TAB_GROUP: [f32; 2] = [244., 42.];
pub const HEADER_CREST: [f32; 2] = [48., 42.];
pub const HEADER_TOOL: [f32; 2] = [36., 36.];
pub const HEADER_GAP: [f32; 2] = [9., 7.];
pub const HEADER_MARGIN_X: i8 = 16;
pub const CREST_MIN_WIDTH: f32 = 880.;
pub const LOGICAL_MIN: [f32; 2] = [760., 520.];
pub fn compact(height: f32) -> bool {
    height < 840.
}
pub fn header_margin_y(height: f32) -> i8 {
    if compact(height) { 4 } else { 10 }
}
pub fn content_margin(height: f32) -> i8 {
    if compact(height) { 10 } else { 18 }
}
pub fn library_width(width: f32, height: f32) -> f32 {
    if compact(height) {
        232.
    } else {
        (width * 0.209).clamp(232., 284.)
    }
}
pub fn fit_scale(width: f32, height: f32) -> f32 {
    (width / LOGICAL_MIN[0])
        .min(height / LOGICAL_MIN[1])
        .clamp(0.5, 1.)
}
pub fn viewer_zoom(width: f32, height: f32) -> f32 {
    let fit = fit_scale(width, height);
    if fit < 1. {
        return fit;
    }
    let handheld = (width / 1200.).min(height / 675.).clamp(1., 1.08);
    (width / 1570.).min(height / 885.).clamp(handheld, 3.)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recommended_geometry_is_stable_and_fits_common_displays() {
        assert_eq!(library_width(1400., 950.), 284.);
        assert_eq!(library_width(760., 520.), 232.);
        assert_eq!(header_margin_y(520.), 4);
        assert_eq!(header_margin_y(950.), 10);
        assert_eq!(viewer_zoom(760., 520.), 1.);
        for (w, h) in [(640., 480.), (720., 412.), (1280., 800.), (3840., 2160.)] {
            let z = viewer_zoom(w, h);
            assert!(w / z >= LOGICAL_MIN[0] - 0.1 && h / z >= LOGICAL_MIN[1] - 0.1);
        }
    }
}
