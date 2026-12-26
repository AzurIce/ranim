//! Three-phase extraction from SoA [`EvaluatedFrame`] into the render world.
//!
//! Extraction runs in three strictly ordered phases inside [`RenderSchedule::Extract`]:
//!
//! 1. [`ExtractPhase::SyncEntities`] ([`sync_frame_entities`]): reconciles the
//!    shared [`FrameEntities`] table and [`SceneOrder`] against
//!    [`EvaluatedFrame::entities`], spawning new entities and despawning absent
//!    ones.
//! 2. [`ExtractPhase::ExtractComponents`] ([`ExtractPlugin<C>`]): reads a single
//!    typed column `frame.column::<C>()`, looks up each entity's shared
//!    [`Entity`] in [`FrameEntities`], updates `C::Target` only when changed
//!    (preserving Bevy's `Changed<C::Target>` tracking), and removes stale
//!    `C::Target` components from surviving entities that left column `C`.
//! 3. [`ExtractPhase::PostExtract`]: generic post-processing stage that runs
//!    strictly after all [`ExtractPhase::ExtractComponents`] systems and before
//!    [`RenderSchedule::Prepare`].

use std::{
    collections::{HashMap, HashSet},
    marker::PhantomData,
};

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use glam::DMat4;
use ranim_core::{
    color::ClearColor,
    frame::{EvaluatedFrame, FrameEntity, FrameItemId},
    lower::WorldTransform,
};

use crate::{
    schedule::RenderSchedule,
    world::{RenderTransform, SceneOrder},
};

/// Ordered stages within [`RenderSchedule::Extract`].
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub enum ExtractPhase {
    /// Reconcile [`FrameEntities`] and [`SceneOrder`] from [`EvaluatedFrame::entities`].
    SyncEntities,
    /// Synchronize individual component columns onto the shared render entities.
    ExtractComponents,
    /// Post-process extracted render-world components after all columns have
    /// been synchronized and before [`RenderSchedule::Prepare`] runs.
    PostExtract,
}

/// Shared mapping from logical [`FrameItemId`] to persistent render-world [`Entity`].
///
/// Maintained by [`sync_frame_entities`] in [`ExtractPhase::SyncEntities`] so
/// every [`ExtractPlugin<C>`] attaches its component to the same ECS entity.
#[derive(Resource, Default)]
pub struct FrameEntities {
    entities: HashMap<FrameItemId, Entity>,
    seen: HashSet<FrameItemId>,
}

impl FrameEntities {
    /// Look up the persistent render-world [`Entity`] for `id`, if present.
    pub fn get(&self, id: &FrameItemId) -> Option<Entity> {
        self.entities.get(id).copied()
    }

    /// Number of currently tracked live entities.
    pub fn len(&self) -> usize {
        self.entities.len()
    }

    /// Whether no entities are currently tracked.
    pub fn is_empty(&self) -> bool {
        self.entities.is_empty()
    }
}

/// Installs [`FrameEntities`] and [`sync_frame_entities`] before all component
/// extraction systems.
///
/// Installed automatically by [`crate::build_render_app`],
/// [`crate::schedule::install_schedules`], and any [`ExtractPlugin`].
pub struct FrameEntitiesPlugin;

impl Plugin for FrameEntitiesPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<FrameEntities>()
            .configure_sets(
                RenderSchedule::Extract,
                (
                    ExtractPhase::SyncEntities,
                    ExtractPhase::ExtractComponents,
                    ExtractPhase::PostExtract,
                )
                    .chain(),
            )
            .add_systems(
                RenderSchedule::Extract,
                sync_frame_entities.in_set(ExtractPhase::SyncEntities),
            );
    }
}

pub(crate) fn ensure_frame_entities_plugin(app: &mut App) {
    if !app.is_plugin_added::<FrameEntitiesPlugin>() {
        app.add_plugins(FrameEntitiesPlugin);
    }
}

/// Reconcile render-world entity lifecycles and [`SceneOrder`] against
/// [`EvaluatedFrame::entities`].
///
/// - Rejects duplicate [`FrameItemId`]s in [`EvaluatedFrame::entities`].
/// - Spawns a new entity with [`SceneOrder`] for newly appearing IDs.
/// - Updates [`SceneOrder`] in place only when changed.
/// - Despawns entities whose IDs no longer appear in the current frame.
pub fn sync_frame_entities(world: &mut World) {
    let _span = crate::cpu_probe::span("sync_frame_entities");
    world.resource_scope(|world, mut table: Mut<FrameEntities>| {
        world.resource_scope(|world, frame: Mut<EvaluatedFrame>| {
            let table = &mut *table;
            table.seen.clear();

            for &FrameEntity { id, order } in frame.entities() {
                assert!(
                    table.seen.insert(id),
                    "duplicate frame entity id {id:?} in EvaluatedFrame"
                );
                let scene_order = SceneOrder(order);
                match table.entities.get(&id).copied() {
                    Some(entity) if world.entities().contains(entity) => {
                        let mut entity_mut = world.entity_mut(entity);
                        if entity_mut.get::<SceneOrder>() != Some(&scene_order) {
                            entity_mut.insert(scene_order);
                        }
                    }
                    _ => {
                        let entity = world.spawn(scene_order).id();
                        table.entities.insert(id, entity);
                    }
                }
            }

            table.entities.retain(|id, entity| {
                if table.seen.contains(id) {
                    true
                } else {
                    if world.entities().contains(*entity) {
                        world.despawn(*entity);
                    }
                    false
                }
            });
        });
    });
}

/// Maps one CPU component column `Self` in [`EvaluatedFrame`] to a render-world
/// ECS [`Component`] attached to the entity's shared [`Entity`].
///
/// Types that are already Bevy [`Component`]s (such as [`ClearColor`] or
/// `CameraFrame`) can set `type Target = Self`.
pub trait ExtractComponent: Send + Sync + 'static {
    /// Render-world component stored on the shared entity.
    type Target: Component + PartialEq;

    /// Convert the evaluated CPU component into its render-world component.
    fn extract(&self) -> Self::Target;
}

/// Installs single-column component extraction for `C` in
/// [`ExtractPhase::ExtractComponents`].
pub struct ExtractPlugin<C>(PhantomData<fn() -> C>);

impl<C> Default for ExtractPlugin<C> {
    fn default() -> Self {
        Self(PhantomData)
    }
}

impl<C: ExtractComponent> Plugin for ExtractPlugin<C> {
    fn build(&self, app: &mut App) {
        ensure_frame_entities_plugin(app);
        app.init_resource::<ExtractedColumnState<C>>().add_systems(
            RenderSchedule::Extract,
            extract_component::<C>.in_set(ExtractPhase::ExtractComponents),
        );
    }
}

#[derive(Resource)]
struct ExtractedColumnState<C: ExtractComponent> {
    attached: HashSet<Entity>,
    current: HashSet<Entity>,
    seen_ids: HashSet<FrameItemId>,
    marker: PhantomData<fn() -> C>,
}

impl<C: ExtractComponent> Default for ExtractedColumnState<C> {
    fn default() -> Self {
        Self {
            attached: HashSet::new(),
            current: HashSet::new(),
            seen_ids: HashSet::new(),
            marker: PhantomData,
        }
    }
}

fn extract_component<C: ExtractComponent>(world: &mut World) {
    let _span = crate::cpu_probe::span("extract_component").with_detail(std::any::type_name::<C>());
    world.resource_scope(|world, mut state: Mut<ExtractedColumnState<C>>| {
        world.resource_scope(|world, frame: Mut<EvaluatedFrame>| {
            world.resource_scope(|world, entities: Mut<FrameEntities>| {
                let state = &mut *state;
                state.current.clear();
                state.seen_ids.clear();

                for (id, component) in frame.column::<C>() {
                    assert!(
                        state.seen_ids.insert(*id),
                        "duplicate frame item id {id:?} in component column `{}`",
                        std::any::type_name::<C>()
                    );
                    let entity = entities.get(id).unwrap_or_else(|| {
                        panic!(
                            "component column `{}` referenced unknown frame entity id {id:?}",
                            std::any::type_name::<C>()
                        )
                    });
                    state.current.insert(entity);

                    let target = component.extract();
                    let mut entity_mut = world.entity_mut(entity);
                    if entity_mut.get::<C::Target>() != Some(&target) {
                        entity_mut.insert(target);
                    }
                }

                // Remove stale components from entities that survived in the
                // frame but are no longer present in column `C`.
                for &entity in &state.attached {
                    if !state.current.contains(&entity) && world.entities().contains(entity) {
                        world.entity_mut(entity).remove::<C::Target>();
                    }
                }

                std::mem::swap(&mut state.attached, &mut state.current);
            });
        });
    });
}

impl ExtractComponent for WorldTransform {
    type Target = RenderTransform;

    fn extract(&self) -> Self::Target {
        RenderTransform(DMat4::from(self.0).as_mat4())
    }
}

impl ExtractComponent for ClearColor {
    type Target = ClearColor;

    fn extract(&self) -> Self::Target {
        *self
    }
}

#[cfg(test)]
mod tests {
    use bevy_app::SubApp;
    use bevy_ecs::{query::Changed, schedule::ScheduleLabel};
    use glam::{DAffine3, DVec3, Mat4};
    use ranim_core::lower::{Lower, LowerContext};
    use ranim_core::transformed::TransformedExt;

    use super::*;

    #[derive(Clone, Debug, PartialEq)]
    struct TestItem(f32);

    impl Lower for TestItem {
        fn lower(self, ctx: &mut LowerContext<'_>) {
            ctx.emit_leaf(self);
        }
    }

    #[derive(Component, Clone, Debug, PartialEq)]
    struct RenderTestItem(f32);

    impl ExtractComponent for TestItem {
        type Target = RenderTestItem;

        fn extract(&self) -> Self::Target {
            RenderTestItem(self.0)
        }
    }

    #[derive(Component, Clone, Copy, Debug, PartialEq)]
    struct RenderTag(u32);

    impl ExtractComponent for RenderTag {
        type Target = Self;

        fn extract(&self) -> Self::Target {
            *self
        }
    }

    fn extraction_app() -> SubApp {
        let mut app = SubApp::new();
        app.update_schedule = Some(RenderSchedule::Extract.intern());
        app.init_resource::<EvaluatedFrame>().add_plugins((
            ExtractPlugin::<TestItem>::default(),
            ExtractPlugin::<WorldTransform>::default(),
            ExtractPlugin::<RenderTag>::default(),
        ));
        app
    }

    #[test]
    fn shared_entity_receives_parallel_components_and_removes_stale_ones() {
        let mut app = extraction_app();
        let tf = DAffine3::from_translation(DVec3::X * 3.0);

        // Frame 1: entity has TestItem + WorldTransform + RenderTag.
        {
            let mut frame = app.world_mut().resource_mut::<EvaluatedFrame>();
            let mut leaf = frame.spawn((1, 0));
            leaf.insert(TestItem(5.0));
            leaf.insert(WorldTransform(tf));
            leaf.insert(RenderTag(99));
        }
        app.update();

        let entity = app
            .world()
            .resource::<FrameEntities>()
            .get(&(1, 0))
            .unwrap();
        assert_eq!(app.world().get::<SceneOrder>(entity), Some(&SceneOrder(0)));
        assert_eq!(
            app.world().get::<RenderTestItem>(entity),
            Some(&RenderTestItem(5.0))
        );
        assert_eq!(
            app.world().get::<RenderTransform>(entity),
            Some(&RenderTransform(DMat4::from(tf).as_mat4()))
        );
        assert_eq!(app.world().get::<RenderTag>(entity), Some(&RenderTag(99)));

        // Frame 2: same entity survives with TestItem only; WorldTransform and RenderTag removed!
        {
            let mut frame = app.world_mut().resource_mut::<EvaluatedFrame>();
            frame.clear();
            frame.spawn((1, 0)).insert(TestItem(5.0));
        }
        app.update();

        assert_eq!(
            app.world().resource::<FrameEntities>().get(&(1, 0)),
            Some(entity)
        );
        assert!(app.world().entities().contains(entity));
        assert_eq!(
            app.world().get::<RenderTestItem>(entity),
            Some(&RenderTestItem(5.0))
        );
        assert_eq!(app.world().get::<RenderTransform>(entity), None);
        assert_eq!(app.world().get::<RenderTag>(entity), None);

        // Frame 3: entity disappears -> despawned from World.
        app.world_mut().resource_mut::<EvaluatedFrame>().clear();
        app.update();
        assert!(!app.world().entities().contains(entity));
        assert!(app.world().resource::<FrameEntities>().is_empty());
    }

    #[test]
    fn unchanged_component_outputs_preserve_bevy_changed_tracking() {
        #[derive(Resource, Default)]
        struct Changes(Vec<usize>);

        let mut app = extraction_app();
        app.init_resource::<Changes>().add_systems(
            RenderSchedule::Extract,
            (|items: Query<Entity, Changed<RenderTestItem>>, mut changes: ResMut<Changes>| {
                changes.0.push(items.iter().count());
            })
            .after(ExtractPhase::ExtractComponents),
        );

        {
            let mut frame = app.world_mut().resource_mut::<EvaluatedFrame>();
            TestItem(1.0).lower(&mut LowerContext::new(&mut frame, 1, 0));
        }
        app.update();
        let original = app
            .world()
            .resource::<FrameEntities>()
            .get(&(1, 0))
            .unwrap();
        // Same frame re-extracted -> 0 changes.
        app.update();
        assert_eq!(
            app.world().resource::<FrameEntities>().get(&(1, 0)),
            Some(original)
        );
        assert_eq!(app.world().resource::<Changes>().0, [1, 0]);

        // Value changes -> 1 change, same Entity.
        {
            let mut frame = app.world_mut().resource_mut::<EvaluatedFrame>();
            frame.clear();
            TestItem(2.0).lower(&mut LowerContext::new(&mut frame, 1, 0));
        }
        app.update();
        assert_eq!(
            app.world().resource::<FrameEntities>().get(&(1, 0)),
            Some(original)
        );
        assert_eq!(app.world().resource::<Changes>().0, [1, 0, 1]);
    }

    #[test]
    fn lowered_nested_transforms_extract_to_render_transform() {
        let outer = DAffine3::from_translation(DVec3::X * 3.0);
        let inner = DAffine3::from_scale(DVec3::splat(2.0));
        let mut app = extraction_app();
        {
            let mut frame = app.world_mut().resource_mut::<EvaluatedFrame>();
            TestItem(7.0)
                .transformed(inner)
                .transformed(outer)
                .lower(&mut LowerContext::new(&mut frame, 1, 0));
        }
        app.update();

        let entity = app
            .world()
            .resource::<FrameEntities>()
            .get(&(1, 0))
            .unwrap();
        assert_eq!(
            app.world().get::<RenderTestItem>(entity),
            Some(&RenderTestItem(7.0))
        );
        assert_eq!(
            app.world().get::<RenderTransform>(entity),
            Some(&RenderTransform(DMat4::from(outer * inner).as_mat4()))
        );
        assert_ne!(
            app.world().get::<RenderTransform>(entity).unwrap().0,
            Mat4::IDENTITY
        );
    }

    #[test]
    #[should_panic(expected = "duplicate frame entity id (1, 0)")]
    fn duplicate_entity_ids_are_rejected() {
        let mut app = extraction_app();
        {
            let mut frame = app.world_mut().resource_mut::<EvaluatedFrame>();
            frame.spawn((1, 0)).insert(TestItem(1.0));
            frame.spawn((1, 0)).insert(TestItem(2.0));
        }
        app.update();
    }

    #[test]
    #[should_panic(expected = "duplicate frame item id (1, 0) in component column")]
    fn duplicate_component_column_ids_are_rejected() {
        let mut app = extraction_app();
        {
            let mut frame = app.world_mut().resource_mut::<EvaluatedFrame>();
            let mut leaf = frame.spawn((1, 0));
            leaf.insert(TestItem(1.0));
            leaf.insert(TestItem(2.0));
        }
        app.update();
    }
}
