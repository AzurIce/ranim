use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use ranim_core::{
    glam::{DAffine3, Vec2},
    traits::ApplyTransform,
};
use ranim_render::{
    RenderTransform,
    extract::{ExtractComponent, ExtractPlugin},
    primitives::viewport::{DEPTH_ORDER_SPAN, ViewportGpuPacket, ViewportUniform},
    schedule::{RenderDimensions, RenderSchedule},
    utils::WgpuContext,
    world::SceneOrder,
};

use super::CameraFrame;

/// Installs camera extraction and uploads the active view before rendering.
///
/// Each rendered frame must contain exactly one extracted [`CameraFrame`].
/// If the camera was lowered inside a [`Transformed`](ranim_core::transformed::Transformed)
/// wrapper, its [`RenderTransform`] component is automatically applied during
/// [`RenderSchedule::Prepare`].
pub struct CameraFramePlugin;

impl Plugin for CameraFramePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(ExtractPlugin::<CameraFrame>::default())
            .add_systems(RenderSchedule::Prepare, prepare_camera);
    }
}

impl ExtractComponent for CameraFrame {
    type Target = Self;

    fn extract(&self) -> Self::Target {
        self.clone()
    }
}

pub(crate) fn effective_camera(
    camera: &CameraFrame,
    transform: Option<&RenderTransform>,
) -> CameraFrame {
    let mut effective = camera.clone();
    if let Some(tf) = transform {
        effective.apply(DAffine3::from_mat4(tf.0.as_dmat4()));
    }
    effective
}

pub(crate) fn build_viewport_uniform(
    camera: &CameraFrame,
    transform: Option<&RenderTransform>,
    width: u32,
    height: u32,
    order_span: usize,
) -> ViewportUniform {
    let camera = effective_camera(camera, transform);
    let aspect_ratio = width as f64 / height as f64;
    ViewportUniform::new(
        camera.projection_matrix(aspect_ratio).as_mat4(),
        camera.view_matrix().as_mat4(),
        Vec2::new(
            (camera.frame_height * aspect_ratio) as f32 / 2.0,
            camera.frame_height as f32 / 2.0,
        ),
        DEPTH_ORDER_SPAN / order_span.max(1) as f32,
    )
}

fn prepare_camera(
    ctx: Res<WgpuContext>,
    dimensions: Res<RenderDimensions>,
    cameras: Query<(&SceneOrder, &CameraFrame, Option<&RenderTransform>)>,
    orders: Query<&SceneOrder>,
    mut viewport: ResMut<ViewportGpuPacket>,
) {
    let (camera, transform) = single_camera(cameras.iter().map(|(_, camera, tf)| (camera, tf)));
    let order_span = orders.iter().map(|order| order.0).max().unwrap_or(0);
    let uniform = build_viewport_uniform(
        camera,
        transform,
        dimensions.width,
        dimensions.height,
        order_span,
    );
    viewport.update(&ctx, &uniform);
}

fn single_camera<'a>(
    mut cameras: impl Iterator<Item = (&'a CameraFrame, Option<&'a RenderTransform>)>,
) -> (&'a CameraFrame, Option<&'a RenderTransform>) {
    let camera = cameras
        .next()
        .expect("D0002 requires exactly one active CameraFrame per rendered frame");
    assert!(
        cameras.next().is_none(),
        "D0002 requires exactly one active CameraFrame per rendered frame"
    );
    camera
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_app::SubApp;
    use ranim_core::{
        frame::EvaluatedFrame,
        glam::{DQuat, DVec3, Vec3},
        lower::{Lower, LowerContext, WorldTransform},
        traits::Rigid,
        transformed::TransformedExt,
    };
    use ranim_render::extract::FrameEntities;

    #[test]
    fn single_camera_is_accepted() {
        let camera = CameraFrame::default();
        assert_eq!(
            single_camera([(&camera, None)].into_iter()),
            (&camera, None)
        );
    }

    #[test]
    #[should_panic(expected = "D0002 requires exactly one active CameraFrame")]
    fn missing_camera_is_rejected() {
        single_camera(std::iter::empty());
    }

    #[test]
    #[should_panic(expected = "D0002 requires exactly one active CameraFrame")]
    fn multiple_cameras_are_rejected() {
        let camera = CameraFrame::default();
        single_camera([(&camera, None), (&camera, None)].into_iter());
    }

    #[test]
    fn camera_frame_under_transformed_applies_render_transform_to_viewport_uniform() {
        let mut app = SubApp::new();
        app.init_resource::<EvaluatedFrame>().add_plugins((
            ExtractPlugin::<CameraFrame>::default(),
            ExtractPlugin::<WorldTransform>::default(),
        ));

        let rigid = Rigid {
            rotation: DQuat::from_rotation_y(std::f64::consts::FRAC_PI_2),
            translation: DVec3::new(4.0, 2.0, 6.0),
        };
        let cam = CameraFrame {
            perspective_blend: 1.0,
            ..Default::default()
        };

        {
            let mut frame = app.world_mut().resource_mut::<EvaluatedFrame>();
            cam.clone()
                .transformed(rigid)
                .lower(&mut LowerContext::new(&mut frame, 0, 0));
        }
        app.world_mut().run_schedule(RenderSchedule::Extract);

        let entity = app
            .world()
            .resource::<FrameEntities>()
            .get(&(0, 0))
            .unwrap();
        let extracted_cam = app.world().get::<CameraFrame>(entity).unwrap();
        let extracted_tf = app.world().get::<RenderTransform>(entity).unwrap();

        // Leaf camera stays in local space; RenderTransform carries the world pose.
        assert_eq!(extracted_cam.pos, DVec3::ZERO);

        let uniform = build_viewport_uniform(extracted_cam, Some(extracted_tf), 1920, 1080, 1);
        assert!(
            (uniform.cam_pos() - Vec3::new(4.0, 2.0, 6.0)).length() < 1e-4,
            "got cam_pos {:?}",
            uniform.cam_pos()
        );

        let mut expected = cam;
        expected.apply(rigid);
        let expected_uniform = build_viewport_uniform(&expected, None, 1920, 1080, 1);
        assert!(
            uniform
                .inv_view_proj()
                .abs_diff_eq(expected_uniform.inv_view_proj(), 1e-4)
        );
    }
}
