use std::cmp::Ordering;

use approx::relative_eq;

use derive_more::{Deref, DerefMut};
use glam::DVec3;
use itertools::Itertools;

use crate::anchor::Aabb;
use crate::traits::{
    Alignable, ApplyTransform, RotateTransform, ScaleTransform, ShiftTransform, ShiftTransformExt,
};
use crate::utils::bezier::{get_subpath_closed_flag, trim_quad_bezier};
use crate::utils::math::interpolate_usize;
use crate::utils::{avg, resize_preserving_order_with_repeated_indices};

fn bezier_aabb(p1: DVec3, p2: DVec3, p3: DVec3) -> [DVec3; 2] {
    // The parametric equation of a quadratic bezier curve is:
    // $ P(t) = (1 - t)^2 P_1 + 2 t (1 - t) P_2 + t^2 P_3 $
    // By taking the derivative of the equation, we get:
    // $ P'(t) = 2 (1 - t) (P_2 - P_1) + 2 t (P_3 - P_2) $
    // Extrema of the curve are points at parameter $t in [0, 1]$
    // where one component ($x$, $y$ or $z$) of $P'(t)$ is zero.

    let mut min = p1.min(p3);
    let mut max = p1.max(p3);

    let denom = p1 - 2. * p2 + p3;
    let numer = p1 - p2;

    for i in 0..3 {
        if denom[i].abs() > f64::EPSILON {
            let t = numer[i] / denom[i];
            if (0.0..=1.0).contains(&t) {
                let val = (1. - t).powi(2) * p1[i] + 2. * t * (1. - t) * p2[i] + t.powi(2) * p3[i];
                min[i] = min[i].min(val);
                max[i] = max[i].max(val);
            }
        }
    }

    [min, max]
}

/// A Vec of VPoint Data. It is used to represent a bunch of quad bezier paths.
///
/// Every 3 elements in the inner vector is a quad bezier path.
///
/// | 0(Anchor) | 1(Handle) | 2(Anchor) | 3(Handle) | 4(Anchor) |
/// |-----------|-----------|-----------|-----------|-----------|
/// | a | b | c | d | e(subpath0) |
///
/// If the handle is equal to the previous anchor, it represents a subpath's end.
///
/// | 0(Anchor) | 1(Handle) | 2(Anchor) | 3(Handle) | 4(Anchor) | 5(Handle) | 6(Anchor) |
/// |-----------|-----------|-----------|-----------|-----------|-----------|-----------|
/// | a | b | c | c(subpath0) | d | e | f (subpath1) |
#[derive(Debug, Default, Clone, PartialEq, Deref, DerefMut, ranim_macros::Interpolatable)]
pub struct VPointVec(pub Vec<DVec3>);

impl From<Vec<DVec3>> for VPointVec {
    fn from(points: Vec<DVec3>) -> Self {
        Self(points)
    }
}

impl From<VPointVec> for Vec<DVec3> {
    fn from(points: VPointVec) -> Self {
        points.0
    }
}

impl Aabb for VPointVec {
    /// Note: This iterates over all consecutive bezier segments without distinguishing
    /// subpath breaks. A subpath break segment `[c, c, d]` (where handle == previous anchor)
    /// produces B(t) = (1-t²)·c + t²·d, which is monotonic from c to d with no interior
    /// extrema. Since both c and d are real anchor points already included in the AABB,
    /// the break segment contributes nothing extra, making special-casing unnecessary.
    ///
    /// When fewer than 3 points are present (e.g. a single point), falls back to the
    /// point slice's AABB so real degenerate geometry returns `Some([p, p])` while an
    /// empty vector returns `None`.
    fn aabb(&self) -> Option<[DVec3; 2]> {
        self.0
            .windows(3)
            .step_by(2)
            .map(|w| bezier_aabb(w[0], w[1], w[2]))
            .reduce(|[acc_min, acc_max], [min, max]| [acc_min.min(min), acc_max.max(max)])
            .or_else(|| self.0.as_slice().aabb())
    }
}

impl AsRef<[DVec3]> for VPointVec {
    fn as_ref(&self) -> &[DVec3] {
        self.0.as_ref()
    }
}

impl AsMut<[DVec3]> for VPointVec {
    fn as_mut(&mut self) -> &mut [DVec3] {
        self.0.as_mut()
    }
}

impl<G: Into<glam::DAffine3>> ApplyTransform<G> for VPointVec {
    fn apply(&mut self, transform: G) -> &mut Self {
        self.0.apply(transform.into());
        self
    }
}

impl Alignable for VPointVec {
    fn is_aligned(&self, other: &Self) -> bool {
        self.len() == other.len()
    }
    fn align_with(&mut self, other: &mut Self) {
        if self.is_empty() {
            self.0 = vec![DVec3::ZERO; 3];
        }
        if self.len() > other.len() {
            other.align_with(self);
            return;
        }

        let into_closed_subpaths = |subpaths: Vec<Vec<DVec3>>| -> Vec<Vec<DVec3>> {
            subpaths
                .into_iter()
                .map(|sp| {
                    // should have no zero-length subpath
                    if !get_subpath_closed_flag(&sp).map(|f| f.1).unwrap() {
                        let sp_len = sp.len();
                        let sp_iter = sp.into_iter();
                        sp_iter
                            .clone()
                            .take(sp_len - 1)
                            .chain(sp_iter.rev())
                            .collect::<Vec<_>>()
                    } else {
                        sp
                    }
                })
                .collect::<Vec<_>>()
        };
        let mut sps_self = into_closed_subpaths(self.get_subpaths());
        let mut sps_other = into_closed_subpaths(other.get_subpaths());
        let len = sps_self.len().max(sps_other.len());
        let resize_subpaths = |sps: &mut Vec<Vec<DVec3>>| {
            if sps.len() != len {
                let (mut x, idxs) = resize_preserving_order_with_repeated_indices(sps, len);
                for idx in idxs {
                    let center = avg(&x[idx]);
                    x[idx].fill(center);
                }
                *sps = x;
            }
        };
        resize_subpaths(&mut sps_self);
        resize_subpaths(&mut sps_other);

        let points_to_bez_tuples = |points: &[DVec3]| -> Vec<[DVec3; 3]> {
            points
                .windows(3)
                .step_by(2)
                .map(|w| [w[0], w[1], w[2]])
                .collect()
        };
        let align_points = |points: &[DVec3], len: usize| -> Vec<DVec3> {
            let bez_tuples = points_to_bez_tuples(points);

            let diff_len = (len - points.len()) / 2;
            // println!("{:?}", bez_tuples);
            let mut lens = bez_tuples
                .iter()
                .map(|[a, b, c]| {
                    if (a - b).length_squared() < f64::EPSILON {
                        0.0
                    } else {
                        (c - a).length()
                    }
                })
                .collect::<Vec<_>>();
            let mut ipc = vec![0usize; bez_tuples.len()];

            for _ in 0..diff_len {
                // println!("{:?}", lens);
                let idx = lens
                    .iter()
                    .position_max_by(|a, b| a.partial_cmp(b).unwrap_or(Ordering::Equal))
                    .unwrap();
                ipc[idx] += 1;
                lens[idx] *= ipc[idx] as f64 / (ipc[idx] + 1) as f64;
            }
            // println!("BEZ: {:?}", bez_tuples);
            // println!("IPC: {:?}", ipc);
            let new_segs = bez_tuples
                .into_iter()
                .zip(ipc)
                .map(|(bez, ipc)| {
                    // curve cnt is ipc + 1, anchor cnt is ipc + 2
                    let alphas = (0..ipc + 2)
                        .map(|i: usize| i as f64 / (ipc + 1) as f64)
                        .collect::<Vec<_>>();
                    let mut new_points = Vec::with_capacity((ipc + 1) * 2 + 1);
                    new_points.push(bez[0]);
                    // println!("###bez: {:?}, ipc: {}", bez, ipc);
                    alphas.iter().tuple_windows().for_each(|(a1, a2)| {
                        let partial = trim_quad_bezier(&bez, *a1, *a2);
                        // println!("{} {}: {:?}", a1, a2, partial);
                        new_points.extend(partial[1..].iter())
                    });
                    // println!("{:?}", new_points);
                    new_points
                })
                .collect::<Vec<_>>();
            let mut new_points = Vec::with_capacity(other.len());
            new_points.extend_from_slice(&new_segs[0]);
            for seg in new_segs.into_iter().skip(1) {
                new_points.extend(&seg[1..]);
            }
            new_points
        };

        sps_self
            .iter_mut()
            .zip(sps_other.iter_mut())
            .for_each(|(sp_a, sp_b)| {
                // println!("sp align: {} {}", sp_a.len(), sp_b.len());
                let len = sp_a.len().max(sp_b.len());
                if sp_a.len() != len {
                    *sp_a = align_points(sp_a, len)
                }
                if sp_b.len() != len {
                    *sp_b = align_points(sp_b, len)
                }
            });

        let sps_to_points = |sps: Vec<Vec<DVec3>>| -> Vec<DVec3> {
            let mut points = sps
                .into_iter()
                .flat_map(|sp| {
                    let last = *sp.last().unwrap();
                    sp.into_iter().chain(std::iter::once(last))
                })
                .collect::<Vec<_>>();
            points.pop();
            points
        };

        self.0 = sps_to_points(sps_self);
        other.0 = sps_to_points(sps_other);
    }
}

// fn extend_subpath_with_n(mut subpath: Vec<DVec3>, n: usize) -> Vec<DVec3> {
//     let beziers = subpath.iter().zip(other)
// }

impl VPointVec {
    /// Get Subpaths
    pub fn get_subpaths(&self) -> Vec<Vec<DVec3>> {
        if self.is_empty() {
            return Vec::new();
        }
        let mut subpaths = Vec::new();
        let mut subpath = Vec::new();

        let mut i = 0;
        while i < self.len() {
            let a = self[i];
            subpath.push(a);
            match (self.get(i + 1), self.get(i + 2)) {
                (Some(&b), Some(&c)) => {
                    // Distinguish a real subpath separator (`a == b && b != c`)
                    // from a zero-length degenerate segment (`a == b && b == c`),
                    // which stays in the current subpath.
                    if a == b && b != c {
                        assert!(subpath.len() % 2 != 0);
                        subpaths.push(std::mem::take(&mut subpath));
                    } else {
                        subpath.push(b);
                    }
                }
                (Some(_), None) | (None, None) => {
                    assert!(subpath.len() % 2 != 0);
                    subpaths.push(std::mem::take(&mut subpath));
                    break;
                }
                (None, Some(_)) => unreachable!(),
            }
            i += 2;
        }

        subpaths
    }
    /// Get the segment
    pub fn get_seg(&self, idx: usize) -> Option<&[DVec3; 3]> {
        self.get(idx * 2..idx * 2 + 3)
            .and_then(|seg| seg.try_into().ok())
    }
    /// Get closed path flags
    ///
    /// A subpath is closed when its last point equals its first. Every point
    /// of a closed subpath inherits the flag; the shader skips the fill of
    /// segments whose flag is false.
    pub fn get_closepath_flags(&self) -> Vec<bool> {
        let mut flags = vec![false; self.len()];

        let mut start = 0;
        for subpath in self.get_subpaths() {
            let count = subpath.len();
            let closed = count >= 2 && relative_eq!(subpath[0], subpath[count - 1]);
            // Advance past the subpath and its trailing separator handle (if any)
            // so subsequent subpaths align with their actual indices in `self`.
            let end = (start + count + 1).min(self.len());
            flags[start..end].fill(closed);
            start = end;
        }
        flags
    }

    /// Returns whether the subpath covering `range_end` (in `0.0..=1.0`, matching
    /// [`Self::get_partial`]) is closed in `self`.
    pub fn is_subpath_closed_at(&self, range_end: f64) -> bool {
        if self.len() < 3 {
            return false;
        }
        let flags = self.get_closepath_flags();
        let max_anchor_idx = self.len() / 2;
        let (end_index, end_residue) = interpolate_usize(0, max_anchor_idx, range_end);
        let point_idx = if end_residue > 0.0 || end_index == 0 {
            end_index * 2
        } else {
            (end_index - 1) * 2
        };
        flags
            .get(point_idx.min(flags.len() - 1))
            .copied()
            .unwrap_or(false)
    }

    /// Returns the closing handle and anchor `[mid, start]` for the last subpath,
    /// or `None` if it has fewer than one segment or is already closed.
    pub fn last_subpath_closing_segment(&self) -> Option<[DVec3; 2]> {
        let last = self.get_subpaths().pop()?;
        let (&start, &end) = (last.first()?, last.last()?);
        if last.len() >= 3 && !relative_eq!(start, end) {
            Some([(start + end) / 2.0, start])
        } else {
            None
        }
    }

    /// Put the start and end points of the item on the given points.
    pub fn put_start_and_end_on(&mut self, start: DVec3, end: DVec3) -> &mut Self {
        let (cur_start, cur_end) = (
            self.first().cloned().unwrap_or_default(),
            self.last().cloned().unwrap_or_default(),
        );
        let cur_v = cur_end - cur_start;
        if cur_v.length_squared() <= f64::EPSILON {
            return self;
        }

        let v = end - start;
        self.with_origin(cur_start, |x| {
            x.scale(DVec3::splat(v.length() / cur_v.length()));
        });
        let rotate_angle = cur_v.angle_between(v);
        let mut rotate_axis = cur_v.cross(v);
        if rotate_axis.length_squared() <= f64::EPSILON {
            rotate_axis = DVec3::Z;
        }
        rotate_axis = rotate_axis.normalize();
        self.with_origin(cur_start, |x| {
            x.rotate_on_axis(rotate_axis, rotate_angle);
        });
        self.shift(start - cur_start);

        self
    }

    /// Get partial of the vpoint.
    ///
    /// This will trim the bezier.
    pub fn get_partial(&self, range: std::ops::Range<f64>) -> Self {
        let max_anchor_idx = self.len() / 2;

        let (start_index, start_residue) = interpolate_usize(0, max_anchor_idx, range.start);
        let (end_index, end_residue) = interpolate_usize(0, max_anchor_idx, range.end);

        if end_index - start_index == 0 {
            let seg = *self.get_seg(start_index).unwrap();
            let quad = trim_quad_bezier(&seg, start_residue, end_residue);
            VPointVec(quad.into())
        } else {
            let mut partial = Vec::with_capacity((end_index - start_index + 1 + 2) * 2 + 1);

            let seg = *self.get_seg(start_index).unwrap();
            let start_part = trim_quad_bezier(&seg, start_residue, 1.0);
            partial.extend_from_slice(&start_part);

            // If start_index < end_index - 1, we need to add the middle segment
            //  start     mid    end
            // [o - o] [- o - o] [- o]
            if end_index - start_index > 1 {
                let mid = self
                    .get((start_index + 1) * 2 + 1..=end_index * 2)
                    .unwrap()
                    .iter();
                partial.extend(mid);
            }

            if end_residue != 0.0 {
                let seg = *self.get_seg(end_index).unwrap();
                let end_part = trim_quad_bezier(&seg, 0.0, end_residue);
                partial.extend_from_slice(&end_part[1..]);
            }

            VPointVec(partial)
        }
    }
}

#[cfg(test)]
mod test {
    use std::f64::consts::PI;

    use assert_float_eq::assert_float_absolute_eq;
    use glam::{DVec3, dvec3};

    use crate::{
        components::vpoint::VPointVec,
        traits::{Aabb, RotateTransform},
    };

    fn assert_dvec3_eq(a: DVec3, b: DVec3) {
        assert_float_absolute_eq!(a.distance_squared(b), 0.0, 1e-10);
    }

    fn assert_points_eq(result: &[DVec3], expected: &[DVec3]) {
        assert_eq!(result.len(), expected.len(), "length mismatch");
        for (r, e) in result.iter().zip(expected) {
            assert_dvec3_eq(*r, *e);
        }
    }

    fn partial_fixture() -> VPointVec {
        VPointVec(vec![
            dvec3(0.0, 0.0, 0.0),
            dvec3(1.0, 1.0, 1.0),
            dvec3(2.0, 2.0, 2.0),
            dvec3(2.0, 2.0, 2.0),
            dvec3(3.0, 3.0, 3.0),
            dvec3(4.0, 4.0, 4.0),
            dvec3(5.0, 5.0, 5.0),
        ])
    }

    #[test]
    fn get_subpaths_splits_on_degenerate_seam_handles() {
        let two = VPointVec(vec![
            DVec3::X,
            DVec3::Y,
            DVec3::Z,
            DVec3::Z,
            DVec3::NEG_X,
            DVec3::NEG_Y,
            DVec3::ZERO,
        ]);
        let subpaths = two.get_subpaths();
        assert_eq!(subpaths.len(), 2);
        assert_points_eq(&subpaths[0], &[DVec3::X, DVec3::Y, DVec3::Z]);
        assert_points_eq(&subpaths[1], &[DVec3::NEG_X, DVec3::NEG_Y, DVec3::ZERO]);

        let single = VPointVec(vec![DVec3::X, DVec3::Y, DVec3::Z]);
        assert_eq!(
            single.get_subpaths(),
            vec![vec![DVec3::X, DVec3::Y, DVec3::Z]]
        );

        // A trailing zero-length segment (a == b == c) stays in the same subpath.
        let degenerate_tail = VPointVec(vec![DVec3::X, DVec3::Y, DVec3::Z, DVec3::Z, DVec3::Z]);
        let subpaths = degenerate_tail.get_subpaths();
        assert_eq!(subpaths.len(), 1);
        assert_points_eq(
            &subpaths[0],
            &[DVec3::X, DVec3::Y, DVec3::Z, DVec3::Z, DVec3::Z],
        );
    }

    #[test]
    fn capsule_with_zero_length_edges_stays_single_closed_subpath() {
        let top_right = dvec3(1.0, 0.5, 0.0);
        let right_mid = dvec3(1.5, 0.0, 0.0);
        let bot_right = dvec3(1.0, -0.5, 0.0);
        let bot_left = dvec3(-1.0, -0.5, 0.0);
        let left_mid = dvec3(-1.5, 0.0, 0.0);
        let top_left = dvec3(-1.0, 0.5, 0.0);

        let capsule = VPointVec(vec![
            top_left,
            dvec3(0.0, 0.5, 0.0),
            top_right,
            dvec3(1.5, 0.5, 0.0),
            right_mid,
            right_mid,
            right_mid, // zero-length right straight edge (a == b == c)
            dvec3(1.5, -0.5, 0.0),
            bot_right,
            dvec3(0.0, -0.5, 0.0),
            bot_left,
            dvec3(-1.5, -0.5, 0.0),
            left_mid,
            left_mid,
            left_mid, // zero-length left straight edge (a == b == c)
            dvec3(-1.5, 0.5, 0.0),
            top_left,
        ]);

        let subpaths = capsule.get_subpaths();
        assert_eq!(subpaths.len(), 1);
        assert_eq!(subpaths[0].len(), capsule.len());
        let flags = capsule.get_closepath_flags();
        assert_eq!(flags.len(), capsule.len());
        assert!(flags.iter().all(|&c| c));

        // Mixed open + closed subpaths keep per-subpath flags aligned past the separator.
        let mixed = VPointVec(vec![
            dvec3(0.0, 0.0, 0.0),
            dvec3(0.5, 0.0, 0.0),
            dvec3(1.0, 0.0, 0.0),
            dvec3(1.0, 0.0, 0.0), // separator handle
            dvec3(2.0, 0.0, 0.0),
            dvec3(3.0, 1.0, 0.0),
            dvec3(4.0, 0.0, 0.0),
            dvec3(3.0, -1.0, 0.0),
            dvec3(2.0, 0.0, 0.0),
        ]);
        assert_eq!(mixed.get_subpaths().len(), 2);
        assert_eq!(
            mixed.get_closepath_flags(),
            vec![false, false, false, false, true, true, true, true, true]
        );
    }

    #[test]
    fn get_partial_covers_range_boundaries() {
        let points = partial_fixture();
        assert_eq!(points.get_partial(0.0..1.0), points);

        // Ends halfway through the second segment.
        let half = points.get_partial(0.0..0.5);
        assert_eq!(half.len(), 5);
        assert_dvec3_eq(*half.last().unwrap(), dvec3(2.25, 2.25, 2.25));

        // Ends inside the first segment.
        let single = points.get_partial(0.0..1.0 / 6.0);
        assert_eq!(single.len(), 3);
        assert_dvec3_eq(single[0], dvec3(0.0, 0.0, 0.0));
        assert_dvec3_eq(single[1], dvec3(0.5, 0.5, 0.5));
        assert_dvec3_eq(single[2], dvec3(1.0, 1.0, 1.0));

        // Ends exactly on a segment boundary.
        let exact = points.get_partial(0.0..1.0 / 3.0);
        assert_eq!(exact.len(), 3);
        assert_dvec3_eq(exact[2], dvec3(2.0, 2.0, 2.0));
    }

    #[test]
    fn point_transforms_rotate_and_fit_segments() {
        let mut points = VPointVec(vec![
            dvec3(0.0, 0.0, 0.0),
            dvec3(1.0, 0.0, 0.0),
            dvec3(2.0, 2.0, 0.0),
        ]);
        points.rotate_on_z(PI);
        assert_points_eq(
            &points.0,
            &[
                dvec3(0.0, 0.0, 0.0),
                dvec3(-1.0, 0.0, 0.0),
                dvec3(-2.0, -2.0, 0.0),
            ],
        );

        let mut scaled = VPointVec(vec![
            dvec3(0.0, 0.0, 0.0),
            dvec3(1.0, 0.0, 0.0),
            dvec3(2.0, 2.0, 0.0),
        ]);
        scaled.put_start_and_end_on(dvec3(0.0, 0.0, 0.0), dvec3(4.0, 4.0, 0.0));
        assert_points_eq(
            &scaled.0,
            &[
                dvec3(0.0, 0.0, 0.0),
                dvec3(2.0, 0.0, 0.0),
                dvec3(4.0, 4.0, 0.0),
            ],
        );

        scaled.put_start_and_end_on(dvec3(0.0, 0.0, 0.0), dvec3(-2.0, -2.0, 0.0));
        assert_points_eq(
            &scaled.0,
            &[
                dvec3(0.0, 0.0, 0.0),
                dvec3(-1.0, 0.0, 0.0),
                dvec3(-2.0, -2.0, 0.0),
            ],
        );
    }

    #[test]
    fn aabb_covers_curve_extrema_and_degenerates() {
        // Handle below the endpoints: the minimum is at the curve extremum.
        let [min, max] = VPointVec(vec![
            dvec3(-2.0, 1.0, 0.0),
            dvec3(0.0, -1.0, 0.0),
            dvec3(2.0, 1.0, 0.0),
        ])
        .aabb()
        .unwrap();
        assert_dvec3_eq(min, dvec3(-2.0, 0.0, 0.0));
        assert_dvec3_eq(max, dvec3(2.0, 1.0, 0.0));

        // Handle on the line: no extremum beyond the endpoints.
        let [min, max] = VPointVec(vec![
            dvec3(0.0, 0.0, 0.0),
            dvec3(1.0, 1.0, 0.0),
            dvec3(2.0, 2.0, 0.0),
        ])
        .aabb()
        .unwrap();
        assert_dvec3_eq(min, dvec3(0.0, 0.0, 0.0));
        assert_dvec3_eq(max, dvec3(2.0, 2.0, 0.0));

        // Two adjacent segments pulling in opposite y directions.
        let [min, max] = VPointVec(vec![
            dvec3(0.0, 0.0, 0.0),
            dvec3(1.0, 2.0, 0.0),
            dvec3(2.0, 0.0, 0.0),
            dvec3(3.0, -2.0, 0.0),
            dvec3(4.0, 0.0, 0.0),
        ])
        .aabb()
        .unwrap();
        assert_dvec3_eq(min, dvec3(0.0, -1.0, 0.0));
        assert_dvec3_eq(max, dvec3(4.0, 1.0, 0.0));

        // A degenerate-seam handle splits the geometry into two subpaths.
        let [min, max] = VPointVec(vec![
            dvec3(0.0, 0.0, 0.0),
            dvec3(0.0, 2.0, 0.0),
            dvec3(2.0, 0.0, 0.0),
            dvec3(2.0, 0.0, 0.0),
            dvec3(3.0, 0.0, 0.0),
            dvec3(3.0, -2.0, 0.0),
            dvec3(5.0, 0.0, 0.0),
        ])
        .aabb()
        .unwrap();
        assert_dvec3_eq(min, dvec3(0.0, -1.0, 0.0));
        assert_dvec3_eq(max, dvec3(5.0, 1.0, 0.0));

        // Degenerate single-point and all-equal geometry return `Some([p, p])`.
        let p = dvec3(5.0, 0.0, 0.0);
        assert_eq!(VPointVec(vec![p]).aabb(), Some([p, p]));
        let [min, max] = VPointVec(vec![DVec3::ONE; 3]).aabb().unwrap();
        assert_dvec3_eq(min, DVec3::ONE);
        assert_dvec3_eq(max, DVec3::ONE);

        // Empty geometry has no bounds.
        assert_eq!(VPointVec(vec![]).aabb(), None);
    }

    // Regression: a TextItem "i" (stem + tittle contours) must keep both
    // subpaths flagged closed, otherwise the tittle renders unfilled.
    #[test]
    fn repro_textitem_i_flags() {
        let points = vec![
            dvec3(-1.1095102, 0.2, 0.0),
            dvec3(-1.1095102, 0.24466859, 0.0),
            dvec3(-1.1095102, 0.2893372, 0.0),
            dvec3(-0.965936, 0.2893372, 0.0),
            dvec3(-0.93119603, 0.3029707, 0.0),
            dvec3(-0.8847263, 0.3212075, 0.0),
            dvec3(-0.8847263, 0.39596543, 0.0),
            dvec3(-0.8847263, 0.8008646, 0.0),
            dvec3(-0.8847263, 1.2057637, 0.0),
            dvec3(-0.8847263, 1.3013107, 0.0),
            dvec3(-0.92327094, 1.3273722, 0.0),
            dvec3(-0.96078646, 1.3527378, 0.0),
            dvec3(-1.0979828, 1.3527378, 0.0),
            dvec3(-1.0979828, 1.3974065, 0.0),
            dvec3(-1.0979828, 1.442075, 0.0),
            dvec3(-0.89625365, 1.4579251, 0.0),
            dvec3(-0.6945245, 1.4737753, 0.0),
            dvec3(-0.6945245, 0.93487036, 0.0),
            dvec3(-0.6945245, 0.39596543, 0.0),
            dvec3(-0.6945245, 0.32224214, 0.0),
            dvec3(-0.65309805, 0.30372962, 0.0),
            dvec3(-0.6208913, 0.2893372, 0.0),
            dvec3(-0.49279544, 0.2893372, 0.0),
            dvec3(-0.49279544, 0.24466859, 0.0),
            dvec3(-0.49279544, 0.2, 0.0),
            dvec3(-0.52158666, 0.2, 0.0),
            dvec3(-0.60612535, 0.20347658, 0.0),
            dvec3(-0.7318171, 0.20864554, 0.0),
            dvec3(-0.79538906, 0.20864554, 0.0),
            dvec3(-0.85056424, 0.20864554, 0.0),
            dvec3(-0.9803795, 0.20371476, 0.0),
            dvec3(-1.0781803, 0.2, 0.0),
            dvec3(-1.1095102, 0.2, 0.0),
            dvec3(-1.1095102, 0.2, 0.0),
            dvec3(-1.1095102, 0.2, 0.0),
            dvec3(-1.1095102, 0.2, 0.0),
            dvec3(-0.8328531, 1.8224784, 0.0),
            dvec3(-0.766148, 1.8224784, 0.0),
            dvec3(-0.72442365, 1.8653458, 0.0),
            dvec3(-0.68299717, 1.9079074, 0.0),
            dvec3(-0.68299717, 1.9752162, 0.0),
            dvec3(-0.68299717, 2.0446506, 0.0),
            dvec3(-0.73126805, 2.0868876, 0.0),
            dvec3(-0.7749074, 2.125072, 0.0),
            dvec3(-0.8357349, 2.125072, 0.0),
            dvec3(-0.89681745, 2.125072, 0.0),
            dvec3(-0.9387609, 2.0879683, 0.0),
            dvec3(-0.9855908, 2.0465417, 0.0),
            dvec3(-0.9855908, 1.9752162, 0.0),
            dvec3(-0.9855908, 1.9138817, 0.0),
            dvec3(-0.95028824, 1.87183, 0.0),
            dvec3(-0.9088573, 1.8224784, 0.0),
            dvec3(-0.8328531, 1.8224784, 0.0),
        ];
        let vp = VPointVec(points);
        let flags = vp.get_closepath_flags();
        assert!(
            flags.iter().all(|f| *f),
            "some segments flagged open: {flags:?}"
        );
    }
}
