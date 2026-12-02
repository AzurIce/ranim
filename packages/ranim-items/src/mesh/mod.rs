//! Mesh-based items (Surface, Sphere, etc.)

#[cfg(feature = "render")]
use ranim_render::extract::{Extract, ExtractContext};

use ranim_core::{
    anchor::Aabb,
    color::{AlphaColor, Srgb},
    components::{PointVec, rgba::Rgba},
    glam::{DVec2, DVec3},
    traits::{Alignable, ApplyTransform, Empty, FillColor, Interpolatable, Opacity},
};

/// Render-world components and GPU implementation.
#[cfg(feature = "render")]
pub mod render;

mod sphere;
mod surface;

/// glTF scene-graph import (opt-in via the `gltf` feature).
#[cfg(feature = "gltf")]
pub mod gltf;

pub use sphere::*;
pub use surface::*;

/// Installs mesh-item extraction, GPU preparation, and rendering.
///
/// Registers [`MeshItem`], [`Sphere`], and [`Surface`]. Composite frame payloads
/// require an [`ExtractPlugin`](ranim_render::extract::ExtractPlugin) for their
/// exact type.
#[cfg(feature = "render")]
pub struct MeshItemPlugin;

#[cfg(feature = "render")]
impl bevy_app::Plugin for MeshItemPlugin {
    fn build(&self, app: &mut bevy_app::App) {
        render::install(app);
    }
}

/// A high-level mesh item with per-vertex data wrapped in PointVec for animation support.
///
/// This struct uses [`PointVec`] to wrap vertex data, enabling proper alignment
/// and interpolation for animations. When extracted, it converts to the low-level
/// `RenderMeshItem` for rendering.
///
/// The vertices are expressed in the mesh's local space. To place or animate the
/// mesh with an external transform, wrap it in
/// [`ranim_core::transformed::Transformed`], commonly storing
/// [`ranim_core::glam::DAffine3`] as the transform representation.
#[derive(Debug, Clone, PartialEq)]
pub struct MeshItem {
    /// The vertices of the mesh (local space)
    pub points: PointVec<DVec3>,
    /// The triangle indices
    pub triangle_indices: Vec<u32>,
    /// Per-vertex colors
    pub vertex_colors: PointVec<Rgba>,
    /// Per-vertex normals for smooth shading.
    /// All-zero (or empty) → shader falls back to flat shading via `dpdx`/`dpdy`.
    pub vertex_normals: PointVec<DVec3>,
    /// Per-vertex texture coordinates (`[0, 1] × [0, 1]` by convention).
    /// Empty or shorter than `points` → padded with `(0, 0)` on upload.
    pub vertex_uvs: PointVec<DVec2>,
}

impl MeshItem {
    /// Create a MeshItem from vertices only (no indices, suitable for point clouds).
    pub fn from_vertices(points: Vec<DVec3>) -> Self {
        let len = points.len();
        Self {
            points: points.into(),
            triangle_indices: Vec::new(),
            vertex_colors: vec![Rgba::default(); len].into(),
            vertex_normals: vec![DVec3::ZERO; len].into(),
            vertex_uvs: vec![DVec2::ZERO; len].into(),
        }
    }

    /// Create a MeshItem from vertices and triangle indices.
    pub fn from_indexed_vertices(points: Vec<DVec3>, triangle_indices: Vec<u32>) -> Self {
        let len = points.len();
        Self {
            points: points.into(),
            triangle_indices,
            vertex_colors: vec![Rgba::default(); len].into(),
            vertex_normals: vec![DVec3::ZERO; len].into(),
            vertex_uvs: vec![DVec2::ZERO; len].into(),
        }
    }

    /// Set per-vertex UV coordinates.
    pub fn with_uvs(mut self, uvs: Vec<DVec2>) -> Self {
        self.vertex_uvs = uvs.into();
        self
    }

    /// Set all vertex colors to the same value.
    pub fn with_color(mut self, color: AlphaColor<Srgb>) -> Self {
        let rgba: Rgba = color.into();
        self.vertex_colors = vec![rgba; self.points.len()].into();
        self
    }
}

#[cfg(feature = "render")]
impl From<MeshItem> for render::RenderMeshItem {
    fn from(value: MeshItem) -> Self {
        Self {
            points: value.points.iter().map(|p| p.as_vec3()).collect(),
            triangle_indices: value.triangle_indices,
            transform: ranim_core::glam::Mat4::IDENTITY,
            vertex_colors: value.vertex_colors.iter().copied().collect(),
            vertex_normals: value.vertex_normals.iter().map(|n| n.as_vec3()).collect(),
            vertex_uvs: value.vertex_uvs.iter().map(|uv| uv.as_vec2()).collect(),
        }
    }
}

#[cfg(feature = "render")]
impl Extract for MeshItem {
    fn extract(&self, ctx: &mut ExtractContext<'_>) {
        let mut value = render::RenderMeshItem::from(self.clone());
        value.transform =
            ranim_core::glam::DMat4::from(ctx.transform()).as_mat4() * value.transform;
        let mut entity = ctx.entity::<render::RenderMeshItem>();
        if entity.get::<render::RenderMeshItem>() != Some(&value) {
            entity.insert(value);
        }
    }
}

impl<G: Into<ranim_core::glam::DAffine3>> ApplyTransform<G> for MeshItem {
    fn apply(&mut self, transform: G) -> &mut Self {
        let transform = transform.into();
        self.points.apply(transform);
        if transform.matrix3.determinant().abs() > 1e-12 {
            let normal_matrix = transform.matrix3.inverse().transpose();
            self.vertex_normals.iter_mut().for_each(|normal| {
                if let Some(unit) = (normal_matrix * *normal).try_normalize() {
                    *normal = unit;
                }
            });
        }
        self
    }
}

impl Alignable for MeshItem {
    fn is_aligned(&self, other: &Self) -> bool {
        self.points.is_aligned(&other.points)
            && self.vertex_colors.is_aligned(&other.vertex_colors)
            && self.vertex_normals.is_aligned(&other.vertex_normals)
            && self.vertex_uvs.is_aligned(&other.vertex_uvs)
    }

    fn align_with(&mut self, other: &mut Self) {
        self.points.align_with(&mut other.points);
        self.vertex_colors.align_with(&mut other.vertex_colors);
        self.vertex_normals.align_with(&mut other.vertex_normals);
        self.vertex_uvs.align_with(&mut other.vertex_uvs);
    }
}

impl Interpolatable for MeshItem {
    fn lerp(&self, target: &Self, t: f64) -> Self {
        Self {
            points: self.points.lerp(&target.points, t),
            triangle_indices: if t < 0.5 {
                self.triangle_indices.clone()
            } else {
                target.triangle_indices.clone()
            },
            vertex_colors: self.vertex_colors.lerp(&target.vertex_colors, t),
            vertex_normals: self.vertex_normals.lerp(&target.vertex_normals, t),
            vertex_uvs: self.vertex_uvs.lerp(&target.vertex_uvs, t),
        }
    }
}

impl FillColor for MeshItem {
    fn fill_color(&self) -> AlphaColor<Srgb> {
        let Rgba(rgba) = self.vertex_colors.first().cloned().unwrap_or_default();
        AlphaColor::new([rgba.x, rgba.y, rgba.z, rgba.w])
    }

    fn set_fill_color(&mut self, color: AlphaColor<Srgb>) -> &mut Self {
        let rgba: Rgba = color.into();
        self.vertex_colors.iter_mut().for_each(|c| *c = rgba);
        self
    }

    fn set_fill_opacity(&mut self, opacity: f32) -> &mut Self {
        self.vertex_colors.set_opacity(opacity);
        self
    }
}

impl Opacity for MeshItem {
    fn set_opacity(&mut self, opacity: f32) -> &mut Self {
        self.vertex_colors.set_opacity(opacity);
        self
    }
}

impl Aabb for MeshItem {
    fn aabb(&self) -> [DVec3; 2] {
        if self.points.is_empty() {
            return [DVec3::ZERO, DVec3::ZERO];
        }

        // TODO: do some optimize and caching
        let mut min = self.points[0];
        let mut max = self.points[0];

        for &p in &self.points[1..] {
            min = min.min(p);
            max = max.max(p);
        }

        [min, max]
    }
}

impl Empty for MeshItem {
    fn empty() -> Self {
        Self {
            points: Vec::new().into(),
            triangle_indices: Vec::new(),
            vertex_colors: Vec::new().into(),
            vertex_normals: Vec::new().into(),
            vertex_uvs: Vec::new().into(),
        }
    }
}

/// Compute smooth vertex normals from a triangle mesh.
///
/// Each face normal is weighted by the angle at the vertex before accumulation.
/// The result is normalized per vertex. Degenerate triangles are skipped.
pub fn compute_smooth_normals(points: &[DVec3], triangle_indices: &[u32]) -> Vec<DVec3> {
    let mut normals = vec![DVec3::ZERO; points.len()];

    for tri in triangle_indices.as_chunks::<3>().0 {
        let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        let (p0, p1, p2) = (points[i0], points[i1], points[i2]);

        let e01 = p1 - p0;
        let e02 = p2 - p0;
        let face_normal = e01.cross(e02);

        // Skip degenerate triangles
        if face_normal.length_squared() < 1e-20 {
            continue;
        }

        // Weight by angle at each vertex
        let e10 = p0 - p1;
        let e12 = p2 - p1;
        let e20 = p0 - p2;
        let e21 = p1 - p2;

        let angle0 = angle_between(e01, e02);
        let angle1 = angle_between(e10, e12);
        let angle2 = angle_between(e20, e21);

        normals[i0] += face_normal * angle0;
        normals[i1] += face_normal * angle1;
        normals[i2] += face_normal * angle2;
    }

    for n in &mut normals {
        let len = n.length();
        if len > 1e-10 {
            *n /= len;
        }
    }

    normals
}

/// Angle (in radians) between two vectors.
fn angle_between(a: DVec3, b: DVec3) -> f64 {
    let denom = a.length() * b.length();
    if denom < 1e-20 {
        return 0.0;
    }
    (a.dot(b) / denom).clamp(-1.0, 1.0).acos()
}

/// Generate triangle indices for a `nu × nv` grid of vertices (row-major layout).
///
/// Each quad `[i, j]` → 2 triangles: `[tl, bl, tr]` and `[tr, bl, br]`
/// where `tl = i*nv + j`, `tr = i*nv + j+1`, `bl = (i+1)*nv + j`, `br = (i+1)*nv + j+1`.
///
/// Total index count = `6 * (nu - 1) * (nv - 1)`.
pub fn generate_grid_indices(nu: u32, nv: u32) -> Vec<u32> {
    let mut indices = Vec::with_capacity(6 * (nu as usize - 1) * (nv as usize - 1));
    for i in 0..nu - 1 {
        for j in 0..nv - 1 {
            let tl = i * nv + j;
            let tr = i * nv + j + 1;
            let bl = (i + 1) * nv + j;
            let br = (i + 1) * nv + j + 1;
            // Triangle 1: tl, bl, tr
            indices.push(tl);
            indices.push(bl);
            indices.push(tr);
            // Triangle 2: tr, bl, br
            indices.push(tr);
            indices.push(bl);
            indices.push(br);
        }
    }
    indices
}

#[cfg(test)]
mod tests {
    use super::*;
    use ranim_core::{
        anchor::Aabb,
        color::palette::css,
        glam::DVec3,
        traits::{Alignable, Empty},
    };

    #[test]
    fn generate_grid_indices_follows_quad_layout() {
        // 2x2 grid -> 1 quad -> 2 triangles -> 6 indices, with the
        // documented vertex order (tl, tr, bl, br).
        let indices = generate_grid_indices(2, 2);
        assert_eq!(indices, vec![0, 2, 1, 1, 2, 3]);

        // General count: 6 indices per cell.
        let nu = 10;
        let nv = 5;
        assert_eq!(
            generate_grid_indices(nu, nv).len(),
            6 * (nu as usize - 1) * (nv as usize - 1)
        );
    }

    #[test]
    fn test_mesh_item_alignable() {
        let mut short = MeshItem::from_indexed_vertices(vec![DVec3::ZERO, DVec3::X], vec![0, 1, 2]);
        let mut long = MeshItem::from_indexed_vertices(
            vec![DVec3::ZERO, DVec3::X, DVec3::Y, DVec3::X + DVec3::Y],
            vec![0, 1, 2, 1, 3, 2],
        );
        let original = long.points.clone();
        assert!(!short.is_aligned(&long));
        short.align_with(&mut long);
        assert!(short.is_aligned(&long));
        assert_eq!(
            short.points.as_slice(),
            &[DVec3::ZERO, DVec3::X, DVec3::X, DVec3::X]
        );
        assert_eq!(short.vertex_colors.len(), 4);
        assert_eq!(short.vertex_normals.len(), 4);
        assert_eq!(long.points, original);
    }

    #[test]
    fn test_mesh_item_interpolate() {
        use ranim_core::traits::Interpolatable;

        let mut mesh1 = MeshItem::from_indexed_vertices(
            vec![DVec3::new(0.0, 0.0, 0.0), DVec3::new(1.0, 0.0, 0.0)],
            vec![0, 1, 2],
        )
        .with_color(css::RED.with_alpha(1.0));

        let mut mesh2 = MeshItem::from_indexed_vertices(
            vec![DVec3::new(2.0, 0.0, 0.0), DVec3::new(3.0, 0.0, 0.0)],
            vec![0, 1, 3],
        )
        .with_color(css::GREEN.with_alpha(1.0));

        // Align first
        mesh1.align_with(&mut mesh2);

        // Interpolate at t = 0.5
        let interpolated = mesh1.lerp(&mesh2, 0.5);

        // Points should be halfway between
        assert_eq!(interpolated.points[0], DVec3::new(1.0, 0.0, 0.0));
        assert_eq!(interpolated.points[1], DVec3::new(2.0, 0.0, 0.0));

        // triangle_indices should be from mesh2 (since t >= 0.5)
        assert_eq!(interpolated.triangle_indices, vec![0, 1, 3]);
    }

    #[test]
    fn mesh_item_empty_and_bounds() {
        let mesh = MeshItem::empty();
        assert_eq!(mesh.points.len(), 0);
        assert_eq!(mesh.triangle_indices.len(), 0);
        assert_eq!(mesh.vertex_colors.len(), 0);
        assert_eq!(mesh.vertex_normals.len(), 0);

        let mesh = MeshItem::from_indexed_vertices(
            vec![
                DVec3::new(-1.0, -1.0, -1.0),
                DVec3::new(1.0, -1.0, -1.0),
                DVec3::new(1.0, 1.0, -1.0),
                DVec3::new(-1.0, 1.0, 1.0),
            ],
            vec![0, 1, 2],
        );
        let [min, max] = mesh.aabb();
        assert_eq!(min, DVec3::splat(-1.0));
        assert_eq!(max, DVec3::splat(1.0));
    }
}
