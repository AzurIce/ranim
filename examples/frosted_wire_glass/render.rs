//! Custom render items and render-world extension plugins for the embossed
//! wired frosted glass showcase.
//!
//! Structured around Ranim's three rendering extension axes:
//!
//! 1. [`lighting`] — Custom lighting via `@group(1)` [`LightingBindings`](ranim::render::LightingBindings)
//!    and WESL slot override of `ranim_items::mesh::shading`.
//! 2. [`glass`] — Custom transmissive material in [`ViewPhase::Transmissive`](ranim::render::schedule::ViewPhase::Transmissive)
//!    combining a GPU-baked Smooth Voronoi pebble normal map, a 4-level blur
//!    pyramid over `FrameTarget::snapshot_color`, hardware depth sampling via
//!    `FrameTarget::depth_texture_view` + `world_pos_from_depth`, interlayer
//!    wire refraction, dual-lobe GGX microfacet specular, and raindrops.
//! 3. [`vignette`] — Full-screen post-processing in [`ViewPhase::PostProcess`](ranim::render::schedule::ViewPhase::PostProcess)
//!    via `FrameTarget::post_process_write`.

use ranim::core::glam::{DAffine3, DVec2, DVec3, dvec2, dvec3};
use ranim::core::lower::{Lower, LowerContext};

// ============================================================================
// CPU scene-world items (always available, even when `render` feature is off)
// ============================================================================

/// Animated sunlit botanical lighting rig extracted into the render world.
#[derive(Clone, Debug, PartialEq)]
pub struct BotanicalLights {
    /// Direction toward the sun (normalized on upload).
    pub sun_dir: DVec3,
    /// Warm sunlight radiance.
    pub sun_color: [f32; 3],
    /// Hemisphere ambient weight.
    pub ambient: f32,
    /// Backlit chlorophyll translucency strength.
    pub translucency: f32,
    /// Cool zenith sky fill color.
    pub sky_color: [f32; 3],
    /// Leaf cuticle specular strength.
    pub leaf_spec: f32,
    /// Warm foliage bounce color.
    pub bounce_color: [f32; 3],
    /// Current scene time in seconds.
    pub time: f32,
}

impl Default for BotanicalLights {
    fn default() -> Self {
        Self {
            // Aimed so half-vector lands squarely on the upper-left quadrant of the pane.
            sun_dir: dvec3(-0.36, 0.22, 0.91).normalize(),
            sun_color: [1.55, 1.48, 1.24],
            ambient: 0.16,
            translucency: 0.85,
            sky_color: [0.55, 0.72, 0.76],
            leaf_spec: 0.28,
            bounce_color: [0.04, 0.12, 0.04],
            time: 0.0,
        }
    }
}

impl Lower for BotanicalLights {
    fn lower(self, ctx: &mut LowerContext<'_>) {
        ctx.emit_leaf(self);
    }
}

/// A 3D embossed wired frosted glass pane.
#[derive(Clone, Debug, PartialEq)]
pub struct FrostedWireGlass {
    /// World-space placement and tilt of the glass pane.
    pub transform: DAffine3,
    /// Half-extents `(half_width, half_height)` in local XY.
    pub half_size: DVec2,
    /// Rounded corner radius in normalized height units (`0.0` for full-bleed window).
    pub corner_radius: f32,
    /// World-space distance behind the glass that maps to full optical blur (`d = 1.0`).
    pub optical_depth_range: f32,
    /// Maximum frost blur intensity (`u_frost`).
    pub frost_strength: f32,
    /// Embossed pebble refraction strength in screen UV units.
    pub refract_strength: f32,
    /// Micro-surface normal perturbation strength for dual-lobe GGX specular.
    pub bump_strength: f32,
    /// Number of square wire cells along the pane height (width scales by aspect).
    pub wire_density: f32,
    /// Interlayer wire UV refraction by the front-surface embossed normal.
    pub wire_refract: f32,
    /// Wire opacity inside the glass laminate.
    pub wire_opacity: f32,
    /// Dual-lobe GGX glare intensity.
    pub glare_strength: f32,
    /// Animated raindrop & frost-clearing wet trail blend `[0, 1]`.
    pub rain_amount: f32,
    /// Elapsed animation time in seconds (drives sliding raindrops).
    pub time: f32,
    /// Subtle architectural glass body tint.
    pub tint: [f32; 3],
    /// Overall pane opacity.
    pub opacity: f32,
}

impl Default for FrostedWireGlass {
    fn default() -> Self {
        Self {
            transform: DAffine3::IDENTITY,
            // Slightly oversized to fill 100% of the 16:9 viewport cleanly while tilting.
            half_size: dvec2(3.55, 2.02),
            corner_radius: 0.0,
            optical_depth_range: 1.75,
            frost_strength: 0.98,
            refract_strength: 0.017,
            bump_strength: 0.25,
            // ~54 visible square wire cells across the 16:9 viewport width.
            wire_density: 39.0,
            wire_refract: 0.13,
            wire_opacity: 0.34,
            glare_strength: 0.46,
            rain_amount: 0.0,
            time: 0.0,
            tint: [0.97, 0.995, 0.98],
            opacity: 1.0,
        }
    }
}

impl Lower for FrostedWireGlass {
    fn lower(self, ctx: &mut LowerContext<'_>) {
        ctx.emit_leaf(self);
    }
}

// ============================================================================
// Render-world plugins (gated behind `#[cfg(feature = "render")]`)
// ============================================================================

/// Installs all custom render plugins for the `frosted_wire_glass` example:
/// [`lighting::BotanicalLightingPlugin`],
/// [`glass::FrostedWireGlassPlugin`], and [`vignette::VignettePlugin`].
#[cfg(feature = "render")]
pub struct FrostedWireGlassRenderPlugin;

#[cfg(feature = "render")]
impl ranim::render::bevy_app::Plugin for FrostedWireGlassRenderPlugin {
    fn build(&self, app: &mut ranim::render::bevy_app::App) {
        app.add_plugins((
            lighting::BotanicalLightingPlugin,
            glass::FrostedWireGlassPlugin,
            vignette::VignettePlugin,
        ));
    }
}

/// Extension axis 1: custom botanical sunlight plugin owning `@group(1)` via
/// [`LightingBindings`](ranim::render::LightingBindings) and overriding
/// `ranim_items::mesh::shading`.
#[cfg(feature = "render")]
pub mod lighting {
    use super::BotanicalLights;
    // Bring `bevy_ecs` into scope so `#[derive(Component / Resource)]` works
    // in downstream crates that depend only on `ranim`.
    use ranim::bevy_ecs;
    use ranim::render::{
        LightingBindings, ShaderRegistry,
        bevy_app::{App, Plugin},
        bevy_ecs::prelude::*,
        extract::{ExtractComponent, ExtractPlugin},
        primitives::viewport::{ViewportGpuPacket, ViewportUniform},
        schedule::RenderSchedule,
        utils::{WgpuBuffer, WgpuContext},
        wgpu,
    };

    type LightUniformData = [[f32; 4]; 4];

    /// Render-world component holding packed botanical lighting uniforms.
    #[derive(Component, Clone, Debug, PartialEq)]
    pub struct RenderBotanicalLights {
        data: LightUniformData,
    }

    impl BotanicalLights {
        fn pack(&self) -> LightUniformData {
            let sun = self.sun_dir.normalize_or_zero().as_vec3();
            [
                [sun.x, sun.y, sun.z, self.ambient],
                [
                    self.sun_color[0],
                    self.sun_color[1],
                    self.sun_color[2],
                    self.translucency,
                ],
                [
                    self.sky_color[0],
                    self.sky_color[1],
                    self.sky_color[2],
                    self.leaf_spec,
                ],
                [
                    self.bounce_color[0],
                    self.bounce_color[1],
                    self.bounce_color[2],
                    self.time,
                ],
            ]
        }
    }

    impl ExtractComponent for BotanicalLights {
        type Target = RenderBotanicalLights;

        fn extract(&self) -> Self::Target {
            RenderBotanicalLights { data: self.pack() }
        }
    }

    #[derive(Resource)]
    struct BotanicalLightGpu {
        buffer: WgpuBuffer<LightUniformData>,
    }

    /// Registers sunlit botanical lighting uniforms at `@group(1) @binding(1)`
    /// alongside Ranim's camera uniform and overrides `ranim_items::mesh::shading`.
    pub struct BotanicalLightingPlugin;

    impl Plugin for BotanicalLightingPlugin {
        fn build(&self, app: &mut App) {
            {
                let mut shaders = app.world_mut().resource_mut::<ShaderRegistry>();
                shaders
                    .register(
                        "frosted_wire_glass::lighting",
                        include_str!("./shaders/lighting.wesl"),
                    )
                    .register(
                        "ranim_items::mesh::shading",
                        include_str!("./shaders/mesh_shading.wesl"),
                    );
            }

            let ctx = app.world().resource::<WgpuContext>().clone();
            let layout = ctx
                .device
                .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: Some("Botanical Lighting Bind Group Layout (@group(1))"),
                    entries: &[
                        ViewportUniform::as_bind_group_layout_entry(0),
                        wgpu::BindGroupLayoutEntry {
                            binding: 1,
                            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                            ty: wgpu::BindingType::Buffer {
                                ty: wgpu::BufferBindingType::Uniform,
                                has_dynamic_offset: false,
                                min_binding_size: None,
                            },
                            count: None,
                        },
                    ],
                });

            let buffer = WgpuBuffer::new_init(
                &ctx,
                Some("Botanical Lights Uniform Buffer"),
                wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                BotanicalLights::default().pack(),
            );
            let cam_buf = app.world().resource::<ViewportGpuPacket>().uniform_buffer();
            let bind_group = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Botanical Lighting Bind Group (@group(1))"),
                layout: &layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: cam_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: buffer.as_ref().as_entire_binding(),
                    },
                ],
            });

            app.insert_resource(BotanicalLightGpu { buffer })
                .insert_resource(LightingBindings::new(layout, bind_group))
                .add_plugins(ExtractPlugin::<BotanicalLights>::default())
                .add_systems(RenderSchedule::Prepare, upload_botanical_lights);
        }
    }

    fn upload_botanical_lights(
        ctx: Res<WgpuContext>,
        mut gpu: ResMut<BotanicalLightGpu>,
        lights: Query<&RenderBotanicalLights>,
    ) {
        if let Some(active) = lights.iter().last() {
            gpu.buffer.set(&ctx, active.data);
        }
    }
}

/// Extension axis 2: embossed wired frosted glass transmissive material running
/// in [`ViewPhase::Transmissive`](ranim::render::schedule::ViewPhase::Transmissive).
#[cfg(feature = "render")]
pub mod glass {
    use super::FrostedWireGlass;
    use ranim::bevy_ecs;
    use ranim::render::{
        LightingBindings, ShaderRegistry,
        bevy_app::{App, Plugin},
        bevy_ecs::prelude::*,
        bytemuck,
        extract::{ExtractComponent, ExtractPlugin},
        resource::{OUTPUT_TEXTURE_FORMAT, PipelinesPool},
        schedule::{FrameTarget, RenderContext, RenderDimensions, RenderSchedule, ViewPhase},
        utils::{WgpuBuffer, WgpuContext},
        wgpu,
        world::SceneOrder,
    };

    type GlassUniformData = [[f32; 4]; 8];
    type BlurUniformData = [f32; 4];

    const PEBBLE_TEX_SIZE: u32 = 512;
    const PEBBLE_TEX_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

    /// Render-world component holding packed frosted wire glass uniforms.
    #[derive(Component, Clone, Debug, PartialEq)]
    pub struct RenderGlassPane {
        uniform: GlassUniformData,
    }

    impl ExtractComponent for FrostedWireGlass {
        type Target = RenderGlassPane;

        fn extract(&self) -> Self::Target {
            let center = self.transform.translation.as_vec3();
            let right = self
                .transform
                .transform_vector3(ranim::core::glam::DVec3::X)
                .normalize_or_zero()
                .as_vec3();
            let up = self
                .transform
                .transform_vector3(ranim::core::glam::DVec3::Y)
                .normalize_or_zero()
                .as_vec3();
            let normal = right.cross(up).normalize_or_zero();
            let hw = self.half_size.x as f32;
            let hh = self.half_size.y as f32;
            let aspect = (hw / hh.max(1e-4)).max(1e-4);

            RenderGlassPane {
                uniform: [
                    [center.x, center.y, center.z, hw],
                    [right.x, right.y, right.z, hh],
                    [up.x, up.y, up.z, self.corner_radius],
                    [normal.x, normal.y, normal.z, aspect],
                    [
                        self.optical_depth_range,
                        self.frost_strength,
                        self.refract_strength,
                        self.bump_strength,
                    ],
                    [
                        self.wire_density,
                        self.wire_refract,
                        self.wire_opacity,
                        self.glare_strength,
                    ],
                    [self.rain_amount, self.time, 0.72, 0.0],
                    [self.tint[0], self.tint[1], self.tint[2], self.opacity],
                ],
            }
        }
    }

    struct PebbleBakePipeline {
        pipeline: wgpu::RenderPipeline,
    }

    impl PebbleBakePipeline {
        fn new(ctx: &WgpuContext, shaders: &ShaderRegistry) -> Self {
            let module = shaders.create_shader_module(
                ctx,
                Some("Pebble Bake Shader"),
                "frosted_wire_glass::pebble_bake",
            );
            let layout = ctx
                .device
                .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("Pebble Bake Pipeline Layout"),
                    bind_group_layouts: &[],
                    immediate_size: 0,
                });
            let pipeline = ctx
                .device
                .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("Pebble Bake Pipeline"),
                    layout: Some(&layout),
                    vertex: wgpu::VertexState {
                        module: &module,
                        entry_point: Some("vs_main"),
                        buffers: &[],
                        compilation_options: Default::default(),
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &module,
                        entry_point: Some("fs_main"),
                        targets: &[Some(wgpu::ColorTargetState {
                            format: PEBBLE_TEX_FORMAT,
                            blend: None,
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                        compilation_options: Default::default(),
                    }),
                    primitive: wgpu::PrimitiveState::default(),
                    depth_stencil: None,
                    multisample: wgpu::MultisampleState::default(),
                    multiview_mask: None,
                    cache: None,
                });
            Self { pipeline }
        }
    }

    struct BlurPassPipeline {
        pipeline: wgpu::RenderPipeline,
        bgl: wgpu::BindGroupLayout,
    }

    impl BlurPassPipeline {
        fn new(ctx: &WgpuContext, shaders: &ShaderRegistry, format: wgpu::TextureFormat) -> Self {
            let module = shaders.create_shader_module(
                ctx,
                Some("Frosted Blur Shader"),
                "frosted_wire_glass::blur",
            );
            let bgl = ctx
                .device
                .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: Some("Frosted Blur BGL"),
                    entries: &[
                        wgpu::BindGroupLayoutEntry {
                            binding: 0,
                            visibility: wgpu::ShaderStages::FRAGMENT,
                            ty: wgpu::BindingType::Texture {
                                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                                view_dimension: wgpu::TextureViewDimension::D2,
                                multisampled: false,
                            },
                            count: None,
                        },
                        wgpu::BindGroupLayoutEntry {
                            binding: 1,
                            visibility: wgpu::ShaderStages::FRAGMENT,
                            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                            count: None,
                        },
                        wgpu::BindGroupLayoutEntry {
                            binding: 2,
                            visibility: wgpu::ShaderStages::FRAGMENT,
                            ty: wgpu::BindingType::Buffer {
                                ty: wgpu::BufferBindingType::Uniform,
                                has_dynamic_offset: false,
                                min_binding_size: None,
                            },
                            count: None,
                        },
                    ],
                });
            let layout = ctx
                .device
                .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("Frosted Blur Pipeline Layout"),
                    bind_group_layouts: &[Some(&bgl)],
                    immediate_size: 0,
                });
            let pipeline = ctx
                .device
                .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("Frosted Blur Pipeline"),
                    layout: Some(&layout),
                    vertex: wgpu::VertexState {
                        module: &module,
                        entry_point: Some("vs_main"),
                        buffers: &[],
                        compilation_options: Default::default(),
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &module,
                        entry_point: Some("fs_main"),
                        targets: &[Some(wgpu::ColorTargetState {
                            format,
                            blend: None,
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                        compilation_options: Default::default(),
                    }),
                    primitive: wgpu::PrimitiveState::default(),
                    depth_stencil: None,
                    multisample: wgpu::MultisampleState::default(),
                    multiview_mask: None,
                    cache: None,
                });
            Self { pipeline, bgl }
        }
    }

    struct GlassPanePipeline {
        pipeline: wgpu::RenderPipeline,
        uniform_bgl: wgpu::BindGroupLayout,
        textures_bgl: wgpu::BindGroupLayout,
    }

    impl GlassPanePipeline {
        fn new(
            ctx: &WgpuContext,
            shaders: &ShaderRegistry,
            format: wgpu::TextureFormat,
            lighting_bgl: &wgpu::BindGroupLayout,
        ) -> Self {
            let module = shaders.create_shader_module(
                ctx,
                Some("Glass Pane Shader"),
                "frosted_wire_glass::pane",
            );
            let uniform_bgl =
                ctx.device
                    .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                        label: Some("Glass Pane Uniform BGL (@group(0))"),
                        entries: &[wgpu::BindGroupLayoutEntry {
                            binding: 0,
                            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                            ty: wgpu::BindingType::Buffer {
                                ty: wgpu::BufferBindingType::Uniform,
                                has_dynamic_offset: false,
                                min_binding_size: None,
                            },
                            count: None,
                        }],
                    });

            let float_tex_entry = |binding: u32| wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            };
            let textures_bgl =
                ctx.device
                    .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                        label: Some("Glass Pane Textures BGL (@group(2))"),
                        entries: &[
                            float_tex_entry(0), // lvl0
                            float_tex_entry(1), // lvl1
                            float_tex_entry(2), // lvl2
                            float_tex_entry(3), // lvl3
                            float_tex_entry(4), // lvl4
                            wgpu::BindGroupLayoutEntry {
                                binding: 5, // depth_tex
                                visibility: wgpu::ShaderStages::FRAGMENT,
                                ty: wgpu::BindingType::Texture {
                                    sample_type: wgpu::TextureSampleType::Depth,
                                    view_dimension: wgpu::TextureViewDimension::D2,
                                    multisampled: false,
                                },
                                count: None,
                            },
                            float_tex_entry(6), // pebble_tex
                            wgpu::BindGroupLayoutEntry {
                                binding: 7, // clamp_samp
                                visibility: wgpu::ShaderStages::FRAGMENT,
                                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                                count: None,
                            },
                            wgpu::BindGroupLayoutEntry {
                                binding: 8, // repeat_samp
                                visibility: wgpu::ShaderStages::FRAGMENT,
                                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                                count: None,
                            },
                        ],
                    });
            let layout = ctx
                .device
                .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("Glass Pane Pipeline Layout"),
                    bind_group_layouts: &[
                        Some(&uniform_bgl),
                        Some(lighting_bgl),
                        Some(&textures_bgl),
                    ],
                    immediate_size: 0,
                });
            let pipeline = ctx
                .device
                .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("Glass Pane Pipeline"),
                    layout: Some(&layout),
                    vertex: wgpu::VertexState {
                        module: &module,
                        entry_point: Some("vs_main"),
                        buffers: &[],
                        compilation_options: Default::default(),
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &module,
                        entry_point: Some("fs_main"),
                        targets: &[Some(wgpu::ColorTargetState {
                            format,
                            blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                        compilation_options: Default::default(),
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
                    multisample: wgpu::MultisampleState::default(),
                    multiview_mask: None,
                    cache: None,
                });
            Self {
                pipeline,
                uniform_bgl,
                textures_bgl,
            }
        }
    }

    struct BlurLevel {
        tmp_view: wgpu::TextureView,
        out_view: wgpu::TextureView,
        step_h: WgpuBuffer<BlurUniformData>,
        step_v: WgpuBuffer<BlurUniformData>,
    }

    impl BlurLevel {
        fn new(
            ctx: &WgpuContext,
            width: u32,
            height: u32,
            format: wgpu::TextureFormat,
            scale: f32,
            label_prefix: &str,
        ) -> Self {
            let make_tex = |suffix: &str| {
                let tex = ctx.device.create_texture(&wgpu::TextureDescriptor {
                    label: Some(&format!("{label_prefix} {suffix}")),
                    size: wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                });
                tex.create_view(&wgpu::TextureViewDescriptor::default())
            };
            let usage = wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST;
            let dx = scale / width as f32;
            let dy = scale / height as f32;
            Self {
                tmp_view: make_tex("Tmp"),
                out_view: make_tex("Out"),
                step_h: WgpuBuffer::new_init(ctx, None, usage, [dx, 0.0, 0.0, 0.0]),
                step_v: WgpuBuffer::new_init(ctx, None, usage, [0.0, dy, 0.0, 0.0]),
            }
        }
    }

    #[derive(Resource)]
    struct GlassGpuResources {
        clamp_sampler: wgpu::Sampler,
        repeat_sampler: wgpu::Sampler,
        pebble_view: wgpu::TextureView,
        pebble_baked: bool,
        pyramid_dims: (u32, u32),
        pyramid: [BlurLevel; 4],
        glass_uniform: WgpuBuffer<GlassUniformData>,
    }

    impl GlassGpuResources {
        fn build_pyramid(
            ctx: &WgpuContext,
            width: u32,
            height: u32,
            format: wgpu::TextureFormat,
        ) -> [BlurLevel; 4] {
            [
                BlurLevel::new(
                    ctx,
                    (width / 2).max(1),
                    (height / 2).max(1),
                    format,
                    1.25,
                    "Frost Pyramid L1",
                ),
                BlurLevel::new(
                    ctx,
                    (width / 4).max(1),
                    (height / 4).max(1),
                    format,
                    1.55,
                    "Frost Pyramid L2",
                ),
                BlurLevel::new(
                    ctx,
                    (width / 8).max(1),
                    (height / 8).max(1),
                    format,
                    1.85,
                    "Frost Pyramid L3",
                ),
                BlurLevel::new(
                    ctx,
                    (width / 16).max(1),
                    (height / 16).max(1),
                    format,
                    2.10,
                    "Frost Pyramid L4",
                ),
            ]
        }

        fn new(ctx: &WgpuContext, dims: RenderDimensions) -> Self {
            let clamp_sampler = ctx.device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("Glass Clamp Linear Sampler"),
                address_mode_u: wgpu::AddressMode::ClampToEdge,
                address_mode_v: wgpu::AddressMode::ClampToEdge,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            });
            let repeat_sampler = ctx.device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("Glass Repeat Linear Sampler"),
                address_mode_u: wgpu::AddressMode::Repeat,
                address_mode_v: wgpu::AddressMode::Repeat,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            });
            let pebble_tex = ctx.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("Baked Embossed Pebble Normal Map"),
                size: wgpu::Extent3d {
                    width: PEBBLE_TEX_SIZE,
                    height: PEBBLE_TEX_SIZE,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: PEBBLE_TEX_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let pebble_view = pebble_tex.create_view(&wgpu::TextureViewDescriptor::default());
            let pyramid = Self::build_pyramid(ctx, dims.width, dims.height, OUTPUT_TEXTURE_FORMAT);
            let glass_uniform = WgpuBuffer::new_init(
                ctx,
                Some("Glass Pane Uniform"),
                wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                [[0.0; 4]; 8],
            );

            Self {
                clamp_sampler,
                repeat_sampler,
                pebble_view,
                pebble_baked: false,
                pyramid_dims: (dims.width, dims.height),
                pyramid,
                glass_uniform,
            }
        }

        fn ensure_pyramid(
            &mut self,
            ctx: &WgpuContext,
            dims: RenderDimensions,
            format: wgpu::TextureFormat,
        ) {
            let target = (dims.width, dims.height);
            if self.pyramid_dims != target {
                self.pyramid = Self::build_pyramid(ctx, dims.width, dims.height, format);
                self.pyramid_dims = target;
            }
        }
    }

    /// Registers the embossed wired frosted glass shaders, GPU resources, and
    /// [`ViewPhase::Transmissive`] render pass.
    pub struct FrostedWireGlassPlugin;

    impl Plugin for FrostedWireGlassPlugin {
        fn build(&self, app: &mut App) {
            {
                let mut shaders = app.world_mut().resource_mut::<ShaderRegistry>();
                shaders
                    .register(
                        "frosted_wire_glass::pebble_bake",
                        include_str!("./shaders/pebble_bake.wesl"),
                    )
                    .register(
                        "frosted_wire_glass::blur",
                        include_str!("./shaders/blur.wesl"),
                    )
                    .register(
                        "frosted_wire_glass::pane",
                        include_str!("./shaders/pane.wesl"),
                    );
            }
            let ctx = app.world().resource::<WgpuContext>().clone();
            let dims = *app.world().resource::<RenderDimensions>();
            app.insert_resource(GlassGpuResources::new(&ctx, dims))
                .add_plugins(ExtractPlugin::<FrostedWireGlass>::default())
                .add_systems(
                    RenderSchedule::View,
                    draw_frosted_wire_glass.in_set(ViewPhase::Transmissive),
                );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_frosted_wire_glass(
        mut render: RenderContext,
        ctx: Res<WgpuContext>,
        shaders: Res<ShaderRegistry>,
        pipelines: Res<PipelinesPool>,
        dims: Res<RenderDimensions>,
        mut target: ResMut<FrameTarget>,
        lighting: Res<LightingBindings>,
        mut glass_res: ResMut<GlassGpuResources>,
        panes: Query<(&SceneOrder, &RenderGlassPane)>,
    ) {
        let mut sorted: Vec<_> = panes.iter().collect();
        if sorted.is_empty() {
            return;
        }
        sorted.sort_by_key(|(order, _)| order.0);

        let format = target.color_format();
        glass_res.ensure_pyramid(&ctx, *dims, format);

        // 0. One-shot bake of the seamless 512x512 Smooth Voronoi embossed normal map.
        if !glass_res.pebble_baked {
            let bake_pipeline =
                pipelines.get_or_init_with(|| PebbleBakePipeline::new(&ctx, &shaders));
            let mut pass = render
                .encoder()
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("Bake Embossed Pebble Normal Map"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &glass_res.pebble_view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                        depth_slice: None,
                    })],
                    depth_stencil_attachment: None,
                    occlusion_query_set: None,
                    timestamp_writes: None,
                    multiview_mask: None,
                });
            pass.set_pipeline(&bake_pipeline.pipeline);
            pass.draw(0..3, 0..1);
            glass_res.pebble_baked = true;
        }

        let blur_pipeline =
            pipelines.get_or_init_with(|| BlurPassPipeline::new(&ctx, &shaders, format));
        let pane_pipeline = pipelines
            .get_or_init_with(|| GlassPanePipeline::new(&ctx, &shaders, format, lighting.layout()));

        // 1. Grab the fully resolved scene behind the glass (3D foliage + sky backdrop).
        let bg_snapshot_view = target.snapshot_color(&ctx, render.encoder()).clone();

        // 2. Build 4-level separable Gaussian blur pyramid (`lvl1` .. `lvl4`).
        let run_blur = |encoder: &mut wgpu::CommandEncoder,
                        label: &str,
                        src: &wgpu::TextureView,
                        dst: &wgpu::TextureView,
                        step_buf: &WgpuBuffer<BlurUniformData>| {
            let bg = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout: &blur_pipeline.bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(src),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&glass_res.clamp_sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: step_buf.as_ref().as_entire_binding(),
                    },
                ],
            });
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(label),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: dst,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&blur_pipeline.pipeline);
            pass.set_bind_group(0, &bg, &[]);
            pass.draw(0..3, 0..1);
        };

        {
            let encoder = render.encoder();
            let [l1, l2, l3, l4] = &glass_res.pyramid;
            // Level 1 (1/2 res)
            run_blur(
                encoder,
                "Blur L1 H",
                &bg_snapshot_view,
                &l1.tmp_view,
                &l1.step_h,
            );
            run_blur(encoder, "Blur L1 V", &l1.tmp_view, &l1.out_view, &l1.step_v);
            // Level 2 (1/4 res)
            run_blur(encoder, "Blur L2 H", &l1.out_view, &l2.tmp_view, &l2.step_h);
            run_blur(encoder, "Blur L2 V", &l2.tmp_view, &l2.out_view, &l2.step_v);
            // Level 3 (1/8 res, two passes for smooth midground bokeh)
            run_blur(
                encoder,
                "Blur L3 H1",
                &l2.out_view,
                &l3.tmp_view,
                &l3.step_h,
            );
            run_blur(
                encoder,
                "Blur L3 V1",
                &l3.tmp_view,
                &l3.out_view,
                &l3.step_v,
            );
            run_blur(
                encoder,
                "Blur L3 H2",
                &l3.out_view,
                &l3.tmp_view,
                &l3.step_h,
            );
            run_blur(
                encoder,
                "Blur L3 V2",
                &l3.tmp_view,
                &l3.out_view,
                &l3.step_v,
            );
            // Level 4 (1/16 res, three wide passes for liquid-smooth far bokeh wash)
            run_blur(
                encoder,
                "Blur L4 H1",
                &l3.out_view,
                &l4.tmp_view,
                &l4.step_h,
            );
            run_blur(
                encoder,
                "Blur L4 V1",
                &l4.tmp_view,
                &l4.out_view,
                &l4.step_v,
            );
            run_blur(
                encoder,
                "Blur L4 H2",
                &l4.out_view,
                &l4.tmp_view,
                &l4.step_h,
            );
            run_blur(
                encoder,
                "Blur L4 V2",
                &l4.tmp_view,
                &l4.out_view,
                &l4.step_v,
            );
            run_blur(
                encoder,
                "Blur L4 H3",
                &l4.out_view,
                &l4.tmp_view,
                &l4.step_h,
            );
            run_blur(
                encoder,
                "Blur L4 V3",
                &l4.tmp_view,
                &l4.out_view,
                &l4.step_v,
            );
        }

        // 3. Draw each glass pane with read-only hardware depth testing AND depth sampling.
        let [l1, l2, l3, l4] = &glass_res.pyramid;
        let textures_bg = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Glass Pane Textures Bind Group (@group(2))"),
            layout: &pane_pipeline.textures_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&bg_snapshot_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&l1.out_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&l2.out_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&l3.out_view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&l4.out_view),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(target.depth_texture_view()),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::TextureView(&glass_res.pebble_view),
                },
                wgpu::BindGroupEntry {
                    binding: 7,
                    resource: wgpu::BindingResource::Sampler(&glass_res.clamp_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 8,
                    resource: wgpu::BindingResource::Sampler(&glass_res.repeat_sampler),
                },
            ],
        });

        let uniform_bg = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Glass Pane Uniform Bind Group (@group(0))"),
            layout: &pane_pipeline.uniform_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: glass_res.glass_uniform.as_ref().as_entire_binding(),
            }],
        });

        for (_order, pane) in sorted {
            ctx.queue.write_buffer(
                glass_res.glass_uniform.as_ref(),
                0,
                bytemuck::bytes_of(&pane.uniform),
            );
            let mut pass = render
                .encoder()
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("Frosted Wire Glass Pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: target.render_view(),
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Load,
                            store: wgpu::StoreOp::Store,
                        },
                        depth_slice: None,
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: target.depth_stencil_view(),
                        // Read-only depth attachment: preserves hardware depth occlusion by
                        // foreground items while allowing `depth_tex` sampling in the shader.
                        depth_ops: None,
                        stencil_ops: None,
                    }),
                    occlusion_query_set: None,
                    timestamp_writes: None,
                    multiview_mask: None,
                });
            pass.set_pipeline(&pane_pipeline.pipeline);
            pass.set_bind_group(0, &uniform_bg, &[]);
            pass.set_bind_group(1, lighting.bind_group(), &[]);
            pass.set_bind_group(2, &textures_bg, &[]);
            pass.draw(0..4, 0..1);
        }
    }
}

/// Extension axis 3: subtle photographic vignette & contrast post-processing
/// running in [`ViewPhase::PostProcess`](ranim::render::schedule::ViewPhase::PostProcess).
#[cfg(feature = "render")]
pub mod vignette {
    use ranim::bevy_ecs;
    use ranim::render::{
        ShaderRegistry,
        bevy_app::{App, Plugin},
        bevy_ecs::prelude::*,
        resource::PipelinesPool,
        schedule::{FrameTarget, RenderContext, RenderSchedule, ViewPhase},
        utils::{WgpuBuffer, WgpuContext},
        wgpu,
    };

    struct VignettePipeline {
        pipeline: wgpu::RenderPipeline,
        bgl: wgpu::BindGroupLayout,
    }

    impl VignettePipeline {
        fn new(ctx: &WgpuContext, shaders: &ShaderRegistry, format: wgpu::TextureFormat) -> Self {
            let module = shaders.create_shader_module(
                ctx,
                Some("Vignette Shader"),
                "frosted_wire_glass::vignette",
            );
            let bgl = ctx
                .device
                .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: Some("Vignette BGL"),
                    entries: &[
                        wgpu::BindGroupLayoutEntry {
                            binding: 0,
                            visibility: wgpu::ShaderStages::FRAGMENT,
                            ty: wgpu::BindingType::Texture {
                                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                                view_dimension: wgpu::TextureViewDimension::D2,
                                multisampled: false,
                            },
                            count: None,
                        },
                        wgpu::BindGroupLayoutEntry {
                            binding: 1,
                            visibility: wgpu::ShaderStages::FRAGMENT,
                            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                            count: None,
                        },
                        wgpu::BindGroupLayoutEntry {
                            binding: 2,
                            visibility: wgpu::ShaderStages::FRAGMENT,
                            ty: wgpu::BindingType::Buffer {
                                ty: wgpu::BufferBindingType::Uniform,
                                has_dynamic_offset: false,
                                min_binding_size: None,
                            },
                            count: None,
                        },
                    ],
                });
            let layout = ctx
                .device
                .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("Vignette Pipeline Layout"),
                    bind_group_layouts: &[Some(&bgl)],
                    immediate_size: 0,
                });
            let pipeline = ctx
                .device
                .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("Vignette Pipeline"),
                    layout: Some(&layout),
                    vertex: wgpu::VertexState {
                        module: &module,
                        entry_point: Some("vs_main"),
                        buffers: &[],
                        compilation_options: Default::default(),
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &module,
                        entry_point: Some("fs_main"),
                        targets: &[Some(wgpu::ColorTargetState {
                            format,
                            blend: None,
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                        compilation_options: Default::default(),
                    }),
                    primitive: wgpu::PrimitiveState::default(),
                    depth_stencil: None,
                    multisample: wgpu::MultisampleState::default(),
                    multiview_mask: None,
                    cache: None,
                });
            Self { pipeline, bgl }
        }
    }

    #[derive(Resource)]
    struct VignetteGpuResources {
        sampler: wgpu::Sampler,
        params: WgpuBuffer<[f32; 4]>,
    }

    /// Applies subtle photographic vignetting via `FrameTarget::post_process_write`.
    pub struct VignettePlugin;

    impl Plugin for VignettePlugin {
        fn build(&self, app: &mut App) {
            app.world_mut().resource_mut::<ShaderRegistry>().register(
                "frosted_wire_glass::vignette",
                include_str!("./shaders/vignette.wesl"),
            );
            let ctx = app.world().resource::<WgpuContext>().clone();
            let sampler = ctx.device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("Vignette Linear Clamp Sampler"),
                address_mode_u: wgpu::AddressMode::ClampToEdge,
                address_mode_v: wgpu::AddressMode::ClampToEdge,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            });
            let params = WgpuBuffer::new_init(
                &ctx,
                Some("Vignette Params"),
                wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                [0.22, 0.56, 0.05, 0.0],
            );
            app.insert_resource(VignetteGpuResources { sampler, params })
                .add_systems(
                    RenderSchedule::View,
                    apply_vignette.in_set(ViewPhase::PostProcess),
                );
        }
    }

    fn apply_vignette(
        mut render: RenderContext,
        ctx: Res<WgpuContext>,
        shaders: Res<ShaderRegistry>,
        pipelines: Res<PipelinesPool>,
        mut target: ResMut<FrameTarget>,
        vig: Res<VignetteGpuResources>,
    ) {
        let format = target.color_format();
        let pipeline = pipelines.get_or_init_with(|| VignettePipeline::new(&ctx, &shaders, format));
        let pp = target.post_process_write(&ctx);

        let bg = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Vignette Bind Group"),
            layout: &pipeline.bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(pp.source),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&vig.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: vig.params.as_ref().as_entire_binding(),
                },
            ],
        });

        let mut pass = render
            .encoder()
            .begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Vignette PostProcess Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: pp.destination,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
                multiview_mask: None,
            });
        pass.set_pipeline(&pipeline.pipeline);
        pass.set_bind_group(0, &bg, &[]);
        pass.draw(0..3, 0..1);
    }
}
