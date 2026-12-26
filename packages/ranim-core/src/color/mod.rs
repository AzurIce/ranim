// pub use color::{AlphaColor, OpaqueColor, Srgb};
pub use color::*;

/// palettes
pub mod palettes;
pub use ::color::HueDirection;

use crate::traits::{Alignable, Interpolatable, Opacity};

/// Color preludes
pub mod prelude {
    pub use super::ClearColor;
    pub use super::{color, try_color};
    pub use super::{rgb, rgb8, rgba, rgba8};
}

/// Dynamic per-frame clear (background) color item.
///
/// Play a [`ClearColor`] on a scene timeline (for example with `.show()`,
/// `Morph::to(...)`, `FadeIn`, or `Pure`) to override or animate the frame's
/// clear color without needing a full-screen background quad.
///
/// When no [`ClearColor`] item is active in an evaluated frame, the renderer
/// falls back to the scene's static `#[scene(clear_color = "...")]` default.
/// When multiple [`ClearColor`] items are active simultaneously, they are
/// composited in scene insertion order (`SceneOrder`) using linear alpha-over
/// blending: an opaque later [`ClearColor`] replaces earlier ones (useful for
/// chapter cards), while a translucent one cross-fades over them.
#[derive(bevy_ecs::component::Component, Debug, Clone, Copy, PartialEq)]
pub struct ClearColor(pub AlphaColor<Srgb>);

impl ClearColor {
    /// Fully transparent clear color (`rgba(0, 0, 0, 0)`), useful for
    /// alpha-preserving exports such as WebM or ProRes 4444.
    pub const TRANSPARENT: Self = Self(AlphaColor::TRANSPARENT);

    /// Construct a [`ClearColor`] from an [`AlphaColor<Srgb>`].
    pub const fn new(color: AlphaColor<Srgb>) -> Self {
        Self(color)
    }

    /// Construct an opaque [`ClearColor`] from 8-bit sRGB channels.
    pub const fn from_rgb8(r: u8, g: u8, b: u8) -> Self {
        Self(rgb8(r, g, b))
    }

    /// Construct a [`ClearColor`] from 8-bit sRGB+alpha channels.
    pub const fn from_rgba8(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self(rgba8(r, g, b, a))
    }

    /// Parse a CSS color string into a [`ClearColor`].
    ///
    /// # Panics
    ///
    /// Panics if `color_str` is not a valid CSS color string.
    pub fn from_css(color_str: &str) -> Self {
        Self(color(color_str))
    }

    /// Parse a CSS color string into a [`ClearColor`] without panicking.
    pub fn try_from_css(color_str: &str) -> Result<Self, ParseError> {
        try_color(color_str).map(Self)
    }

    /// Return the underlying [`AlphaColor<Srgb>`].
    pub const fn color(self) -> AlphaColor<Srgb> {
        self.0
    }

    /// Convert to linear sRGB `[r, g, b, a]` components for GPU clear passes.
    pub fn to_linear_rgba(self) -> [f32; 4] {
        self.0.convert::<LinearSrgb>().components
    }
}

impl Default for ClearColor {
    fn default() -> Self {
        Self::from_rgb8(0x33, 0x33, 0x33)
    }
}

impl From<AlphaColor<Srgb>> for ClearColor {
    fn from(value: AlphaColor<Srgb>) -> Self {
        Self(value)
    }
}

impl From<OpaqueColor<Srgb>> for ClearColor {
    fn from(value: OpaqueColor<Srgb>) -> Self {
        Self(value.with_alpha(1.0))
    }
}

impl From<ClearColor> for AlphaColor<Srgb> {
    fn from(value: ClearColor) -> Self {
        value.0
    }
}

impl Interpolatable for ClearColor {
    fn lerp(&self, target: &Self, t: f64) -> Self {
        if t <= 0.0 {
            return *self;
        }
        if t >= 1.0 {
            return *target;
        }
        Self(Interpolatable::lerp(&self.0, &target.0, t))
    }
}

impl Alignable for ClearColor {
    fn is_aligned(&self, _other: &Self) -> bool {
        true
    }

    fn align_with(&mut self, _other: &mut Self) {}
}

impl Opacity for ClearColor {
    fn set_opacity(&mut self, opacity: f32) -> &mut Self {
        self.0 = self.0.with_alpha(opacity);
        self
    }
}

/// Construct an [`AlphaColor<Srgb>`] from rgb u8, the alpha value will be 255
pub const fn rgb8(r: u8, g: u8, b: u8) -> AlphaColor<Srgb> {
    OpaqueColor::from_rgb8(r, g, b).with_alpha(1.0)
}

/// Construct an [`AlphaColor<Srgb>`] from rgba u8
pub const fn rgba8(r: u8, g: u8, b: u8, a: u8) -> AlphaColor<Srgb> {
    AlphaColor::from_rgba8(r, g, b, a)
}

/// Construct an [`AlphaColor<Srgb>`] from rgb f32, the alpha value will be 1.0
pub const fn rgb(r: f32, g: f32, b: f32) -> AlphaColor<Srgb> {
    OpaqueColor::new([r, g, b]).with_alpha(1.0)
}

/// Construct an [`AlphaColor<Srgb>`] from rgba f32
pub const fn rgba(r: f32, g: f32, b: f32, a: f32) -> AlphaColor<Srgb> {
    AlphaColor::new([r, g, b, a])
}

/// Parse color string to [`AlphaColor<Srgb>`]
///
/// In its inner it uses [`color::parse_color`]
pub fn color(color_str: &str) -> AlphaColor<Srgb> {
    parse_color(color_str)
        .expect("Invalid color string")
        .to_alpha_color::<Srgb>()
}

/// Parse color string to [`AlphaColor<Srgb>`] without panic
///
/// In its inner it uses [`color::parse_color`]
pub fn try_color(color_str: &str) -> Result<AlphaColor<Srgb>, ParseError> {
    parse_color(color_str).map(|c| c.to_alpha_color::<Srgb>())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clear_color_interpolates_and_converts_to_linear_srgb() {
        let light = ClearColor::from_css("#F4F5F7");
        let dark = ClearColor::from_css("#181B22");

        assert_eq!(
            ClearColor::default(),
            ClearColor::from_rgb8(0x33, 0x33, 0x33)
        );
        assert!(light.is_aligned(&dark));
        assert_eq!(light.lerp(&dark, 0.0), light);
        assert_eq!(light.lerp(&dark, 1.0), dark);

        let mid = light.lerp(&dark, 0.5).color().to_rgba8();
        // Midpoint between (244, 245, 247) and (24, 27, 34) is ~(134, 136, 141).
        assert!((mid.r as i16 - 134).abs() <= 1, "mid.r = {}", mid.r);
        assert!((mid.g as i16 - 136).abs() <= 1, "mid.g = {}", mid.g);
        assert!((mid.b as i16 - 141).abs() <= 1, "mid.b = {}", mid.b);
        assert_eq!(mid.a, 255);

        let linear = light.to_linear_rgba();
        assert!(linear[0] > 0.85 && linear[0] < 0.95);
        assert_eq!(linear[3], 1.0);

        let mut fading = dark;
        fading.set_opacity(0.25);
        assert!((fading.to_linear_rgba()[3] - 0.25).abs() < 1e-6);
    }
}
