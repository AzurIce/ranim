use glam::{Mat4, Vec2, Vec4};

use crate::utils::{WgpuBuffer, WgpuContext};

/// Total normalized-depth span reserved for scene-order biasing.
///
/// Fragments whose true depth differs by less than this span may be reordered
/// by scene insertion order (later items on top); anything farther apart keeps
/// true depth ordering. The per-order epsilon divides this span by the frame's
/// full scene-order span (at least one). This keeps offsets bounded even when
/// omitted render plugins leave gaps in the prepared items' scene orders.
pub const DEPTH_ORDER_SPAN: f32 = 1e-4;

/// Uniforms for the camera
#[repr(C, align(16))]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct ViewportUniform {
    proj_mat: Mat4,
    view_mat: Mat4,
    inv_view_proj: Mat4,
    cam_pos: Vec4,
    half_frame_size: Vec2,
    /// Per-order depth bias epsilon, see [`DEPTH_ORDER_SPAN`].
    bias_epsilon: f32,
    _padding: u32,
}

impl ViewportUniform {
    /// Build a view packet from projection, view and frame-size data.
    pub fn new(proj_mat: Mat4, view_mat: Mat4, half_frame_size: Vec2, bias_epsilon: f32) -> Self {
        let view_proj = proj_mat * view_mat;
        let inv_view_proj = if view_proj.determinant().abs() > 1e-12 {
            view_proj.inverse()
        } else {
            Mat4::IDENTITY
        };
        let cam_pos = if view_mat.determinant().abs() > 1e-12 {
            view_mat.inverse().w_axis.truncate().extend(1.0)
        } else {
            Vec4::W
        };
        Self {
            proj_mat,
            view_mat,
            inv_view_proj,
            cam_pos,
            half_frame_size,
            bias_epsilon,
            _padding: 0,
        }
    }

    /// World-space camera position derived from the view matrix.
    pub fn cam_pos(&self) -> glam::Vec3 {
        self.cam_pos.truncate()
    }

    /// Inverse of `proj_mat * view_mat`, for reconstructing world positions from depth.
    pub fn inv_view_proj(&self) -> Mat4 {
        self.inv_view_proj
    }

    /// Build a `@group(1)` bind group layout entry for the camera uniform buffer.
    ///
    /// Lighting plugins constructing a composite [`LightingBindings`] at
    /// `@group(1)` should place this entry at `binding = 0` so shaders
    /// importing `ranim_render::view` remain compatible.
    pub fn as_bind_group_layout_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
        wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE | wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        }
    }
}

impl Default for ViewportUniform {
    fn default() -> Self {
        Self::new(Mat4::IDENTITY, Mat4::IDENTITY, Vec2::ONE, 0.0)
    }
}

pub struct ViewportBindGroup {
    pub bind_group: wgpu::BindGroup,
}

impl AsRef<wgpu::BindGroup> for ViewportBindGroup {
    fn as_ref(&self) -> &wgpu::BindGroup {
        &self.bind_group
    }
}

impl ViewportBindGroup {
    pub fn bind_group_layout(ctx: &WgpuContext) -> wgpu::BindGroupLayout {
        ctx.device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("Viewport Bind Group Layout"),
                entries: &[ViewportUniform::as_bind_group_layout_entry(0)],
            })
    }

    pub(crate) fn new(ctx: &WgpuContext, uniforms_buffer: &WgpuBuffer<ViewportUniform>) -> Self {
        let bind_group = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Camera Uniforms"),
            layout: &Self::bind_group_layout(ctx),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(
                    uniforms_buffer.as_ref().as_entire_buffer_binding(),
                ),
            }],
        });
        Self { bind_group }
    }
}

#[derive(bevy_ecs::prelude::Resource)]
pub struct ViewportGpuPacket {
    pub(crate) uniforms_buffer: WgpuBuffer<ViewportUniform>,
    pub(crate) uniforms_bind_group: ViewportBindGroup,
}

impl ViewportGpuPacket {
    /// Bind the current view data in an item rendering pipeline.
    pub fn bind_group(&self) -> &wgpu::BindGroup {
        &self.uniforms_bind_group.bind_group
    }

    /// Underlying GPU uniform buffer holding [`ViewportUniform`].
    ///
    /// Lighting plugins use this buffer as `@binding(0)` when assembling a
    /// composite [`LightingBindings`] for `@group(1)`.
    pub fn uniform_buffer(&self) -> &wgpu::Buffer {
        self.uniforms_buffer.as_ref()
    }

    pub(crate) fn new(ctx: &WgpuContext, data: &ViewportUniform) -> Self {
        let uniforms_buffer = WgpuBuffer::new_init(
            ctx,
            Some("Uniforms Buffer"),
            wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            *data,
        );
        let uniforms_bind_group = ViewportBindGroup::new(ctx, &uniforms_buffer);

        Self {
            uniforms_buffer,
            uniforms_bind_group,
        }
    }

    pub fn update(&mut self, ctx: &WgpuContext, data: &ViewportUniform) {
        self.uniforms_buffer.set(ctx, *data);
    }
}

/// Optional composite `@group(1)` bind group installed by a lighting plugin.
///
/// By convention, `@binding(0)` must bind [`ViewportGpuPacket::uniform_buffer`]
/// (matching `ranim_render::view::cam_uniforms`), while `@binding(1..)` carry
/// scene-level lighting or environment data.
///
/// Lit 3D color passes (such as `MeshItemPlugin` and custom material passes)
/// bind `LightingBindings` at `@group(1)` when present, falling back to
/// [`ViewportGpuPacket`] otherwise. Keeping lighting in `@group(1)` leaves
/// `@group(3)` free for per-material textures and parameters within WebGPU's
/// 4-bind-group limit.
#[derive(bevy_ecs::prelude::Resource)]
pub struct LightingBindings {
    layout: wgpu::BindGroupLayout,
    bind_group: wgpu::BindGroup,
}

impl LightingBindings {
    /// Create a composite `@group(1)` view+lighting resource.
    pub fn new(layout: wgpu::BindGroupLayout, bind_group: wgpu::BindGroup) -> Self {
        Self { layout, bind_group }
    }

    /// The `@group(1)` bind group layout expected by lit pipelines.
    pub fn layout(&self) -> &wgpu::BindGroupLayout {
        &self.layout
    }

    /// The active `@group(1)` bind group for the current frame.
    pub fn bind_group(&self) -> &wgpu::BindGroup {
        &self.bind_group
    }

    /// Replace the active bind group (for example after a light storage buffer
    /// reallocates during `RenderSchedule::Prepare`).
    pub fn set_bind_group(&mut self, bind_group: wgpu::BindGroup) {
        self.bind_group = bind_group;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;

    #[test]
    fn viewport_uniform_derives_cam_pos_and_inv_view_proj() {
        let eye = Vec3::new(3.0, -4.0, 5.0);
        let view = glam::camera::rh::view::look_at_mat4(eye, Vec3::ZERO, Vec3::Y);
        let proj = glam::camera::rh::proj::directx::perspective(
            std::f32::consts::FRAC_PI_4,
            16.0 / 9.0,
            0.1,
            100.0,
        );
        let uniform = ViewportUniform::new(proj, view, Vec2::new(8.0, 4.5), 1e-5);

        assert!((uniform.cam_pos() - eye).length() < 1e-4);

        let world_pt = Vec3::new(1.0, 0.5, -2.0);
        let clip = proj * view * world_pt.extend(1.0);
        let ndc = clip.truncate() / clip.w;
        let reconstructed = uniform.inv_view_proj() * ndc.extend(1.0);
        let reconstructed = reconstructed.truncate() / reconstructed.w;
        assert!((reconstructed - world_pt).length() < 1e-4);
    }
}
