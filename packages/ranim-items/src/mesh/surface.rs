//! Surface — a pure parametric surface mesh geometry primitive.

use ranim_core::{
    anchor::Aabb,
    color::{self, AlphaColor, Srgb},
    components::{PointVec, VecResizeTrait, rgba::Rgba},
    glam::{DVec2, DVec3},
    lower::{Lower, LowerContext},
    traits::{Alignable, ApplyTransform, Interpolatable},
};

use super::{
    MStyle, MStyled, MStyledExt, Mesh, MeshItem, compute_smooth_normals, generate_grid_indices,
};

/// Linearly interpolate a color from a sorted colorscale based on a value.
fn colorscale_lookup(colorscale: &[(AlphaColor<Srgb>, f64)], value: f64) -> AlphaColor<Srgb> {
    if colorscale.is_empty() {
        return color::palette::css::WHITE.with_alpha(1.0);
    }
    if value <= colorscale[0].1 {
        return colorscale[0].0;
    }
    if value >= colorscale[colorscale.len() - 1].1 {
        return colorscale[colorscale.len() - 1].0;
    }
    for i in 0..colorscale.len() - 1 {
        let (c0, v0) = colorscale[i];
        let (c1, v1) = colorscale[i + 1];
        if value >= v0 && value <= v1 {
            let t = ((value - v0) / (v1 - v0)) as f32;
            let [r0, g0, b0, a0] = c0.components;
            let [r1, g1, b1, a1] = c1.components;
            return AlphaColor::new([
                r0 + (r1 - r0) * t,
                g0 + (g1 - g0) * t,
                b0 + (b1 - b0) * t,
                a0 + (a1 - a0) * t,
            ]);
        }
    }
    colorscale[colorscale.len() - 1].0
}

/// A parametric surface defined by pre-generated mesh geometry.
///
/// Vertices are stored in row-major order: `vertices[i * nv + j]` where
/// `i` is the u-index and `j` is the v-index.
///
/// By default, vertex normals are all-zero, which causes flat shading.
/// To enable smooth shading, call [`Self::with_smooth_normals`] or
/// [`Self::update_smooth_normals`] to update the normals.
///
/// The vertices are expressed in the surface's local space. To place or animate
/// the surface with an external transform, wrap it in
/// [`ranim_core::transformed::Transformed`]. To style it, wrap it in
/// [`MStyled`] via `.mstyled()`, [`Self::with_vertex_colors`], or
/// [`Self::with_fill_by_z`].
#[derive(Debug, Clone, PartialEq)]
pub struct Surface {
    /// Vertices — `nu * nv` points in row-major order (local space).
    pub vertices: Vec<DVec3>,
    /// Per-vertex normals for smooth shading. All-zero -> flat shading.
    pub vertex_normals: Vec<DVec3>,
    /// Triangle indices — `6 * (nu-1) * (nv-1)` entries.
    pub triangle_indices: Vec<u32>,
    /// Grid resolution `(nu, nv)`.
    pub resolution: (u32, u32),
}

impl Surface {
    /// Construct a surface by sampling `uv_func` over a uniform grid.
    ///
    /// `u_range` and `v_range` define the parameter domain.
    /// `resolution` `(nu, nv)` must each be >= 2.
    pub fn from_uv_func(
        uv_func: impl Fn(f64, f64) -> DVec3,
        u_range: (f64, f64),
        v_range: (f64, f64),
        resolution: (u32, u32),
    ) -> Self {
        let (nu, nv) = resolution;
        assert!(nu >= 2 && nv >= 2, "resolution must be >= (2, 2)");

        let mut points = Vec::with_capacity((nu * nv) as usize);
        for i in 0..nu {
            let u = u_range.0 + (u_range.1 - u_range.0) * (i as f64 / (nu - 1) as f64);
            for j in 0..nv {
                let v = v_range.0 + (v_range.1 - v_range.0) * (j as f64 / (nv - 1) as f64);
                points.push(uv_func(u, v));
            }
        }

        let triangle_indices = generate_grid_indices(nu, nv);
        let vertex_normals = vec![DVec3::ZERO; points.len()];
        Self {
            vertices: points,
            triangle_indices,
            resolution,
            vertex_normals,
        }
    }

    /// Wrap this surface in [`MStyled`] with per-vertex colors.
    pub fn with_vertex_colors<C: Into<Rgba>>(
        self,
        colors: impl IntoIterator<Item = C>,
    ) -> MStyled<Self> {
        self.mstyled().with_vertex_colors(colors)
    }

    /// Wrap this surface in [`MStyled`] with per-vertex colors mapped from each
    /// vertex's Z coordinate through a sorted colorscale.
    ///
    /// `colorscale` is a list of `(color, z_value)` pairs sorted by ascending `z_value`.
    /// The vertex color is linearly interpolated between adjacent entries.
    pub fn with_fill_by_z(self, colorscale: &[(AlphaColor<Srgb>, f64)]) -> MStyled<Self> {
        let colors: PointVec<Rgba> = self
            .vertices
            .iter()
            .map(|p| Rgba::from(colorscale_lookup(colorscale, p.z)))
            .collect();
        MStyled::with_style(
            self,
            MStyle {
                colors,
                ..MStyle::default()
            },
        )
    }

    /// Update per-vertex normals to smooth shading. Returns `self` for chaining.
    pub fn with_smooth_normals(mut self) -> Self {
        self.update_smooth_normals();
        self
    }

    /// Update per-vertex normals to smooth shading.
    pub fn update_smooth_normals(&mut self) -> &mut Self {
        self.vertex_normals = compute_smooth_normals(&self.vertices, &self.triangle_indices);
        self
    }
}

impl MStyled<Surface> {
    /// Set per-vertex colors by mapping each vertex's Z coordinate through a colorscale.
    pub fn with_fill_by_z(mut self, colorscale: &[(AlphaColor<Srgb>, f64)]) -> Self {
        self.style.colors = self
            .inner
            .vertices
            .iter()
            .map(|p| Rgba::from(colorscale_lookup(colorscale, p.z)))
            .collect();
        self
    }

    /// Update the wrapped surface's per-vertex normals to smooth shading.
    pub fn with_smooth_normals(mut self) -> Self {
        self.inner.update_smooth_normals();
        self
    }
}

impl Aabb for Surface {
    fn aabb(&self) -> Option<[DVec3; 2]> {
        self.vertices.as_slice().aabb()
    }
}

impl Interpolatable for Surface {
    fn lerp(&self, target: &Self, t: f64) -> Self {
        Self {
            vertices: self.vertices.lerp(&target.vertices, t),
            // TODO: better interpolation
            triangle_indices: if t < 0.5 {
                self.triangle_indices.clone()
            } else {
                target.triangle_indices.clone()
            },
            resolution: if t < 0.5 {
                self.resolution
            } else {
                target.resolution
            },
            vertex_normals: self.vertex_normals.lerp(&target.vertex_normals, t),
        }
    }
}

impl Alignable for Surface {
    fn is_aligned(&self, other: &Self) -> bool {
        self.vertices.len() == other.vertices.len()
            && self.vertex_normals.len() == other.vertex_normals.len()
    }

    fn align_with(&mut self, other: &mut Self) {
        let vertex_len = self.vertices.len().max(other.vertices.len());
        self.vertices.resize_with_last(vertex_len);
        other.vertices.resize_with_last(vertex_len);
        let normal_len = self.vertex_normals.len().max(other.vertex_normals.len());
        self.vertex_normals.resize_with_last(normal_len);
        other.vertex_normals.resize_with_last(normal_len);
    }
}

impl From<Surface> for Mesh {
    fn from(value: Surface) -> Self {
        let (nu, nv) = value.resolution;
        let mut vertex_uvs = Vec::with_capacity(value.vertices.len());
        if nu >= 2 && nv >= 2 && (nu as usize) * (nv as usize) == value.vertices.len() {
            for i in 0..nu {
                let u = i as f64 / (nu - 1) as f64;
                for j in 0..nv {
                    let v = j as f64 / (nv - 1) as f64;
                    vertex_uvs.push(DVec2::new(u, v));
                }
            }
        } else {
            vertex_uvs.resize(value.vertices.len(), DVec2::ZERO);
        }
        Mesh {
            points: value.vertices.into(),
            triangle_indices: value.triangle_indices,
            vertex_normals: value.vertex_normals.into(),
            vertex_uvs: vertex_uvs.into(),
        }
    }
}

impl From<Surface> for MeshItem {
    fn from(value: Surface) -> Self {
        MeshItem::new(Mesh::from(value))
    }
}

impl From<MStyled<Surface>> for MeshItem {
    fn from(value: MStyled<Surface>) -> Self {
        value.into_mesh_item()
    }
}

impl Lower for Surface {
    fn lower(self, ctx: &mut LowerContext<'_>) {
        Mesh::from(self).lower(ctx);
    }
}

impl<G: Into<ranim_core::glam::DAffine3>> ApplyTransform<G> for Surface {
    fn apply(&mut self, transform: G) -> &mut Self {
        let transform = transform.into();
        self.vertices.apply(transform);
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

#[cfg(test)]
mod tests {
    use super::*;
    use ranim_core::glam::dvec3;

    #[test]
    fn test_flat_surface() {
        let surface =
            Surface::from_uv_func(|u, v| dvec3(u, v, 0.0), (0.0, 1.0), (0.0, 1.0), (3, 3));
        assert_eq!(surface.vertices.len(), 9);
        assert_eq!(surface.triangle_indices.len(), 24);
        let mesh = Mesh::from(surface.clone());
        assert_eq!(mesh.points.len(), surface.vertices.len());
        assert_eq!(mesh.triangle_indices, surface.triangle_indices);

        // Check corners
        assert_eq!(surface.vertices[0], dvec3(0.0, 0.0, 0.0));
        assert_eq!(surface.vertices[2], dvec3(0.0, 1.0, 0.0));
        assert_eq!(surface.vertices[6], dvec3(1.0, 0.0, 0.0));
        assert_eq!(surface.vertices[8], dvec3(1.0, 1.0, 0.0));
        assert_eq!(mesh.vertex_uvs[0], DVec2::new(0.0, 0.0));
        assert_eq!(mesh.vertex_uvs[2], DVec2::new(0.0, 1.0));
        assert_eq!(mesh.vertex_uvs[6], DVec2::new(1.0, 0.0));
        assert_eq!(mesh.vertex_uvs[8], DVec2::new(1.0, 1.0));
    }

    #[test]
    fn test_surface_interpolation() {
        let a = Surface::from_uv_func(|u, v| dvec3(u, v, 0.0), (0.0, 1.0), (0.0, 1.0), (2, 2));
        let b = Surface::from_uv_func(|u, v| dvec3(u, v, 1.0), (0.0, 1.0), (0.0, 1.0), (2, 2));
        let mid = a.lerp(&b, 0.5);
        for p in &mid.vertices {
            assert!((p.z - 0.5).abs() < 1e-10);
        }
    }
}
