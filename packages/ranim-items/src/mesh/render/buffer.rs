use super::{RenderMStyle, RenderMesh};
use bytemuck::{Pod, Zeroable};
use ranim_core::components::rgba::Rgba;
use ranim_core::glam::{Vec2, Vec3};
use ranim_render::utils::{WgpuContext, WgpuVecBuffer};

/// Bitflag in [`MeshMeta::flags`] forcing per-triangle flat shading (ignoring vertex normals).
pub const MESH_FLAG_FLAT_SHADING: u32 = 1 << 0;

/// Per-mesh metadata stored in a GPU storage buffer, indexed by `mesh_id`.
#[repr(C)]
#[derive(Debug, Default, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct MeshMeta {
    /// Global scene order, consumed by the fragment depth-order bias.
    pub order: f32,
    /// Per-mesh rendering flags (bit 0 = [`MESH_FLAG_FLAT_SHADING`]).
    pub flags: u32,
}

impl MeshMeta {
    /// Encode per-mesh rendering flags into [`MeshMeta::flags`].
    pub const fn flags_for(flat_shading: bool) -> u32 {
        if flat_shading {
            MESH_FLAG_FLAT_SHADING
        } else {
            0
        }
    }
}

#[repr(C)]
#[derive(Debug, Default, Clone, Copy, Pod, Zeroable)]
pub struct MeshTransform {
    pub transform: [[f32; 4]; 4],
}

#[derive(bevy_ecs::prelude::Resource)]
pub struct MeshItemsBuffer {
    /// Per-vertex positions (vertex buffer)
    pub(crate) vertices_buffer: WgpuVecBuffer<Vec3>,
    /// Per-vertex mesh id (vertex buffer)
    pub(crate) mesh_ids_buffer: WgpuVecBuffer<u32>,
    /// Per-vertex colors (vertex buffer)
    pub(crate) vertex_colors_buffer: WgpuVecBuffer<Rgba>,
    /// Per-vertex normals (vertex buffer) — all-zero → flat shading fallback
    pub(crate) vertex_normals_buffer: WgpuVecBuffer<Vec3>,
    /// Per-vertex UVs (vertex buffer)
    pub(crate) vertex_uvs_buffer: WgpuVecBuffer<Vec2>,
    /// Merged triangle indices (index buffer)
    pub(crate) indices_buffer: WgpuVecBuffer<u32>,

    /// Per-mesh transform matrices (storage buffer, indexed by mesh_id)
    pub(crate) transforms_buffer: WgpuVecBuffer<MeshTransform>,
    /// Per-mesh metadata (storage buffer, indexed by mesh_id):
    /// global scene order for fragment depth-order bias and shading flags.
    pub(crate) mesh_metas_buffer: WgpuVecBuffer<MeshMeta>,

    pub(crate) item_count: u32,
    pub(crate) total_vertices: u32,
    pub(crate) total_indices: u32,

    pub(crate) render_bind_group: Option<wgpu::BindGroup>,
}

impl MeshItemsBuffer {
    pub fn new(ctx: &WgpuContext) -> Self {
        let vertex_usage = wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST;
        let index_usage = wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST;
        let storage_ro = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST;

        Self {
            vertices_buffer: WgpuVecBuffer::new(ctx, Some("MeshVertices"), vertex_usage, 1),
            mesh_ids_buffer: WgpuVecBuffer::new(ctx, Some("MeshIds"), vertex_usage, 1),
            vertex_colors_buffer: WgpuVecBuffer::new(
                ctx,
                Some("MeshVertexColors"),
                vertex_usage,
                1,
            ),
            vertex_normals_buffer: WgpuVecBuffer::new(
                ctx,
                Some("MeshVertexNormals"),
                vertex_usage,
                1,
            ),
            vertex_uvs_buffer: WgpuVecBuffer::new(ctx, Some("MeshVertexUvs"), vertex_usage, 1),
            indices_buffer: WgpuVecBuffer::new(ctx, Some("MeshIndices"), index_usage, 1),
            transforms_buffer: WgpuVecBuffer::new(ctx, Some("MeshTransforms"), storage_ro, 1),
            mesh_metas_buffer: WgpuVecBuffer::new(ctx, Some("MeshMetas"), storage_ro, 1),
            item_count: 0,
            total_vertices: 0,
            total_indices: 0,
            render_bind_group: None,
        }
    }

    pub fn update<'a, I>(&mut self, ctx: &WgpuContext, mesh_items: I)
    where
        I: IntoIterator<
            Item = (
                f32,
                &'a RenderMesh,
                &'a RenderMStyle,
                ranim_core::glam::Mat4,
            ),
        >,
        I::IntoIter: ExactSizeIterator + Clone,
    {
        let mesh_items = mesh_items.into_iter();
        if mesh_items.len() == 0 {
            self.item_count = 0;
            self.total_vertices = 0;
            self.total_indices = 0;
            return;
        }

        let item_count = mesh_items.len();
        let total_vertices: usize = mesh_items.clone().map(|(_, m, _, _)| m.points.len()).sum();
        let total_indices: usize = mesh_items
            .clone()
            .map(|(_, m, _, _)| m.triangle_indices.len())
            .sum();

        let mut transforms = Vec::with_capacity(item_count);
        let mut mesh_metas = Vec::with_capacity(item_count);
        let mut all_vertices = Vec::with_capacity(total_vertices);
        let mut all_mesh_ids = Vec::with_capacity(total_vertices);
        let mut all_vertex_colors = Vec::with_capacity(total_vertices);
        let mut all_vertex_normals = Vec::with_capacity(total_vertices);
        let mut all_vertex_uvs = Vec::with_capacity(total_vertices);
        let mut all_indices = Vec::with_capacity(total_indices);

        let mut vertex_offset: u32 = 0;

        for (mesh_idx, (order, mesh, style, transform)) in mesh_items.enumerate() {
            let vc = mesh.points.len() as u32;

            transforms.push(MeshTransform {
                transform: transform.to_cols_array_2d(),
            });
            mesh_metas.push(MeshMeta {
                order,
                flags: MeshMeta::flags_for(style.flat_shading),
            });

            all_vertices.extend_from_slice(&mesh.points);
            all_mesh_ids.extend(std::iter::repeat_n(mesh_idx as u32, vc as usize));
            style
                .colors
                .write_to_vec(vc as usize, &mut all_vertex_colors);

            // Pad normals with zero if shorter than points (flat shading fallback)
            let normals = &mesh.vertex_normals;
            let normals_len = normals.len();
            if normals_len >= vc as usize {
                all_vertex_normals.extend_from_slice(&normals[..vc as usize]);
            } else {
                all_vertex_normals.extend_from_slice(normals);
                all_vertex_normals
                    .extend(std::iter::repeat_n(Vec3::ZERO, vc as usize - normals_len));
            }

            // Pad UVs with zero if shorter than points
            let uvs = &mesh.vertex_uvs;
            let uvs_len = uvs.len();
            if uvs_len >= vc as usize {
                all_vertex_uvs.extend_from_slice(&uvs[..vc as usize]);
            } else {
                all_vertex_uvs.extend_from_slice(uvs);
                all_vertex_uvs.extend(std::iter::repeat_n(Vec2::ZERO, vc as usize - uvs_len));
            }

            all_indices.extend(mesh.triangle_indices.iter().map(|&i| i + vertex_offset));

            vertex_offset += vc;
        }

        self.item_count = item_count as u32;
        self.total_vertices = total_vertices as u32;
        self.total_indices = total_indices as u32;

        // Vertex/index buffers (no bind group dependency)
        self.vertices_buffer.set(ctx, &all_vertices);
        self.mesh_ids_buffer.set(ctx, &all_mesh_ids);
        self.vertex_colors_buffer.set(ctx, &all_vertex_colors);
        self.vertex_normals_buffer.set(ctx, &all_vertex_normals);
        self.vertex_uvs_buffer.set(ctx, &all_vertex_uvs);
        self.indices_buffer.set(ctx, &all_indices);

        // Storage buffers (bind group recreated on realloc)
        let mut any_realloc = self.transforms_buffer.set(ctx, &transforms);
        any_realloc |= self.mesh_metas_buffer.set(ctx, &mesh_metas);

        if any_realloc || self.render_bind_group.is_none() {
            self.render_bind_group = Some(Self::create_render_bind_group(ctx, self));
        }
    }

    pub fn item_count(&self) -> u32 {
        self.item_count
    }

    pub fn total_indices(&self) -> u32 {
        self.total_indices
    }

    pub fn vertex_buffer_layouts() -> [wgpu::VertexBufferLayout<'static>; 5] {
        [
            // Slot 0: positions (vec3<f32>)
            wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<Vec3>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &[wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x3,
                    offset: 0,
                    shader_location: 0,
                }],
            },
            // Slot 1: mesh_id (u32)
            wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<u32>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &[wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Uint32,
                    offset: 0,
                    shader_location: 1,
                }],
            },
            // Slot 2: vertex_color (vec4<f32>)
            wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<Rgba>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &[wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x4,
                    offset: 0,
                    shader_location: 2,
                }],
            },
            // Slot 3: vertex_normal (vec3<f32>)
            wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<Vec3>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &[wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x3,
                    offset: 0,
                    shader_location: 3,
                }],
            },
            // Slot 4: vertex_uv (vec2<f32>)
            wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<Vec2>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &[wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x2,
                    offset: 0,
                    shader_location: 4,
                }],
            },
        ]
    }

    pub fn render_bind_group_layout(ctx: &WgpuContext) -> wgpu::BindGroupLayout {
        ctx.device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("MeshItems Render BGL"),
                entries: &[
                    // binding 0: transforms (per-mesh, vertex stage)
                    bgl_storage_entry(0, wgpu::ShaderStages::VERTEX),
                    // binding 1: mesh_metas (per-mesh, fragment stage: depth order & shading flags)
                    bgl_storage_entry(1, wgpu::ShaderStages::FRAGMENT),
                ],
            })
    }

    fn create_render_bind_group(ctx: &WgpuContext, this: &Self) -> wgpu::BindGroup {
        ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("MeshItems Render BG"),
            layout: &Self::render_bind_group_layout(ctx),
            entries: &[
                bg_entry(0, this.transforms_buffer.buffer()),
                bg_entry(1, this.mesh_metas_buffer.buffer()),
            ],
        })
    }
}

fn bgl_storage_entry(binding: u32, visibility: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only: true },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn bg_entry(binding: u32, buffer: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry {
        binding,
        resource: wgpu::BindingResource::Buffer(buffer.as_entire_buffer_binding()),
    }
}
