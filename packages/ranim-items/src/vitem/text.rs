//! Plain-text single-font canonical local primitive ([`TextItem`]).
//!
//! Backed by the in-memory `ranim-typst` backend: renders literal text without
//! markup interpretation, anchored at the baseline origin `(0, 0, 0)` with
//! configurable [`TextFont`] fallback chains and OpenType features.

use std::{collections::HashMap, ops::Range, sync::OnceLock};

use ranim_core::{
    color::{AlphaColor, Srgb},
    components::width::{StrokeWidthUnit, Width},
    glam::{DMat3, DVec3},
    lower::{Lower, LowerContext},
    traits::{
        Aabb, Alignable, Discard, Empty, FillColor, Interpolatable, Locate, Opacity, Partial,
        PointsFunc, StrokeColor, StrokeWidth, With,
    },
};
use ranim_typst::CompileOptions;
pub use ranim_typst::{FontStretch, FontStyle, FontVariant, FontWeight};

use crate::vitem::{
    VItem, VStyle,
    geometry::{Parallelogram, anchor::Origin},
    typst::{align_keyed_vitems, escape_typst_string, path_to_vitem},
};

/// Font configuration for [`TextItem`].
#[derive(Clone, Debug)]
pub struct TextFont {
    families: Vec<String>,
    variant: FontVariant,
    features: HashMap<String, u32>,
}

impl TextFont {
    /// Create a new font family fallback list.
    pub fn new(families: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self {
            families: families.into_iter().map(|v| v.into()).collect(),
            variant: Default::default(),
            features: Default::default(),
        }
    }
    /// Set font weight.
    pub fn with_weight(mut self, weight: FontWeight) -> Self {
        self.variant.weight = weight;
        self
    }
    /// Set font style.
    pub fn with_style(mut self, style: FontStyle) -> Self {
        self.variant.style = style;
        self
    }
    /// Set font stretch.
    pub fn with_stretch(mut self, stretch: FontStretch) -> Self {
        self.variant.stretch = stretch;
        self
    }
    /// Add OpenType font features.
    pub fn with_features(
        mut self,
        features: impl IntoIterator<Item = (impl Into<String>, u32)>,
    ) -> Self {
        self.features
            .extend(features.into_iter().map(|(k, v)| (k.into(), v)));
        self
    }
}

impl Default for TextFont {
    fn default() -> Self {
        Self::new(["New Computer Modern", "Libertinus Serif"])
    }
}

#[derive(Clone, Debug)]
struct CompiledText {
    vitems: Vec<VItem>,
    keys: Vec<String>,
    inline_length_em: f64,
}

/// First-class single-font plain-text primitive.
///
/// Renders literal plain text (never interprets Typst markup characters such as
/// `_`, `$`, `#`, `%`, `<`, `>`, or `*`) anchored at its typographic baseline
/// origin (`DVec3::ZERO`) with height normalized to [`Self::em_size`].
///
/// Vector outlines are compiled lazily via `OnceLock` and cached; all standard
/// animation traits ([`Partial`], [`Empty`], [`Interpolatable`], [`Alignable`],
/// [`Opacity`], [`FillColor`], [`StrokeColor`], [`StrokeWidth`]) are
/// implemented directly so `TextItem` (and `Transformed<TextItem, G>`) can be
/// used out of the box with `Write`, `Unwrite`, `Create`, `FadeIn`, `FadeOut`,
/// and `Morph`.
#[derive(Clone, Debug)]
pub struct TextItem {
    /// Literal plain-text content.
    text: String,
    /// Intrinsic em size in local coordinates.
    em_size: f64,
    /// Font configuration.
    font: TextFont,
    /// Fill color.
    fill_rgbas: AlphaColor<Srgb>,
    /// Stroke color.
    stroke_rgbas: AlphaColor<Srgb>,
    /// Stroke width.
    stroke_width: f32,
    /// Stroke width unit.
    stroke_width_unit: StrokeWidthUnit,
    /// Lazily materialized vector outlines, glyph keys, and inline length.
    compiled: OnceLock<CompiledText>,
}

impl Locate<TextItem> for Origin {
    fn locate(&self, _target: &TextItem) -> Option<DVec3> {
        Some(DVec3::ZERO)
    }
}

impl TextItem {
    /// Create a new plain-text item with the given text and intrinsic `em_size`.
    pub fn new(text: impl Into<String>, em_size: f64) -> Self {
        Self {
            text: text.into(),
            em_size,
            font: TextFont::default(),
            fill_rgbas: AlphaColor::WHITE,
            stroke_rgbas: AlphaColor::WHITE,
            stroke_width: 0.0,
            stroke_width_unit: StrokeWidthUnit::World,
            compiled: OnceLock::new(),
        }
    }

    /// Builder method to set the font.
    pub fn with_font(mut self, font: TextFont) -> Self {
        self.set_font(font);
        self
    }

    /// Replace the font, invalidating cached outlines for lazy recompilation.
    pub fn set_font(&mut self, font: TextFont) -> &mut Self {
        self.font = font;
        self.compiled.take();
        self
    }

    /// Replace the plain-text content, invalidating cached outlines for lazy
    /// recompilation.
    pub fn set_text(&mut self, text: impl Into<String>) -> &mut Self {
        self.text = text.into();
        self.compiled.take();
        self
    }

    /// Update the intrinsic `em_size`.
    ///
    /// If outlines are already materialized and the previous `em_size` is
    /// non-zero, scales existing geometry around the baseline origin in place
    /// without recompiling.
    pub fn set_em_size(&mut self, em_size: f64) -> &mut Self {
        let old_em = self.em_size;
        self.em_size = em_size;
        if let Some(compiled) = self.compiled.get_mut() {
            if old_em.is_finite() && old_em != 0.0 && em_size.is_finite() {
                let ratio = em_size / old_em;
                compiled.vitems.apply_point_func(|p| {
                    *p *= ratio;
                });
            } else {
                self.compiled.take();
            }
        }
        self
    }

    /// Get font configuration.
    pub fn font(&self) -> &TextFont {
        &self.font
    }

    /// Get intrinsic em size.
    pub fn em_size(&self) -> f64 {
        self.em_size
    }

    /// Get the canonical local basis.
    pub fn basis(&self) -> (DVec3, DVec3) {
        (DVec3::X * self.em_size, DVec3::Y * self.em_size)
    }

    /// Get plain-text content.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Get inline length in em units.
    pub fn inline_length_em(&self) -> f64 {
        self.compiled().inline_length_em
    }

    /// Returns the canonical local text outline box from the baseline origin.
    ///
    /// Positioning and orientation are supplied by `Transformed<TextItem, G>`.
    pub fn text_box(&self) -> Parallelogram {
        let (u, v) = self.basis();
        Parallelogram::from_origin_and_axes(DVec3::ZERO, (u * self.inline_length_em(), v))
    }

    fn compiled(&self) -> &CompiledText {
        self.compiled.get_or_init(|| self.generate_compiled())
    }

    fn compiled_mut(&mut self) -> &mut CompiledText {
        if self.compiled.get().is_none() {
            let _ = self.compiled.set(self.generate_compiled());
        }
        self.compiled
            .get_mut()
            .expect("compiled text must be initialized")
    }

    fn generate_compiled(&self) -> CompiledText {
        let font = &self.font;
        let escaped_text = escape_typst_string(&self.text);

        // Font families
        let mut families = String::new();
        for family in &font.families {
            families.push('"');
            families.push_str(&escape_typst_string(family));
            families.push_str("\", ");
        }

        // Font weight as an integer between 100 and 900
        let weight = font.variant.weight.to_number();

        // Font style
        let style = match font.variant.style {
            FontStyle::Normal => "normal",
            FontStyle::Italic => "italic",
            FontStyle::Oblique => "oblique",
        };

        // Font stretch as Typst ratio percentage (e.g. 100%)
        let stretch_pct = font.variant.stretch.to_ratio().get() * 100.0;

        // OpenType features
        let features = if font.features.is_empty() {
            ":".to_string()
        } else {
            let mut features = String::new();
            for (tag, value) in &font.features {
                features.push('"');
                features.push_str(&escape_typst_string(tag));
                features.push_str("\": ");
                features.push_str(&value.to_string());
                features.push_str(", ");
            }
            features
        };

        let typst_src = format!(
            r#"#set text(
    top-edge: 1em,
    font: ({families}),
    weight: {weight},
    style: "{style}",
    stretch: {stretch_pct}%,
    features: ({features}),
)
#set page(
    width: auto,
    height: auto,
    margin: 0pt,
)

#("{escaped_text}")
"#
        );

        let output = ranim_typst::compile_with_options(
            &typst_src,
            CompileOptions {
                include_page_fill: false,
                center_content: false,
                y_up: true,
            },
        )
        .expect("failed to compile plain text item");

        let Some(page) = output.document.pages.first() else {
            return CompiledText {
                vitems: Vec::new(),
                keys: Vec::new(),
                inline_length_em: 0.0,
            };
        };

        let em_height = page
            .text_runs
            .first()
            .map(|run| run.size_pt)
            .filter(|&size| size.is_finite() && size > 0.0)
            .unwrap_or(page.size.y);
        if !em_height.is_finite() || em_height <= 0.0 {
            return CompiledText {
                vitems: Vec::new(),
                keys: Vec::new(),
                inline_length_em: 0.0,
            };
        }

        let baseline_y = page
            .text_runs
            .first()
            .map(|run| run.baseline_origin.y)
            .unwrap_or(-page.size.y);

        let inline_length_em = page.size.x / em_height;
        let (u, v) = self.basis();
        let mat = DMat3::from_cols(u, v, DVec3::ZERO);
        let inv_em_height = 1.0 / em_height;
        let fill_rgbas = self.fill_rgbas;
        let stroke_rgbas = self.stroke_rgbas;
        let stroke_width = self.stroke_width;
        let stroke_width_unit = self.stroke_width_unit;

        let mut keys = vec![String::from("\0shape"); page.paths.len()];
        for glyph in &page.glyphs {
            if let Some(index) = glyph.item_index
                && index < keys.len()
            {
                keys[index] = glyph.text.clone();
            }
        }

        let vitems: Vec<VItem> = page.paths.iter().map(path_to_vitem).collect();
        let vitems = vitems.with(|x| {
            x.apply_point_func(|p| {
                let normalized =
                    DVec3::new(p.x * inv_em_height, (p.y - baseline_y) * inv_em_height, p.z);
                *p = mat * normalized;
            })
            .set_fill_color(fill_rgbas)
            .set_stroke_color(stroke_rgbas)
            .set_stroke_width_unit(stroke_width_unit)
            .set_stroke_width(stroke_width)
            .discard()
        });

        CompiledText {
            vitems,
            keys,
            inline_length_em,
        }
    }

    /// Borrow the canonical local outlines, generating and caching them on first use.
    pub fn vitems(&self) -> &[VItem] {
        &self.compiled().vitems
    }

    /// Mutably borrow the canonical local outlines, generating and caching them
    /// on first use.
    pub fn vitems_mut(&mut self) -> &mut [VItem] {
        &mut self.compiled_mut().vitems
    }

    fn transform_items(&mut self, transformation: impl FnOnce(&mut Vec<VItem>)) {
        if let Some(compiled) = self.compiled.get_mut() {
            transformation(&mut compiled.vitems);
        }
    }
}

impl Aabb for TextItem {
    fn aabb(&self) -> Option<[DVec3; 2]> {
        self.vitems().aabb()
    }
}

impl FillColor for TextItem {
    fn fill_color(&self) -> AlphaColor<Srgb> {
        self.fill_rgbas
    }

    fn set_fill_color(&mut self, color: AlphaColor<Srgb>) -> &mut Self {
        self.fill_rgbas = color;
        self.transform_items(|items| items.set_fill_color(color).discard());
        self
    }

    fn set_fill_opacity(&mut self, opacity: f32) -> &mut Self {
        self.fill_rgbas = self.fill_rgbas.with_alpha(opacity);
        self.transform_items(|items| items.set_fill_opacity(opacity).discard());
        self
    }
}

impl StrokeColor for TextItem {
    fn stroke_color(&self) -> AlphaColor<Srgb> {
        self.stroke_rgbas
    }

    fn set_stroke_color(&mut self, color: AlphaColor<Srgb>) -> &mut Self {
        self.stroke_rgbas = color;
        self.transform_items(|items| items.set_stroke_color(color).discard());
        self
    }

    fn set_stroke_opacity(&mut self, opacity: f32) -> &mut Self {
        self.stroke_rgbas = self.stroke_rgbas.with_alpha(opacity);
        self.transform_items(|items| items.set_stroke_opacity(opacity).discard());
        self
    }
}

impl Opacity for TextItem {
    fn set_opacity(&mut self, opacity: f32) -> &mut Self {
        self.fill_rgbas = self.fill_rgbas.with_alpha(opacity);
        self.stroke_rgbas = self.stroke_rgbas.with_alpha(opacity);
        self.transform_items(|items| {
            items.set_fill_opacity(opacity);
            items.set_stroke_opacity(opacity);
        });
        self
    }
}

impl StrokeWidth for TextItem {
    fn stroke_width(&self) -> f32 {
        self.stroke_width
    }

    fn apply_stroke_func(&mut self, f: impl for<'a> Fn(&'a mut [Width])) -> &mut Self {
        let mut scalar = Width(self.stroke_width);
        f(std::slice::from_mut(&mut scalar));
        self.stroke_width = scalar.0;
        let compiled = self.compiled_mut();
        compiled.vitems.iter_mut().for_each(|vitem| {
            vitem.apply_stroke_func(&f);
        });
        if let Some(first) = compiled.vitems.first() {
            self.stroke_width = first.stroke_width();
        }
        self
    }

    fn set_stroke_width(&mut self, width: f32) -> &mut Self {
        self.stroke_width = width;
        self.transform_items(|items| items.set_stroke_width(width).discard());
        self
    }

    fn stroke_width_unit(&self) -> StrokeWidthUnit {
        self.stroke_width_unit
    }

    fn set_stroke_width_unit(&mut self, unit: StrokeWidthUnit) -> &mut Self {
        self.stroke_width_unit = unit;
        self.transform_items(|items| items.set_stroke_width_unit(unit).discard());
        self
    }
}

impl Partial for TextItem {
    fn get_partial(&self, range: Range<f64>) -> Self {
        let compiled = self.compiled();
        let partial = CompiledText {
            vitems: compiled
                .vitems
                .iter()
                .map(|v| v.get_partial(range.clone()))
                .collect(),
            keys: compiled.keys.clone(),
            inline_length_em: compiled.inline_length_em,
        };
        Self {
            text: self.text.clone(),
            em_size: self.em_size,
            font: self.font.clone(),
            fill_rgbas: self.fill_rgbas,
            stroke_rgbas: self.stroke_rgbas,
            stroke_width: self.stroke_width,
            stroke_width_unit: self.stroke_width_unit,
            compiled: OnceLock::from(partial),
        }
    }

    fn get_partial_closed(&self, range: Range<f64>) -> Self {
        let compiled = self.compiled();
        let partial = CompiledText {
            vitems: compiled
                .vitems
                .iter()
                .map(|v| v.get_partial_closed(range.clone()))
                .collect(),
            keys: compiled.keys.clone(),
            inline_length_em: compiled.inline_length_em,
        };
        Self {
            text: self.text.clone(),
            em_size: self.em_size,
            font: self.font.clone(),
            fill_rgbas: self.fill_rgbas,
            stroke_rgbas: self.stroke_rgbas,
            stroke_width: self.stroke_width,
            stroke_width_unit: self.stroke_width_unit,
            compiled: OnceLock::from(partial),
        }
    }
}

impl Empty for TextItem {
    fn empty() -> Self {
        Self {
            text: String::new(),
            em_size: 0.0,
            font: TextFont::default(),
            fill_rgbas: AlphaColor::TRANSPARENT,
            stroke_rgbas: AlphaColor::TRANSPARENT,
            stroke_width: 0.0,
            stroke_width_unit: StrokeWidthUnit::World,
            compiled: OnceLock::from(CompiledText {
                vitems: Vec::new(),
                keys: Vec::new(),
                inline_length_em: 0.0,
            }),
        }
    }
}

impl Alignable for TextItem {
    fn is_aligned(&self, other: &Self) -> bool {
        let left = &self.compiled().vitems;
        let right = &other.compiled().vitems;
        left.len() == right.len() && left.iter().zip(right).all(|(a, b)| a.is_aligned(b))
    }

    fn align_with(&mut self, other: &mut Self) {
        let left = self.compiled_mut();
        let right = other.compiled_mut();
        let (left_out, right_out, keys_out) =
            align_keyed_vitems(&left.vitems, &left.keys, &right.vitems, &right.keys);
        left.vitems = left_out;
        right.vitems = right_out;
        left.keys = keys_out.clone();
        right.keys = keys_out;
    }
}

impl Interpolatable for TextItem {
    fn lerp(&self, target: &Self, t: f64) -> Self {
        let left = self.compiled();
        let right = target.compiled();
        let vitems = left
            .vitems
            .iter()
            .zip(&right.vitems)
            .map(|(a, b)| a.lerp(b, t))
            .collect();
        let compiled = CompiledText {
            vitems,
            keys: left.keys.clone(),
            inline_length_em: left.inline_length_em.lerp(&right.inline_length_em, t),
        };
        Self {
            text: if t < 0.5 {
                self.text.clone()
            } else {
                target.text.clone()
            },
            em_size: self.em_size.lerp(&target.em_size, t),
            font: if t < 0.5 {
                self.font.clone()
            } else {
                target.font.clone()
            },
            fill_rgbas: Interpolatable::lerp(&self.fill_rgbas, &target.fill_rgbas, t),
            stroke_rgbas: Interpolatable::lerp(&self.stroke_rgbas, &target.stroke_rgbas, t),
            stroke_width: self.stroke_width.lerp(&target.stroke_width, t),
            stroke_width_unit: self.stroke_width_unit.lerp(&target.stroke_width_unit, t),
            compiled: OnceLock::from(compiled),
        }
    }
}

impl From<TextItem> for Vec<VItem> {
    fn from(mut item: TextItem) -> Self {
        item.compiled
            .take()
            .map(|c| c.vitems)
            .unwrap_or_else(|| item.generate_compiled().vitems)
    }
}

impl Lower for TextItem {
    fn lower(self, ctx: &mut LowerContext<'_>) {
        let vitems = Vec::<VItem>::from(self);
        if ctx.get::<VStyle>().is_some() {
            for (idx, vitem) in vitems.into_iter().enumerate() {
                ctx.with_id(idx, |ctx| vitem.inner.lower(ctx));
            }
        } else {
            vitems.lower(ctx);
        }
    }
}

#[cfg(test)]
mod tests {
    use assert_float_eq::assert_float_absolute_eq;
    use ranim_core::{
        color::palette::css,
        frame::EvaluatedFrame,
        lower::{Lower, LowerContext},
    };

    use crate::vitem::{VPath, VStyle, VStyledExt};

    use super::*;

    #[test]
    fn text_item_baseline_origin_and_em_metrics() {
        let item = TextItem::new("The quick brown fox jumps over the lazy dog.", 0.5);
        assert_float_absolute_eq!(item.basis().0.length(), 0.5, 1e-10);
        assert_float_absolute_eq!(
            Origin.locate(&item).unwrap().distance(DVec3::ZERO),
            0.0,
            1e-10
        );
        let [min, max] = item.aabb().unwrap();
        // Descenders (g/p/q/y) extend below baseline y = 0, ascenders above.
        assert!(min.y < 0.0);
        assert!(max.y > 0.0);
        assert!(item.inline_length_em() > 10.0);
    }

    #[test]
    fn text_item_escapes_typst_special_characters_as_literal_text() {
        let special = r#"user_id < 50% ($100) #tag *bold* `code` "quoted" \slash"#;
        let item = TextItem::new(special, 0.5);
        assert!(!item.vitems().is_empty());
        assert!(item.aabb().is_some());

        // Empty plain text compiles cleanly without panicking.
        let empty_str = TextItem::new("", 0.5);
        assert!(empty_str.vitems().is_empty());
        assert_eq!(empty_str.aabb(), None);
    }

    #[test]
    fn text_item_mutators_update_lazily_and_scale_without_recompiling() {
        let mut item = TextItem::new("Hi", 0.5);
        let [orig_min, orig_max] = item.aabb().unwrap();
        let orig_count = item.vitems().len();
        assert_eq!(orig_count, 2);

        // Scaling materialized TextItem scales around baseline origin in place.
        item.set_em_size(1.0);
        assert!(item.compiled.get().is_some());
        let [scaled_min, scaled_max] = item.aabb().unwrap();
        assert_float_absolute_eq!(
            (scaled_max.y - scaled_min.y),
            (orig_max.y - orig_min.y) * 2.0,
            1e-6
        );
        assert_float_absolute_eq!(scaled_min.x, orig_min.x * 2.0, 1e-6);

        // Updating text invalidates the cache lazily and produces new outlines on read.
        item.set_text("Hello!");
        assert!(item.compiled.get().is_none());
        assert_eq!(item.vitems().len(), 6);

        // Updating font invalidates the cache lazily.
        item.set_font(TextFont::default().with_weight(FontWeight::BOLD));
        assert!(item.compiled.get().is_none());
        assert_eq!(item.vitems().len(), 6);
    }

    #[test]
    fn text_item_supports_animation_traits_and_vstyled_lowering() {
        let mut a = TextItem::new("Hello", 0.5);
        let mut b = TextItem::new("World!", 0.8);
        b.set_fill_color(css::CYAN);

        // Alignable + Interpolatable (Morph)
        a.align_with(&mut b);
        assert!(a.is_aligned(&b));
        let mid = a.lerp(&b, 0.5);
        // Intermediate state must already be materialized (never recompile).
        assert!(mid.compiled.get().is_some());
        assert!(!mid.vitems().is_empty());

        // Partial + Empty (Write / Create)
        let partial = a.get_partial(0.0..0.5);
        assert!(partial.compiled.get().is_some());
        assert_eq!(partial.vitems().len(), a.vitems().len());
        let closed = a.get_partial_closed(0.0..0.5);
        assert!(closed.compiled.get().is_some());

        let empty = TextItem::empty();
        assert!(empty.compiled.get().is_some());
        assert!(empty.vitems().is_empty());

        // Opacity + StrokeWidth
        let mut styled = TextItem::new("Ab", 0.5);
        styled.set_opacity(0.4).set_stroke_width(0.03);
        assert!((styled.fill_color().components[3] - 0.4).abs() < 1e-5);
        assert!((styled.stroke_width() - 0.03).abs() < 1e-6);

        // Bare TextItem lowers with visible white fill, VStyled<TextItem> overrides style.
        let bare = TextItem::new("Ab", 0.5);
        let mut bare_frame = EvaluatedFrame::new();
        bare.clone()
            .lower(&mut LowerContext::new(&mut bare_frame, 0, 0));
        assert_eq!(bare_frame.column::<VPath>().len(), 2);
        assert_eq!(bare_frame.column::<VStyle>().len(), 2);
        assert!(
            bare_frame
                .column::<VStyle>()
                .iter()
                .all(|(_, s)| s.fill_color().components[3] > 0.99)
        );

        let override_style = VStyle::new().with_fill_color(css::GOLD);
        let mut vstyled_frame = EvaluatedFrame::new();
        bare.with_vstyle(override_style.clone())
            .lower(&mut LowerContext::new(&mut vstyled_frame, 0, 0));
        assert!(
            vstyled_frame
                .column::<VStyle>()
                .iter()
                .all(|(_, s)| s == &override_style)
        );
    }
}
