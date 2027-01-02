//! The core of ranim.

#![warn(missing_docs)]
#![cfg_attr(docsrs, feature(doc_cfg))]
#![allow(rustdoc::private_intra_doc_links)]
#![doc(
    html_logo_url = "https://raw.githubusercontent.com/AzurIce/ranim/refs/heads/main/assets/ranim.svg",
    html_favicon_url = "https://raw.githubusercontent.com/AzurIce/ranim/refs/heads/main/assets/ranim.svg"
)]

extern crate self as ranim_core;

/// Anchors and semantic bounds.
pub mod anchor;
pub mod animation;
/// The audio plane of a scene.
pub mod audio;
/// Color utilities.
pub mod color;
/// Component data.
pub mod components;
/// Reusable typed output of scene evaluation.
pub mod frame;
/// Pure-CPU lowering from scene values into SoA [`frame::EvaluatedFrame`] columns.
pub mod lower;
/// Scene evaluation driver (lightweight session, no ECS).
pub mod scene_evaluator;
/// Time vocabulary for animation evaluation.
pub mod time;
/// Fundamental traits.
pub mod traits;
/// Generic values paired with typed external transforms.
pub mod transformed;
pub use scene_evaluator::SceneEvaluator;
/// Utilities.
pub mod utils;

pub use glam;
use std::fmt::Debug;
use std::sync::Arc;

use animation::{
    compose::stack::AnimStack,
    def_node::AnimDefNode,
    node::{AnimNode, bake_audio},
    refs::{FrameRefStore, RefPlan, build_ref_plan, eval_scene_at},
};
use frame::EvaluatedFrame;
use lower::LowerScopeBuf;

pub use animation::refs::SealError;

/// Commonly used ranim APIs.
pub mod prelude {
    pub use crate::color::prelude::*;
    pub use crate::components::width::StrokeWidthUnit;
    pub use crate::traits::*;

    pub use crate::animation::build::{PlaybackExt, Unplaced};
    pub use crate::animation::compose::{
        AnimIterExt,
        lagged::{AnimLagged, LaggedFill},
        sequence::AnimSequence,
        stack::AnimStack,
    };
    pub use crate::animation::def_node::{AnimDef, AnimDefNode, AnimDefNodeContent, ItemAnimExt};
    pub use crate::animation::eval::{
        Eval, EvalExt, Static, StaticAnim,
        iterative::{Iterative, IterativeEval, IterativeFn},
        pure::Pure,
    };
    pub use crate::animation::refs::{
        Derived, DerivedScopeDef, ItemRef, NodeRef, RefSet, Sampled, SampledNode, SealError, TagId,
        TagTarget,
    };
    pub use crate::animation::scope::{self, IntoScopeDef, ScopeDef, StaticScope};
    pub use crate::animation::sound::Sound;
    pub use crate::animation::{AnimRecipe, AnimWriteBack, EvalRecipe};
    pub use crate::audio::{AudioClip, AudioTrack};
    pub use crate::lower::{
        ApplyScope, ItemTags, LeafEmitter, Lower, LowerContext, LowerScope, ScopeSnapshot,
        WorldTransform,
    };
    pub use crate::transformed::{Transformed, TransformedExt};
    pub use crate::{RanimScene, TimeMark};
    pub use ranim_macros::Lower;
}

/// A marker attached to a time in a scene definition.
#[derive(Debug, Clone)]
pub enum TimeMark {
    /// Capture a picture with a name.
    Capture(String),
}

/// Animation definition builder passed to scene constructors.
///
/// The public [`RanimScene::root`] stack is the scene's animation composition
/// root. Calling [`RanimScene::play`] is a convenience alias for pushing into
/// that stack.
#[derive(Default)]
pub struct RanimScene {
    /// Root animation stack. Modules pushed here share the same local origin.
    ///
    /// Audio leaves ([`Sound`](crate::animation::sound::Sound)) compose in the same tree beside visual
    /// animations; [`RanimScene::seal`] bakes them through the same cell
    /// remaps the visuals experience.
    pub root: AnimStack,
    time_marks: Vec<(f64, TimeMark)>,
}

impl RanimScene {
    /// Create an empty scene definition.
    pub fn new() -> Self {
        Self::default()
    }

    /// Push an animation module into the root stack.
    pub fn play<A: Into<AnimDefNode>>(&mut self, animation: A) -> &mut Self {
        self.root.push(animation);
        self
    }

    /// Get the duration of the root anim node
    pub fn duration_secs(&self) -> f64 {
        self.root.duration_secs()
    }

    /// Insert a time mark.
    pub fn insert_time_mark(&mut self, sec: f64, time_mark: TimeMark) {
        self.time_marks.push((sec, time_mark));
    }

    /// Scene time marks retained alongside the definition tree.
    pub fn time_marks(&self) -> &[(f64, TimeMark)] {
        &self.time_marks
    }

    /// Retain the definitions, validate cross-item references, and compile an
    /// independent runtime tree.
    ///
    /// Visual cells are evaluated per frame by [`SceneEvaluator::sample_at`]
    /// (or [`SealedRanimScene::eval_at_sec`]), and sound leaves are baked here —
    /// see [`bake_audio`](crate::animation) — using the same runtime timing.
    /// Definitions remain available through [`SealedRanimScene::definition`].
    ///
    /// Returns [`SealError`] if the reference graph contains a cycle, duplicate
    /// tag binding, dangling reference, type mismatch on an `ItemRef<T>`, or an
    /// ambiguous strongly-typed tag on a multi-branch `Stack`.
    pub fn try_seal(self) -> Result<SealedRanimScene, SealError> {
        let total_secs = self.root.duration_secs();
        let mut animations = self
            .root
            .definitions()
            .iter()
            .map(AnimDefNode::build)
            .collect::<Vec<_>>();
        let ref_plan = build_ref_plan(&mut animations)?;
        let sample_rate = crate::audio::MASTER_SAMPLE_RATE as f64;
        let audio: Arc<[f32]> = bake_audio(&animations, total_secs, sample_rate).into();
        Ok(SealedRanimScene {
            total_secs,
            animations,
            ref_plan,
            audio,
            time_marks: self.time_marks,
            definition: self.root,
        })
    }

    /// Retain the definitions and compile an independent runtime tree.
    ///
    /// Convenience wrapper around [`Self::try_seal`] that panics with the
    /// formatted [`SealError`] on invalid cross-item references.
    pub fn seal(self) -> SealedRanimScene {
        self.try_seal().unwrap_or_else(|err| panic!("{err}"))
    }
}

impl Debug for RanimScene {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RanimScene")
            .field("animations", &self.root.definitions().len())
            .field("duration_secs", &self.root.duration_secs())
            .finish()
    }
}

/// Retained definitions and compiled execution state produced by [`RanimScene::seal`].
pub struct SealedRanimScene {
    definition: AnimStack,
    total_secs: f64,
    animations: Vec<AnimNode>,
    ref_plan: RefPlan,
    /// The baked audio plane: interleaved stereo at the master sample rate
    /// over `[0, total_secs]`, produced once at seal. Empty when the tree
    /// has no sound leaves.
    audio: Arc<[f32]>,
    time_marks: Vec<(f64, TimeMark)>,
}

impl SealedRanimScene {
    /// Retained root definitions, independent of the compiled execution tree.
    pub fn definition(&self) -> &AnimStack {
        &self.definition
    }

    /// Consume this scene into a [`SceneEvaluator`] driving session.
    ///
    /// `logic_fps` is retained for call-site compatibility; it no longer drives
    /// stepping (each iterative segment owns its own `sim_step`).
    pub fn into_evaluator(self, logic_fps: f64) -> SceneEvaluator {
        SceneEvaluator::new(self, logic_fps)
    }

    /// The baked audio plane: interleaved stereo at the master sample rate
    /// over `[0, total_secs]` (shared, cheap to clone). Empty when the scene
    /// has no sound leaves.
    pub fn audio(&self) -> &Arc<[f32]> {
        &self.audio
    }

    /// Total scene duration.
    pub fn total_secs(&self) -> f64 {
        self.total_secs
    }

    /// Scene time marks.
    pub fn time_marks(&self) -> &[(f64, TimeMark)] {
        &self.time_marks
    }

    /// Sample all clips active at `target_sec` into the SoA [`EvaluatedFrame`].
    ///
    /// Clears `out` while retaining its entity and column capacities, then
    /// lowers every active leaf through [`LowerContext`](lower::LowerContext) under its top-level
    /// animation source.
    pub fn eval_at_sec(&self, target_sec: f64, out: &mut EvaluatedFrame) {
        let mut ref_store = FrameRefStore::default();
        let _ = eval_scene_at(
            &self.animations,
            &self.ref_plan,
            target_sec,
            out,
            LowerScopeBuf::default(),
            &mut ref_store,
        );
    }

    /// Sample by normalized scene progress, replacing `out`.
    pub fn eval_at_alpha(&self, alpha: f64, out: &mut EvaluatedFrame) {
        self.eval_at_sec(self.total_secs * alpha, out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::animation::{
        build::{PlaybackExt, Unplaced},
        compose::sequence::AnimSequence,
        eval::Static,
    };

    fn leaf(duration: f64) -> impl Unplaced {
        Static(0_u8).with_duration(duration)
    }

    #[test]
    fn scene_play_places_sequences_on_the_root_timeline() {
        // A reusable sequence module keeps its local gaps on the root stack,
        // and later modules start at the root origin.
        let mut reusable = AnimSequence::new();
        reusable.push(leaf(2.0)).forward(1.0).push(leaf(1.0));
        let mut scene = RanimScene::new();
        scene.play(reusable);
        scene.root.push(leaf(5.0));
        let sealed = scene.seal();
        assert_eq!(sealed.total_secs(), 5.0);
        let definitions = sealed.definition().definitions();
        assert_eq!(definitions[0].time_range(), 0.0..4.0);
        assert_eq!(definitions[0].definitions()[1].time_range(), 3.0..4.0);
        assert_eq!(definitions[1].time_range(), 0.0..5.0);
    }

    #[test]
    fn leaf_outputs_lower_containers_into_soa_columns_with_stable_order() {
        use crate::lower::NESTED_ID_MASK;

        let mut scene = RanimScene::new();
        scene.play(crate::stack![
            Static(vec![1_u8, 2]).with_duration(1.0),
            Static(3_u8).with_duration(1.0),
            Static((42_u32, String::from("tuple"))).with_duration(1.0),
        ]);
        let sealed = scene.seal();
        let mut frame = EvaluatedFrame::new();
        sealed.eval_at_sec(0.5, &mut frame);

        assert_eq!(frame.len(), 5);
        let bytes = frame.column::<u8>();
        assert_eq!(bytes.len(), 3);
        assert_eq!(bytes[0].1, 1);
        assert_eq!(bytes[1].1, 2);
        assert_eq!(bytes[2].1, 3);
        // Stack children all receive nested IDs tied to their slot index, so
        // sibling identities stay unique and never drift across frames.
        assert_ne!(bytes[0].0.1 & NESTED_ID_MASK, 0);
        assert_ne!(bytes[1].0.1 & NESTED_ID_MASK, 0);
        assert_ne!(bytes[2].0.1 & NESTED_ID_MASK, 0);
        assert_ne!(bytes[0].0, bytes[1].0);
        assert_ne!(bytes[1].0, bytes[2].0);
        assert_ne!(bytes[0].0, bytes[2].0);

        let nums = frame.column::<u32>();
        assert_eq!(nums.len(), 1);
        assert_eq!(nums[0].1, 42);
        let strings = frame.column::<String>();
        assert_eq!(strings.len(), 1);
        assert_eq!(strings[0].1, "tuple");
        assert_ne!(nums[0].0, strings[0].0);

        // Entities preserve exact painter's order across all lowered leaves.
        let orders: Vec<usize> = frame.entities().iter().map(|e| e.order).collect();
        assert_eq!(orders, vec![0, 1, 2, 3, 4]);
    }
}
