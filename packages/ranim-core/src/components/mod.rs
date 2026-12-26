use std::fmt::Debug;

use derive_more::{Deref, DerefMut, From};

use crate::{
    traits::{Alignable, Interpolatable},
    utils::{math::interpolate_usize, resize_preserving_order},
};

/// A Vec of Pointwise data
#[derive(Debug, PartialEq, Eq, Deref, DerefMut, From)]
pub struct PointVec<T>(Vec<T>);

impl<T: Interpolatable> Interpolatable for PointVec<T> {
    fn lerp(&self, target: &Self, t: f64) -> Self {
        Self(self.0.lerp(&target.0, t))
    }
}

impl<T: Clone> Clone for PointVec<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T: Component + Interpolatable> PointVec<T> {
    /// Get a partial PointVec within a specified range.
    ///
    /// This will interpolate the values at the start and end indices, and then
    /// return a new PointVec containing the interpolated values.
    pub fn get_partial(&self, range: std::ops::Range<f64>) -> Self {
        if self.len() < 2 {
            return self.clone();
        }
        let max_idx = self.len() - 1;

        let (start_index, start_residue) = interpolate_usize(0, max_idx, range.start);
        let (end_index, end_residue) = interpolate_usize(0, max_idx, range.end);
        // trace!("max_idx: {max_idx}, range: {:?}, start: {} {}, end: {} {}", range, start_index, start_residue, end_index, end_residue);
        if start_index == end_index {
            if start_index == max_idx {
                let last = self[max_idx].clone();
                return vec![last.clone(), last].into();
            }
            let start_v = self[start_index].lerp(&self[start_index + 1], start_residue);
            let end_v = self[end_index].lerp(&self[end_index + 1], end_residue);
            vec![start_v, end_v]
        } else {
            let start_v = self[start_index].lerp(&self[start_index + 1], start_residue);

            let mut partial = Vec::with_capacity(end_index - start_index + 2);
            partial.push(start_v);
            partial.extend_from_slice(&self[start_index + 1..=end_index]);
            if end_residue != 0.0 {
                let end_v = self[end_index].lerp(&self[end_index + 1], end_residue);
                partial.push(end_v);
            }
            partial
        }
        .into()
    }
}

/// Point
pub mod point;
/// Rgba
pub mod rgba;
/// Vpoint
pub mod vpoint;
/// Width
pub mod width;

/// An component
pub trait Component: Debug + Default + Clone + PartialEq {}

impl<T: Debug + Default + Clone + PartialEq> Component for T {}

/// Vec resizing utils
pub trait VecResizeTrait {
    /// Resize with default value
    fn resize_with_default(&mut self, new_len: usize);
    /// Resize with last element
    fn resize_with_last(&mut self, new_len: usize);
    /// Resize preserved order
    fn resize_preserving_order(&mut self, new_len: usize);
}

impl<T: Component> VecResizeTrait for Vec<T> {
    /// Resize with default value
    fn resize_with_default(&mut self, new_len: usize) {
        self.resize(new_len, Default::default());
    }
    /// Resize with last element
    fn resize_with_last(&mut self, new_len: usize) {
        let last = self.last().cloned().unwrap_or_default();
        self.resize(new_len, last);
    }
    /// Resize preserved order
    fn resize_preserving_order(&mut self, new_len: usize) {
        *self = resize_preserving_order(self, new_len);
    }
}

impl<T: Component> Alignable for PointVec<T> {
    fn is_aligned(&self, other: &Self) -> bool {
        self.len() == other.len()
    }
    fn align_with(&mut self, other: &mut Self) {
        if self.len() == other.len() {
            return;
        }
        if self.len() < other.len() {
            self.resize_with_last(other.len());
        } else {
            other.resize_with_last(self.len());
        }
    }
}

// MARK: Test
#[cfg(test)]
mod test {
    use glam::{DVec3, dvec3};

    use crate::{
        anchor::{Aabb, AabbPoint, Locate},
        components::vpoint::VPointVec,
        traits::{ScaleTransform, ShiftTransformExt},
    };

    #[test]
    fn test_bounding_box() {
        // 5 points = 2 bezier segments: [P0,P1,P2] and [P2,P3,P4]
        // P3 == P2 signals a subpath break, so 2nd segment is a line from P2 to P4.
        let points: VPointVec = VPointVec(vec![
            dvec3(-100.0, -100.0, 0.0),
            dvec3(-100.0, 100.0, 0.0),
            dvec3(100.0, 100.0, 0.0),
            dvec3(100.0, 100.0, 0.0),
            dvec3(100.0, -200.0, 0.0),
        ]);
        assert_eq!(
            points.aabb(),
            Some([dvec3(-100.0, -200.0, 0.0), dvec3(100.0, 100.0, 0.0)])
        );
        assert_eq!(
            Some(dvec3(0.0, -50.0, 0.0)),
            AabbPoint(dvec3(0.0, 0.0, 0.0)).locate(&points)
        );
        assert_eq!(
            Some(dvec3(-100.0, -200.0, 0.0)),
            AabbPoint(dvec3(-1.0, -1.0, 0.0)).locate(&points)
        );
        assert_eq!(
            Some(dvec3(-100.0, 100.0, 0.0)),
            AabbPoint(dvec3(-1.0, 1.0, 0.0)).locate(&points)
        );
        assert_eq!(
            Some(dvec3(100.0, -200.0, 0.0)),
            AabbPoint(dvec3(1.0, -1.0, 0.0)).locate(&points)
        );
        assert_eq!(
            Some(dvec3(100.0, 100.0, 0.0)),
            AabbPoint(dvec3(1.0, 1.0, 0.0)).locate(&points)
        );
    }

    #[test]
    fn test_transform() {
        let square = vec![
            dvec3(-1.0, -1.0, 0.0),
            dvec3(2.0, -2.0, 0.0),
            dvec3(0.5, 1.0, 0.0),
            dvec3(-3.0, 3.0, 0.0),
            dvec3(4.0, 4.0, 0.0),
        ];
        let mut scale_origin = VPointVec(square.clone());
        // Bezier-aware AABB center: ((-1+4)/2, (-1.25+4)/2, 0) = (1.5, 1.375, 0)
        assert_eq!(
            AabbPoint(DVec3::ZERO).locate(&scale_origin),
            Some(dvec3(1.5, 1.375, 0.0))
        );
        scale_origin.with_origin(AabbPoint::CENTER, |x| {
            x.scale(DVec3::splat(3.0));
        });

        let ans = VPointVec(vec![
            dvec3(-6.0, -5.75, 0.0),
            dvec3(3.0, -8.75, 0.0),
            dvec3(-1.5, 0.25, 0.0),
            dvec3(-12.0, 6.25, 0.0),
            dvec3(9.0, 9.25, 0.0),
        ]);
        assert_eq!(scale_origin, ans);
    }

    #[test]
    fn point_vec_get_partial_matches_vpoint_anchor_count() {
        use super::{PointVec, width::Width};

        for num_segs in [1usize, 2, 4] {
            let vpoints = VPointVec(
                (0..=num_segs * 2)
                    .map(|i| dvec3(i as f64, 0.0, 0.0))
                    .collect(),
            );
            let attrs: PointVec<Width> = (0..=num_segs)
                .map(|i| Width(1.0 + i as f32))
                .collect::<Vec<_>>()
                .into();

            for (a, b) in [
                (0.0, 0.25),
                (0.0, 0.5),
                (0.0, 0.75),
                (0.0, 0.99),
                (0.0, 1.0),
                (0.25, 0.75),
                (0.5, 1.0),
            ] {
                let pv = vpoints.get_partial(a..b);
                let pa = attrs.get_partial(a..b);
                assert_eq!(
                    pa.len(),
                    pv.len().div_ceil(2),
                    "anchor mismatch for num_segs={num_segs}, range={a}..{b}"
                );
            }
        }
    }
}
