//! Debug utilities for visualizing item properties.

use std::ops::{Deref, DerefMut};

use crate::vitem::{VItem, geometry::Rectangle};
use ranim_core::{
    anchor::Aabb,
    color::{self, AlphaColor},
    glam::DVec3,
    lower::{Lower, LowerContext},
    traits::{FillColor, RotateTransform, ScaleTransform, ShiftTransform, StrokeColor},
};

/// Wrapper that visualizes the AABB of the inner item as a wireframe rectangle.
#[derive(Clone)]
pub struct VisualizeAabbItem<T: Aabb>(pub T);

impl<T: Aabb> Deref for VisualizeAabbItem<T> {
    type Target = T;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl<T: Aabb> DerefMut for VisualizeAabbItem<T> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl<T: Aabb> Aabb for VisualizeAabbItem<T> {
    fn aabb(&self) -> Option<[DVec3; 2]> {
        self.0.aabb()
    }
}

impl<T: Aabb + ShiftTransform> ShiftTransform for VisualizeAabbItem<T> {
    fn shift(&mut self, offset: DVec3) -> &mut Self {
        self.0.shift(offset);
        self
    }
}

impl<T: Aabb + RotateTransform> RotateTransform for VisualizeAabbItem<T> {
    fn rotate_on_axis(&mut self, axis: DVec3, angle: f64) -> &mut Self {
        self.0.rotate_on_axis(axis, angle);
        self
    }
}

impl<T: Aabb + ScaleTransform> ScaleTransform for VisualizeAabbItem<T> {
    fn scale(&mut self, scale: DVec3) -> &mut Self {
        self.0.scale(scale);
        self
    }
}

impl<T: Aabb + Lower> Lower for VisualizeAabbItem<T> {
    fn lower(self, ctx: &mut LowerContext<'_>) {
        let bounds = self.0.aabb();
        ctx.with_id(0u8, |ctx| self.0.lower(ctx));
        let Some([min, max]) = bounds else {
            return;
        };
        let size = max - min;
        let mut rect = VItem::from(Rectangle::new(size.x, size.y));
        rect.shift(min + size / 2.0);
        rect.set_stroke_color(color::palettes::manim::YELLOW_C);
        rect.set_fill_color(AlphaColor::TRANSPARENT);
        ctx.with_id(1u8, |ctx| rect.lower(ctx));
    }
}
