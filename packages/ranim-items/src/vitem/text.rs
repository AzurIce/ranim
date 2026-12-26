#[cfg(feature = "render")]
use ranim_render::extract::{Extract, ExtractContext};

use std::{collections::HashMap, sync::OnceLock};

use ranim_core::{
    color::{AlphaColor, Srgb},
    glam::{DMat3, DVec3},
    traits::{Aabb, Discard, FillColor, Locate, PointsFunc, StrokeColor, StrokeWidth, With},
};
use ranim_typst::CompileOptions;
use typst::foundations::Repr;

use crate::vitem::{
    VItem,
    geometry::{Parallelogram, anchor::Origin},
    typst::path_to_vitem,
};
pub use typst::text::{FontStretch, FontStyle, FontVariant, FontWeight};

/// Font information for text items
#[derive(Clone, Debug)]
pub struct TextFont {
    families: Vec<String>,
    variant: FontVariant,
    features: HashMap<String, u32>,
}

impl TextFont {
    /// Create a new font
    pub fn new(families: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self {
            families: families.into_iter().map(|v| v.into()).collect(),
            variant: Default::default(),
            features: Default::default(),
        }
    }
    /// Set font weight
    pub fn with_weight(mut self, weight: FontWeight) -> Self {
        self.variant.weight = weight;
        self
    }
    /// Set font style
    pub fn with_style(mut self, style: FontStyle) -> Self {
        self.variant.style = style;
        self
    }
    /// Set font stretch
    pub fn with_stretch(mut self, stretch: FontStretch) -> Self {
        self.variant.stretch = stretch;
        self
    }
    /// Add OTF features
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

/// Simple single-line text item
#[derive(Clone, Debug)]
pub struct TextItem {
    /// Text content
    text: String,
    /// Intrinsic em size in local coordinates.
    em_size: f64,
    /// Font info
    font: TextFont,
    /// Fill color
    fill_rgbas: AlphaColor<Srgb>,
    /// Stroke color
    stroke_rgbas: AlphaColor<Srgb>,
    /// Stroke width
    stroke_width: f32,
    /// Cached items
    items: OnceLock<Vec<VItem>>,
    /// cached text inline size
    inline_length_em: OnceLock<f64>,
}

impl Locate<TextItem> for Origin {
    fn locate(&self, _target: &TextItem) -> Option<DVec3> {
        Some(DVec3::ZERO)
    }
}

impl TextItem {
    /// Create a new text item
    pub fn new(text: impl Into<String>, em_size: f64) -> Self {
        Self {
            text: text.into(),
            em_size,
            font: TextFont::default(),
            fill_rgbas: AlphaColor::WHITE,
            stroke_rgbas: AlphaColor::WHITE,
            stroke_width: 0.0,
            items: OnceLock::new(),
            inline_length_em: OnceLock::new(),
        }
    }

    /// Set font
    pub fn with_font(mut self, font: TextFont) -> Self {
        self.font = font;
        self.items.take();
        self.inline_length_em.take();
        self
    }

    /// Get font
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

    /// Get text
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Get inline length in em units
    pub fn inline_length_em(&self) -> f64 {
        let _ = self.vitems(); // ensure outlines are generated
        *self.inline_length_em.get().unwrap()
    }

    /// Returns the canonical local text outline box from the baseline origin.
    ///
    /// Positioning and orientation are supplied by `Transformed<TextItem, G>`.
    pub fn text_box(&self) -> Parallelogram {
        let (u, v) = self.basis();
        Parallelogram::from_origin_and_axes(DVec3::ZERO, (u * self.inline_length_em(), v))
    }

    fn generate_items(&self) -> Vec<VItem> {
        let font = &self.font;
        let text = self.text.as_str();

        // font families
        let mut families = String::new();
        for family in font.families.iter() {
            families.push('"');
            families.push_str(family);
            families.push_str("\", ");
        }

        // font weight as an integer between 100 and 900
        let weight = font.variant.weight.to_number();

        // font style
        let style = {
            use FontStyle::*;
            match font.variant.style {
                Normal => "normal",
                Italic => "italic",
                Oblique => "oblique",
            }
        };

        // font stretch
        let stretch = font.variant.stretch.to_ratio().repr();

        // OTF features
        let features = if font.features.is_empty() {
            ":".to_string()
        } else {
            let mut features = String::new();
            for (tag, value) in font.features.iter() {
                features.push('"');
                features.push_str(tag);
                features.push_str("\": ");
                features.push_str(value.to_string().as_str());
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
    stretch: {stretch},
    features: ({features}),
)
#set page(
    width: auto,
    height: auto,
    margin: 0pt,
)

{text}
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
        .expect("failed to compile typst text item");

        let Some(page) = output.document.pages.first() else {
            let _ = self.inline_length_em.set(0.0);
            return Vec::new();
        };

        let em_height = page
            .text_runs
            .first()
            .map(|run| run.size_pt)
            .filter(|&size| size.is_finite() && size > 0.0)
            .unwrap_or(page.size.y);
        if !em_height.is_finite() || em_height <= 0.0 {
            let _ = self.inline_length_em.set(0.0);
            return Vec::new();
        }
        let baseline_y = page
            .text_runs
            .first()
            .map(|run| run.baseline_origin.y)
            .unwrap_or(-page.size.y);

        let _ = self.inline_length_em.set(page.size.x / em_height);

        let (u, v) = self.basis();
        let mat = DMat3::from_cols(u, v, DVec3::ZERO);
        let inv_em_height = 1.0 / em_height;
        let fill_rgbas = self.fill_rgbas;
        let stroke_rgbas = self.stroke_rgbas;
        let stroke_width = self.stroke_width;

        let texts: Vec<VItem> = page.paths.iter().map(path_to_vitem).collect();
        texts.with(|x| {
            x.apply_point_func(|p| {
                let normalized =
                    DVec3::new(p.x * inv_em_height, (p.y - baseline_y) * inv_em_height, p.z);
                *p = mat * normalized;
            })
            .set_fill_color(fill_rgbas)
            .set_stroke_color(stroke_rgbas)
            .set_stroke_width(stroke_width)
            .discard()
        })
    }

    /// Borrow the canonical local outlines, generating and caching them on first use.
    pub fn vitems(&self) -> &[VItem] {
        self.items.get_or_init(|| self.generate_items())
    }

    fn transform_items(&mut self, transformation: impl FnOnce(&mut Vec<VItem>)) {
        if let Some(v) = self.items.get_mut() {
            transformation(v);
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
        self.transform_items(|item| item.set_fill_color(color).discard());
        self
    }

    fn set_fill_opacity(&mut self, opacity: f32) -> &mut Self {
        self.fill_rgbas = self.fill_rgbas.with_alpha(opacity);
        self.transform_items(|item| item.set_fill_opacity(opacity).discard());
        self
    }
}

impl StrokeColor for TextItem {
    fn stroke_color(&self) -> AlphaColor<Srgb> {
        self.stroke_rgbas
    }

    fn set_stroke_color(&mut self, color: AlphaColor<Srgb>) -> &mut Self {
        self.stroke_rgbas = color;
        self.transform_items(|item| item.set_stroke_color(color).discard());
        self
    }

    fn set_stroke_opacity(&mut self, opacity: f32) -> &mut Self {
        self.stroke_rgbas = self.stroke_rgbas.with_alpha(opacity);
        self.transform_items(|item| item.set_stroke_opacity(opacity).discard());
        self
    }
}

impl From<TextItem> for Vec<VItem> {
    fn from(mut item: TextItem) -> Self {
        item.items.take().unwrap_or_else(|| item.generate_items())
    }
}

#[cfg(feature = "render")]
impl Extract for TextItem {
    fn extract(&self, ctx: &mut ExtractContext<'_>) {
        for item in self.vitems() {
            item.extract(ctx);
        }
    }
}

#[cfg(test)]
mod tests {
    use assert_float_eq::assert_float_absolute_eq;

    use crate::vitem::{svg::SvgItem, typst::typst_svg};

    use super::*;

    #[test]
    fn test_text_item() {
        let item = TextItem::new("Hello, world!", 0.25);
        assert_float_absolute_eq!(item.basis().0.length(), 0.25, 1e-10);
        assert_float_absolute_eq!(
            Origin.locate(&item).unwrap().distance(DVec3::ZERO),
            0.0,
            1e-10
        );
    }

    #[test]
    fn text_item_matches_legacy_svg_ruler_geometry() {
        let text = "The quick brown fox jumps over the lazy dog.";
        let em_size = 0.5;
        let item = TextItem::new(text, em_size);
        let new_vitems = item.vitems();
        let [new_min, new_max] = item.aabb().unwrap();

        // Legacy typst_svg + background rect ruler pipeline for exact A/B verification.
        let legacy_svg = typst_svg(&format!(
            r#"#set text(
    top-edge: 1em,
    font: ("New Computer Modern", "Libertinus Serif", ),
    weight: 400,
    style: "normal",
    stretch: 100%,
    features: (:),
)
#set page(
    width: auto,
    height: auto,
    margin: 0pt,
    background: rect(width: 100%, height: 100%),
)

{text}
"#
        ));
        let mut legacy_items = Vec::<VItem>::from(SvgItem::new(legacy_svg));
        let [box_min, box_max] = legacy_items[0].aabb().unwrap();
        let legacy_texts = legacy_items.split_off(1);
        let h = box_max.y - box_min.y;
        let legacy_inline_em = (box_max.x - box_min.x) / h;
        let mat = DMat3::from_cols(DVec3::X * em_size, DVec3::Y * em_size, DVec3::ZERO);
        let legacy_texts: Vec<VItem> = legacy_texts
            .into_iter()
            .map(|mut v| {
                v.apply_point_func(|p| {
                    *p = mat * ((*p - box_min) / h);
                });
                v
            })
            .collect();
        let [legacy_min, legacy_max] = legacy_texts.aabb().unwrap();

        assert_eq!(new_vitems.len(), legacy_texts.len());
        assert_float_absolute_eq!(item.inline_length_em(), legacy_inline_em, 1e-4);
        assert!(
            new_min.abs_diff_eq(legacy_min, 1e-3),
            "min mismatch: new {new_min:?} vs legacy {legacy_min:?}"
        );
        assert!(
            new_max.abs_diff_eq(legacy_max, 1e-3),
            "max mismatch: new {new_max:?} vs legacy {legacy_max:?}"
        );
        // Descenders (g/p/q/y) extend below baseline y = 0, ascenders above.
        assert!(new_min.y < 0.0);
        assert!(new_max.y > 0.0);
    }
}
