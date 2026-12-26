use bevy_app::{App, Plugin, SubApp};
use bevy_ecs::prelude::*;
use ranim_core::{
    frame::{EvaluatedFrame, FrameItemId},
    glam::{DAffine3, DMat4, DVec3},
    lower::{LeafEmitter, Lower, LowerContext, LowerScope, WorldTransform},
    transformed::TransformedExt,
};
use ranim_render::{
    RenderTransform, SceneOrder,
    extract::{ExtractComponent, ExtractPlugin, FrameEntities},
    schedule::RenderSchedule,
};

// Custom column read directly by a handwritten extraction system into a resource.
struct Sample {
    values: Vec<u32>,
}

#[derive(Resource, Default)]
struct ExtractedSamples(Vec<(FrameItemId, u32)>);

struct SamplePlugin;

impl Plugin for SamplePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ExtractedSamples>()
            .add_systems(RenderSchedule::Extract, extract_samples);
    }
}

fn extract_samples(frame: Res<EvaluatedFrame>, mut samples: ResMut<ExtractedSamples>) {
    samples.0 = frame
        .column::<Sample>()
        .iter()
        .flat_map(|(id, sample)| sample.values.iter().map(move |value| (*id, *value)))
        .collect();
}

#[test]
fn external_plugin_extracts_typed_column_into_its_own_resource() {
    let mut app = SubApp::new();
    app.init_resource::<EvaluatedFrame>()
        .add_plugins(SamplePlugin);
    {
        let mut frame = app.world_mut().resource_mut::<EvaluatedFrame>();
        frame.spawn((1, 0)).insert(42_u64);
        frame.spawn((2, 0)).insert(Sample { values: vec![3, 5] });
        frame.spawn((3, 0)).insert(Sample { values: vec![8] });
    }

    app.world_mut().run_schedule(RenderSchedule::Extract);
    assert_eq!(
        app.world().resource::<ExtractedSamples>().0,
        [((2, 0), 3), ((2, 0), 5), ((3, 0), 8)]
    );
    assert_eq!(app.world().resource::<EvaluatedFrame>().len(), 3);

    app.world_mut().resource_mut::<EvaluatedFrame>().clear();
    app.world_mut().run_schedule(RenderSchedule::Extract);
    assert!(app.world().resource::<ExtractedSamples>().0.is_empty());
}

#[derive(Clone, Debug, PartialEq)]
struct LeafMesh(u32);

impl Lower for LeafMesh {
    fn lower(self, ctx: &mut LowerContext<'_>) {
        ctx.emit_leaf(self);
    }
}

#[derive(Component, Debug, PartialEq)]
struct RenderLeafMesh(u32);

impl ExtractComponent for LeafMesh {
    type Target = RenderLeafMesh;

    fn extract(&self) -> Self::Target {
        RenderLeafMesh(self.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct TagScope(u32);

impl LowerScope for TagScope {
    fn emit_to(&self, leaf: &mut LeafEmitter<'_>) {
        leaf.insert(*self);
    }
}

#[derive(Component, Debug, PartialEq)]
struct RenderTag(u32);

impl ExtractComponent for TagScope {
    type Target = RenderTag;

    fn extract(&self) -> Self::Target {
        RenderTag(self.0)
    }
}

#[test]
fn parallel_extract_plugins_populate_shared_entity_and_clean_removed_modifiers() {
    let mut app = SubApp::new();
    app.init_resource::<EvaluatedFrame>().add_plugins((
        ExtractPlugin::<LeafMesh>::default(),
        ExtractPlugin::<WorldTransform>::default(),
        ExtractPlugin::<TagScope>::default(),
    ));

    let shift = DAffine3::from_translation(DVec3::new(1.0, 2.0, 3.0));
    // Frame 1: composite Vec<Option<LeafMesh>> wrapped in WorldTransform + TagScope.
    {
        let mut frame = app.world_mut().resource_mut::<EvaluatedFrame>();
        let mut ctx = LowerContext::new(&mut frame, 5, 0);
        ctx.with_scope(TagScope(77), |ctx| {
            vec![Some(LeafMesh(10)), None, Some(LeafMesh(20))]
                .transformed(shift)
                .lower(ctx);
        });
    }
    app.world_mut().run_schedule(RenderSchedule::Extract);

    let world = app.world_mut();
    let mut rows = world
        .query::<(
            Entity,
            &SceneOrder,
            &RenderLeafMesh,
            Option<&RenderTransform>,
            Option<&RenderTag>,
        )>()
        .iter(world)
        .map(|(e, order, mesh, tf, tag)| (order.0, e, mesh.0, tf.copied(), tag.map(|t| t.0)))
        .collect::<Vec<_>>();
    rows.sort_by_key(|(order, ..)| *order);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].0, 0);
    assert_eq!(rows[0].2, 10);
    assert_eq!(
        rows[0].3,
        Some(RenderTransform(DMat4::from(shift).as_mat4()))
    );
    assert_eq!(rows[0].4, Some(77));
    assert_eq!(rows[1].0, 1);
    assert_eq!(rows[1].2, 20);
    assert_eq!(
        rows[1].3,
        Some(RenderTransform(DMat4::from(shift).as_mat4()))
    );
    assert_eq!(rows[1].4, Some(77));
    let entity0 = rows[0].1;
    let entity1 = rows[1].1;

    // Frame 2: same IDs, but TagScope & WorldTransform removed from index 0, index 2 removed entirely.
    {
        let mut frame = world.resource_mut::<EvaluatedFrame>();
        frame.clear();
        let mut ctx = LowerContext::new(&mut frame, 5, 0);
        vec![Some(LeafMesh(10)), None, None].lower(&mut ctx);
    }
    world.run_schedule(RenderSchedule::Extract);

    assert!(world.entities().contains(entity0));
    assert!(!world.entities().contains(entity1));
    assert_eq!(
        world.get::<RenderLeafMesh>(entity0),
        Some(&RenderLeafMesh(10))
    );
    assert_eq!(world.get::<RenderTransform>(entity0), None);
    assert_eq!(world.get::<RenderTag>(entity0), None);
    assert_eq!(world.resource::<FrameEntities>().len(), 1);
}
