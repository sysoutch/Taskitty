//! Pan/zoom maths shared by the canvas views (Mind map, Connections): pure
//! functions, so they are unit-tested on the host.

pub const MIN_ZOOM: f64 = 0.3;
pub const MAX_ZOOM: f64 = 2.0;
const ZOOM_STEP: f64 = 0.1;
/// Wheel distance (px) that changes the zoom by a factor of e; ~10% per notch.
const WHEEL_ZOOM_RATE: f64 = 0.001;

/// One zoom-button step, rounded to tenths so repeated clicks land on 100%.
pub fn next_zoom(current: f64, direction: f64) -> f64 {
    ((current + direction * ZOOM_STEP) * 10.0).round() / 10.0
}

pub fn clamp_zoom(zoom: f64) -> f64 {
    zoom.clamp(MIN_ZOOM, MAX_ZOOM)
}

/// New pan offset that keeps the map point under `point` (viewport-local
/// pixels) fixed while the zoom changes from `zoom` to `next`.
pub fn pan_for_zoom(pan: (f64, f64), zoom: f64, next: f64, point: (f64, f64)) -> (f64, f64) {
    let world = ((point.0 - pan.0) / zoom, (point.1 - pan.1) / zoom);
    (point.0 - world.0 * next, point.1 - world.1 * next)
}

/// Pixels per wheel delta unit: `deltaMode` 1 = lines, 2 = pages.
pub fn wheel_unit(delta_mode: u32) -> f64 {
    match delta_mode {
        1 => 16.0,
        2 => 400.0,
        _ => 1.0,
    }
}

/// Zoom multiplier for a wheel event, scaled by distance so a trackpad zooms
/// smoothly and a wheel notch steps about 10%. Scrolling up zooms in.
pub fn wheel_zoom_factor(delta_y: f64, delta_mode: u32) -> f64 {
    (-delta_y * wheel_unit(delta_mode) * WHEEL_ZOOM_RATE).exp()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_steps_in_tenths_and_clamps() {
        assert_eq!(next_zoom(1.0, 1.0), 1.1);
        assert_eq!(next_zoom(1.0, -1.0), 0.9);
        assert_eq!(clamp_zoom(next_zoom(MIN_ZOOM, -1.0)), MIN_ZOOM);
        assert_eq!(clamp_zoom(next_zoom(MAX_ZOOM, 1.0)), MAX_ZOOM);
    }

    #[test]
    fn zooming_keeps_the_point_under_the_cursor_fixed() {
        let (pan, zoom, point) = ((40.0, -20.0), 0.8, (300.0, 200.0));
        let world = ((point.0 - pan.0) / zoom, (point.1 - pan.1) / zoom);
        let next = 1.6;
        let moved = pan_for_zoom(pan, zoom, next, point);
        assert!((moved.0 + world.0 * next - point.0).abs() < 1e-9);
        assert!((moved.1 + world.1 * next - point.1).abs() < 1e-9);
    }

    #[test]
    fn wheel_up_zooms_in_and_lines_count_more_than_pixels() {
        assert!(wheel_zoom_factor(-100.0, 0) > 1.0);
        assert!(wheel_zoom_factor(100.0, 0) < 1.0);
        assert!(wheel_zoom_factor(-3.0, 1) > wheel_zoom_factor(-3.0, 0));
        assert_eq!(wheel_zoom_factor(0.0, 0), 1.0);
    }
}
