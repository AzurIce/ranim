//! Shared metadata and transform components for render-world entities.

use bevy_ecs::prelude::*;
use glam::Mat4;

/// Painter's order of a render-world entity.
///
/// Assigned directly from [`ranim_core::frame::FrameEntity::order`] during
/// [`crate::extract::sync_frame_entities`]. GPU preparation systems use this
/// rank to resolve coplanar geometry consistently across all renderable types.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct SceneOrder(
    /// Zero-based rank in the evaluated frame.
    pub usize,
);

/// Local-to-world transform attached to a render-world entity.
///
/// Populated automatically by [`crate::extract::ExtractPlugin`] for
/// [`ranim_core::lower::WorldTransform`]. Entities lowered without an active
/// `WorldTransform` scope do not carry this component and default to
/// [`Mat4::IDENTITY`] during GPU preparation.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct RenderTransform(
    /// 4x4 local-to-world matrix in GPU `f32` precision.
    pub Mat4,
);

impl Default for RenderTransform {
    fn default() -> Self {
        Self(Mat4::IDENTITY)
    }
}
