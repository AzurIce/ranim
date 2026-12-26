use derive_more::From;

use crate::prelude::Interpolatable;

/// Unit used to interpret an item's stroke width values.
#[repr(u32)]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StrokeWidthUnit {
    /// Stroke width values are half-widths (radius from curve centerline) in
    /// the item's local coordinate units.
    ///
    /// This is the default and matches legacy Ranim behavior.
    #[default]
    World = 0,
    /// Stroke width values are total stroke thicknesses in screen pixels
    /// (half-width = `0.5 * width` pixels), invariant to camera zoom,
    /// perspective foreshortening, instance scaling, and viewport resolution.
    Pixels = 1,
}

impl Interpolatable for StrokeWidthUnit {
    fn lerp(&self, target: &Self, t: f64) -> Self {
        if t < 0.5 { *self } else { *target }
    }
}

/// Width
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, bytemuck::Pod, bytemuck::Zeroable, From)]
pub struct Width(pub f32);

impl Width {
    /// Max
    pub fn max(self, other: Self) -> Self {
        Self(self.0.max(other.0))
    }
    /// Min
    pub fn min(self, other: Self) -> Self {
        Self(self.0.min(other.0))
    }
}

impl Default for Width {
    fn default() -> Self {
        1.0.into()
    }
}

impl Interpolatable for Width {
    fn lerp(&self, target: &Self, t: f64) -> Self {
        Self(self.0.lerp(&target.0, t))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stroke_width_unit_defaults_to_world_and_steps_at_midpoint() {
        assert_eq!(StrokeWidthUnit::default(), StrokeWidthUnit::World);
        assert_eq!(
            StrokeWidthUnit::World.lerp(&StrokeWidthUnit::Pixels, 0.49),
            StrokeWidthUnit::World
        );
        assert_eq!(
            StrokeWidthUnit::World.lerp(&StrokeWidthUnit::Pixels, 0.5),
            StrokeWidthUnit::Pixels
        );
    }
}
