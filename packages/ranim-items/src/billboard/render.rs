use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use ranim_core::{
    glam::{DAffine3, DMat3, DMat4, DQuat, DVec3, Mat4},
    lower::WorldTransform,
};
use ranim_render::{
    RenderTransform,
    extract::{ExtractComponent, ExtractPhase, ExtractPlugin},
    schedule::RenderSchedule,
};

use super::{BillboardMode, BillboardState};
use crate::camera::{CameraFrame, effective_camera};

const EPS_SQ: f64 = 1e-12;

/// Render-world billboard specification extracted from [`BillboardState`].
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct RenderBillboard {
    /// Orientation mode used to align this entity toward the camera.
    pub mode: BillboardMode,
    /// Outer world transform captured outside the enclosing [`Billboard`](super::Billboard).
    pub outer_transform: DAffine3,
}

impl ExtractComponent for BillboardState {
    type Target = RenderBillboard;

    fn extract(&self) -> Self::Target {
        RenderBillboard {
            mode: self.mode,
            outer_transform: self.outer_transform,
        }
    }
}

/// Installs [`BillboardState`] extraction and generic post-extract billboard
/// transform resolution.
///
/// During [`ExtractPhase::PostExtract`], every non-camera entity carrying
/// [`RenderBillboard`] has its [`RenderTransform`] updated in place using the
/// active [`CameraFrame`], replacing the outer rotation with the camera-facing
/// basis while preserving outer translation, outer scale, and inner local
/// transforms.
pub struct BillboardPlugin;

impl Plugin for BillboardPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<ExtractPlugin<WorldTransform>>() {
            app.add_plugins(ExtractPlugin::<WorldTransform>::default());
        }
        app.add_plugins(ExtractPlugin::<BillboardState>::default())
            .add_systems(
                RenderSchedule::Extract,
                resolve_billboards.in_set(ExtractPhase::PostExtract),
            );
    }
}

/// Orthonormal right-handed camera basis (`det == +1`) cached once per frame.
#[derive(Debug, Clone, Copy)]
struct CameraBasis {
    pos: DVec3,
    right: DVec3,
    up: DVec3,
    back: DVec3,
    perspective_blend: f64,
}

fn any_perpendicular(axis: DVec3) -> DVec3 {
    let reference = if axis.dot(DVec3::X).abs() < 0.9 {
        DVec3::X
    } else {
        DVec3::Y
    };
    axis.cross(reference).normalize()
}

impl CameraBasis {
    fn from_camera(camera: &CameraFrame) -> Self {
        let inv_view = camera.view_matrix().inverse();
        let raw_pos = inv_view.w_axis.truncate();
        let pos = if raw_pos.is_finite() {
            raw_pos
        } else {
            DVec3::ZERO
        };
        let back = inv_view
            .z_axis
            .truncate()
            .try_normalize()
            .unwrap_or(DVec3::Z);
        let right = inv_view
            .y_axis
            .truncate()
            .cross(back)
            .try_normalize()
            .or_else(|| inv_view.x_axis.truncate().try_normalize())
            .unwrap_or_else(|| any_perpendicular(back));
        let up = back.cross(right).normalize();
        Self {
            pos,
            right,
            up,
            back,
            perspective_blend: camera.perspective_blend.clamp(0.0, 1.0),
        }
    }

    fn view_plane_rotation(&self) -> DMat3 {
        DMat3::from_cols(self.right, self.up, self.back)
    }

    fn spherical_rotation(&self, anchor: DVec3) -> DMat3 {
        let view_plane = self.view_plane_rotation();
        if self.perspective_blend <= 0.0 {
            return view_plane;
        }
        let Some(back) = (self.pos - anchor).try_normalize() else {
            return view_plane;
        };
        let right_raw = self.up.cross(back);
        let (right, up) = if right_raw.length_squared() > EPS_SQ {
            let right = right_raw.normalize();
            let up = back.cross(right).normalize();
            (right, up)
        } else {
            // View ray is nearly collinear with ±cam_up; derive up from
            // cam_right so local +X stays aligned with cam_right and det == +1.
            let up = back
                .cross(self.right)
                .try_normalize()
                .unwrap_or_else(|| any_perpendicular(back));
            let right = up.cross(back).normalize();
            (right, up)
        };
        let spherical = DMat3::from_cols(right, up, back);
        if self.perspective_blend >= 1.0 {
            spherical
        } else {
            let q_view = DQuat::from_mat3(&view_plane);
            let q_sphere = DQuat::from_mat3(&spherical);
            DMat3::from_quat(q_view.slerp(q_sphere, self.perspective_blend))
        }
    }

    fn cylindrical_from_dir(&self, up: DVec3, target_back: DVec3) -> DMat3 {
        let right_raw = up.cross(target_back);
        let right = if right_raw.length_squared() > EPS_SQ {
            right_raw.normalize()
        } else {
            let cam_back_right = up.cross(self.back);
            if cam_back_right.length_squared() > EPS_SQ {
                cam_back_right.normalize()
            } else {
                let proj_right = self.right - up * self.right.dot(up);
                if proj_right.length_squared() > EPS_SQ {
                    proj_right.normalize()
                } else {
                    let proj_up = self.up - up * self.up.dot(up);
                    proj_up
                        .try_normalize()
                        .unwrap_or_else(|| any_perpendicular(up))
                }
            }
        };
        let back = right.cross(up).normalize();
        DMat3::from_cols(right, up, back)
    }

    fn cylindrical_rotation(&self, axis: DVec3, anchor: DVec3) -> DMat3 {
        let Some(up) = axis.try_normalize() else {
            return self.view_plane_rotation();
        };
        let ortho = self.cylindrical_from_dir(up, self.back);
        if self.perspective_blend <= 0.0 {
            return ortho;
        }
        let Some(to_eye) = (self.pos - anchor).try_normalize() else {
            return ortho;
        };
        let persp = self.cylindrical_from_dir(up, to_eye);
        if self.perspective_blend >= 1.0 {
            persp
        } else {
            let q_ortho = DQuat::from_mat3(&ortho);
            let q_persp = DQuat::from_mat3(&persp);
            DMat3::from_quat(q_ortho.slerp(q_persp, self.perspective_blend))
        }
    }

    fn billboard_rotation(&self, mode: BillboardMode, anchor: DVec3) -> DMat3 {
        match mode {
            BillboardMode::ViewPlane => self.view_plane_rotation(),
            BillboardMode::Spherical => self.spherical_rotation(anchor),
            BillboardMode::Cylindrical(axis) => self.cylindrical_rotation(axis, anchor),
        }
    }
}

fn compose_billboard_transform(
    billboard: &RenderBillboard,
    inner_transform: Mat4,
    basis: &CameraBasis,
) -> Mat4 {
    let outer = billboard.outer_transform;
    let anchor = outer.translation;
    let scale = DVec3::new(
        outer.matrix3.x_axis.length(),
        outer.matrix3.y_axis.length(),
        outer.matrix3.z_axis.length(),
    );
    let rotation = basis.billboard_rotation(billboard.mode, anchor);
    let billboard_outer = DAffine3 {
        matrix3: DMat3::from_cols(
            rotation.x_axis * scale.x,
            rotation.y_axis * scale.y,
            rotation.z_axis * scale.z,
        ),
        translation: anchor,
    };
    (DMat4::from(billboard_outer) * inner_transform.as_dmat4()).as_mat4()
}

fn resolve_billboards(
    cameras: Query<(&CameraFrame, Option<&RenderTransform>)>,
    mut billboards: Query<(&RenderBillboard, &mut RenderTransform), Without<CameraFrame>>,
) {
    if billboards.is_empty() {
        return;
    }
    let mut camera_iter = cameras.iter();
    let Some((camera, cam_tf)) = camera_iter.next() else {
        return;
    };
    assert!(
        camera_iter.next().is_none(),
        "D0002 requires exactly one active CameraFrame per rendered frame"
    );

    let effective = effective_camera(camera, cam_tf);
    let basis = CameraBasis::from_camera(&effective);

    for (billboard, mut transform) in &mut billboards {
        transform.0 = compose_billboard_transform(billboard, transform.0, &basis);
    }
}

#[cfg(test)]
mod tests {
    use std::f64::consts::{FRAC_PI_2, PI};

    use bevy_app::SubApp;
    use ranim_core::{
        frame::EvaluatedFrame,
        glam::{DQuat, Vec3, dvec3},
        lower::{Lower, LowerContext},
        traits::{Rigid, Similarity, Translation},
        transformed::TransformedExt,
    };
    use ranim_render::extract::FrameEntities;

    use super::*;
    use crate::billboard::BillboardExt;

    fn assert_orthonormal_rh(rot: DMat3) {
        assert!(
            rot.x_axis.is_finite() && rot.y_axis.is_finite() && rot.z_axis.is_finite(),
            "non-finite rotation: {rot:?}"
        );
        assert!((rot.x_axis.length() - 1.0).abs() < 1e-10);
        assert!((rot.y_axis.length() - 1.0).abs() < 1e-10);
        assert!((rot.z_axis.length() - 1.0).abs() < 1e-10);
        assert!(rot.x_axis.dot(rot.y_axis).abs() < 1e-10);
        assert!(rot.y_axis.dot(rot.z_axis).abs() < 1e-10);
        assert!(rot.z_axis.dot(rot.x_axis).abs() < 1e-10);
        assert!(
            (rot.determinant() - 1.0).abs() < 1e-10,
            "expected right-handed det == +1, got {}",
            rot.determinant()
        );
    }

    #[test]
    fn view_plane_matches_camera_basis_and_preserves_right_handedness() {
        let default_basis = CameraBasis::from_camera(&CameraFrame::default());
        let rot = default_basis.billboard_rotation(BillboardMode::ViewPlane, dvec3(3.0, 4.0, 5.0));
        assert_orthonormal_rh(rot);
        assert!(rot.abs_diff_eq(DMat3::IDENTITY, 1e-12));

        let cam = CameraFrame::from_spherical(50.0f64.to_radians(), -FRAC_PI_2, 60.0);
        let basis = CameraBasis::from_camera(&cam);
        let rot = basis.billboard_rotation(BillboardMode::ViewPlane, dvec3(8.0, 0.0, 1.0));
        assert_orthonormal_rh(rot);
        assert!(rot.x_axis.abs_diff_eq(DVec3::X, 1e-12));
        assert!(rot.z_axis.abs_diff_eq(-cam.facing.normalize(), 1e-12));
    }

    #[test]
    fn spherical_handles_perspective_ortho_blend_coincidence_and_poles() {
        // Pure orthographic default camera: anchor at origin coincides with cam_pos,
        // must fall back cleanly to ViewPlane (identity).
        let ortho = CameraBasis::from_camera(&CameraFrame::default());
        let r_ortho = ortho.billboard_rotation(BillboardMode::Spherical, DVec3::ZERO);
        assert_orthonormal_rh(r_ortho);
        assert!(r_ortho.abs_diff_eq(DMat3::IDENTITY, 1e-12));

        // Pure perspective camera at (0, 0, 10) looking along -Z.
        let mut cam = CameraFrame {
            pos: dvec3(0.0, 0.0, 10.0),
            perspective_blend: 1.0,
            ..Default::default()
        };
        let persp = CameraBasis::from_camera(&cam);

        // Off-center anchor: +Z points directly toward eye.
        let anchor = dvec3(10.0, 0.0, 0.0);
        let r_persp = persp.billboard_rotation(BillboardMode::Spherical, anchor);
        assert_orthonormal_rh(r_persp);
        assert!(
            r_persp
                .z_axis
                .abs_diff_eq((cam.pos - anchor).normalize(), 1e-12)
        );
        assert!(r_persp.y_axis.abs_diff_eq(DVec3::Y, 1e-12));

        // Anchor coinciding with camera eye -> falls back to ViewPlane.
        let r_coincide = persp.billboard_rotation(BillboardMode::Spherical, cam.pos);
        assert_orthonormal_rh(r_coincide);
        assert!(r_coincide.abs_diff_eq(persp.view_plane_rotation(), 1e-12));

        // Pole degeneracy: anchor directly below/above eye along ±cam_up.
        for pole_anchor in [dvec3(0.0, -5.0, 10.0), dvec3(0.0, 5.0, 10.0)] {
            let r_pole = persp.billboard_rotation(BillboardMode::Spherical, pole_anchor);
            assert_orthonormal_rh(r_pole);
            assert!(
                r_pole
                    .z_axis
                    .abs_diff_eq((cam.pos - pole_anchor).normalize(), 1e-12)
            );
            assert!(r_pole.x_axis.abs_diff_eq(DVec3::X, 1e-12));
        }

        // Mid-blend (0.5): smooth proper rotation strictly between ViewPlane and Spherical.
        cam.perspective_blend = 0.5;
        let mid = CameraBasis::from_camera(&cam);
        let r_mid = mid.billboard_rotation(BillboardMode::Spherical, anchor);
        assert_orthonormal_rh(r_mid);
        let angle_to_view = r_mid.z_axis.angle_between(mid.back);
        let angle_to_persp = r_mid.z_axis.angle_between(r_persp.z_axis);
        assert!((angle_to_view - angle_to_persp).abs() < 1e-10);
        assert!(angle_to_view > 0.1);
    }

    #[test]
    fn cylindrical_supports_y_up_z_up_and_degenerate_inputs() {
        // Y-up perspective camera looking from (10, 5, 10) at origin.
        let mut y_cam = CameraFrame {
            pos: dvec3(10.0, 5.0, 10.0),
            up: DVec3::Y,
            perspective_blend: 1.0,
            ..Default::default()
        };
        y_cam.look_at(DVec3::ZERO);
        let y_basis = CameraBasis::from_camera(&y_cam);
        let r_y = y_basis.billboard_rotation(BillboardMode::Cylindrical(DVec3::Y), DVec3::ZERO);
        assert_orthonormal_rh(r_y);
        assert!(r_y.y_axis.abs_diff_eq(DVec3::Y, 1e-12));
        assert!(
            r_y.z_axis
                .abs_diff_eq(dvec3(1.0, 0.0, 1.0).normalize(), 1e-12)
        );

        // Z-up spherical camera (like solar_system): +Y locked to +Z, +Z faces horizontally toward camera.
        let z_cam = CameraFrame::from_spherical(50.0f64.to_radians(), -FRAC_PI_2, 60.0);
        let z_basis = CameraBasis::from_camera(&z_cam);
        let r_z = z_basis.billboard_rotation(BillboardMode::Cylindrical(DVec3::Z), DVec3::ZERO);
        assert_orthonormal_rh(r_z);
        assert!(r_z.y_axis.abs_diff_eq(DVec3::Z, 1e-12));
        assert!(r_z.x_axis.abs_diff_eq(DVec3::X, 1e-12));
        assert!(r_z.z_axis.abs_diff_eq(DVec3::NEG_Y, 1e-12));

        // Collinear view ray (camera looking straight down -Z onto Cylindrical(Z)).
        let top_down = CameraFrame {
            pos: dvec3(0.0, 0.0, 20.0),
            facing: DVec3::NEG_Z,
            up: DVec3::Y,
            perspective_blend: 1.0,
            ..Default::default()
        };
        let td_basis = CameraBasis::from_camera(&top_down);
        let r_collinear =
            td_basis.billboard_rotation(BillboardMode::Cylindrical(DVec3::Z), DVec3::ZERO);
        assert_orthonormal_rh(r_collinear);
        assert!(r_collinear.y_axis.abs_diff_eq(DVec3::Z, 1e-12));

        // Zero axis falls back cleanly to ViewPlane.
        let r_zero =
            z_basis.billboard_rotation(BillboardMode::Cylindrical(DVec3::ZERO), DVec3::ZERO);
        assert_orthonormal_rh(r_zero);
        assert!(r_zero.abs_diff_eq(z_basis.view_plane_rotation(), 1e-12));
    }

    #[test]
    fn compose_preserves_outer_scale_discards_outer_rotation_and_applies_inner() {
        let cam = CameraFrame::from_spherical(50.0f64.to_radians(), -FRAC_PI_2, 60.0);
        let basis = CameraBasis::from_camera(&cam);

        let outer = DAffine3::from_scale_rotation_translation(
            dvec3(2.0, 3.0, 4.0),
            DQuat::from_rotation_y(1.23), // Must be replaced by billboard rotation.
            dvec3(7.0, -2.0, 5.0),
        );
        let inner = DAffine3::from_translation(dvec3(1.0, 0.0, 0.0));
        let bb = RenderBillboard {
            mode: BillboardMode::ViewPlane,
            outer_transform: outer,
        };

        let mat = compose_billboard_transform(&bb, DMat4::from(inner).as_mat4(), &basis);
        // Linear part determinant = +1 * 2 * 3 * 4 = 24 > 0.
        assert!((mat.determinant() - 24.0).abs() < 1e-4);

        // Local origin (0, 0, 0) -> inner shifts by +X -> scaled by 2 along cam_right -> + anchor.
        let p0 = mat.transform_point3(Vec3::ZERO);
        let expected_p0 = (dvec3(7.0, -2.0, 5.0) + basis.right * 2.0).as_vec3();
        assert!(p0.abs_diff_eq(expected_p0, 1e-4));

        // Local +Y maps along scaled cam_up.
        let p_y = mat.transform_vector3(Vec3::Y);
        assert!(p_y.abs_diff_eq((basis.up * 3.0).as_vec3(), 1e-4));
    }

    #[test]
    fn end_to_end_extract_and_post_extract_handles_ordering_multi_frame_and_custom_items() {
        #[derive(Clone, Copy, Debug, PartialEq)]
        struct CustomMarker(u32);

        impl Lower for CustomMarker {
            fn lower(self, ctx: &mut LowerContext<'_>) {
                ctx.emit_leaf(self);
            }
        }

        #[derive(Component, Clone, Copy, Debug, PartialEq)]
        struct RenderCustomMarker(u32);

        impl ExtractComponent for CustomMarker {
            type Target = RenderCustomMarker;

            fn extract(&self) -> Self::Target {
                RenderCustomMarker(self.0)
            }
        }

        let mut app = SubApp::new();
        app.init_resource::<EvaluatedFrame>().add_plugins((
            ExtractPlugin::<CameraFrame>::default(),
            ExtractPlugin::<CustomMarker>::default(),
            BillboardPlugin,
        ));

        let pos = dvec3(4.0, 1.0, 2.0);
        let inner = Rigid {
            rotation: DQuat::from_axis_angle(DVec3::Z, FRAC_PI_2),
            translation: dvec3(1.0, 0.0, 0.0),
        };
        let outer = Similarity {
            scale: 2.0,
            rotation: DQuat::from_rotation_x(0.8),
            translation: pos,
        };

        let eval_frame = |frame: &mut EvaluatedFrame, cam: CameraFrame, with_billboard: bool| {
            frame.clear();
            cam.lower(&mut LowerContext::new(frame, 0, 0));
            if with_billboard {
                CustomMarker(1)
                    .billboard()
                    .transformed(Translation(pos))
                    .lower(&mut LowerContext::new(frame, 1, 0));
                CustomMarker(2)
                    .transformed(inner)
                    .billboard()
                    .transformed(outer)
                    .lower(&mut LowerContext::new(frame, 2, 0));
            } else {
                CustomMarker(1)
                    .transformed(Translation(pos))
                    .lower(&mut LowerContext::new(frame, 1, 0));
            }
        };

        // Frame 1: camera from spherical angle 1.
        let cam1 = CameraFrame::from_spherical(50.0f64.to_radians(), -FRAC_PI_2, 60.0);
        eval_frame(
            &mut app.world_mut().resource_mut::<EvaluatedFrame>(),
            cam1.clone(),
            true,
        );
        app.world_mut().run_schedule(RenderSchedule::Extract);

        let e1 = app
            .world()
            .resource::<FrameEntities>()
            .get(&(1, 0))
            .unwrap();
        let e2 = app
            .world()
            .resource::<FrameEntities>()
            .get(&(2, 0))
            .unwrap();
        assert_eq!(
            app.world().get::<RenderCustomMarker>(e1),
            Some(&RenderCustomMarker(1))
        );
        let basis1 = CameraBasis::from_camera(&cam1);
        let expected_e1_f1 = compose_billboard_transform(
            &RenderBillboard {
                mode: BillboardMode::ViewPlane,
                outer_transform: DAffine3::from(Translation(pos)),
            },
            Mat4::IDENTITY,
            &basis1,
        );
        let expected_e2_f1 = compose_billboard_transform(
            &RenderBillboard {
                mode: BillboardMode::ViewPlane,
                outer_transform: DAffine3::from(outer),
            },
            DMat4::from(DAffine3::from(inner)).as_mat4(),
            &basis1,
        );
        assert!(
            app.world()
                .get::<RenderTransform>(e1)
                .unwrap()
                .0
                .abs_diff_eq(expected_e1_f1, 1e-5)
        );
        assert!(
            app.world()
                .get::<RenderTransform>(e2)
                .unwrap()
                .0
                .abs_diff_eq(expected_e2_f1, 1e-5)
        );

        // Frame 2: camera orbits to a completely different azimuth (and sits inside a Transformed).
        // Static billboard entities must match Frame 2's camera with ZERO drift from Frame 1.
        let cam2_local = CameraFrame::from_spherical(35.0f64.to_radians(), 0.3, 40.0);
        let cam2_tf = Rigid::from_axis_angle(DVec3::Z, PI / 3.0);
        {
            let mut frame = app.world_mut().resource_mut::<EvaluatedFrame>();
            frame.clear();
            cam2_local
                .clone()
                .transformed(cam2_tf)
                .lower(&mut LowerContext::new(&mut frame, 0, 0));
            CustomMarker(1)
                .billboard()
                .transformed(Translation(pos))
                .lower(&mut LowerContext::new(&mut frame, 1, 0));
            CustomMarker(2)
                .transformed(inner)
                .billboard()
                .transformed(outer)
                .lower(&mut LowerContext::new(&mut frame, 2, 0));
        }
        app.world_mut().run_schedule(RenderSchedule::Extract);

        let mut cam2_effective = cam2_local;
        ranim_core::traits::ApplyTransform::apply(&mut cam2_effective, cam2_tf);
        let basis2 = CameraBasis::from_camera(&cam2_effective);
        let expected_e1_f2 = compose_billboard_transform(
            &RenderBillboard {
                mode: BillboardMode::ViewPlane,
                outer_transform: DAffine3::from(Translation(pos)),
            },
            Mat4::IDENTITY,
            &basis2,
        );
        let expected_e2_f2 = compose_billboard_transform(
            &RenderBillboard {
                mode: BillboardMode::ViewPlane,
                outer_transform: DAffine3::from(outer),
            },
            DMat4::from(DAffine3::from(inner)).as_mat4(),
            &basis2,
        );
        assert!(
            app.world()
                .get::<RenderTransform>(e1)
                .unwrap()
                .0
                .abs_diff_eq(expected_e1_f2, 1e-5)
        );
        assert!(
            app.world()
                .get::<RenderTransform>(e2)
                .unwrap()
                .0
                .abs_diff_eq(expected_e2_f2, 1e-5)
        );

        // Frame 3: drop Billboard from e1 -> RenderBillboard removed and RenderTransform reverts to plain Translation(pos).
        eval_frame(
            &mut app.world_mut().resource_mut::<EvaluatedFrame>(),
            cam1,
            false,
        );
        app.world_mut().run_schedule(RenderSchedule::Extract);
        assert_eq!(app.world().get::<RenderBillboard>(e1), None);
        assert!(
            app.world()
                .get::<RenderTransform>(e1)
                .unwrap()
                .0
                .abs_diff_eq(
                    DMat4::from(DAffine3::from(Translation(pos))).as_mat4(),
                    1e-5
                )
        );
    }
}
