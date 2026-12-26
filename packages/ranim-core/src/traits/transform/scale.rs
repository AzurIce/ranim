use std::cmp::Ordering;

use glam::{DVec3, dvec3};

use crate::{
    anchor::Aabb,
    components::width::StrokeWidthUnit,
    traits::{StrokeWidth, transform::group::Similarity},
};

use super::ApplyTransform;

/// A hint for scaling the mobject.
#[derive(Debug, Clone, Copy)]
pub enum ScaleHint {
    /// Scale the mobject's X axe
    X(f64),
    /// Scale the mobject's Y axe
    Y(f64),
    /// Scale the mobject's Z axe
    Z(f64),
    /// Scale the mobject's X axe, while other axes are scaled accordingly.
    PorportionalX(f64),
    /// Scale the mobject's Y axe, while other axes are scaled accordingly.
    PorportionalY(f64),
    /// Scale the mobject's Z axe, while other axes are scaled accordingly.
    PorportionalZ(f64),
}

/// Scaling operations: the axis-aligned (diagonal group) scaling action.
///
/// This trait is blanket-implemented for all `T: ApplyTransform<Diag>`
/// (see [`super::ApplyTransform`]). For uniform scaling of
/// similarity-closure types, see [`super::UniformScaleTransform`].
pub trait ScaleTransform {
    /// Scale at the origin.
    fn scale(&mut self, scale: DVec3) -> &mut Self;
}

/// Useful extensions for scaling operations.
///
/// This trait is implemented automatically for types that implement [`ScaleTransform`], you should not implement it yourself.
pub trait ScaleTransformExt: ScaleTransform {
    /// Calculate the scale ratio for a given hint, or `None` when `self` has no AABB.
    ///
    /// See [`ScaleHint`] for more details.
    fn calc_scale_ratio(&self, hint: ScaleHint) -> Option<DVec3>
    where
        Self: Aabb,
    {
        let aabb_size = self.aabb_size()?;
        let safe_ratio = |target: f64, size: f64| {
            if size <= f64::EPSILON {
                1.0
            } else {
                target / size
            }
        };
        Some(match hint {
            ScaleHint::X(v) => dvec3(safe_ratio(v, aabb_size.x), 1.0, 1.0),
            ScaleHint::Y(v) => dvec3(1.0, safe_ratio(v, aabb_size.y), 1.0),
            ScaleHint::Z(v) => dvec3(1.0, 1.0, safe_ratio(v, aabb_size.z)),
            ScaleHint::PorportionalX(v) => DVec3::splat(safe_ratio(v, aabb_size.x)),
            ScaleHint::PorportionalY(v) => DVec3::splat(safe_ratio(v, aabb_size.y)),
            ScaleHint::PorportionalZ(v) => DVec3::splat(safe_ratio(v, aabb_size.z)),
        })
    }
    /// Scale the item to a given hint (at origin).
    ///
    /// No-ops if `self` has no AABB.
    /// See [`ScaleHint`] for more details.
    fn scale_to(&mut self, hint: ScaleHint) -> &mut Self
    where
        Self: Aabb,
    {
        if let Some(scale) = self.calc_scale_ratio(hint) {
            self.scale(scale);
        }
        self
    }
    /// Scale the item to the minimum scale ratio of each axis from the given hints.
    ///
    /// No-ops if `self` has no AABB or `hints` is empty.
    /// See [`ScaleHint`] for more details.
    fn scale_to_min(&mut self, hints: &[ScaleHint]) -> &mut Self
    where
        Self: Aabb,
    {
        if let Some(scale) = hints
            .iter()
            .filter_map(|hint| self.calc_scale_ratio(*hint))
            .reduce(|a, b| a.min(b))
        {
            self.scale(scale);
        }
        self
    }
    /// Scale the item to the maximum scale ratio of each axis from the given hints.
    ///
    /// No-ops if `self` has no AABB or `hints` is empty.
    /// See [`ScaleHint`] for more details.
    fn scale_to_max(&mut self, hints: &[ScaleHint]) -> &mut Self
    where
        Self: Aabb,
    {
        if let Some(scale) = hints
            .iter()
            .filter_map(|hint| self.calc_scale_ratio(*hint))
            .reduce(|a, b| a.max(b))
        {
            self.scale(scale);
        }
        self
    }
}

impl<T: ScaleTransform + ?Sized> ScaleTransformExt for T {}

/// A trait for scaling operations with stroke width.
pub trait ScaleTransformStrokeExt: ScaleTransform + StrokeWidth {
    /// Scale the item with stroke width (at origin).
    fn scale_with_stroke(&mut self, scale: DVec3) -> &mut Self {
        self.scale(scale);

        if self.stroke_width_unit() == StrokeWidthUnit::World {
            let scales = [scale.x, scale.y, scale.z];
            if let Some(&scale) = scales
                .iter()
                .filter(|x| x.abs() > f64::EPSILON)
                .max_by(|a, b| {
                    let metric = |x: f64| {
                        let ax = x.abs();
                        if ax > 1.0 { ax } else { 1.0 / ax }
                    };
                    metric(**a)
                        .partial_cmp(&metric(**b))
                        .unwrap_or(Ordering::Equal)
                })
            {
                let factor = scale.abs() as f32;
                self.apply_stroke_func(|widths| widths.iter_mut().for_each(|w| w.0 *= factor));
            }
        }
        self
    }
    /// Scale the item to a given hint with stroke width.
    ///
    /// No-ops if `self` has no AABB.
    /// See [`ScaleHint`] for more details.
    fn scale_to_with_stroke(&mut self, hint: ScaleHint) -> &mut Self
    where
        Self: Aabb,
    {
        if let Some(scale) = self.calc_scale_ratio(hint) {
            self.scale_with_stroke(scale);
        }
        self
    }
}

impl<T: ScaleTransform + StrokeWidth + ?Sized> ScaleTransformStrokeExt for T {}

/// Uniform-scaling operations: the similarity-group action.
pub trait UniformScaleTransform {
    /// Scale the item uniformly by `s` (at origin).
    fn scale_uniform(&mut self, s: f64) -> &mut Self;
}

impl<T: ApplyTransform<Similarity> + ?Sized> UniformScaleTransform for T {
    fn scale_uniform(&mut self, s: f64) -> &mut Self {
        self.apply(Similarity::from_scale(s))
    }
}

#[cfg(test)]
mod tests {
    use glam::{DVec3, dvec3};

    use super::{ScaleHint, ScaleTransform, ScaleTransformExt, ScaleTransformStrokeExt};
    use crate::{
        anchor::Aabb,
        components::width::{StrokeWidthUnit, Width},
        traits::StrokeWidth,
    };

    struct DummyItem {
        half_extents: DVec3,
        stroke: [Width; 1],
    }

    impl Aabb for DummyItem {
        fn aabb(&self) -> Option<[DVec3; 2]> {
            Some([-self.half_extents, self.half_extents])
        }
    }

    impl ScaleTransform for DummyItem {
        fn scale(&mut self, scale: DVec3) -> &mut Self {
            self.half_extents *= scale;
            self
        }
    }

    impl StrokeWidth for DummyItem {
        fn stroke_width(&self) -> f32 {
            self.stroke[0].0
        }
        fn apply_stroke_func(&mut self, f: impl for<'a> Fn(&'a mut [Width])) -> &mut Self {
            f(&mut self.stroke);
            self
        }
        fn stroke_width_unit(&self) -> StrokeWidthUnit {
            StrokeWidthUnit::World
        }
        fn set_stroke_width_unit(&mut self, _unit: StrokeWidthUnit) -> &mut Self {
            self
        }
    }

    #[test]
    fn calc_scale_ratio_guards_zero_extent_axes() {
        let zero_width = DummyItem {
            half_extents: dvec3(0.0, 1.0, 0.0),
            stroke: [Width(0.04)],
        };
        assert_eq!(
            zero_width.calc_scale_ratio(ScaleHint::X(4.0)),
            Some(DVec3::ONE)
        );
        assert_eq!(
            zero_width.calc_scale_ratio(ScaleHint::X(0.0)),
            Some(DVec3::ONE)
        );
        assert_eq!(
            zero_width.calc_scale_ratio(ScaleHint::Y(4.0)),
            Some(dvec3(1.0, 2.0, 1.0))
        );
        assert_eq!(
            zero_width.calc_scale_ratio(ScaleHint::Z(4.0)),
            Some(DVec3::ONE)
        );
        assert_eq!(
            zero_width.calc_scale_ratio(ScaleHint::PorportionalX(4.0)),
            Some(DVec3::ONE)
        );
        assert_eq!(
            zero_width.calc_scale_ratio(ScaleHint::PorportionalY(4.0)),
            Some(DVec3::splat(2.0))
        );
        assert_eq!(
            zero_width.calc_scale_ratio(ScaleHint::PorportionalZ(4.0)),
            Some(DVec3::ONE)
        );
    }

    #[test]
    fn scale_with_stroke_skips_zero_axes() {
        let mut item = DummyItem {
            half_extents: dvec3(1.0, 1.0, 0.0),
            stroke: [Width(0.04)],
        };
        item.scale_with_stroke(dvec3(0.0, 1.0, 1.0));
        assert!((item.stroke_width() - 0.04).abs() < 1e-6);

        item.scale_with_stroke(dvec3(0.0, 2.0, 1.0));
        assert!((item.stroke_width() - 0.08).abs() < 1e-6);

        item.scale_with_stroke(DVec3::ZERO);
        assert!((item.stroke_width() - 0.08).abs() < 1e-6);
    }
}
