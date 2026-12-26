//! Mesh-based items (`Mesh`, `MStyle`, `MStyled`, `Sphere`, `Surface`, etc.).

use ranim_core::glam::DVec3;

/// glTF scene-graph import (opt-in via the `gltf` feature).
#[cfg(feature = "gltf")]
pub mod gltf;
mod mesh_data;
mod mstyle;
/// Render-world components and GPU implementation.
#[cfg(feature = "render")]
pub mod render;
mod sphere;
mod surface;

pub use mesh_data::Mesh;
pub use mstyle::{MStyle, MStyled, MStyledExt, MeshItem};
pub use sphere::*;
pub use surface::*;

/// Installs mesh-item extraction, GPU preparation, and rendering.
///
/// Registers [`Mesh`] and [`MStyle`] extraction plugins, merged GPU buffer
/// preparation, and depth/color render passes.
#[cfg(feature = "render")]
pub struct MeshItemPlugin;

#[cfg(feature = "render")]
impl bevy_app::Plugin for MeshItemPlugin {
    fn build(&self, app: &mut bevy_app::App) {
        render::install(app);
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
        color::{palette::css, palettes::manim},
        components::rgba::Rgba,
        frame::EvaluatedFrame,
        glam::{DAffine3, DVec3, dvec3},
        lower::{Lower, LowerContext, WorldTransform},
        traits::{Alignable, Empty, Interpolatable, Rigid},
        transformed::TransformedExt,
    };

    #[test]
    fn generate_grid_indices_follows_quad_layout() {
        let indices = generate_grid_indices(2, 2);
        assert_eq!(indices, vec![0, 2, 1, 1, 2, 3]);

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
        let original = long.inner.points.clone();
        assert!(!short.is_aligned(&long));
        short.align_with(&mut long);
        assert!(short.is_aligned(&long));
        assert_eq!(
            short.inner.points.as_slice(),
            &[DVec3::ZERO, DVec3::ZERO, DVec3::X, DVec3::X]
        );
        assert!(short.style.colors.is_uniform());
        assert!(!short.style.colors.0.spilled());
        assert_eq!(short.inner.vertex_normals.len(), 4);
        assert_eq!(long.inner.points, original);
    }

    #[test]
    fn test_mesh_item_interpolate() {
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

        mesh1.align_with(&mut mesh2);
        let interpolated = mesh1.lerp(&mesh2, 0.5);

        assert_eq!(interpolated.inner.points[0], DVec3::new(1.0, 0.0, 0.0));
        assert_eq!(interpolated.inner.points[1], DVec3::new(2.0, 0.0, 0.0));
        assert_eq!(interpolated.inner.triangle_indices, vec![0, 1, 3]);
        assert!(interpolated.style.colors.is_uniform());
        assert!(!interpolated.style.colors.0.spilled());
    }

    #[test]
    fn mesh_item_empty_and_bounds() {
        let mesh = MeshItem::empty();
        assert_eq!(mesh.inner.points.len(), 0);
        assert_eq!(mesh.inner.triangle_indices.len(), 0);
        assert_eq!(mesh.inner.vertex_normals.len(), 0);
        assert_eq!(mesh.aabb(), None);

        let mesh = MeshItem::from_indexed_vertices(
            vec![
                DVec3::new(-1.0, -1.0, -1.0),
                DVec3::new(1.0, -1.0, -1.0),
                DVec3::new(1.0, 1.0, -1.0),
                DVec3::new(-1.0, 1.0, 1.0),
            ],
            vec![0, 1, 2],
        );
        let [min, max] = mesh.aabb().unwrap();
        assert_eq!(min, DVec3::splat(-1.0));
        assert_eq!(max, DVec3::splat(1.0));
    }

    #[test]
    fn bare_sphere_lowers_only_mesh_without_mstyle() {
        let mut frame = EvaluatedFrame::new();
        Sphere::new(1.0)
            .with_resolution((4, 4))
            .lower(&mut LowerContext::new(&mut frame, 0, 0));

        assert_eq!(frame.column::<Mesh>().len(), 1);
        assert!(frame.column::<MStyle>().is_empty());
        assert_eq!(
            frame.column::<Mesh>()[0].1,
            Mesh::from(Sphere::new(1.0).with_resolution((4, 4)))
        );
    }

    #[test]
    fn mstyled_sphere_emits_paired_mesh_and_mstyle_and_supports_container_override() {
        let outer_style = MStyle::new().with_color(manim::BLUE_C);
        let inner_style = MStyle::new().with_color(manim::RED_C);

        // Single MStyled<Sphere> emits paired (Mesh, MStyle) at same FrameItemId.
        let mut frame = EvaluatedFrame::new();
        Sphere::new(1.0)
            .with_resolution((4, 4))
            .with_mstyle(outer_style.clone())
            .lower(&mut LowerContext::new(&mut frame, 3, 7));
        assert_eq!(frame.column::<Mesh>().len(), 1);
        assert_eq!(frame.column::<MStyle>().len(), 1);
        assert_eq!(frame.column::<Mesh>()[0].0, (3, 7));
        assert_eq!(frame.column::<MStyle>()[0].0, (3, 7));
        assert_eq!(frame.column::<MStyle>()[0].1, outer_style);

        // Container propagation: MStyled<Vec<Sphere>> forwards MStyle to both leaves.
        let mut frame = EvaluatedFrame::new();
        vec![
            Sphere::new(1.0).with_resolution((4, 4)),
            Sphere::new(2.0).with_resolution((4, 4)),
        ]
        .with_mstyle(outer_style.clone())
        .lower(&mut LowerContext::new(&mut frame, 0, 0));
        assert_eq!(frame.column::<Mesh>().len(), 2);
        assert_eq!(frame.column::<MStyle>().len(), 2);
        assert_eq!(frame.column::<MStyle>()[0].1, outer_style);
        assert_eq!(frame.column::<MStyle>()[1].1, outer_style);

        // Inner MStyled replaces outer MStyle wholly (Option A) and restores outer for sibling.
        let mut frame = EvaluatedFrame::new();
        (
            Sphere::new(1.0)
                .with_resolution((4, 4))
                .with_mstyle(inner_style.clone()),
            Sphere::new(2.0).with_resolution((4, 4)),
        )
            .with_mstyle(outer_style.clone())
            .lower(&mut LowerContext::new(&mut frame, 1, 0));
        let meshes = frame.column::<Mesh>();
        let styles = frame.column::<MStyle>();
        assert_eq!(meshes.len(), 2);
        assert_eq!(styles.len(), 2);
        assert_eq!(styles[0].0, meshes[0].0);
        assert_eq!(styles[0].1, inner_style);
        assert_eq!(styles[1].0, meshes[1].0);
        assert_eq!(styles[1].1, outer_style);
    }

    #[test]
    fn transformed_and_mstyled_nesting_order_is_equivalent() {
        let rigid = Rigid::from_translation(dvec3(1.0, -2.0, 3.0));
        let style = MStyle::new().with_color(manim::GREEN_C);

        let mut frame_a = EvaluatedFrame::new();
        Sphere::new(1.0)
            .with_resolution((4, 4))
            .with_mstyle(style.clone())
            .transformed(rigid)
            .lower(&mut LowerContext::new(&mut frame_a, 0, 0));

        let mut frame_b = EvaluatedFrame::new();
        Sphere::new(1.0)
            .with_resolution((4, 4))
            .transformed(rigid)
            .with_mstyle(style)
            .lower(&mut LowerContext::new(&mut frame_b, 0, 0));

        assert_eq!(frame_a.column::<Mesh>(), frame_b.column::<Mesh>());
        assert_eq!(frame_a.column::<MStyle>(), frame_b.column::<MStyle>());
        assert_eq!(
            frame_a.column::<WorldTransform>(),
            frame_b.column::<WorldTransform>()
        );
        assert_eq!(
            frame_a.column::<WorldTransform>()[0].1.0,
            DAffine3::from(rigid)
        );
    }

    #[test]
    fn surface_with_fill_by_z_expands_per_vertex_colors() {
        let colorscale = [(css::BLUE, 0.0), (css::RED, 1.0)];
        let styled = Surface::from_uv_func(|u, v| dvec3(u, v, u), (0.0, 1.0), (0.0, 1.0), (3, 2))
            .with_smooth_normals()
            .with_fill_by_z(&colorscale);

        assert!(!styled.style.colors.is_uniform());
        let expanded = styled
            .style
            .colors
            .expand_to_len(styled.inner.vertices.len());
        assert_eq!(expanded.len(), 6);
        assert_eq!(expanded[0], Rgba::from(css::BLUE));
        assert_eq!(expanded[5], Rgba::from(css::RED));

        let mut frame = EvaluatedFrame::new();
        styled.lower(&mut LowerContext::new(&mut frame, 0, 0));
        assert_eq!(frame.column::<Mesh>().len(), 1);
        assert_eq!(frame.column::<MStyle>().len(), 1);
        assert_eq!(frame.column::<Mesh>()[0].1.points.len(), 6);
        assert_eq!(
            frame.column::<MStyle>()[0].1.colors.expand_to_len(6),
            expanded
        );
    }

    #[test]
    fn mstyle_flat_shading_builders_lerp_and_scope_override() {
        // Default is false.
        assert!(!MStyle::default().flat_shading);
        assert!(!MStyle::new().flat_shading);
        assert!(!MeshItem::empty().style.flat_shading);

        // Builder & setter on MStyle and MStyled.
        let mut style = MStyle::new().with_flat_shading(true);
        assert!(style.flat_shading);
        style.set_flat_shading(false);
        assert!(!style.flat_shading);

        let mut styled = Sphere::unit().mstyled().with_flat_shading(true);
        assert!(styled.style.flat_shading);
        styled.set_flat_shading(false);
        assert!(!styled.style.flat_shading);

        // Lerp steps at t = 0.5 (same contract as VStyle::fill_rule).
        let smooth_style = MStyle::new().with_flat_shading(false);
        let flat_style = MStyle::new().with_flat_shading(true);
        assert!(!smooth_style.lerp(&flat_style, 0.0).flat_shading);
        assert!(!smooth_style.lerp(&flat_style, 0.49).flat_shading);
        assert!(smooth_style.lerp(&flat_style, 0.5).flat_shading);
        assert!(smooth_style.lerp(&flat_style, 1.0).flat_shading);

        // LowerScope override and sibling restore.
        let outer = MStyle::new()
            .with_color(manim::BLUE_C)
            .with_flat_shading(true);
        let inner = MStyle::new()
            .with_color(manim::RED_C)
            .with_flat_shading(false);

        let mut frame = EvaluatedFrame::new();
        (
            Sphere::unit()
                .with_resolution((4, 4))
                .with_mstyle(inner.clone()),
            Sphere::unit().with_resolution((4, 4)),
        )
            .with_mstyle(outer.clone())
            .lower(&mut LowerContext::new(&mut frame, 0, 0));

        let styles = frame.column::<MStyle>();
        assert_eq!(styles.len(), 2);
        assert!(!styles[0].1.flat_shading);
        assert!(styles[1].1.flat_shading);
        assert_eq!(styles[0].1, inner);
        assert_eq!(styles[1].1, outer);
    }

    #[test]
    fn mesh_and_mesh_item_smooth_normals_helpers() {
        let points = vec![
            dvec3(0.0, 0.0, 0.0),
            dvec3(1.0, 0.0, 0.0),
            dvec3(0.0, 1.0, 0.0),
            dvec3(0.0, 0.0, 1.0),
        ];
        let indices = vec![0, 2, 1, 0, 1, 3, 1, 2, 3, 2, 0, 3];
        let expected = compute_smooth_normals(&points, &indices);

        let mesh =
            Mesh::from_indexed_vertices(points.clone(), indices.clone()).with_smooth_normals();
        assert_eq!(mesh.vertex_normals.as_slice(), expected.as_slice());
        assert!(
            mesh.vertex_normals
                .iter()
                .all(|n| (n.length() - 1.0).abs() < 1e-12)
        );

        let mut mesh_mut = Mesh::from_indexed_vertices(points.clone(), indices.clone());
        mesh_mut.update_smooth_normals();
        assert_eq!(mesh_mut.vertex_normals.as_slice(), expected.as_slice());

        let item =
            MeshItem::from_indexed_vertices(points.clone(), indices.clone()).with_smooth_normals();
        assert_eq!(item.inner.vertex_normals.as_slice(), expected.as_slice());

        let mut item_mut = MeshItem::from_indexed_vertices(points, indices);
        item_mut.update_smooth_normals();
        assert_eq!(
            item_mut.inner.vertex_normals.as_slice(),
            expected.as_slice()
        );
    }
}
