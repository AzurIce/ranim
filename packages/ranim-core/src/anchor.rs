//! Anchor
//!
//! Ranim has an anchor system based on generics, an anchor can be any type `T`,
//! and types that implement [`crate::anchor::Locate<T>`] can use
//! [`crate::anchor::Locate::locate`] to convert the anchor to a [`glam::DVec3`] point.
//!
//! Ranim provides some built-in anchors and related [`crate::anchor::Locate`] implementations:
//! - [`glam::DVec3`]: The point itself in 3d space.
//! - [`crate::anchor::Centroid`]: The avg point of all points.
//!   Note that sometime the center of Aabb is not the centroid.
//!   (0, 0, 0) is the center point.
//! - [`crate::anchor::AabbPoint`]: A point based on [`crate::anchor::Aabb`]'s size,
//!   the number in each axis means the fraction of the size of the [`crate::anchor::Aabb`].

use glam::DVec3;

/// Locate a point.
pub trait Locate<T: ?Sized> {
    /// Locate self on the target, returning `None` if the target has no locatable geometry.
    fn locate(&self, target: &T) -> Option<DVec3>;
}

impl<T: ?Sized> Locate<T> for DVec3 {
    fn locate(&self, _target: &T) -> Option<DVec3> {
        Some(*self)
    }
}

/// The centroid.
///
/// Avg of all points.
pub struct Centroid;

impl Locate<DVec3> for Centroid {
    fn locate(&self, target: &DVec3) -> Option<DVec3> {
        Some(*target)
    }
}

impl<T> Locate<[T]> for Centroid
where
    Centroid: Locate<T>,
{
    fn locate(&self, target: &[T]) -> Option<DVec3> {
        let mut sum = DVec3::ZERO;
        let mut count = 0usize;
        for item in target {
            if let Some(p) = self.locate(item) {
                sum += p;
                count += 1;
            }
        }
        (count > 0).then(|| sum / count as f64)
    }
}

/// A point based on [`Aabb`], the number in each axis means the fraction of the size of the [`Aabb`].
/// (0, 0, 0) is the center point.
/// ```text
///      +Y
///      |
///      |
///      +----- +X
///    /
/// +Z
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AabbPoint(pub DVec3);

impl AabbPoint {
    /// Center point, shorthand of `Anchor(DVec3::ZERO)`.
    pub const CENTER: Self = Self(DVec3::ZERO);
    /// Left point (-X)
    pub const LEFT: Self = Self(DVec3::NEG_X);
    /// Right point (+X)
    pub const RIGHT: Self = Self(DVec3::X);
    /// Top point (+Y)
    pub const TOP: Self = Self(DVec3::Y);
    /// Bottom point (-Y)
    pub const BOTTOM: Self = Self(DVec3::NEG_Y);
    /// Top Right point (+X, +Y)
    pub const TOP_RIGHT: Self = Self(DVec3::new(1.0, 1.0, 0.0));
    /// Top Left point (-X, +Y)
    pub const TOP_LEFT: Self = Self(DVec3::new(-1.0, 1.0, 0.0));
    /// Bottom Right point (+X, -Y)
    pub const BOTTOM_RIGHT: Self = Self(DVec3::new(1.0, -1.0, 0.0));
    /// Bottom Left point (-X, -Y)
    pub const BOTTOM_LEFT: Self = Self(DVec3::new(-1.0, -1.0, 0.0));
}

impl<T: Aabb + ?Sized> Locate<T> for AabbPoint {
    fn locate(&self, target: &T) -> Option<DVec3> {
        let [min, max] = target.aabb()?;
        let center = (min + max) / 2.0;
        let half_size = (max - min) / 2.0;
        Some(center + self.0 * half_size)
    }
}

/// Axis-Aligned Bounding Box
///
/// This is the basic trait for an item.
pub trait Aabb {
    /// Get the Axis-aligned bounding box represented as `[<min>, <max>]`,
    /// or `None` when the item contains no geometry.
    fn aabb(&self) -> Option<[DVec3; 2]>;
    /// Get the size of the Aabb, or `None` when the item contains no geometry.
    fn aabb_size(&self) -> Option<DVec3> {
        let [min, max] = self.aabb()?;
        Some(max - min)
    }
    /// Get the center of the Aabb, or `None` when the item contains no geometry.
    fn aabb_center(&self) -> Option<DVec3> {
        let [min, max] = self.aabb()?;
        Some((max + min) / 2.0)
    }
}

impl Aabb for DVec3 {
    fn aabb(&self) -> Option<[DVec3; 2]> {
        Some([*self; 2])
    }
}

impl<T: Aabb> Aabb for [T] {
    fn aabb(&self) -> Option<[DVec3; 2]> {
        self.iter()
            .filter_map(Aabb::aabb)
            .reduce(|[acc_min, acc_max], [min, max]| [acc_min.min(min), acc_max.max(max)])
    }
}

impl<T: Aabb> Aabb for Vec<T> {
    fn aabb(&self) -> Option<[DVec3; 2]> {
        self.as_slice().aabb()
    }
}

#[cfg(test)]
mod tests {
    use glam::dvec3;

    use super::*;
    use crate::traits::{ScaleHint, ScaleTransformExt, ShiftTransformExt};

    #[test]
    fn aabb_point_direction_constants_locate_expected_corners_and_edges() {
        let bounds = [dvec3(-2.0, -4.0, 0.0), dvec3(6.0, 4.0, 0.0)];
        assert_eq!(
            AabbPoint::CENTER.locate(bounds.as_slice()),
            Some(dvec3(2.0, 0.0, 0.0))
        );
        assert_eq!(
            AabbPoint::LEFT.locate(bounds.as_slice()),
            Some(dvec3(-2.0, 0.0, 0.0))
        );
        assert_eq!(
            AabbPoint::RIGHT.locate(bounds.as_slice()),
            Some(dvec3(6.0, 0.0, 0.0))
        );
        assert_eq!(
            AabbPoint::TOP.locate(bounds.as_slice()),
            Some(dvec3(2.0, 4.0, 0.0))
        );
        assert_eq!(
            AabbPoint::BOTTOM.locate(bounds.as_slice()),
            Some(dvec3(2.0, -4.0, 0.0))
        );
        assert_eq!(
            AabbPoint::TOP_LEFT.locate(bounds.as_slice()),
            Some(dvec3(-2.0, 4.0, 0.0))
        );
        assert_eq!(
            AabbPoint::TOP_RIGHT.locate(bounds.as_slice()),
            Some(dvec3(6.0, 4.0, 0.0))
        );
        assert_eq!(
            AabbPoint::BOTTOM_LEFT.locate(bounds.as_slice()),
            Some(dvec3(-2.0, -4.0, 0.0))
        );
        assert_eq!(
            AabbPoint::BOTTOM_RIGHT.locate(bounds.as_slice()),
            Some(dvec3(6.0, -4.0, 0.0))
        );
    }

    #[test]
    fn empty_vs_degenerate_single_point_aabb_and_noop_transforms() {
        let empty: Vec<DVec3> = Vec::new();
        assert_eq!(empty.aabb(), None);
        assert_eq!(empty.aabb_size(), None);
        assert_eq!(empty.aabb_center(), None);
        assert_eq!(AabbPoint::CENTER.locate(&empty), None);
        assert_eq!(Centroid.locate(empty.as_slice()), None);

        let point = dvec3(5.0, 0.0, 0.0);
        assert_eq!(point.aabb(), Some([point, point]));
        assert_eq!([point].aabb(), Some([point, point]));
        assert_eq!(AabbPoint::CENTER.locate(&point), Some(point));

        // Merging empty containers with a single real point keeps the point's exact bounds.
        let mixed: Vec<Vec<DVec3>> = vec![vec![], vec![point], vec![]];
        assert_eq!(mixed.aabb(), Some([point, point]));

        // High-level transforms on empty geometry silently no-op.
        let mut empty_pts = Vec::<DVec3>::new();
        empty_pts
            .move_anchor_to(AabbPoint::CENTER, dvec3(10.0, 20.0, 30.0))
            .scale_to(ScaleHint::X(5.0));
        assert!(empty_pts.is_empty());
        assert_eq!(empty_pts.calc_scale_ratio(ScaleHint::X(5.0)), None);
    }
}
