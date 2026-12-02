//! Surface — a parametric surface mesh item.

#[cfg(feature = "render")]
use ranim_render::extract::{Extract, ExtractContext};

use ranim_core::{
    color::{self, AlphaColor, Srgb},
    components::rgba::Rgba,
    glam::{DVec2, DVec3},
    traits::{ApplyTransform, FillColor, Interpolatable, Opacity},
};

use crate::mesh::MeshItem;

use super::{compute_smooth_normals, generate_grid_indices};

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

/// A parametric surface defined by pre-generated mesh data.
///
/// Vertices are stored in row-major order: `points[i * nv + j]` where
/// `i` is the u-index and `j` is the v-index.
///
/// By default, vertex normals are all-zero, which causes flat shading.
/// To enable smooth shading, call [`Self::with_smooth_normals`] or [`Self::update_smooth_normals`] to update the normals.
///
/// The vertices are expressed in the surface's local space. To place or animate
/// the surface with an external transform, wrap it in
/// [`ranim_core::transformed::Transformed`], commonly storing
/// [`ranim_core::glam::DAffine3`] as the transform representation.
#[derive(Debug, Clone, PartialEq)]
pub struct Surface {
    /// Vertices — `nu * nv` points in row-major order (local space).
    pub vertices: Vec<DVec3>,
    /// Per-vertex colors.
    pub vertex_colors: Vec<AlphaColor<Srgb>>,
    /// Per-vertex normals for smooth shading. All-zero → flat shading.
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

        let vertex_colors = vec![color::palette::css::BLUE.with_alpha(1.0); points.len()];
        let vertex_normals = vec![DVec3::ZERO; points.len()];
        Self {
            vertices: points,
            triangle_indices,
            resolution,
            vertex_colors,
            vertex_normals,
        }
    }

    /// Set per-vertex colors. Returns `self` for chaining.
    pub fn with_vertex_colors(mut self, colors: Vec<AlphaColor<Srgb>>) -> Self {
        self.vertex_colors = colors;
        self
    }

    /// Set per-vertex colors by mapping the Z coordinate of each vertex through a colorscale.
    ///
    /// `colorscale` is a list of `(color, z_value)` pairs sorted by ascending `z_value`.
    /// The vertex color is linearly interpolated between adjacent entries.
    pub fn with_fill_by_z(mut self, colorscale: &[(AlphaColor<Srgb>, f64)]) -> Self {
        let colors = self
            .vertices
            .iter()
            .map(|p| colorscale_lookup(colorscale, p.z))
            .collect();
        self.vertex_colors = colors;
        self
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
            vertex_colors: self.vertex_colors.lerp(&target.vertex_colors, t),
            vertex_normals: self.vertex_normals.lerp(&target.vertex_normals, t),
        }
    }
}

impl FillColor for Surface {
    fn fill_color(&self) -> AlphaColor<Srgb> {
        // TODO: make it better
        let Rgba(rgba) = self
            .vertex_colors
            .first()
            .cloned()
            .map(Rgba::from)
            .unwrap_or_default();
        AlphaColor::new([rgba.x, rgba.y, rgba.z, rgba.w])
    }

    fn set_fill_color(&mut self, color: AlphaColor<Srgb>) -> &mut Self {
        self.vertex_colors.fill(color);
        self
    }

    fn set_fill_opacity(&mut self, opacity: f32) -> &mut Self {
        self.vertex_colors
            .iter_mut()
            .for_each(|x| *x = x.with_alpha(opacity));
        self
    }
}

impl Opacity for Surface {
    fn set_opacity(&mut self, opacity: f32) -> &mut Self {
        self.set_fill_opacity(opacity)
    }
}

impl From<Surface> for MeshItem {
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
        MeshItem {
            points: value.vertices.into(),
            triangle_indices: value.triangle_indices,
            vertex_colors: value
                .vertex_colors
                .into_iter()
                .map(Rgba::from)
                .collect::<Vec<_>>()
                .into(),
            vertex_normals: value.vertex_normals.into(),
            vertex_uvs: vertex_uvs.into(),
        }
    }
}

#[cfg(feature = "render")]
impl Extract for Surface {
    fn extract(&self, ctx: &mut ExtractContext<'_>) {
        MeshItem::from(self.clone()).extract(ctx);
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
        let mesh = MeshItem::from(surface.clone());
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
        // z should be 0.5 for all points
        for p in &mid.vertices {
            assert!((p.z - 0.5).abs() < 1e-10);
        }
    }
}
