//! Lagged (staggered, end-filled) authoring combinator.
//!
//! [`AnimLagged`] staggers child definitions on the content axis. Conversion
//! into [`AnimDefNode`] applies declarative `hold_before` / `hold_after`
//! margins directly onto each child inside a single `Stack` container,
//! preserving stable `with_id(idx)` identities without materializing snapshot
//! leaves.

use std::any::type_name;

use crate::animation::{build::Unplaced, def_node::AnimDefNode};

/// How an [`AnimLagged`] fills the time outside a child's window.
///
/// Fills are recorded declaratively as `hold_before` / `hold_after` margins on
/// each child during conversion into [`AnimDefNode`], keeping body playback
/// windows distinct from held regions in inspection and timeline tooling.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaggedFill {
    /// Render nothing outside the window.
    Empty,
    /// Hold the window-edge state via declarative time clamping
    /// (`hold_before` before start, `hold_after` after end).
    Hold,
}

/// Dynamic lagged (staggered, end-filled) animation container.
///
/// Children are pushed un-placed ([`Unplaced`]); the container computes the
/// placement itself: child `i` starts at `start_{i-1} + lag_ratio · d_{i-1}`.
/// `lag_ratio` interpolates between the other two containers:
///
/// - `0.0` — all children start together (like [`AnimStack`](super::stack::AnimStack));
/// - `1.0` — each child starts when the previous ends (like [`AnimSequence`](super::sequence::AnimSequence));
/// - in between — overlapping succession.
///
/// By default the time outside each child's window is held declaratively
/// ([`LaggedFill::Hold`] on both ends) via [`AnimDefNode::hold_before`] and
/// [`AnimDefNode::hold_after`], emitting a single `Stack` node so every child
/// retains its stable `with_id(idx)` identity across the entire span.
/// Configure with [`with_leading`](Self::with_leading) /
/// [`with_trailing`](Self::with_trailing) — e.g. `Empty` leading makes items
/// appear only at their window; to hide an item after its window instead of
/// holding it, give it an animation that ends hidden, e.g.
/// `seq![item.anim_ref(FadeIn), item.hide()]`.
///
/// A zero-duration child gets no leading hold (it appears at its point, which
/// is what "show from that point on" means).
pub struct AnimLagged {
    animations: Vec<AnimDefNode>,
    lag_ratio: f64,
    /// Start offset for the next pushed child.
    cursor_sec: f64,
    duration_secs: f64,
    leading: LaggedFill,
    trailing: LaggedFill,
}

impl AnimLagged {
    /// Create an empty lagged container with the given stagger ratio.
    pub fn new(lag_ratio: f64) -> Self {
        assert!(
            lag_ratio.is_finite() && lag_ratio >= 0.0,
            "lag ratio must be finite and non-negative"
        );
        Self {
            animations: Vec::new(),
            lag_ratio,
            cursor_sec: 0.0,
            duration_secs: 0.0,
            leading: LaggedFill::Hold,
            trailing: LaggedFill::Hold,
        }
    }

    /// The stagger ratio between successive children.
    pub fn lag_ratio(&self) -> f64 {
        self.lag_ratio
    }

    /// Configure the fill before each child's window (default
    /// [`LaggedFill::Hold`]).
    pub fn with_leading(mut self, behavior: LaggedFill) -> Self {
        self.leading = behavior;
        self
    }

    /// Configure the fill after each child's window (default
    /// [`LaggedFill::Hold`]).
    pub fn with_trailing(mut self, behavior: LaggedFill) -> Self {
        self.trailing = behavior;
        self
    }

    /// Add an animation, placed by the container's stagger rule.
    pub fn push<A: Unplaced + 'static>(&mut self, animation: A) -> &mut Self {
        let mut animation = animation.into();
        let active = animation.active_range();
        let duration_secs = active.end - active.start;
        animation.shift_by(self.cursor_sec - active.start);
        self.duration_secs = self.duration_secs.max(animation.active_range().end);
        self.animations.push(animation);
        self.cursor_sec += self.lag_ratio * duration_secs;
        self
    }

    /// Apply declarative `hold_before` / `hold_after` fills directly onto each
    /// staggered child.
    fn apply_fills(&mut self) {
        let total = self.duration_secs;
        for child in &mut self.animations {
            if child.enabled == Some(false) {
                continue;
            }
            let active = child.active_range();
            let body_duration = child.duration_secs();
            if self.leading == LaggedFill::Hold && active.start > 0.0 && body_duration > 0.0 {
                child.hold_before += active.start;
            }
            if self.trailing == LaggedFill::Hold && active.end < total {
                child.hold_after += total - active.end;
            }
        }
    }

    /// Current total extent (the maximum child end).
    pub fn duration_secs(&self) -> f64 {
        self.duration_secs
    }

    /// Borrow the children as placed by the stagger rule — before conversion
    /// attaches `hold_before` / `hold_after` fills.
    pub fn definitions(&self) -> &[AnimDefNode] {
        &self.animations
    }
}

impl Unplaced for AnimLagged {}
impl From<AnimLagged> for AnimDefNode {
    /// Attach declarative edge holds and emit a `Stack` of staggered children.
    fn from(mut lagged: AnimLagged) -> Self {
        lagged.apply_fills();
        let duration = lagged.duration_secs;
        let mut node = Self::stack(lagged.animations);
        node.internal_time_secs = Some(duration);
        node.time_range = Some(0.0..duration);
        node.anim_name = Some(type_name::<AnimLagged>());
        node
    }
}

/// Construct an [`AnimLagged`] with a stagger ratio, pushing each animation in order.
#[macro_export]
macro_rules! lagged {
    ($lag_ratio:expr; $($animation:expr),* $(,)?) => {
        {
            #[allow(unused_mut)]
            let mut lagged = $crate::animation::compose::lagged::AnimLagged::new($lag_ratio);
            $(lagged.push($animation);)*
            lagged
        }
    };
}
