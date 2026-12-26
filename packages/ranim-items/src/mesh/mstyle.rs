use ranim_core::{
    anchor::{Aabb, Centroid, Locate},
    color::{AlphaColor, Srgb},
    components::{PointVec, rgba::Rgba},
    glam::{DAffine3, DVec2, DVec3},
    lower::{LeafEmitter, Lower, LowerContext, LowerScope},
    traits::{Alignable, ApplyTransform, Empty, FillColor, Interpolatable, Opacity},
};
#[cfg(feature = "render")]
use ranim_render::extract::ExtractComponent;

use super::Mesh;

/// Mesh styling data and [`LowerScope`] modifier.
///
/// When lowered via [`MStyled`], `MStyle` occupies a single [`LowerScope`] slot
/// where an inner `MStyle` replaces an outer `MStyle` cleanly and restores the
/// outer style for sibling branches.
#[derive(Debug, Clone, PartialEq)]
pub struct MStyle {
    /// Mesh colors (uniform `len == 1` inline or per-vertex).
    pub colors: PointVec<Rgba>,
    /// When `true`, ignore vertex normals and shade using per-triangle face normals.
    ///
    /// Defaults to `false` (respect geometry vertex normals, falling back to face normals
    /// when vertex normals are absent or zero).
    pub flat_shading: bool,
}

impl Default for MStyle {
    fn default() -> Self {
        Self {
            colors: PointVec::uniform(Rgba::default()),
            flat_shading: false,
        }
    }
}

impl MStyle {
    /// Construct the default mesh style (`PointVec::uniform(Rgba::default())`).
    pub fn new() -> Self {
        Self::default()
    }

    /// Set a uniform color and return `Self`.
    pub fn with_color(mut self, color: AlphaColor<Srgb>) -> Self {
        self.set_fill_color(color);
        self
    }

    /// Set a uniform fill color and return `Self`.
    pub fn with_fill_color(mut self, color: AlphaColor<Srgb>) -> Self {
        self.set_fill_color(color);
        self
    }

    /// Set per-vertex colors and return `Self`.
    pub fn with_vertex_colors<C: Into<Rgba>>(
        mut self,
        colors: impl IntoIterator<Item = C>,
    ) -> Self {
        self.colors = colors.into_iter().map(Into::into).collect();
        self
    }

    /// Set opacity and return `Self`.
    pub fn with_opacity(mut self, opacity: f32) -> Self {
        self.set_opacity(opacity);
        self
    }

    /// Set fill opacity and return `Self`.
    pub fn with_fill_opacity(mut self, opacity: f32) -> Self {
        self.set_fill_opacity(opacity);
        self
    }

    /// Set whether to use flat shading (per-triangle face normals) and return `Self`.
    pub fn with_flat_shading(mut self, flat_shading: bool) -> Self {
        self.set_flat_shading(flat_shading);
        self
    }

    /// Set whether to use flat shading (per-triangle face normals).
    pub fn set_flat_shading(&mut self, flat_shading: bool) -> &mut Self {
        self.flat_shading = flat_shading;
        self
    }
}

impl LowerScope for MStyle {
    fn emit_to(&self, leaf: &mut LeafEmitter<'_>) {
        leaf.insert(self.clone());
    }
}

#[cfg(feature = "render")]
impl From<&MStyle> for super::render::RenderMStyle {
    fn from(value: &MStyle) -> Self {
        Self {
            colors: value.colors.clone(),
            flat_shading: value.flat_shading,
        }
    }
}

#[cfg(feature = "render")]
impl From<MStyle> for super::render::RenderMStyle {
    fn from(value: MStyle) -> Self {
        Self {
            colors: value.colors,
            flat_shading: value.flat_shading,
        }
    }
}

#[cfg(feature = "render")]
impl ExtractComponent for MStyle {
    type Target = super::render::RenderMStyle;

    fn extract(&self) -> Self::Target {
        super::render::RenderMStyle::from(self)
    }
}

impl FillColor for MStyle {
    fn fill_color(&self) -> AlphaColor<Srgb> {
        self.colors.first().copied().unwrap_or_default().into()
    }

    fn set_fill_color(&mut self, color: AlphaColor<Srgb>) -> &mut Self {
        self.colors.set_uniform(color.into());
        self
    }

    fn set_fill_opacity(&mut self, opacity: f32) -> &mut Self {
        self.colors.set_opacity(opacity);
        self
    }
}

impl Opacity for MStyle {
    fn set_opacity(&mut self, opacity: f32) -> &mut Self {
        self.colors.set_opacity(opacity);
        self
    }
}

impl Interpolatable for MStyle {
    fn lerp(&self, target: &Self, t: f64) -> Self {
        Self {
            colors: self.colors.lerp(&target.colors, t),
            flat_shading: if t < 0.5 {
                self.flat_shading
            } else {
                target.flat_shading
            },
        }
    }
}

impl Alignable for MStyle {
    fn is_aligned(&self, other: &Self) -> bool {
        self.colors.is_aligned(&other.colors)
    }

    fn align_with(&mut self, other: &mut Self) {
        self.colors.align_with(&mut other.colors);
    }
}

/// A wrapper pairing a mesh item or composite container `T` with an [`MStyle`] modifier.
///
/// Like [`Transformed`](ranim_core::transformed::Transformed) and
/// [`VStyled`](crate::vitem::VStyled), [`MStyled`] does not implement
/// `Deref` / `DerefMut`: access the wrapped geometry explicitly via
/// [`Self::inner`] and the style via [`Self::style`].
#[derive(Debug, Clone, PartialEq)]
pub struct MStyled<T> {
    /// The wrapped mesh geometry or composite item.
    pub inner: T,
    /// Mesh style applied when lowering `inner`.
    pub style: MStyle,
}

impl<T> MStyled<T> {
    /// Pair `inner` with the default [`MStyle`].
    pub fn new(inner: T) -> Self {
        Self {
            inner,
            style: MStyle::default(),
        }
    }

    /// Pair `inner` with an explicit [`MStyle`].
    pub fn with_style(inner: T, style: MStyle) -> Self {
        Self { inner, style }
    }

    /// Map the wrapped item while keeping [`Self::style`] unchanged.
    pub fn map_inner<U>(self, f: impl FnOnce(T) -> U) -> MStyled<U> {
        MStyled {
            inner: f(self.inner),
            style: self.style,
        }
    }

    /// Convert `self` into a [`MeshItem`] (`MStyled<Mesh>`), preserving [`Self::style`].
    pub fn into_mesh_item(self) -> MeshItem
    where
        T: Into<Mesh>,
    {
        MStyled {
            inner: self.inner.into(),
            style: self.style,
        }
    }

    /// Set a uniform color and return `Self`.
    pub fn with_color(mut self, color: AlphaColor<Srgb>) -> Self {
        self.style.set_fill_color(color);
        self
    }

    /// Set a uniform fill color and return `Self`.
    pub fn with_fill_color(mut self, color: AlphaColor<Srgb>) -> Self {
        self.style.set_fill_color(color);
        self
    }

    /// Set per-vertex colors and return `Self`.
    pub fn with_vertex_colors<C: Into<Rgba>>(
        mut self,
        colors: impl IntoIterator<Item = C>,
    ) -> Self {
        self.style = self.style.with_vertex_colors(colors);
        self
    }

    /// Set opacity and return `Self`.
    pub fn with_opacity(mut self, opacity: f32) -> Self {
        self.style.set_opacity(opacity);
        self
    }

    /// Set fill opacity and return `Self`.
    pub fn with_fill_opacity(mut self, opacity: f32) -> Self {
        self.style.set_fill_opacity(opacity);
        self
    }

    /// Set whether to use flat shading (per-triangle face normals) and return `Self`.
    pub fn with_flat_shading(mut self, flat_shading: bool) -> Self {
        self.style.set_flat_shading(flat_shading);
        self
    }

    /// Set whether to use flat shading (per-triangle face normals).
    pub fn set_flat_shading(&mut self, flat_shading: bool) -> &mut Self {
        self.style.set_flat_shading(flat_shading);
        self
    }
}

/// Extension methods for wrapping a value with an [`MStyle`].
pub trait MStyledExt: Sized {
    /// Wrap `self` in [`MStyled`] with the default [`MStyle`].
    fn mstyled(self) -> MStyled<Self> {
        MStyled::new(self)
    }

    /// Wrap `self` in [`MStyled`] with the given [`MStyle`].
    fn with_mstyle(self, style: MStyle) -> MStyled<Self> {
        MStyled::with_style(self, style)
    }
}

impl<T> MStyledExt for T {}

impl<T: Lower> Lower for MStyled<T> {
    fn lower(self, ctx: &mut LowerContext<'_>) {
        ctx.with_scope(self.style, |ctx| self.inner.lower(ctx));
    }
}

impl<T> FillColor for MStyled<T> {
    fn fill_color(&self) -> AlphaColor<Srgb> {
        self.style.fill_color()
    }

    fn set_fill_color(&mut self, color: AlphaColor<Srgb>) -> &mut Self {
        self.style.set_fill_color(color);
        self
    }

    fn set_fill_opacity(&mut self, opacity: f32) -> &mut Self {
        self.style.set_fill_opacity(opacity);
        self
    }
}

impl<T> Opacity for MStyled<T> {
    fn set_opacity(&mut self, opacity: f32) -> &mut Self {
        self.style.set_opacity(opacity);
        self
    }
}

impl<T: Aabb> Aabb for MStyled<T> {
    fn aabb(&self) -> Option<[DVec3; 2]> {
        self.inner.aabb()
    }
}

impl<T> Locate<MStyled<T>> for Centroid
where
    Centroid: Locate<T>,
{
    fn locate(&self, target: &MStyled<T>) -> Option<DVec3> {
        self.locate(&target.inner)
    }
}

impl<T: Interpolatable> Interpolatable for MStyled<T> {
    fn lerp(&self, target: &Self, t: f64) -> Self {
        Self {
            inner: self.inner.lerp(&target.inner, t),
            style: self.style.lerp(&target.style, t),
        }
    }
}

impl<T: Alignable> Alignable for MStyled<T> {
    fn is_aligned(&self, other: &Self) -> bool {
        self.inner.is_aligned(&other.inner) && self.style.is_aligned(&other.style)
    }

    fn align_with(&mut self, other: &mut Self) {
        self.inner.align_with(&mut other.inner);
        self.style.align_with(&mut other.style);
    }
}

impl<T, G> ApplyTransform<G> for MStyled<T>
where
    T: ApplyTransform<G>,
    G: Into<DAffine3>,
{
    fn apply(&mut self, transform: G) -> &mut Self {
        self.inner.apply(transform);
        self
    }
}

/// A styled triangle mesh item (`MStyled<Mesh>`).
pub type MeshItem = MStyled<Mesh>;

impl MeshItem {
    /// Create a [`MeshItem`] from vertices only (no indices, suitable for point clouds).
    pub fn from_vertices(points: Vec<DVec3>) -> Self {
        Self::new(Mesh::from_vertices(points))
    }

    /// Create a [`MeshItem`] from vertices and triangle indices.
    pub fn from_indexed_vertices(points: Vec<DVec3>, triangle_indices: Vec<u32>) -> Self {
        Self::new(Mesh::from_indexed_vertices(points, triangle_indices))
    }

    /// Set per-vertex UV coordinates.
    pub fn with_uvs(mut self, uvs: Vec<DVec2>) -> Self {
        self.inner = self.inner.with_uvs(uvs);
        self
    }

    /// Set per-vertex normals.
    pub fn with_normals(mut self, normals: Vec<DVec3>) -> Self {
        self.inner = self.inner.with_normals(normals);
        self
    }

    /// Compute and assign smooth per-vertex normals on the wrapped mesh.
    /// Returns `self` for chaining.
    pub fn with_smooth_normals(mut self) -> Self {
        self.inner.update_smooth_normals();
        self
    }

    /// Compute and assign smooth per-vertex normals on the wrapped mesh.
    pub fn update_smooth_normals(&mut self) -> &mut Self {
        self.inner.update_smooth_normals();
        self
    }
}

impl From<Mesh> for MeshItem {
    fn from(mesh: Mesh) -> Self {
        Self::new(mesh)
    }
}

impl Empty for MeshItem {
    fn empty() -> Self {
        Self::new(Mesh::empty())
    }
}
