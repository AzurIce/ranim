use ranim_core::{
    anchor::Aabb,
    components::PointVec,
    glam::{DVec2, DVec3},
    lower::{Lower, LowerContext},
    traits::{Alignable, ApplyTransform, Empty, Interpolatable},
};
#[cfg(feature = "render")]
use ranim_render::extract::ExtractComponent;

/// Pure triangle-mesh geometry in local space without styling.
///
/// Lowering a bare [`Mesh`] emits only the `Mesh` column (rendering with
/// default styling). Wrap it in [`super::MStyled`] (or use the
/// [`super::MeshItem`] alias) to attach uniform or per-vertex colors.
#[derive(Debug, Clone, PartialEq)]
pub struct Mesh {
    /// The vertices of the mesh (local space).
    pub points: PointVec<DVec3>,
    /// The triangle indices.
    pub triangle_indices: Vec<u32>,
    /// Per-vertex normals for smooth shading.
    /// All-zero (or empty) -> shader falls back to flat shading via `dpdx`/`dpdy`.
    pub vertex_normals: PointVec<DVec3>,
    /// Per-vertex texture coordinates (`[0, 1] x [0, 1]` by convention).
    /// Empty or shorter than `points` -> padded with `(0, 0)` on upload.
    pub vertex_uvs: PointVec<DVec2>,
}

impl Default for Mesh {
    fn default() -> Self {
        Self::empty()
    }
}

impl Mesh {
    /// Create an empty mesh with no vertices or indices.
    pub fn empty() -> Self {
        Self {
            points: Vec::new().into(),
            triangle_indices: Vec::new(),
            vertex_normals: Vec::new().into(),
            vertex_uvs: Vec::new().into(),
        }
    }

    /// Create a [`Mesh`] from vertices only (no indices, suitable for point clouds).
    pub fn from_vertices(points: Vec<DVec3>) -> Self {
        let len = points.len();
        Self {
            points: points.into(),
            triangle_indices: Vec::new(),
            vertex_normals: vec![DVec3::ZERO; len].into(),
            vertex_uvs: vec![DVec2::ZERO; len].into(),
        }
    }

    /// Create a [`Mesh`] from vertices and triangle indices.
    pub fn from_indexed_vertices(points: Vec<DVec3>, triangle_indices: Vec<u32>) -> Self {
        let len = points.len();
        Self {
            points: points.into(),
            triangle_indices,
            vertex_normals: vec![DVec3::ZERO; len].into(),
            vertex_uvs: vec![DVec2::ZERO; len].into(),
        }
    }

    /// Set per-vertex UV coordinates.
    pub fn with_uvs(mut self, uvs: Vec<DVec2>) -> Self {
        self.vertex_uvs = uvs.into();
        self
    }

    /// Set per-vertex normals.
    pub fn with_normals(mut self, normals: Vec<DVec3>) -> Self {
        self.vertex_normals = normals.into();
        self
    }

    /// Compute and assign smooth per-vertex normals from the mesh geometry.
    /// Returns `self` for chaining.
    pub fn with_smooth_normals(mut self) -> Self {
        self.update_smooth_normals();
        self
    }

    /// Compute and assign smooth per-vertex normals from the mesh geometry.
    pub fn update_smooth_normals(&mut self) -> &mut Self {
        self.vertex_normals =
            super::compute_smooth_normals(&self.points, &self.triangle_indices).into();
        self
    }
}

impl Lower for Mesh {
    fn lower(self, ctx: &mut LowerContext<'_>) {
        ctx.emit_leaf(self);
    }
}

#[cfg(feature = "render")]
impl From<&Mesh> for super::render::RenderMesh {
    fn from(value: &Mesh) -> Self {
        Self {
            points: value.points.iter().map(|p| p.as_vec3()).collect(),
            triangle_indices: value.triangle_indices.clone(),
            vertex_normals: value.vertex_normals.iter().map(|n| n.as_vec3()).collect(),
            vertex_uvs: value.vertex_uvs.iter().map(|uv| uv.as_vec2()).collect(),
        }
    }
}

#[cfg(feature = "render")]
impl From<Mesh> for super::render::RenderMesh {
    fn from(value: Mesh) -> Self {
        Self {
            points: value.points.iter().map(|p| p.as_vec3()).collect(),
            triangle_indices: value.triangle_indices,
            vertex_normals: value.vertex_normals.iter().map(|n| n.as_vec3()).collect(),
            vertex_uvs: value.vertex_uvs.iter().map(|uv| uv.as_vec2()).collect(),
        }
    }
}

#[cfg(feature = "render")]
impl ExtractComponent for Mesh {
    type Target = super::render::RenderMesh;

    fn extract(&self) -> Self::Target {
        super::render::RenderMesh::from(self)
    }
}

impl<G: Into<ranim_core::glam::DAffine3>> ApplyTransform<G> for Mesh {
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

impl Alignable for Mesh {
    fn is_aligned(&self, other: &Self) -> bool {
        self.points.is_aligned(&other.points)
            && self.vertex_normals.is_aligned(&other.vertex_normals)
            && self.vertex_uvs.is_aligned(&other.vertex_uvs)
    }

    fn align_with(&mut self, other: &mut Self) {
        self.points.align_with(&mut other.points);
        self.vertex_normals.align_with(&mut other.vertex_normals);
        self.vertex_uvs.align_with(&mut other.vertex_uvs);
    }
}

impl Interpolatable for Mesh {
    fn lerp(&self, target: &Self, t: f64) -> Self {
        Self {
            points: self.points.lerp(&target.points, t),
            triangle_indices: if t < 0.5 {
                self.triangle_indices.clone()
            } else {
                target.triangle_indices.clone()
            },
            vertex_normals: self.vertex_normals.lerp(&target.vertex_normals, t),
            vertex_uvs: self.vertex_uvs.lerp(&target.vertex_uvs, t),
        }
    }
}

impl Aabb for Mesh {
    fn aabb(&self) -> Option<[DVec3; 2]> {
        let (&first, rest) = self.points.split_first()?;
        let mut min = first;
        let mut max = first;
        for &p in rest {
            min = min.min(p);
            max = max.max(p);
        }
        Some([min, max])
    }
}

impl Empty for Mesh {
    fn empty() -> Self {
        Self::empty()
    }
}
