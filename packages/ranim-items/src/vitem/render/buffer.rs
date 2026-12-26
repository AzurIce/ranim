use super::{FillRule, RenderVPath, RenderVStyle, StrokeDash, vitem_plane_from_points};
use bytemuck::{Pod, Zeroable};
use ranim_core::components::{
    rgba::Rgba,
    width::{StrokeWidthUnit, Width},
};
use ranim_core::glam::{self, Vec3, Vec4};
use ranim_render::utils::{WgpuContext, WgpuVecBuffer};

/// Bitflag in [`ItemInfo::flags`] indicating [`StrokeWidthUnit::Pixels`].
pub const ITEM_FLAG_STROKE_WIDTH_PIXELS: u32 = 1 << 0;
/// Bitflag in [`ItemInfo::flags`] indicating [`FillRule::EvenOdd`].
pub const ITEM_FLAG_FILL_RULE_EVEN_ODD: u32 = 1 << 1;
/// Bitflag in [`ItemInfo::flags`] indicating a degenerate zero-area / collinear item.
pub const ITEM_FLAG_ZERO_AREA: u32 = 1 << 2;
/// Bitflag in [`ItemInfo::flags`] indicating an active dashed stroke pattern.
pub const ITEM_FLAG_STROKE_DASHED: u32 = 1 << 3;
/// Bit shift in [`ItemInfo::flags`] for the 2-bit [`DashCap`](super::super::DashCap) field.
pub const ITEM_FLAG_DASH_CAP_SHIFT: u32 = 4;

/// Per-item metadata stored in a GPU buffer.
/// Tells shaders where each vector item's data lives in the merged buffers.
#[repr(C)]
#[derive(Debug, Default, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct ItemInfo {
    /// Offset into the merged points buffer
    pub point_offset: u32,
    /// Number of points for this item
    pub point_count: u32,
    /// Offset into the merged attribute buffers (fill_rgbas, stroke_rgbas, stroke_widths)
    pub attr_offset: u32,
    /// Number of attributes (= point_count.div_ceil(2))
    pub attr_count: u32,
    /// Per-item rendering flags (bit 0 = [`ITEM_FLAG_STROKE_WIDTH_PIXELS`],
    /// bit 1 = [`ITEM_FLAG_FILL_RULE_EVEN_ODD`],
    /// bit 2 = [`ITEM_FLAG_ZERO_AREA`],
    /// bit 3 = [`ITEM_FLAG_STROKE_DASHED`],
    /// bits 4..=5 = [`DashCap`](super::super::DashCap)).
    pub flags: u32,
    /// Clamped visible dash length (`>= 0.0`, or `0.0` when solid).
    pub dash_len: f32,
    /// Gap length between consecutive dashes (`> 0.0` when dashed, `0.0` when solid).
    pub dash_gap: f32,
    /// Phase offset along each subpath (`0.0` when solid).
    pub dash_offset: f32,
}

impl ItemInfo {
    /// Encode per-item rendering flags into [`ItemInfo::flags`].
    pub fn flags_for(
        unit: StrokeWidthUnit,
        fill_rule: FillRule,
        is_zero_area: bool,
        stroke_dash: Option<StrokeDash>,
    ) -> u32 {
        let mut flags = 0;
        if matches!(unit, StrokeWidthUnit::Pixels) {
            flags |= ITEM_FLAG_STROKE_WIDTH_PIXELS;
        }
        if matches!(fill_rule, FillRule::EvenOdd) {
            flags |= ITEM_FLAG_FILL_RULE_EVEN_ODD;
        }
        if is_zero_area {
            flags |= ITEM_FLAG_ZERO_AREA;
        }
        if let Some(dash) = stroke_dash
            && dash.is_active()
        {
            flags |= ITEM_FLAG_STROKE_DASHED;
            flags |= (dash.cap as u32) << ITEM_FLAG_DASH_CAP_SHIFT;
        }
        flags
    }

    /// Encode dash floats `(dash_len, dash_gap, dash_offset)` for GPU upload.
    pub fn dash_params(stroke_dash: Option<StrokeDash>) -> (f32, f32, f32) {
        if let Some(dash) = stroke_dash
            && dash.is_active()
        {
            (dash.dash.max(0.0), dash.gap, dash.offset)
        } else {
            (0.0, 0.0, 0.0)
        }
    }
}

/// Per-item local-to-world transform, applied by the vertex stage after
/// reconstructing the 3D position from the plane basis.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct VitemTransform {
    pub transform: [[f32; 4]; 4],
}

impl Default for VitemTransform {
    fn default() -> Self {
        Self {
            transform: glam::Mat4::IDENTITY.to_cols_array_2d(),
        }
    }
}

/// Per-item plane data (normal + origin), stored as array of structs.
/// The origin is the first point of the item (used by vertex shader).
/// basis_u/basis_v are generated deterministically from the normal in the shader.
#[repr(C)]
#[derive(Debug, Default, Clone, Copy, Pod, Zeroable)]
pub struct PlaneData {
    pub normal: Vec4, // xyz = normal, w = pad
    pub origin: Vec4, // xyz = first point, w = scene order
}

/// Merged GPU buffers for all vector items in a frame.
///
/// Instead of one set of buffers per [`RenderVPath`], all data is packed into
/// contiguous arrays with an index table (`item_infos`) that tells
/// shaders where each item's data lives.
#[derive(bevy_ecs::prelude::Resource)]
pub struct VItemsBuffer {
    /// Per-item metadata: offsets and counts
    pub(crate) item_infos_buffer: WgpuVecBuffer<ItemInfo>,
    /// Per-item plane data (normal + origin for vertex shader)
    pub(crate) planes_buffer: WgpuVecBuffer<PlaneData>,
    /// Per-item clip boxes (5 i32 each: min_x, max_x, min_y, max_y, max_w)
    pub(crate) clip_boxes_buffer: WgpuVecBuffer<i32>,
    /// Per-item local-to-world transforms
    pub(crate) transforms_buffer: WgpuVecBuffer<VitemTransform>,

    /// Merged 3D points from all vector items
    pub(crate) points3d_buffer: WgpuVecBuffer<Vec4>,
    /// Merged 2D projected points (written by compute shader)
    pub(crate) points2d_buffer: WgpuVecBuffer<Vec4>,
    /// Merged fill colors
    pub(crate) fill_rgbas_buffer: WgpuVecBuffer<Rgba>,
    /// Merged stroke colors
    pub(crate) stroke_rgbas_buffer: WgpuVecBuffer<Rgba>,
    /// Merged stroke widths
    pub(crate) stroke_widths_buffer: WgpuVecBuffer<Width>,

    /// Number of items
    pub(crate) item_count: u32,
    /// Total number of points across all items
    pub(crate) total_points: u32,
    /// Whether any item in the current frame uses an active dashed stroke
    pub(crate) has_any_dashed: bool,

    /// Compute bind group (recreated when buffers resize)
    pub(crate) compute_bind_group: Option<wgpu::BindGroup>,
    /// Render bind group (recreated when buffers resize)
    pub(crate) render_bind_group: Option<wgpu::BindGroup>,
}

impl VItemsBuffer {
    pub fn new(ctx: &WgpuContext) -> Self {
        // Start with empty buffers (minimum size 1 to avoid zero-size buffer)
        let storage_rw = wgpu::BufferUsages::STORAGE
            | wgpu::BufferUsages::COPY_DST
            | wgpu::BufferUsages::COPY_SRC;
        let storage_ro = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST;

        Self {
            item_infos_buffer: WgpuVecBuffer::new(ctx, Some("Merged ItemInfos"), storage_ro, 1),
            planes_buffer: WgpuVecBuffer::new(ctx, Some("Merged Planes"), storage_ro, 1),
            clip_boxes_buffer: WgpuVecBuffer::new(ctx, Some("Merged ClipBoxes"), storage_rw, 5),
            transforms_buffer: WgpuVecBuffer::new(
                ctx,
                Some("Merged RenderVPath Transforms"),
                storage_ro,
                1,
            ),
            points3d_buffer: WgpuVecBuffer::new(ctx, Some("Merged Points3D"), storage_ro, 1),
            points2d_buffer: WgpuVecBuffer::new(ctx, Some("Merged Points2D"), storage_rw, 1),
            fill_rgbas_buffer: WgpuVecBuffer::new(ctx, Some("Merged FillRgbas"), storage_ro, 1),
            stroke_rgbas_buffer: WgpuVecBuffer::new(ctx, Some("Merged StrokeRgbas"), storage_ro, 1),
            stroke_widths_buffer: WgpuVecBuffer::new(
                ctx,
                Some("Merged StrokeWidths"),
                storage_ro,
                1,
            ),
            item_count: 0,
            total_points: 0,
            has_any_dashed: false,
            compute_bind_group: None,
            render_bind_group: None,
        }
    }

    /// Pack all vector items into the merged buffers. Called once per frame.
    pub fn update<'a, I>(&mut self, ctx: &WgpuContext, vitems: I)
    where
        I: IntoIterator<Item = (f32, &'a RenderVPath, &'a RenderVStyle, glam::Mat4)>,
        I::IntoIter: Clone,
    {
        let vitems = vitems.into_iter();
        let mut item_count = 0usize;
        let mut total_points = 0usize;
        let mut total_attrs = 0usize;

        for (_, path, _, _) in vitems.clone() {
            if path.points.is_empty() {
                continue;
            }
            item_count += 1;
            total_points += path.points.len();
            total_attrs += path.points.len().div_ceil(2);
        }

        if item_count == 0 {
            self.item_count = 0;
            self.total_points = 0;
            self.has_any_dashed = false;
            return;
        }

        // Build index table and collect data
        let mut item_infos = Vec::with_capacity(item_count);
        let mut planes = Vec::with_capacity(item_count);
        let mut transforms = Vec::with_capacity(item_count);
        let mut all_points3d = Vec::with_capacity(total_points);
        let mut all_fill_rgbas = Vec::with_capacity(total_attrs);
        let mut all_stroke_rgbas = Vec::with_capacity(total_attrs);
        let mut all_stroke_widths = Vec::with_capacity(total_attrs);

        let mut point_offset: u32 = 0;
        let mut attr_offset: u32 = 0;
        let mut has_any_dashed = false;

        for (order, path, style, transform) in vitems {
            if path.points.is_empty() {
                continue;
            }
            let pc = path.points.len() as u32;
            let ac = pc.div_ceil(2);

            let (inferred_normal, is_zero_area) = vitem_plane_from_points(&path.points);
            let normal = style.normal.unwrap_or(inferred_normal);
            let origin = Vec3::new(path.points[0].x, path.points[0].y, path.points[0].z);

            let flags = ItemInfo::flags_for(
                style.stroke_width_unit,
                style.fill_rule,
                is_zero_area,
                style.stroke_dash,
            );
            let (dash_len, dash_gap, dash_offset) = ItemInfo::dash_params(style.stroke_dash);
            has_any_dashed |= (flags & ITEM_FLAG_STROKE_DASHED) != 0;

            item_infos.push(ItemInfo {
                point_offset,
                point_count: pc,
                attr_offset,
                attr_count: ac,
                flags,
                dash_len,
                dash_gap,
                dash_offset,
            });

            planes.push(PlaneData {
                normal: Vec4::from((normal, 0.0)),
                // origin.w carries the item's global scene order for the
                // depth-order bias; the plane basis ignores it.
                origin: Vec4::from((origin, order)),
            });

            all_points3d.extend_from_slice(&path.points);
            transforms.push(VitemTransform {
                transform: transform.to_cols_array_2d(),
            });
            style
                .fill_rgbas
                .write_to_vec(ac as usize, &mut all_fill_rgbas);
            style
                .stroke_rgbas
                .write_to_vec(ac as usize, &mut all_stroke_rgbas);
            style
                .stroke_widths
                .write_to_vec(ac as usize, &mut all_stroke_widths);

            point_offset += pc;
            attr_offset += ac;
        }

        // Build clip_boxes initial values: [MAX, MIN, MAX, MIN, 0] per item
        let mut clip_boxes = Vec::with_capacity(item_count * 5);
        for _ in 0..item_count {
            clip_boxes.extend_from_slice(&[i32::MAX, i32::MIN, i32::MAX, i32::MIN, 0]);
        }

        // Points2d: zeroed, same size as points3d
        let points2d = vec![Vec4::ZERO; total_points];

        self.item_count = item_count as u32;
        self.total_points = total_points as u32;
        self.has_any_dashed = has_any_dashed;

        // Upload all data — track if any buffer was reallocated
        let mut any_realloc = false;
        any_realloc |= self.item_infos_buffer.set(ctx, &item_infos);
        any_realloc |= self.planes_buffer.set(ctx, &planes);
        any_realloc |= self.transforms_buffer.set(ctx, &transforms);
        any_realloc |= self.clip_boxes_buffer.set(ctx, &clip_boxes);
        any_realloc |= self.points3d_buffer.set(ctx, &all_points3d);
        any_realloc |= self.points2d_buffer.set(ctx, &points2d);
        any_realloc |= self.fill_rgbas_buffer.set(ctx, &all_fill_rgbas);
        any_realloc |= self.stroke_rgbas_buffer.set(ctx, &all_stroke_rgbas);
        any_realloc |= self.stroke_widths_buffer.set(ctx, &all_stroke_widths);

        // Recreate bind groups if any buffer was reallocated
        if any_realloc || self.compute_bind_group.is_none() {
            self.compute_bind_group = Some(Self::create_compute_bind_group(ctx, self));
            self.render_bind_group = Some(Self::create_render_bind_group(ctx, self));
        }
    }

    pub fn item_count(&self) -> u32 {
        self.item_count
    }

    pub fn total_points(&self) -> u32 {
        self.total_points
    }

    pub fn has_any_dashed(&self) -> bool {
        self.has_any_dashed
    }

    // MARK: Bind group layouts

    pub fn compute_bind_group_layout(ctx: &WgpuContext) -> wgpu::BindGroupLayout {
        ctx.device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("Merged RenderVPath Compute BGL"),
                entries: &[
                    // binding 0: item_infos (read-only)
                    bgl_entry(0, wgpu::ShaderStages::COMPUTE, false),
                    // binding 1: planes (read-only)
                    bgl_entry(1, wgpu::ShaderStages::COMPUTE, false),
                    // binding 2: points3d (read-only)
                    bgl_entry(2, wgpu::ShaderStages::COMPUTE, false),
                    // binding 3: stroke_widths (read-only)
                    bgl_entry(3, wgpu::ShaderStages::COMPUTE, false),
                    // binding 4: points2d (read-write)
                    bgl_entry(4, wgpu::ShaderStages::COMPUTE, true),
                    // binding 5: clip_boxes (read-write)
                    bgl_entry(5, wgpu::ShaderStages::COMPUTE, true),
                    // binding 6: transforms (read-only, for pixel-space arc lengths)
                    bgl_entry(6, wgpu::ShaderStages::COMPUTE, false),
                ],
            })
    }

    pub fn render_bind_group_layout(ctx: &WgpuContext) -> wgpu::BindGroupLayout {
        let vf = wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT;
        let v = wgpu::ShaderStages::VERTEX;
        ctx.device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("Merged RenderVPath Render BGL"),
                entries: &[
                    // binding 0: item_infos
                    bgl_entry(0, vf, false),
                    // binding 1: planes (normal + origin; origin.w = scene order)
                    bgl_entry(1, vf, false),
                    // binding 2: clip_boxes
                    bgl_entry(2, v, false),
                    // binding 3: points2d
                    bgl_entry(3, vf, false),
                    // binding 4: fill_rgbas
                    bgl_entry(4, vf, false),
                    // binding 5: stroke_rgbas
                    bgl_entry(5, vf, false),
                    // binding 6: stroke_widths
                    bgl_entry(6, vf, false),
                    // binding 7: per-item local-to-world transforms
                    bgl_entry(7, vf, false),
                ],
            })
    }

    fn create_compute_bind_group(ctx: &WgpuContext, this: &Self) -> wgpu::BindGroup {
        ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Merged RenderVPath Compute BG"),
            layout: &Self::compute_bind_group_layout(ctx),
            entries: &[
                bg_entry(0, this.item_infos_buffer.buffer()),
                bg_entry(1, this.planes_buffer.buffer()),
                bg_entry(2, this.points3d_buffer.buffer()),
                bg_entry(3, this.stroke_widths_buffer.buffer()),
                bg_entry(4, this.points2d_buffer.buffer()),
                bg_entry(5, this.clip_boxes_buffer.buffer()),
                bg_entry(6, this.transforms_buffer.buffer()),
            ],
        })
    }

    fn create_render_bind_group(ctx: &WgpuContext, this: &Self) -> wgpu::BindGroup {
        ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Merged RenderVPath Render BG"),
            layout: &Self::render_bind_group_layout(ctx),
            entries: &[
                bg_entry(0, this.item_infos_buffer.buffer()),
                bg_entry(1, this.planes_buffer.buffer()),
                bg_entry(2, this.clip_boxes_buffer.buffer()),
                bg_entry(3, this.points2d_buffer.buffer()),
                bg_entry(4, this.fill_rgbas_buffer.buffer()),
                bg_entry(5, this.stroke_rgbas_buffer.buffer()),
                bg_entry(6, this.stroke_widths_buffer.buffer()),
                bg_entry(7, this.transforms_buffer.buffer()),
            ],
        })
    }
}

fn bgl_entry(
    binding: u32,
    visibility: wgpu::ShaderStages,
    read_write: bool,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage {
                read_only: !read_write,
            },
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vitem::DashCap;

    #[test]
    fn item_info_matches_wgsl_stride_and_encodes_flags() {
        assert_eq!(std::mem::size_of::<ItemInfo>(), 32);
        assert_eq!(
            ItemInfo::flags_for(StrokeWidthUnit::World, FillRule::NonZero, false, None),
            0
        );
        assert_eq!(
            ItemInfo::flags_for(StrokeWidthUnit::Pixels, FillRule::NonZero, false, None),
            ITEM_FLAG_STROKE_WIDTH_PIXELS
        );
        assert_eq!(
            ItemInfo::flags_for(StrokeWidthUnit::World, FillRule::EvenOdd, false, None),
            ITEM_FLAG_FILL_RULE_EVEN_ODD
        );
        assert_eq!(
            ItemInfo::flags_for(StrokeWidthUnit::World, FillRule::NonZero, true, None),
            ITEM_FLAG_ZERO_AREA
        );
        assert_eq!(
            ItemInfo::flags_for(StrokeWidthUnit::Pixels, FillRule::EvenOdd, true, None),
            ITEM_FLAG_STROKE_WIDTH_PIXELS | ITEM_FLAG_FILL_RULE_EVEN_ODD | ITEM_FLAG_ZERO_AREA
        );

        // Inactive dash (gap <= 0 or non-finite) leaves dashed bit cleared.
        assert_eq!(
            ItemInfo::flags_for(
                StrokeWidthUnit::World,
                FillRule::NonZero,
                false,
                Some(StrokeDash::new(0.2, 0.0)),
            ),
            0
        );
        assert_eq!(
            ItemInfo::flags_for(
                StrokeWidthUnit::World,
                FillRule::NonZero,
                false,
                Some(StrokeDash::new(0.2, -0.1)),
            ),
            0
        );

        // Active dashes encode dashed bit + 2-bit cap enum.
        for cap in [DashCap::Butt, DashCap::Round, DashCap::Square] {
            let dash = StrokeDash::new(0.2, 0.1).with_cap(cap);
            let flags =
                ItemInfo::flags_for(StrokeWidthUnit::World, FillRule::NonZero, false, Some(dash));
            assert_eq!(
                flags,
                ITEM_FLAG_STROKE_DASHED | ((cap as u32) << ITEM_FLAG_DASH_CAP_SHIFT)
            );
        }

        // Negative dash length clamps to 0.0 for GPU upload (dotted / zero-length).
        assert_eq!(
            ItemInfo::dash_params(Some(StrokeDash::new(-0.5, 0.2).with_offset(0.3))),
            (0.0, 0.2, 0.3)
        );
        assert_eq!(
            ItemInfo::dash_params(Some(StrokeDash::new(0.2, 0.0))),
            (0.0, 0.0, 0.0)
        );
    }
}
