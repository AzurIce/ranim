//! Procedural 3D sunlit garden backdrop and botanical foliage clusters.
//!
//! Produces lightweight batched [`MeshItem`]s with smooth vertex normals and
//! organic chlorophyll color gradients so the frosted glass example needs no
//! external asset files.

use ranim::{
    core::{
        color::{AlphaColor, Srgb},
        components::{PointVec, rgba::Rgba},
        glam::{DQuat, DVec2, DVec3, dvec2, dvec3},
    },
    items::mesh::{MStyledExt, Mesh, MeshItem},
};

fn rgba(r: f32, g: f32, b: f32, a: f32) -> Rgba {
    Rgba::from(AlphaColor::<Srgb>::new([r, g, b, a]))
}

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed ^ 0x9e37_79b9_7f4a_7c15)
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn f64(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / ((1u64 << 53) as f64)
    }

    fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.f64()
    }
}

struct MeshBuilder {
    points: Vec<DVec3>,
    indices: Vec<u32>,
    colors: Vec<Rgba>,
    normals: Vec<DVec3>,
    uvs: Vec<DVec2>,
}

impl MeshBuilder {
    fn new() -> Self {
        Self {
            points: Vec::new(),
            indices: Vec::new(),
            colors: Vec::new(),
            normals: Vec::new(),
            uvs: Vec::new(),
        }
    }

    /// Append a smooth curved botanical leaf (ovate/lanceolate silhouette with
    /// organic arch, midrib crease, smooth normals, and base-to-tip gradient).
    #[allow(clippy::too_many_arguments)]
    fn push_leaf(
        &mut self,
        origin: DVec3,
        rot: DQuat,
        length: f64,
        width: f64,
        arch: f64,
        fold: f64,
        color_base: [f32; 3],
        color_tip: [f32; 3],
    ) {
        let nu: usize = 9;
        let nv: usize = 7;
        let base_idx = self.points.len() as u32;

        let mut local_pos = vec![DVec3::ZERO; nu * nv];
        for iu in 0..nu {
            let u = iu as f64 / (nu - 1) as f64;
            let profile = (u * std::f64::consts::PI).sin().powf(0.72) * (1.0 - 0.16 * u);
            let half_w = width * 0.5 * profile;
            let z_arch = -arch * (u * u - 0.35 * u);
            for iv in 0..nv {
                let v = iv as f64 / (nv - 1) as f64;
                let s = v * 2.0 - 1.0;
                let x = s * half_w;
                let y = u * length;
                let z = z_arch + fold * s.abs() * profile;
                local_pos[iu * nv + iv] = dvec3(x, y, z);
            }
        }

        for iu in 0..nu {
            let u = iu as f64 / (nu - 1) as f64;
            let iu0 = iu.saturating_sub(1);
            let iu1 = (iu + 1).min(nu - 1);
            let t = u as f32;
            let cr = color_base[0] + (color_tip[0] - color_base[0]) * t;
            let cg = color_base[1] + (color_tip[1] - color_base[1]) * t;
            let cb = color_base[2] + (color_tip[2] - color_base[2]) * t;

            for iv in 0..nv {
                let v = iv as f64 / (nv - 1) as f64;
                let iv0 = iv.saturating_sub(1);
                let iv1 = (iv + 1).min(nv - 1);

                let du = local_pos[iu1 * nv + iv] - local_pos[iu0 * nv + iv];
                let dv = local_pos[iu * nv + iv1] - local_pos[iu * nv + iv0];
                let n_local = dv.cross(du).normalize_or_zero();
                let n_local = if n_local.length_squared() < 1e-6 {
                    DVec3::Z
                } else {
                    n_local
                };

                let p_world = origin + rot * local_pos[iu * nv + iv];
                let n_world = (rot * n_local).normalize();
                let midrib = 1.0 - 0.12 * (1.0 - (v * 2.0 - 1.0).abs() as f32).powi(4);

                self.points.push(p_world);
                self.normals.push(n_world);
                self.colors
                    .push(rgba(cr * midrib, cg * midrib, cb * midrib, 1.0));
                self.uvs.push(dvec2(u, v));
            }
        }

        for iu in 0..(nu - 1) {
            for iv in 0..(nv - 1) {
                let a = base_idx + (iu * nv + iv) as u32;
                let b = base_idx + (iu * nv + iv + 1) as u32;
                let c = base_idx + ((iu + 1) * nv + iv) as u32;
                let d = base_idx + ((iu + 1) * nv + iv + 1) as u32;
                self.indices.extend_from_slice(&[a, b, d, a, d, c]);
            }
        }
    }

    /// Append a slender tapered twig connecting a branch of leaves.
    fn push_stem(&mut self, p0: DVec3, p1: DVec3, radius: f64, color: [f32; 3]) {
        let dir = (p1 - p0).normalize_or_zero();
        if dir.length_squared() < 1e-6 {
            return;
        }
        let up = if dir.y.abs() < 0.9 {
            DVec3::Y
        } else {
            DVec3::X
        };
        let side = dir.cross(up).normalize();
        let fwd = side.cross(dir).normalize();
        let segs = 5usize;
        let base_idx = self.points.len() as u32;
        let col = rgba(color[0], color[1], color[2], 1.0);

        for end in 0..2 {
            let center = if end == 0 { p0 } else { p1 };
            let r = if end == 0 { radius } else { radius * 0.45 };
            for s in 0..segs {
                let ang = (s as f64 / segs as f64) * std::f64::consts::TAU;
                let n = side * ang.cos() + fwd * ang.sin();
                self.points.push(center + n * r);
                self.normals.push(n);
                self.colors.push(col);
                self.uvs.push(dvec2(end as f64, s as f64 / segs as f64));
            }
        }
        for s in 0..segs {
            let s1 = (s + 1) % segs;
            let a = base_idx + s as u32;
            let b = base_idx + s1 as u32;
            let c = base_idx + (segs + s) as u32;
            let d = base_idx + (segs + s1) as u32;
            self.indices.extend_from_slice(&[a, b, d, a, d, c]);
        }
    }

    fn build(self) -> MeshItem {
        Mesh {
            points: PointVec::from(self.points),
            triangle_indices: self.indices,
            vertex_normals: PointVec::from(self.normals),
            vertex_uvs: PointVec::from(self.uvs),
        }
        .mstyled()
        .with_vertex_colors(self.colors)
    }
}

/// Build the luminous sunlit garden sky & dappled canopy backdrop at `z = -4.8`.
pub fn build_sunlit_backdrop() -> MeshItem {
    let mut b = MeshBuilder::new();
    let nx = 32usize;
    let ny = 20usize;
    let half_w = 7.8;
    let half_h = 4.6;
    let z = -4.8;

    for iy in 0..ny {
        let v = iy as f64 / (ny - 1) as f64;
        let y = (v * 2.0 - 1.0) * half_h;
        for ix in 0..nx {
            let u = ix as f64 / (nx - 1) as f64;
            let x = (u * 2.0 - 1.0) * half_w;

            // Pale neutral morning daylight opening in the upper-left, deep forest elsewhere.
            let sun_dx = u - 0.19;
            let sun_dy = v - 0.76;
            let sun_dist = (sun_dx * sun_dx * 1.25 + sun_dy * sun_dy * 1.55).sqrt();
            let sun_glow = (1.0 - (sun_dist / 0.72).clamp(0.0, 1.0)).powf(1.9);

            // Soft dappled canopy bokeh pockets
            let dapple = ((u * 8.1 + v * 3.4).sin() * (v * 6.8 - u * 4.7).cos() * 0.5 + 0.5)
                * (1.0 - u * 0.55);
            let b1 = (1.0
                - (((u - 0.28).powi(2) + (v - 0.28).powi(2)).sqrt() / 0.22).clamp(0.0, 1.0))
            .powf(2.0);
            let b2 = (1.0
                - (((u - 0.62).powi(2) + (v - 0.68).powi(2)).sqrt() / 0.24).clamp(0.0, 1.0))
            .powf(2.0);

            let r =
                (0.008 + 0.055 * dapple + 0.16 * b1 + 0.10 * b2 + 0.84 * sun_glow).clamp(0.0, 1.15);
            let g =
                (0.026 + 0.115 * dapple + 0.26 * b1 + 0.18 * b2 + 0.88 * sun_glow).clamp(0.0, 1.18);
            let bl =
                (0.010 + 0.025 * dapple + 0.06 * b1 + 0.04 * b2 + 0.74 * sun_glow).clamp(0.0, 1.05);

            b.points.push(dvec3(x, y, z));
            b.normals.push(DVec3::Z);
            b.colors.push(rgba(r as f32, g as f32, bl as f32, 1.0));
            b.uvs.push(dvec2(u, v));
        }
    }

    for iy in 0..(ny - 1) {
        for ix in 0..(nx - 1) {
            let a = (iy * nx + ix) as u32;
            let b_i = (iy * nx + ix + 1) as u32;
            let c = ((iy + 1) * nx + ix) as u32;
            let d = ((iy + 1) * nx + ix + 1) as u32;
            b.indices.extend_from_slice(&[a, b_i, d, a, d, c]);
        }
    }
    b.build()
}

/// Photographic garden foliage palette: deep velvety forest shadows, lush
/// emerald midtones, and selective golden sunlit leaf accents.
fn leaf_palette(rng: &mut Rng, backlit_bias: f64) -> ([f32; 3], [f32; 3]) {
    let pick = rng.f64() + backlit_bias;
    if pick < 0.34 {
        ([0.026, 0.098, 0.028], [0.058, 0.185, 0.042])
    } else if pick < 0.70 {
        ([0.045, 0.19, 0.028], [0.13, 0.39, 0.055])
    } else if pick < 0.90 {
        ([0.16, 0.38, 0.045], [0.42, 0.64, 0.10])
    } else {
        ([0.48, 0.58, 0.09], [0.86, 0.84, 0.22])
    }
}

/// Build a lush leafy botanical branch cluster anchored around `center`.
pub fn build_foliage_cluster(
    seed: u64,
    center: DVec3,
    spread: DVec3,
    leaf_count: usize,
    size_range: (f64, f64),
    backlit_bias: f64,
) -> MeshItem {
    let mut rng = Rng::new(seed);
    let mut b = MeshBuilder::new();

    let stem_count = (leaf_count / 7).clamp(2, 5);
    let mut twigs = Vec::with_capacity(stem_count);
    for _ in 0..stem_count {
        let p0 = center
            + dvec3(
                rng.range(-spread.x, spread.x) * 0.7,
                rng.range(-spread.y, spread.y) * 0.7,
                rng.range(-spread.z, spread.z) * 0.5,
            );
        let p1 = p0
            + dvec3(
                rng.range(-spread.x, spread.x) * 0.85,
                rng.range(-spread.y, spread.y) * 0.85,
                rng.range(-spread.z, spread.z) * 0.5,
            );
        b.push_stem(p0, p1, 0.016, [0.10, 0.19, 0.06]);
        twigs.push((p0, p1));
    }

    for i in 0..leaf_count {
        let (p0, p1) = twigs[i % twigs.len()];
        let t = rng.range(0.05, 1.0);
        let anchor = p0.lerp(p1, t)
            + dvec3(
                rng.range(-0.14, 0.14),
                rng.range(-0.14, 0.14),
                rng.range(-spread.z * 0.35, spread.z * 0.35),
            );
        let yaw = rng.range(-0.65, 0.65);
        let pitch = rng.range(-0.55, 0.55);
        let roll = rng.range(-std::f64::consts::PI, std::f64::consts::PI);
        let rot = DQuat::from_euler(ranim::glam::EulerRot::ZXY, roll, pitch, yaw);

        let length = rng.range(size_range.0, size_range.1);
        let width = length * rng.range(0.46, 0.68);
        let arch = length * rng.range(0.10, 0.24);
        let fold = width * rng.range(0.06, 0.16);
        let (c0, c1) = leaf_palette(&mut rng, backlit_bias);
        b.push_leaf(anchor, rot, length, width, arch, fold, c0, c1);
    }

    b.build()
}
