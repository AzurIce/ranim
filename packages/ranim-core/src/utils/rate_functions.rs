/// Linear rate function
///
/// t
#[inline]
pub fn linear(t: f64) -> f64 {
    t
}

/// Smooth rate function
///
/// t * t * t * (10.0 * s * s + 5.0 * s * t + t * t)
///
/// from <https://github.com/3b1b/manim/blob/003c4d86262565bb21001f74f67e6788cae62df4/manimlib/utils/rate_functions.py#L17>
#[inline]
pub fn smooth(t: f64) -> f64 {
    let s = 1.0 - t;
    t * t * t * (10.0 * s * s + 5.0 * s * t + t * t)
}

/// Ease-in quad rate function
///
/// t * t
#[inline]
pub fn ease_in_quad(t: f64) -> f64 {
    t * t
}

/// Ease-out quad rate function
///
/// t * (2.0 - t)
#[inline]
pub fn ease_out_quad(t: f64) -> f64 {
    t * (2.0 - t)
}

/// Ease-in-out quad rate function
///
/// when t < 0.5: 2.0 * t * t
/// when t >= 0.5: 1.0 - 2.0 * (t - 1.0) * (t - 1.0)
///
#[inline]
pub fn ease_in_out_quad(t: f64) -> f64 {
    if t < 0.5 {
        2.0 * t * t
    } else {
        1.0 - 2.0 * (t - 1.0) * (t - 1.0)
    }
}

/// Ease-in cubic rate function
///
/// t * t * t
#[inline]
pub fn ease_in_cubic(t: f64) -> f64 {
    t * t * t
}

/// Ease-out cubic rate function
///
/// (t - 1.0).powi(3) + 1.0
#[inline]
pub fn ease_out_cubic(t: f64) -> f64 {
    (t - 1.0).powi(3) + 1.0
}

/// Ease-in-out cubic rate function
///
/// when t < 0.5: 4.0 * t * t * t
/// when t >= 0.5: 1.0 + 4.0 * (t - 1.0).powi(3)
#[inline]
pub fn ease_in_out_cubic(t: f64) -> f64 {
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 + 4.0 * (t - 1.0).powi(3)
    }
}

#[cfg(test)]
mod tests {
    use super::{ease_in_out_cubic, ease_out_cubic};

    #[test]
    fn cubic_easing_key_points() {
        let samples = [0.0, 0.25, 0.5, 0.75, 1.0];
        assert_eq!(
            samples.map(ease_out_cubic),
            [0.0, 0.578125, 0.875, 0.984375, 1.0]
        );
        assert_eq!(
            samples.map(ease_in_out_cubic),
            [0.0, 0.0625, 0.5, 0.9375, 1.0]
        );
    }
}
