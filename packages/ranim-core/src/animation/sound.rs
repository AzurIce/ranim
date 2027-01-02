//! Audio leaf animation: a sound placed and composed like any animation.
//!
//! [`Sound`] makes the audio plane part of the animation tree: a sound sits
//! in `seq!`/`stack!`/`lagged!` beside visual animations, shares their
//! placement vocabulary ([`Unplaced::at`], duration overrides, enable), and
//! never enters the per-frame evaluation pipeline.
//!
//! The leaf contract mirrors `Eval`: content is a pure span, and all time
//! management (windows, placement, container remaps) lives on the cells. At
//! mix time the cells' remaps compose along the tree path — container rate
//! functions and duration overrides warp a sound's playback exactly like the
//! surrounding motion, pitch movement included.

use std::any::type_name;
use std::ops::Range;

use crate::audio::{AudioClip, AudioTrack};

use crate::animation::node::{AnimNode, LeafContent, NodeContent};
use crate::animation::{
    build::Unplaced,
    def_node::{AnimDefNode, DynAnimDef},
};

/// An audio leaf: plays a clip's span inside its placed window.
///
/// Authored with [`Sound::new`] plus the track shapers (`with_gain`,
/// `with_fade_in`, ...), then composed exactly like a visual animation:
///
/// ```ignore
/// seq![
///     square.anim_ref(FadeIn),
///     Sound::new(narration),          // plays while the next cells run
///     square.anim_ref(Write),
/// ]
/// ```
pub struct Sound {
    track: AudioTrack,
}

impl Sound {
    /// A sound playing the whole clip at unit gain.
    pub fn new(clip: AudioClip) -> Self {
        Self {
            track: AudioTrack::new(clip),
        }
    }

    /// A sound from a shaped track (gain, fades, play range).
    pub fn from_track(track: AudioTrack) -> Self {
        Self { track }
    }

    /// Set the sound's linear gain.
    pub fn with_gain(mut self, gain: f64) -> Self {
        self.track = self.track.with_gain(gain);
        self
    }

    /// Fade in linearly over the first `secs` of the sound.
    pub fn with_fade_in(mut self, secs: f64) -> Self {
        self.track = self.track.with_fade_in(secs);
        self
    }

    /// Fade out linearly over the last `secs` of the sound.
    pub fn with_fade_out(mut self, secs: f64) -> Self {
        self.track = self.track.with_fade_out(secs);
        self
    }

    /// Play only the clip's seconds within `range` — a content trim, unlike
    /// the cell layer's `with_duration`, which resamples the sound to fit a
    /// new window length.
    pub fn with_play_secs(mut self, range: Range<f64>) -> Self {
        self.track = self.track.with_play_secs(range);
        self
    }

    /// The sound's natural window length: the clip's play length.
    pub fn duration_secs(&self) -> f64 {
        self.track.play_window_secs()
    }
}

impl Unplaced for Sound {}
impl From<Sound> for AnimDefNode {
    fn from(definition: Sound) -> Self {
        Self::leaf(definition)
    }
}
impl DynAnimDef for Sound {
    fn build(&self) -> AnimNode {
        let window = self.duration_secs();
        AnimNode {
            content: NodeContent::Leaf(LeafContent::Audio(Box::new(self.track.clone()))),
            internal_time_secs: window,
            rate_func: None,
            time_range: 0.0..window,
            hold_before: 0.0,
            hold_after: 0.0,
            end_inclusive: true,
            auto_range: false,
            enabled: true,
            anim_name: type_name::<Self>(),
        }
    }
}
