use std::ops::Deref;

use bevy_ecs::prelude::*;

use super::{RenderVPath, RenderVStyle, buffer::VItemsBuffer};
use ranim_core::glam::Mat4;
use ranim_render::{
    RenderTransform, ResolutionInfo, ShaderRegistry,
    primitives::viewport::{ViewportBindGroup, ViewportGpuPacket},
    resource::PipelinesPool,
    schedule::{FrameTarget, RenderContext, RenderProfiler},
    utils::WgpuContext,
    world::SceneOrder,
};

pub(crate) fn prepare_vitems(
    ctx: Res<WgpuContext>,
    mut buffer: ResMut<VItemsBuffer>,
    items: Query<(
        &SceneOrder,
        &RenderVPath,
        Option<&RenderVStyle>,
        Option<&RenderTransform>,
    )>,
) {
    let _span = ranim_render::cpu_probe::span("prepare_vitems");
    let mut items = items.iter().collect::<Vec<_>>();
    items.sort_by_key(|(order, _, _, _)| order.0);
    let default_style = RenderVStyle::default();
    buffer.update(
        &ctx,
        items.iter().map(|&(order, path, style, tf)| {
            (
                order.0 as f32,
                path,
                style.unwrap_or(&default_style),
                tf.map_or(Mat4::IDENTITY, |t| t.0),
            )
        }),
    );
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn compute(
    mut render: RenderContext,
    ctx: Res<WgpuContext>,
    shaders: Res<ShaderRegistry>,
    pipelines: Res<PipelinesPool>,
    resolution: Res<ResolutionInfo>,
    viewport: Res<ViewportGpuPacket>,
    merged: Res<VItemsBuffer>,
    profiler: Res<RenderProfiler>,
) {
    if merged.item_count() == 0 {
        return;
    }
    let mut pass = render
        .encoder()
        .begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("Merged VItem Map Points Compute Pass"),
            timestamp_writes: None,
        });
    profiler.scope_pass("vitem::compute", &mut pass, |pass| {
        let pipeline = pipelines.get_or_init_with(|| VItemComputePipeline::new(&ctx, &shaders));
        pass.set_bind_group(0, resolution.bind_group(), &[]);
        pass.set_bind_group(1, viewport.bind_group(), &[]);
        pass.set_bind_group(2, merged.compute_bind_group.as_ref().unwrap(), &[]);
        pass.set_pipeline(&pipeline.points_pipeline);
        pass.dispatch_workgroups(merged.total_points().div_ceil(256), 1, 1);
        if merged.has_any_dashed() {
            pass.set_pipeline(&pipeline.arc_lengths_pipeline);
            pass.dispatch_workgroups(merged.item_count().div_ceil(64), 1, 1);
        }
    });
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn depth(
    mut render: RenderContext,
    ctx: Res<WgpuContext>,
    shaders: Res<ShaderRegistry>,
    pipelines: Res<PipelinesPool>,
    resolution: Res<ResolutionInfo>,
    target: Res<FrameTarget>,
    viewport: Res<ViewportGpuPacket>,
    merged: Res<VItemsBuffer>,
    profiler: Res<RenderProfiler>,
) {
    if merged.item_count() == 0 {
        return;
    }
    let mut pass = render
        .encoder()
        .begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Merged VItem Depth Render Pass"),
            color_attachments: &[],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: target.depth_stencil_view(),
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
    profiler.scope_pass("vitem::depth", &mut pass, |pass| {
        let pipeline = pipelines.get_or_init_with(|| VItemDepthPipeline::new(&ctx, &shaders));
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, resolution.bind_group(), &[]);
        pass.set_bind_group(1, viewport.bind_group(), &[]);
        pass.set_bind_group(2, merged.render_bind_group.as_ref().unwrap(), &[]);
        pass.draw(0..4, 0..merged.item_count());
    });
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn color(
    mut render: RenderContext,
    ctx: Res<WgpuContext>,
    shaders: Res<ShaderRegistry>,
    pipelines: Res<PipelinesPool>,
    resolution: Res<ResolutionInfo>,
    target: Res<FrameTarget>,
    viewport: Res<ViewportGpuPacket>,
    merged: Res<VItemsBuffer>,
    profiler: Res<RenderProfiler>,
) {
    if merged.item_count() == 0 {
        return;
    }
    let format = target.color_format();
    let mut pass = render
        .encoder()
        .begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Merged VItem Color Render Pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target.render_view(),
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: target.depth_stencil_view(),
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
    profiler.scope_pass("vitem::color", &mut pass, |pass| {
        let pipeline =
            pipelines.get_or_init_with(|| VItemColorPipeline::new(&ctx, &shaders, format));
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, resolution.bind_group(), &[]);
        pass.set_bind_group(1, viewport.bind_group(), &[]);
        pass.set_bind_group(2, merged.render_bind_group.as_ref().unwrap(), &[]);
        pass.draw(0..4, 0..merged.item_count());
    });
}

// MARK: Compute pipeline

pub struct VItemComputePipeline {
    points_pipeline: wgpu::ComputePipeline,
    arc_lengths_pipeline: wgpu::ComputePipeline,
}

impl Deref for VItemComputePipeline {
    type Target = wgpu::ComputePipeline;
    fn deref(&self) -> &Self::Target {
        &self.points_pipeline
    }
}

impl VItemComputePipeline {
    pub fn new(ctx: &WgpuContext, shaders: &ShaderRegistry) -> Self {
        let module = &shaders.create_shader_module(
            ctx,
            Some("VItem Compute Shader"),
            "ranim_items::vitem::compute",
        );
        let layout = ctx
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("VItem Compute Pipeline Layout"),
                bind_group_layouts: &[
                    Some(&ResolutionInfo::create_bind_group_layout(ctx)),
                    Some(&ViewportBindGroup::bind_group_layout(ctx)),
                    Some(&VItemsBuffer::compute_bind_group_layout(ctx)),
                ],
                immediate_size: 0,
            });
        let points_pipeline =
            ctx.device
                .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some("VItem Compute Points Pipeline"),
                    layout: Some(&layout),
                    module,
                    entry_point: Some("cs_main"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    cache: None,
                });
        let arc_lengths_pipeline =
            ctx.device
                .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some("VItem Compute Arc Lengths Pipeline"),
                    layout: Some(&layout),
                    module,
                    entry_point: Some("cs_arc_lengths"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    cache: None,
                });
        Self {
            points_pipeline,
            arc_lengths_pipeline,
        }
    }
}

// MARK: Color pipeline

pub struct VItemColorPipeline {
    pipeline: wgpu::RenderPipeline,
}

impl Deref for VItemColorPipeline {
    type Target = wgpu::RenderPipeline;
    fn deref(&self) -> &Self::Target {
        &self.pipeline
    }
}

impl VItemColorPipeline {
    pub fn new(
        ctx: &WgpuContext,
        shaders: &ShaderRegistry,
        color_format: wgpu::TextureFormat,
    ) -> Self {
        let module = &shaders.create_shader_module(
            ctx,
            Some("VItem Render Shader"),
            "ranim_items::vitem::render",
        );
        let layout = ctx
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("VItem Color Pipeline Layout"),
                bind_group_layouts: &[
                    Some(&ResolutionInfo::create_bind_group_layout(ctx)),
                    Some(&ViewportBindGroup::bind_group_layout(ctx)),
                    Some(&VItemsBuffer::render_bind_group_layout(ctx)),
                ],
                immediate_size: 0,
            });
        let pipeline = ctx
            .device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("VItem Color Pipeline"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module,
                    entry_point: Some("vs_main"),
                    buffers: &[],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module,
                    entry_point: Some("fs_main"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: color_format,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(false),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState {
                    count: 1,
                    mask: !0,
                    alpha_to_coverage_enabled: false,
                },
                multiview_mask: None,
                cache: None,
            });
        Self { pipeline }
    }
}

// MARK: Depth pipeline

pub struct VItemDepthPipeline {
    pipeline: wgpu::RenderPipeline,
}

impl Deref for VItemDepthPipeline {
    type Target = wgpu::RenderPipeline;
    fn deref(&self) -> &Self::Target {
        &self.pipeline
    }
}

impl VItemDepthPipeline {
    pub fn new(ctx: &WgpuContext, shaders: &ShaderRegistry) -> Self {
        let module = &shaders.create_shader_module(
            ctx,
            Some("VItem Render Shader"),
            "ranim_items::vitem::render",
        );
        let layout = ctx
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("VItem Depth Pipeline Layout"),
                bind_group_layouts: &[
                    Some(&ResolutionInfo::create_bind_group_layout(ctx)),
                    Some(&ViewportBindGroup::bind_group_layout(ctx)),
                    Some(&VItemsBuffer::render_bind_group_layout(ctx)),
                ],
                immediate_size: 0,
            });
        let pipeline = ctx
            .device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("VItem Depth Pipeline"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module,
                    entry_point: Some("vs_main"),
                    buffers: &[],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module,
                    entry_point: Some("fs_depth_only"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[],
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::Less),
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState {
                    count: 1,
                    mask: !0,
                    alpha_to_coverage_enabled: false,
                },
                multiview_mask: None,
                cache: None,
            });
        Self { pipeline }
    }
}
