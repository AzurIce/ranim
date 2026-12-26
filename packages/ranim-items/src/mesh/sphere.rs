//! Sphere — a pure spherical mesh geometry primitive.

use std::f64::consts::{PI, TAU};

use ranim_core::{
    anchor::Aabb,
    glam::DVec3,
    lower::{Lower, LowerContext},
    traits::{Alignable, Interpolatable},
};

use super::{MStyled, Mesh, MeshItem, Surface, generate_grid_indices};

/// A sphere primitive centered at the origin.
#[derive(Debug, Clone, PartialEq)]
pub struct Sphere {
    /// Sphere radius.
    pub radius: f64,
    /// UV mesh resolution `(u, v)`.
    pub resolution: (u32, u32),
}

impl Sphere {
    /// Creates a sphere centered at the origin.
    pub fn new(radius: f64) -> Self {
        Self {
            radius,
            resolution: (101, 51),
        }
    }

    /// Creates a unit sphere.
    pub fn unit() -> Self {
        Self::new(1.0)
    }

    /// Sets the UV mesh resolution.
    pub fn with_resolution(mut self, resolution: (u32, u32)) -> Self {
        self.resolution = resolution;
        self
    }

    /// Returns a point at spherical UV coordinates and radius `r`.
    pub fn points_uv_func(u: f64, v: f64, r: f64) -> DVec3 {
        Self::normals_uv_func(u, v) * r
    }

    /// Returns the unit normal at spherical UV coordinates.
    pub fn normals_uv_func(u: f64, v: f64) -> DVec3 {
        DVec3::new(u.cos() * v.sin(), u.sin() * v.sin(), -v.cos())
    }
}

impl From<Sphere> for Surface {
    fn from(value: Sphere) -> Self {
        let (nu, nv) = value.resolution;
        assert!(nu >= 2 && nv >= 2, "resolution must be >= (2, 2)");

        let len = (nu * nv) as usize;
        let mut vertices = Vec::with_capacity(len);
        let mut vertex_normals = Vec::with_capacity(len);
        for i in 0..nu {
            let u = TAU * (i as f64 / (nu - 1) as f64);
            for j in 0..nv {
                let v = PI * (j as f64 / (nv - 1) as f64);
                let normal = Sphere::normals_uv_func(u, v);
                vertices.push(normal * value.radius);
                vertex_normals.push(normal);
            }
        }

        Surface {
            vertices,
            vertex_normals,
            triangle_indices: generate_grid_indices(nu, nv),
            resolution: value.resolution,
        }
    }
}

impl From<Sphere> for Mesh {
    fn from(value: Sphere) -> Self {
        Surface::from(value).into()
    }
}

impl From<Sphere> for MeshItem {
    fn from(value: Sphere) -> Self {
        MeshItem::new(Mesh::from(value))
    }
}

impl From<MStyled<Sphere>> for MeshItem {
    fn from(value: MStyled<Sphere>) -> Self {
        value.into_mesh_item()
    }
}

impl Interpolatable for Sphere {
    fn lerp(&self, target: &Self, t: f64) -> Self {
        Self {
            radius: self.radius.lerp(&target.radius, t),
            resolution: if t < 0.5 {
                self.resolution
            } else {
                target.resolution
            },
        }
    }
}

impl Alignable for Sphere {
    fn is_aligned(&self, _other: &Self) -> bool {
        true
    }

    fn align_with(&mut self, _other: &mut Self) {}
}

impl Aabb for Sphere {
    fn aabb(&self) -> Option<[DVec3; 2]> {
        let r = DVec3::splat(self.radius);
        [-r, r].aabb()
    }
}

impl Lower for Sphere {
    fn lower(self, ctx: &mut LowerContext<'_>) {
        Mesh::from(self).lower(ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ranim_core::{glam::dvec3, prelude::TransformedExt, traits::Translation};

    #[test]
    fn sphere_surface_uses_canonical_local_vertices() {
        let surface = Surface::from(Sphere::new(1.0).with_resolution((5, 5)));
        assert_eq!(surface.vertices.len(), 25);
        assert_eq!(surface.resolution, (5, 5));
        assert!(surface.vertices[0].abs_diff_eq(Sphere::points_uv_func(0.0, 0.0, 1.0), 1e-10));
    }

    #[test]
    fn sphere_analytical_normals_cover_interior_seam_poles_and_outward_winding() {
        let (nu, nv) = (9u32, 7u32);
        let radius = 2.5;
        let sphere = Sphere::new(radius).with_resolution((nu, nv));
        let surface = Surface::from(sphere.clone());
        let mesh = Mesh::from(sphere);

        assert_eq!(surface.vertex_normals.len(), (nu * nv) as usize);
        assert_eq!(
            mesh.vertex_normals.as_slice(),
            surface.vertex_normals.as_slice()
        );

        // Every vertex has a unit-length outward analytical normal matching position/radius.
        for i in 0..nu {
            let u = TAU * (i as f64 / (nu - 1) as f64);
            for j in 0..nv {
                let v = PI * (j as f64 / (nv - 1) as f64);
                let idx = (i * nv + j) as usize;
                let n = surface.vertex_normals[idx];
                let expected = Sphere::normals_uv_func(u, v);
                assert!(
                    (n.length() - 1.0).abs() < 1e-12,
                    "non-unit normal at ({i}, {j})"
                );
                assert!(n.abs_diff_eq(expected, 1e-12));
                assert!(n.abs_diff_eq(surface.vertices[idx] / radius, 1e-12));
            }
        }

        // Longitude seam (u = 0 vs u = TAU) matches with no discontinuity.
        for j in 0..nv {
            let n_start = surface.vertex_normals[j as usize];
            let n_end = surface.vertex_normals[((nu - 1) * nv + j) as usize];
            assert!(n_start.abs_diff_eq(n_end, 1e-12));
        }

        // South pole (v = 0 -> -Z) and north pole (v = PI -> +Z) are exact outward unit normals.
        for i in 0..nu {
            let south = surface.vertex_normals[(i * nv) as usize];
            let north = surface.vertex_normals[(i * nv + nv - 1) as usize];
            assert!(south.abs_diff_eq(-DVec3::Z, 1e-12));
            assert!(north.abs_diff_eq(DVec3::Z, 1e-12));
        }

        // Every non-degenerate triangle's geometric winding agrees with outward analytical normals.
        let mut checked_tris = 0usize;
        for tri in surface.triangle_indices.as_chunks::<3>().0 {
            let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
            let face = (surface.vertices[i1] - surface.vertices[i0])
                .cross(surface.vertices[i2] - surface.vertices[i0]);
            if face.length_squared() < 1e-12 {
                continue;
            }
            let avg_n = surface.vertex_normals[i0]
                + surface.vertex_normals[i1]
                + surface.vertex_normals[i2];
            assert!(face.dot(avg_n) > 0.0, "inward triangle winding detected");
            checked_tris += 1;
        }
        assert!(checked_tris > 0);
    }

    #[test]
    fn sphere_aabb_tracks_placement() {
        let [min, max] = Sphere::new(1.0).aabb().unwrap();
        assert_eq!(min, dvec3(-1.0, -1.0, -1.0));
        assert_eq!(max, dvec3(1.0, 1.0, 1.0));

        let sphere = Sphere::new(1.0).transformed(Translation(dvec3(1.0, 2.0, 3.0)));
        let [min, max] = sphere.aabb().unwrap();
        assert_eq!(min, dvec3(0.0, 1.0, 2.0));
        assert_eq!(max, dvec3(2.0, 3.0, 4.0));
    }

    #[test]
    fn test_sphere_interpolation() {
        let mid = Sphere::new(1.0).lerp(&Sphere::new(3.0), 0.5);
        assert!((mid.radius - 2.0).abs() < 1e-10);
    }
}
