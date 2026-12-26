//! A project with a private composite animation output lowered via `#[derive(Lower)]`.

use ranim::{
    AppExt, Plugin, RanimScene, Scene,
    color::palette::css,
    items::{
        camera::CameraFrame,
        mesh::MeshItem,
        vitem::{VItem, geometry::Square},
    },
    prelude::{FillColor, Lower, PlaybackExt, ShiftTransform, Static, StrokeColor, StrokeWidth},
};

/// The host cannot name this complete animation output type, yet deriving
/// `Lower` flattens it into built-in `VItem` and `MeshItem` columns with no
/// custom `RenderSetup` required.
#[derive(Clone, Lower)]
struct PrivateDrawing {
    vector: VItem,
    mesh: MeshItem,
}

fn scene(scene: &mut RanimScene) {
    use ranim::glam::DVec3;

    let mut vector = VItem::from(Square::new(1.6));
    vector
        .shift(DVec3::new(-1.5, 0.0, 0.0))
        .set_fill_color(css::RED)
        .set_fill_opacity(1.0)
        .set_stroke_color(css::RED)
        .set_stroke_width(0.04);
    let mesh = MeshItem::from_indexed_vertices(
        vec![
            DVec3::new(0.6, -0.8, 0.0),
            DVec3::new(2.4, -0.8, 0.0),
            DVec3::new(1.5, 0.9, 0.0),
        ],
        vec![0, 1, 2],
    )
    .with_color(css::BLUE);

    scene.play(Static(CameraFrame::default()).with_duration(1.0));
    scene.play(Static(PrivateDrawing { vector, mesh }).with_duration(1.0));
}

/// Configure the project's scene.
pub struct ProjectPlugin;

impl Plugin for ProjectPlugin {
    fn build(&self, app: &mut bevy_app::App) {
        app.add_scene(Scene::new("render_plugin", scene));
    }
}
