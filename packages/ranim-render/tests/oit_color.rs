#![cfg(not(target_family = "wasm"))]

use ranim_render::{
    ResolutionInfo, ShaderRegistry,
    pipelines::OITResolvePipeline,
    resource::{OUTPUT_TEXTURE_FORMAT, RenderTextures},
    utils::WgpuContext,
    wgpu::{self, util::DeviceExt},
};

fn try_create_wgpu_context() -> Option<WgpuContext> {
    pollster::block_on(async {
        let instance = wgpu::Instance::default();
        let adapter = match instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                ..Default::default()
            })
            .await
        {
            Ok(adapter) => adapter,
            Err(_) => instance
                .request_adapter(&wgpu::RequestAdapterOptions {
                    force_fallback_adapter: true,
                    ..Default::default()
                })
                .await
                .ok()?,
        };
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_limits: adapter.limits(),
                ..Default::default()
            })
            .await
            .ok()?;
        Some(WgpuContext {
            instance,
            adapter,
            device,
            queue,
        })
    })
}

fn srgb_u8_to_linear(v: u8) -> f32 {
    let s = v as f32 / 255.0;
    if s <= 0.04045 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb_u8(c: f32) -> u8 {
    let c = c.clamp(0.0, 1.0);
    let s = if c <= 0.0031308 {
        12.92 * c
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0 + 0.5).floor() as u8
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct RoundtripOutput {
    unpacked: [f32; 4],
    packed: u32,
    _pad: [u32; 3],
}

#[test]
fn pack_and_unpack_color_preserve_dark_srgb_linear_alpha_and_clamp_hdr() {
    let Some(ctx) = try_create_wgpu_context() else {
        return;
    };

    let mut shaders = ShaderRegistry::with_builtins();
    shaders.register(
        "test::oit_pack_roundtrip",
        r#"
        import ranim_render::frame::{pack_color, unpack_color};

        struct Output {
            unpacked: vec4<f32>,
            packed: u32,
        }

        @group(0) @binding(0) var<storage, read> inputs: array<vec4<f32>>;
        @group(0) @binding(1) var<storage, read_write> outputs: array<Output>;

        @compute @workgroup_size(1)
        fn cs_main(@builtin(global_invocation_id) gid: vec3<u32>) {
            let idx = gid.x;
            let p = pack_color(inputs[idx]);
            outputs[idx].unpacked = unpack_color(p);
            outputs[idx].packed = p;
        }
        "#,
    );

    let charcoal = [
        srgb_u8_to_linear(0x1C),
        srgb_u8_to_linear(0x1E),
        srgb_u8_to_linear(0x22),
        0.5,
    ];
    let linear_seg_dark = [
        srgb_u8_to_linear(1),
        srgb_u8_to_linear(2),
        srgb_u8_to_linear(3),
        0.25,
    ];
    let threshold_straddle = [
        srgb_u8_to_linear(10),
        srgb_u8_to_linear(11),
        srgb_u8_to_linear(12),
        0.75,
    ];
    let inputs: Vec<[f32; 4]> = vec![
        charcoal,
        linear_seg_dark,
        threshold_straddle,
        [2.5, 0.0, 0.0, 0.5],      // HDR red must not spill into green
        [0.0, 3.0, 0.0, 0.5],      // HDR green must not spill into blue
        [0.0, 0.0, 4.0, 1.5],      // HDR blue & alpha clamp cleanly
        [-0.5, 0.25, -10.0, -0.2], // negative values clamp to 0 without NaN
        [0.0, 0.0, 0.0, 0.0],
        [1.0, 1.0, 1.0, 1.0],
    ];

    let input_buf = ctx
        .device
        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("OIT Test Input Colors"),
            contents: bytemuck::cast_slice(&inputs),
            usage: wgpu::BufferUsages::STORAGE,
        });
    let output_size = (inputs.len() * std::mem::size_of::<RoundtripOutput>()) as u64;
    let output_buf = ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("OIT Test Output"),
        size: output_size,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let staging_buf = ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("OIT Test Staging"),
        size: output_size,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });

    let module = shaders.create_shader_module(
        &ctx,
        Some("OIT Pack Roundtrip Compute"),
        "test::oit_pack_roundtrip",
    );
    let pipeline = ctx
        .device
        .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("OIT Pack Roundtrip Pipeline"),
            layout: None,
            module: &module,
            entry_point: Some("cs_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            cache: None,
        });
    let bind_group = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("OIT Pack Roundtrip BG"),
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: input_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: output_buf.as_entire_binding(),
            },
        ],
    });

    let mut encoder = ctx
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("OIT Pack Roundtrip Encoder"),
        });
    {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("OIT Pack Roundtrip Pass"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &bind_group, &[]);
        pass.dispatch_workgroups(inputs.len() as u32, 1, 1);
    }
    encoder.copy_buffer_to_buffer(&output_buf, 0, &staging_buf, 0, output_size);
    ctx.queue.submit(Some(encoder.finish()));

    let slice = staging_buf.slice(..);
    let (tx, rx) = async_channel::bounded(1);
    slice.map_async(wgpu::MapMode::Read, move |res| {
        let _ = tx.try_send(res);
    });
    ctx.device
        .poll(wgpu::PollType::wait_indefinitely())
        .unwrap();
    pollster::block_on(rx.recv()).unwrap().unwrap();
    let mapped = slice.get_mapped_range().unwrap();
    let results: Vec<RoundtripOutput> = bytemuck::cast_slice(&mapped).to_vec();
    drop(mapped);
    staging_buf.unmap();

    // 0: Deep charcoal #1C1E22 (28, 30, 34) with linear alpha 0.5 -> 128
    assert_eq!(results[0].packed.to_le_bytes(), [28, 30, 34, 128]);
    for c in 0..3 {
        assert!(
            (results[0].unpacked[c] - charcoal[c]).abs() < 1e-5,
            "charcoal channel {c} mismatch: got {}, expected {}",
            results[0].unpacked[c],
            charcoal[c]
        );
    }
    assert_eq!(
        [
            linear_to_srgb_u8(results[0].unpacked[0]),
            linear_to_srgb_u8(results[0].unpacked[1]),
            linear_to_srgb_u8(results[0].unpacked[2]),
        ],
        [28, 30, 34]
    );
    assert!(
        (results[0].unpacked[3] - 128.0 / 255.0).abs() < 1e-6,
        "alpha must stay linear, got {}",
        results[0].unpacked[3]
    );

    // 1: Linear-segment dark colors (#010203) are not crushed to black
    assert_eq!(results[1].packed.to_le_bytes(), [1, 2, 3, 64]);
    for c in 0..3 {
        assert!((results[1].unpacked[c] - linear_seg_dark[c]).abs() < 1e-5);
    }

    // 2: Threshold-straddling dark colors (#0A0B0C)
    assert_eq!(results[2].packed.to_le_bytes(), [10, 11, 12, 191]);
    for c in 0..3 {
        assert!((results[2].unpacked[c] - threshold_straddle[c]).abs() < 1e-5);
    }

    // 3..5: HDR specular highlights > 1.0 clamp without polluting adjacent channels
    assert_eq!(results[3].packed.to_le_bytes(), [255, 0, 0, 128]);
    assert_eq!(results[3].unpacked[0], 1.0);
    assert_eq!(results[3].unpacked[1], 0.0);
    assert_eq!(results[3].unpacked[2], 0.0);

    assert_eq!(results[4].packed.to_le_bytes(), [0, 255, 0, 128]);
    assert_eq!(results[4].unpacked[0], 0.0);
    assert_eq!(results[4].unpacked[1], 1.0);
    assert_eq!(results[4].unpacked[2], 0.0);

    assert_eq!(results[5].packed.to_le_bytes(), [0, 0, 255, 255]);
    assert_eq!(results[5].unpacked[0], 0.0);
    assert_eq!(results[5].unpacked[1], 0.0);
    assert_eq!(results[5].unpacked[2], 1.0);
    assert_eq!(results[5].unpacked[3], 1.0);

    // 6: Negative values clamp to 0 without NaN or spilling into neighbors
    let expected_g = linear_to_srgb_u8(0.25);
    assert_eq!(results[6].packed.to_le_bytes(), [0, expected_g, 0, 0]);
    assert!(results[6].unpacked.iter().all(|v| v.is_finite()));
    assert_eq!(results[6].unpacked[0], 0.0);
    assert_eq!(results[6].unpacked[2], 0.0);
    assert_eq!(results[6].unpacked[3], 0.0);

    // 7..8: Exact endpoints
    assert_eq!(results[7].packed, 0x0000_0000);
    assert_eq!(results[7].unpacked, [0.0, 0.0, 0.0, 0.0]);
    assert_eq!(results[8].packed, 0xFFFF_FFFF);
    assert_eq!(results[8].unpacked, [1.0, 1.0, 1.0, 1.0]);
}

#[test]
fn oit_render_and_resolve_preserve_charcoal_and_isolate_hdr_channels() {
    let Some(ctx) = try_create_wgpu_context() else {
        return;
    };

    let mut shaders = ShaderRegistry::with_builtins();
    shaders.register(
        "test::oit_quad",
        r#"
        import ranim_render::frame::{FragmentOutput, output_color_or_oit};
        import ranim_render::fullscreen::{FullscreenVertexOutput, fullscreen_vertex};

        @group(1) @binding(0) var<uniform> test_color: vec4<f32>;

        @vertex
        fn vs_main(@builtin(vertex_index) idx: u32) -> FullscreenVertexOutput {
            return fullscreen_vertex(idx);
        }

        @fragment
        fn fs_main(@builtin(position) frag_pos: vec4<f32>) -> FragmentOutput {
            return output_color_or_oit(frag_pos, test_color, 0.5);
        }
        "#,
    );

    let width = 4u32;
    let height = 4u32;
    let mut textures = RenderTextures::new(&ctx, width, height);

    let color_bgl = ctx
        .device
        .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("OIT Quad Color BGL"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

    let quad_module = shaders.create_shader_module(&ctx, Some("OIT Quad Shader"), "test::oit_quad");
    let quad_layout = ctx
        .device
        .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("OIT Quad Layout"),
            bind_group_layouts: &[
                Some(&ResolutionInfo::create_bind_group_layout(&ctx)),
                Some(&color_bgl),
            ],
            immediate_size: 0,
        });
    let quad_pipeline = ctx
        .device
        .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("OIT Quad Pipeline"),
            layout: Some(&quad_layout),
            vertex: wgpu::VertexState {
                module: &quad_module,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &quad_module,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: OUTPUT_TEXTURE_FORMAT,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
    let resolve_pipeline = OITResolvePipeline::new(&ctx, &shaders, OUTPUT_TEXTURE_FORMAT);
    let depth_bg = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("OIT Test Depth BG"),
        layout: &OITResolvePipeline::depth_bind_group_layout(&ctx),
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::TextureView(&textures.depth_texture_view),
        }],
    });
    let depth_stencil_view = textures
        .depth_stencil_texture
        .create_view(&Default::default());

    let run_oit_case = |textures: &mut RenderTextures,
                        clear_color: wgpu::Color,
                        frag_color: [f32; 4]|
     -> [u8; 4] {
        let resolution = ResolutionInfo::new(&ctx, width, height, 4);
        let uniform_buf = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("OIT Quad Color Uniform"),
                contents: bytemuck::cast_slice(&frag_color),
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let color_bg = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("OIT Quad Color BG"),
            layout: &color_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buf.as_entire_binding(),
            }],
        });

        let mut encoder = ctx
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("OIT Integration Encoder"),
            });
        // Pass 1: Clear and write transparent fragment into OIT buffers via output_color_or_oit
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("OIT Write Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &textures.render_view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(clear_color),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth_stencil_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&quad_pipeline);
            pass.set_bind_group(0, resolution.bind_group(), &[]);
            pass.set_bind_group(1, &color_bg, &[]);
            pass.draw(0..3, 0..1);
        }
        // Pass 2: Resolve OIT onto Rgba8UnormSrgb target
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("OIT Resolve Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &textures.render_view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&resolve_pipeline);
            pass.set_bind_group(0, resolution.bind_group(), &[]);
            pass.set_bind_group(1, &depth_bg, &[]);
            pass.draw(0..3, 0..1);
        }
        ctx.queue.submit(Some(encoder.finish()));
        textures.mark_dirty();
        let data = textures.get_rendered_texture_data(&ctx);
        [data[0], data[1], data[2], data[3]]
    };

    // Case 1: Transparent #1C1E22 (alpha 0.5 < 0.99 => OIT path) over #1C1E22 clear color.
    // Exact roundtrip keeps the pixel at (28, 30, 34, 255) with zero darkening or hue shift.
    let charcoal_lin = [
        srgb_u8_to_linear(0x1C),
        srgb_u8_to_linear(0x1E),
        srgb_u8_to_linear(0x22),
    ];
    let charcoal_clear = wgpu::Color {
        r: charcoal_lin[0] as f64,
        g: charcoal_lin[1] as f64,
        b: charcoal_lin[2] as f64,
        a: 1.0,
    };
    let pixel = run_oit_case(
        &mut textures,
        charcoal_clear,
        [charcoal_lin[0], charcoal_lin[1], charcoal_lin[2], 0.5],
    );
    assert_eq!(
        pixel,
        [28, 30, 34, 255],
        "OIT #1C1E22 should preserve exact sRGB (28, 30, 34), got {pixel:?}"
    );

    // Case 2: HDR specular red > 1.0 through OIT over black must not spill into green/blue.
    let hdr_pixel = run_oit_case(&mut textures, wgpu::Color::BLACK, [2.5, 0.0, 0.0, 0.5]);
    // Clamped red 1.0 at alpha ~0.502 over black -> linear ~0.502 -> sRGB ~188, green & blue strictly 0
    assert!(
        hdr_pixel[0] >= 180,
        "expected bright red from HDR clamp, got {hdr_pixel:?}"
    );
    assert_eq!(
        hdr_pixel[1], 0,
        "HDR red overflowed into green channel: {hdr_pixel:?}"
    );
    assert_eq!(
        hdr_pixel[2], 0,
        "HDR red overflowed into blue channel: {hdr_pixel:?}"
    );
}
