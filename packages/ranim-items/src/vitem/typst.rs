#[cfg(feature = "render")]
use ranim_render::extract::{Extract, ExtractContext};

use std::{
    collections::HashMap,
    io::Write,
    num::NonZeroUsize,
    sync::{Arc, Mutex, OnceLock},
};

use chrono::{DateTime, Datelike, Local};
use lru::LruCache;
use regex::bytes::Regex;
use sha1::{Digest, Sha1};
use typst::{
    Library, LibraryExt, World,
    diag::{FileError, FileResult},
    foundations::{Bytes, Datetime, Duration},
    layout::Abs,
    syntax::{FileId, Source},
    text::{Font, FontBook},
    utils::LazyHash,
};
use typst_kit::fonts::FontStore;

use crate::vitem::VItem;
use ranim_core::{
    anchor::Aabb,
    color::{self, palette::css},
    components::{VecResizeTrait, width::Width},
    glam,
    traits::{
        Alignable, ApplyTransform, FillColor, Interpolatable, Opacity, StrokeColor, StrokeWidth,
        With,
    },
    utils::resize_preserving_order_with_repeated_indices,
};
use ranim_typst::{CompileOptions, TypstError, TypstPage, TypstPath};

/// Converts a single neutral [`TypstPath`] into a [`VItem`].
pub fn path_to_vitem(path: &TypstPath) -> VItem {
    let mut vitem = VItem::from_vpoints(path.points.clone());
    let fill_color = path.fill.unwrap_or_else(|| color::rgba(0.0, 0.0, 0.0, 0.0));
    vitem.set_fill_color(fill_color);
    if let Some(stroke) = path.stroke {
        vitem.set_stroke_color(stroke.color);
        vitem.set_stroke_width(stroke.width);
    } else {
        vitem.set_stroke_color(fill_color.with_alpha(0.0));
        vitem.set_stroke_width(0.0);
    }
    vitem
}

/// Converts all paths on a compiled [`TypstPage`] into [`VItem`]s.
pub fn page_to_vitems(page: &TypstPage) -> Vec<VItem> {
    page.paths.iter().map(path_to_vitem).collect()
}

/// Compiles Typst source directly in memory via `ranim-typst` into [`VItem`]s.
pub fn compile_vitems(source: &str) -> Result<Vec<VItem>, TypstError> {
    compile_vitems_with_options(source, CompileOptions::default())
}

/// Compiles Typst source directly in memory with explicit [`CompileOptions`] into [`VItem`]s.
pub fn compile_vitems_with_options(
    source: &str,
    options: CompileOptions,
) -> Result<Vec<VItem>, TypstError> {
    let output = ranim_typst::compile_with_options(source, options)?;
    Ok(output
        .document
        .pages
        .iter()
        .flat_map(|page| page.paths.iter().map(path_to_vitem))
        .collect())
}

struct TypstLruCache {
    inner: LruCache<[u8; 20], String>,
}

impl TypstLruCache {
    fn new(cap: NonZeroUsize) -> Self {
        Self {
            inner: LruCache::new(cap),
        }
    }

    fn get_or_insert(&mut self, typst_str: &str) -> &String {
        let mut sha1 = Sha1::new();
        sha1.update(typst_str.as_bytes());
        let sha1 = sha1.finalize();
        self.inner
            .get_or_insert_ref(AsRef::<[u8; 20]>::as_ref(&sha1), || {
                let world = typst_world().lock().unwrap();
                let world = world.with_source_str(typst_str);
                let document = typst::compile(&world)
                    .output
                    .expect("failed to compile typst source");

                let svg = typst_svg::svg_merged(
                    &document,
                    &typst_svg::SvgOptions::default(),
                    Abs::pt(2.0),
                );
                get_typst_element(&svg)
            })
    }
}

fn typst_lru() -> &'static Arc<Mutex<TypstLruCache>> {
    static LRU: OnceLock<Arc<Mutex<TypstLruCache>>> = OnceLock::new();
    LRU.get_or_init(|| {
        Arc::new(Mutex::new(TypstLruCache::new(
            NonZeroUsize::new(256).unwrap(),
        )))
    })
}

fn fonts() -> &'static FontStore {
    static FONTS: OnceLock<FontStore> = OnceLock::new();
    FONTS.get_or_init(|| {
        let mut fonts = FontStore::new();
        fonts.extend(typst_kit::fonts::embedded());
        fonts.extend(typst_kit::fonts::system());
        fonts
    })
}

fn typst_world() -> &'static Arc<Mutex<TypstWorld>> {
    static WORLD: OnceLock<Arc<Mutex<TypstWorld>>> = OnceLock::new();
    WORLD.get_or_init(|| Arc::new(Mutex::new(TypstWorld::new())))
}

/// Compiles typst string to SVG string
pub fn typst_svg(source: &str) -> String {
    typst_lru().lock().unwrap().get_or_insert(source).clone()
}

struct FileEntry {
    bytes: Bytes,
    /// This field is filled on demand.
    source: Option<Source>,
}

impl FileEntry {
    fn source(&mut self, id: FileId) -> FileResult<Source> {
        let source = if let Some(source) = &self.source {
            source
        } else {
            let contents = std::str::from_utf8(&self.bytes).map_err(|_| FileError::InvalidUtf8)?;
            let contents = contents.trim_start_matches('\u{feff}');
            let source = Source::new(id, contents.into());
            self.source.insert(source)
        };
        Ok(source.clone())
    }
}

pub(crate) struct TypstWorld {
    library: LazyHash<Library>,
    book: LazyHash<FontBook>,
    files: Mutex<HashMap<FileId, FileEntry>>,
}

impl TypstWorld {
    pub(crate) fn new() -> Self {
        let fonts = fonts();
        Self {
            library: LazyHash::new(Library::default()),
            book: fonts.book().clone(),
            files: Mutex::new(HashMap::new()),
        }
    }
    pub(crate) fn with_source_str(&self, source: &str) -> TypstWorldWithSource<'_> {
        self.with_source(Source::detached(source))
    }
    pub(crate) fn with_source(&self, source: Source) -> TypstWorldWithSource<'_> {
        TypstWorldWithSource {
            world: self,
            source,
            now: OnceLock::new(),
        }
    }

    fn file<T>(&self, id: FileId, map: impl FnOnce(&mut FileEntry) -> T) -> FileResult<T> {
        let mut files = self.files.lock().unwrap();
        if let Some(entry) = files.get_mut(&id) {
            return Ok(map(entry));
        }

        Err(FileError::NotFound(id.vpath().get_without_slash().into()))
    }
}

pub(crate) struct TypstWorldWithSource<'a> {
    world: &'a TypstWorld,
    source: Source,
    now: OnceLock<DateTime<Local>>,
}

impl World for TypstWorldWithSource<'_> {
    fn library(&self) -> &LazyHash<Library> {
        &self.world.library
    }

    fn book(&self) -> &LazyHash<FontBook> {
        &self.world.book
    }

    fn main(&self) -> FileId {
        self.source.id()
    }

    fn source(&self, id: FileId) -> FileResult<Source> {
        if id == self.source.id() {
            Ok(self.source.clone())
        } else {
            self.world.file(id, |entry| entry.source(id))?
        }
    }

    fn file(&self, id: FileId) -> FileResult<Bytes> {
        self.world.file(id, |file| file.bytes.clone())
    }

    fn font(&self, index: usize) -> Option<Font> {
        fonts().font(index)
    }

    fn today(&self, offset: Option<Duration>) -> Option<Datetime> {
        let now = self.now.get_or_init(chrono::Local::now);

        let naive = match offset {
            None => now.naive_local(),
            Some(o) => now.naive_utc() + chrono::Duration::seconds(o.seconds() as i64),
        };

        Datetime::from_ymd(
            naive.year(),
            naive.month().try_into().ok()?,
            naive.day().try_into().ok()?,
        )
    }
}

/// A Text item constructed through typst.
///
/// Backed by `ranim-typst` direct in-memory vector collection with glyph-cluster
/// LCS alignment so Unicode, CJK, ligatures, and math formulas morph reliably.
#[derive(Clone, Debug)]
pub struct TypstText {
    keys: Vec<String>,
    vitems: Vec<VItem>,
}

impl TypstText {
    /// Create a TypstText with typst string.
    ///
    /// Panics if Typst fails to compile the source; see [`Self::try_new`] for a
    /// fallible constructor.
    pub fn new(typst_str: &str) -> Self {
        Self::try_new(typst_str).expect("failed to compile typst source")
    }

    /// Create a TypstText with typst string, returning an error if compilation fails.
    pub fn try_new(typst_str: &str) -> Result<Self, TypstError> {
        let output = ranim_typst::compile(typst_str)?;
        let mut keys = Vec::new();
        let mut vitems = Vec::new();

        for page in &output.document.pages {
            let mut page_keys = vec![String::from("\0shape"); page.paths.len()];
            for glyph in &page.glyphs {
                if let Some(index) = glyph.item_index
                    && index < page_keys.len()
                {
                    page_keys[index] = glyph.text.clone();
                }
            }
            keys.extend(page_keys);
            vitems.extend(page.paths.iter().map(path_to_vitem));
        }

        Ok(Self { keys, vitems })
    }

    /// Inline code
    pub fn new_inline_code(code: &str) -> Self {
        Self::new(&format!("`{code}`"))
    }

    /// Multiline code
    pub fn new_multiline_code(code: &str, language: Option<&str>) -> Self {
        let language = language.unwrap_or("");
        Self::new(&format!("```{language}\n{code}```"))
    }

    /// Borrow the canonical local vector outlines of this text.
    pub fn vitems(&self) -> &[VItem] {
        &self.vitems
    }

    fn align_block(
        left: &[VItem],
        right: &[VItem],
        block: usize,
        left_out: &mut Vec<VItem>,
        right_out: &mut Vec<VItem>,
        keys_out: &mut Vec<String>,
    ) {
        let mut left = left.to_vec();
        let mut right = right.to_vec();
        if left.is_empty() {
            left.extend(right.iter().cloned().map(|item| {
                item.with(|item| {
                    item.shrink();
                })
            }));
        }
        if right.is_empty() {
            right.extend(left.iter().cloned().map(|item| {
                item.with(|item| {
                    item.shrink();
                })
            }));
        }
        if left.is_empty() {
            return;
        }
        let len = left.len().max(right.len());
        resize_items(&mut left, len);
        resize_items(&mut right, len);
        left.iter_mut()
            .zip(&mut right)
            .for_each(|(left, right)| align_vitems(left, right));
        left_out.extend(left);
        right_out.extend(right);
        keys_out.extend((0..len).map(|index| format!("\0aligned:{block}:{index}")));
    }
}

impl Alignable for TypstText {
    fn is_aligned(&self, other: &Self) -> bool {
        self.vitems.len() == other.vitems.len()
            && self
                .vitems
                .iter()
                .zip(&other.vitems)
                .all(|(a, b)| a.is_aligned(b))
    }

    fn align_with(&mut self, other: &mut Self) {
        let matches = lcs_matches(&self.keys, &other.keys);
        let mut left_out = Vec::new();
        let mut right_out = Vec::new();
        let mut keys_out = Vec::new();
        let mut left_start = 0;
        let mut right_start = 0;

        for (block, (left_match, right_match)) in matches.into_iter().enumerate() {
            Self::align_block(
                &self.vitems[left_start..left_match],
                &other.vitems[right_start..right_match],
                block,
                &mut left_out,
                &mut right_out,
                &mut keys_out,
            );
            let mut left = self.vitems[left_match].clone();
            let mut right = other.vitems[right_match].clone();
            align_vitems(&mut left, &mut right);
            left_out.push(left);
            right_out.push(right);
            keys_out.push(self.keys[left_match].clone());
            left_start = left_match + 1;
            right_start = right_match + 1;
        }

        Self::align_block(
            &self.vitems[left_start..],
            &other.vitems[right_start..],
            keys_out.len(),
            &mut left_out,
            &mut right_out,
            &mut keys_out,
        );

        self.keys = keys_out.clone();
        other.keys = keys_out;
        self.vitems = left_out;
        other.vitems = right_out;
    }
}

fn lcs_matches(left: &[String], right: &[String]) -> Vec<(usize, usize)> {
    let mut lengths = vec![vec![0usize; right.len() + 1]; left.len() + 1];
    for left_index in (0..left.len()).rev() {
        for right_index in (0..right.len()).rev() {
            lengths[left_index][right_index] = if left[left_index] == right[right_index] {
                lengths[left_index + 1][right_index + 1] + 1
            } else {
                lengths[left_index + 1][right_index].max(lengths[left_index][right_index + 1])
            };
        }
    }

    let mut matches = Vec::new();
    let (mut left_index, mut right_index) = (0, 0);
    while left_index < left.len() && right_index < right.len() {
        if left[left_index] == right[right_index] {
            matches.push((left_index, right_index));
            left_index += 1;
            right_index += 1;
        } else if lengths[left_index + 1][right_index] >= lengths[left_index][right_index + 1] {
            left_index += 1;
        } else {
            right_index += 1;
        }
    }
    matches
}

fn resize_items(items: &mut Vec<VItem>, len: usize) {
    if items.len() == len {
        return;
    }
    let (mut resized, repeated) = resize_preserving_order_with_repeated_indices(items, len);
    for index in repeated {
        resized[index].set_opacity(0.0);
    }
    *items = resized;
}

fn align_vitems(left: &mut VItem, right: &mut VItem) {
    let supports_subpath_alignment = |item: &VItem| {
        let subpaths = item.vpoints.get_subpaths();
        !subpaths.is_empty() && subpaths.iter().all(|subpath| subpath.len() >= 3)
    };
    if supports_subpath_alignment(left) && supports_subpath_alignment(right) {
        if !left.is_aligned(right) {
            left.align_with(right);
        }
        return;
    }

    let points_len = left.vpoints.len().max(right.vpoints.len()).max(3);
    left.vpoints.resize_preserving_order(points_len);
    right.vpoints.resize_preserving_order(points_len);
    let components_len = points_len.div_ceil(2);
    left.fill_rgbas.resize_preserving_order(components_len);
    right.fill_rgbas.resize_preserving_order(components_len);
    left.stroke_rgbas.resize_preserving_order(components_len);
    right.stroke_rgbas.resize_preserving_order(components_len);
    left.stroke_widths.resize_preserving_order(components_len);
    right.stroke_widths.resize_preserving_order(components_len);
}

impl Interpolatable for TypstText {
    fn lerp(&self, target: &Self, t: f64) -> Self {
        let vitems = self
            .vitems
            .iter()
            .zip(&target.vitems)
            .map(|(a, b)| a.lerp(b, t))
            .collect::<Vec<_>>();
        Self {
            keys: self.keys.clone(),
            vitems,
        }
    }
}

impl From<TypstText> for Vec<VItem> {
    fn from(value: TypstText) -> Self {
        value.vitems
    }
}

#[cfg(feature = "render")]
impl Extract for TypstText {
    fn extract(&self, ctx: &mut ExtractContext<'_>) {
        for item in self.vitems() {
            item.extract(ctx);
        }
    }
}

impl Aabb for TypstText {
    fn aabb(&self) -> Option<[glam::DVec3; 2]> {
        self.vitems.aabb()
    }
}

impl<G: Into<glam::DAffine3>> ApplyTransform<G> for TypstText {
    fn apply(&mut self, transform: G) -> &mut Self {
        self.vitems.apply(transform.into());
        self
    }
}

impl FillColor for TypstText {
    fn fill_color(&self) -> color::AlphaColor<color::Srgb> {
        self.vitems
            .first()
            .map(FillColor::fill_color)
            .unwrap_or(css::WHITE)
    }
    fn set_fill_color(&mut self, color: color::AlphaColor<color::Srgb>) -> &mut Self {
        self.vitems.set_fill_color(color);
        self
    }
    fn set_fill_opacity(&mut self, opacity: f32) -> &mut Self {
        self.vitems.set_fill_opacity(opacity);
        self
    }
}

impl StrokeColor for TypstText {
    fn stroke_color(&self) -> color::AlphaColor<color::Srgb> {
        self.vitems
            .first()
            .map(StrokeColor::stroke_color)
            .unwrap_or(css::WHITE)
    }
    fn set_stroke_color(&mut self, color: color::AlphaColor<color::Srgb>) -> &mut Self {
        self.vitems.set_stroke_color(color);
        self
    }
    fn set_stroke_opacity(&mut self, opacity: f32) -> &mut Self {
        self.vitems.set_stroke_opacity(opacity);
        self
    }
}

impl Opacity for TypstText {
    fn set_opacity(&mut self, opacity: f32) -> &mut Self {
        self.vitems.set_fill_opacity(opacity);
        self.vitems.set_stroke_opacity(opacity);
        self
    }
}

impl StrokeWidth for TypstText {
    fn stroke_width(&self) -> f32 {
        self.vitems
            .first()
            .map(StrokeWidth::stroke_width)
            .unwrap_or(0.0)
    }
    fn apply_stroke_func(&mut self, f: impl for<'a> Fn(&'a mut [Width])) -> &mut Self {
        self.vitems.iter_mut().for_each(|vitem| {
            vitem.apply_stroke_func(&f);
        });
        self
    }
    fn set_stroke_width(&mut self, width: f32) -> &mut Self {
        self.vitems.set_stroke_width(width);
        self
    }
    fn stroke_width_unit(&self) -> ranim_core::components::width::StrokeWidthUnit {
        self.vitems.stroke_width_unit()
    }
    fn set_stroke_width_unit(
        &mut self,
        unit: ranim_core::components::width::StrokeWidthUnit,
    ) -> &mut Self {
        self.vitems.set_stroke_width_unit(unit);
        self
    }
}

/// remove `r"<path[^>]*(?:>.*?<\/path>|\/>)"`
pub fn get_typst_element(svg: &str) -> String {
    let re = Regex::new(r"<path[^>]*(?:>.*?<\/path>|\/>)").unwrap();
    let removed_bg = re.replace(svg.as_bytes(), b"");
    let re = Regex::new(r#"\s+(?:viewBox|width|height)="[^"]*""#).unwrap();
    let removed_size = re.replace_all(&removed_bg, b"");

    String::from_utf8_lossy(&removed_size).to_string()
}

/// Compiles typst code to SVG string by spawning a typst process
pub fn compile_typst_code(typst_code: &str) -> String {
    let mut child = std::process::Command::new("typst")
        .arg("compile")
        .arg("-")
        .arg("-")
        .arg("-fsvg")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("failed to spawn typst");

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(typst_code.as_bytes())
            .expect("failed to write to typst's stdin");
    }

    let output = child.wait_with_output().unwrap().stdout;
    let output = String::from_utf8_lossy(&output);

    output.to_string()
}

#[cfg(test)]
mod tests {
    use ranim_core::color::palette::css;

    use crate::vitem::svg::SvgItem;

    use super::*;

    #[test]
    fn typst_element_strips_background_paths_and_canvas_size() {
        let svg = r#"<svg viewBox="0 0 5 5" width="5pt" height="5pt"><path d="M0 0"/><g/></svg>"#;
        assert_eq!(get_typst_element(svg), "<svg><g/></svg>");
    }

    #[test]
    fn typst_text_aligns_unicode_ligatures_and_math_without_panic() {
        let mut left = TypstText::new("office 世界");
        let mut right = TypstText::new("official 世界!");
        left.align_with(&mut right);
        assert!(left.is_aligned(&right));
        let mid = left.lerp(&right, 0.5);
        assert!(
            mid.vitems()
                .iter()
                .all(|v| v.vpoints.iter().all(|p| p.is_finite()))
        );

        let mut math_a = TypstText::new("$ s_t = (a + b) / c $");
        let mut math_b = TypstText::new("$ op(\"arg max\", limits: #true) Q(s_t, a) $");
        math_a.align_with(&mut math_b);
        assert!(math_a.is_aligned(&math_b));
        let math_mid = math_a.lerp(&math_b, 0.5);
        assert!(!math_mid.vitems().is_empty());
    }

    #[test]
    fn typst_text_stroke_color_and_empty_safety() {
        let mut text = TypstText::new("Hi");
        text.set_fill_color(css::RED).set_stroke_color(css::BLUE);
        for (a, b) in text.fill_color().components.iter().zip(css::RED.components) {
            assert!((a - b).abs() < 1e-5, "fill mismatch: {a} vs {b}");
        }
        for (a, b) in text
            .stroke_color()
            .components
            .iter()
            .zip(css::BLUE.components)
        {
            assert!((a - b).abs() < 1e-5, "stroke mismatch: {a} vs {b}");
        }

        let empty = TypstText::new("");
        assert!(empty.vitems().is_empty());
        assert_eq!(empty.aabb(), None);
        assert_eq!(empty.fill_color(), css::WHITE);
        assert_eq!(empty.stroke_color(), css::WHITE);
        assert_eq!(empty.stroke_width(), 0.0);
    }

    #[test]
    fn typst_text_geometry_matches_legacy_svg_path() {
        let src = "ELAPSED TIME";
        let direct = TypstText::new(src);
        let legacy = Vec::<VItem>::from(SvgItem::new(typst_svg(src)));

        assert_eq!(direct.vitems().len(), legacy.len());
        let [dmin, dmax] = direct.aabb().unwrap();
        let [lmin, lmax] = legacy.aabb().unwrap();
        assert!(
            (dmax - dmin).abs_diff_eq(lmax - lmin, 1e-2),
            "size mismatch: direct {:?} vs legacy {:?}",
            dmax - dmin,
            lmax - lmin
        );
    }
}
