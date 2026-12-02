use bevy_app::{First, SubApp};
use bevy_ecs::{prelude::*, schedule::ScheduleLabel, system::SystemParam};

use crate::{
    pipelines::oit_resolve,
    resource::{OUTPUT_TEXTURE_FORMAT, RenderTextureState, RenderTextures},
    utils::WgpuContext,
    world::resolve_scene_order,
};

/// Drives one render update: maintenance, extraction, preparation, and submission.
#[derive(ScheduleLabel, Debug, Clone, PartialEq, Eq, Hash)]
struct RenderUpdate;

/// Encodes and submits a frame, running the active view's schedule.
#[derive(ScheduleLabel, Debug, Clone, PartialEq, Eq, Hash)]
struct RenderGraph;

/// The schedules of the render world, in execution order.
#[derive(ScheduleLabel, Debug, Clone, PartialEq, Eq, Hash)]
pub enum RenderSchedule {
    /// Extract the current [`EvaluatedFrame`](ranim_core::frame::EvaluatedFrame).
    /// Systems read complete typed batches and update render components or resources.
    Extract,
    /// Prepare and upload render resources after extraction and scene ordering.
    Prepare,
    /// Run the active view's ordered compute and draw phases.
    View,
}

/// The ordered phases of [`RenderSchedule::View`] shared by all item plugins.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub enum ViewPhase {
    /// Clear the frame's color and depth targets.
    Clear,
    /// Run compute work needed by subsequent draw passes.
    Compute,
    /// Draw all depth prepasses before any color passes.
    Depth,
    /// Draw color and collect transparent fragments.
    Color,
    /// Resolve the accumulated transparent fragments.
    Resolve,
    /// Draw transmissive or refractive surfaces (such as frosted glass or water)
    /// that read the resolved scene color via [`FrameTarget::snapshot_color`]
    /// while testing against the shared depth buffer.
    Transmissive,
    /// Run full-screen post-processing passes via
    /// [`FrameTarget::post_process_write`].
    PostProcess,
    /// Draw screen-space overlays (HUD, subtitles, watermarks) after
    /// post-processing.
    Overlay,
}

/// Internal trailing set in [`RenderSchedule::View`] that copies the active
/// ping-pong buffer back to the caller's output texture when needed.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
struct ViewFinalize;

#[derive(Resource, Clone, Copy)]
pub struct RenderDimensions {
    pub width: u32,
    pub height: u32,
}

/// Read/write views returned by [`FrameTarget::post_process_write`].
pub struct PostProcessWrite<'a> {
    /// Read-only view of the previous pass's rendered color image
    /// (`TEXTURE_BINDING`).
    pub source: &'a wgpu::TextureView,
    /// Color attachment view for writing the post-processed result
    /// (`RENDER_ATTACHMENT`).
    pub destination: &'a wgpu::TextureView,
}

struct OutputTarget {
    texture: wgpu::Texture,
    render_view: wgpu::TextureView,
    depth_stencil_view: wgpu::TextureView,
    depth_texture_view: wgpu::TextureView,
    depth_bind_group: wgpu::BindGroup,
    format: wgpu::TextureFormat,
    size: wgpu::Extent3d,
    clear_color: wgpu::Color,
    texture_state: RenderTextureState,
}

struct ScratchColor {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    size: wgpu::Extent3d,
    format: wgpu::TextureFormat,
}

impl ScratchColor {
    fn new(
        ctx: &WgpuContext,
        label: &'static str,
        size: wgpu::Extent3d,
        format: wgpu::TextureFormat,
        usage: wgpu::TextureUsages,
    ) -> Self {
        let texture = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            format: Some(format),
            ..Default::default()
        });
        Self {
            texture,
            view,
            size,
            format,
        }
    }

    fn matches(&self, size: wgpu::Extent3d, format: wgpu::TextureFormat) -> bool {
        self.size == size && self.format == format
    }
}

/// Active color and depth targets for the current frame, plus lazily allocated
/// scratch buffers for scene-color snapshots (GrabPass) and ping-pong
/// post-processing.
#[derive(Resource, Default)]
pub struct FrameTarget {
    output: Option<OutputTarget>,
    ping_pong: Option<ScratchColor>,
    snapshot: Option<ScratchColor>,
    active_is_ping_pong: bool,
}

impl FrameTarget {
    fn output(&self) -> &OutputTarget {
        self.output
            .as_ref()
            .expect("frame target was not bound before rendering")
    }

    /// Bind this frame's caller-owned output textures while preserving any
    /// lazily allocated scratch textures across frames.
    pub(crate) fn bind(&mut self, textures: &RenderTextures, clear_color: wgpu::Color) {
        let texture: wgpu::Texture = (**textures.render_texture).clone();
        let size = texture.size();
        self.output = Some(OutputTarget {
            texture,
            render_view: textures.render_view.clone(),
            depth_stencil_view: textures.depth_stencil_view.clone(),
            depth_texture_view: textures.depth_texture_view.clone(),
            depth_bind_group: textures.depth_bind_group.clone(),
            format: OUTPUT_TEXTURE_FORMAT,
            size,
            clear_color,
            texture_state: textures.state(),
        });
        self.active_is_ping_pong = false;
    }

    /// Active color attachment for this frame's draw passes.
    ///
    /// Automatically tracks the latest target across ping-pong
    /// [`Self::post_process_write`] passes.
    pub fn render_view(&self) -> &wgpu::TextureView {
        if self.active_is_ping_pong {
            &self
                .ping_pong
                .as_ref()
                .expect("ping-pong buffer must exist when active")
                .view
        } else {
            &self.output().render_view
        }
    }

    /// Texture format of the active color target.
    ///
    /// Pipelines should query this instead of hardcoding a format so future HDR
    /// targets remain compatible.
    pub fn color_format(&self) -> wgpu::TextureFormat {
        self.output().format
    }

    /// Depth attachment shared by the frame's depth, color, and transmissive passes.
    pub fn depth_stencil_view(&self) -> &wgpu::TextureView {
        &self.output().depth_stencil_view
    }

    /// Read-only `DepthOnly` texture view of the shared depth buffer, suitable
    /// for sampling in transmissive or post-processing shaders.
    pub fn depth_texture_view(&self) -> &wgpu::TextureView {
        &self.output().depth_texture_view
    }

    /// Copy the currently rendered color image into a lazily allocated
    /// readable snapshot texture and return its view (`TEXTURE_BINDING`).
    ///
    /// Intended for refractive / transmissive materials (such as frosted glass
    /// or water) that need to sample the background behind them while drawing
    /// into [`Self::render_view`].
    pub fn snapshot_color(
        &mut self,
        ctx: &WgpuContext,
        encoder: &mut wgpu::CommandEncoder,
    ) -> &wgpu::TextureView {
        let (size, format) = {
            let out = self.output();
            (out.size, out.format)
        };
        if !self
            .snapshot
            .as_ref()
            .is_some_and(|s| s.matches(size, format))
        {
            self.snapshot = Some(ScratchColor::new(
                ctx,
                "FrameTarget Snapshot Color Texture",
                size,
                format,
                wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            ));
        }
        let src_texture = if self.active_is_ping_pong {
            &self
                .ping_pong
                .as_ref()
                .expect("ping-pong buffer must exist when active")
                .texture
        } else {
            &self.output().texture
        };
        let snapshot = self.snapshot.as_ref().unwrap();
        encoder.copy_texture_to_texture(
            src_texture.as_image_copy(),
            snapshot.texture.as_image_copy(),
            size,
        );
        &snapshot.view
    }

    /// Advance the ping-pong color buffers for a full-screen post-processing
    /// pass, returning the readable previous frame (`source`) and the next
    /// color attachment (`destination`).
    ///
    /// Multiple post-processing plugins in [`ViewPhase::PostProcess`] can each
    /// call this independently without coordinating intermediate textures; if an
    /// odd number of post-processing passes run, the framework copies the final
    /// result back into the caller's output texture before submission.
    pub fn post_process_write(&mut self, ctx: &WgpuContext) -> PostProcessWrite<'_> {
        let (size, format) = {
            let out = self.output();
            (out.size, out.format)
        };
        if !self
            .ping_pong
            .as_ref()
            .is_some_and(|p| p.matches(size, format))
        {
            self.ping_pong = Some(ScratchColor::new(
                ctx,
                "FrameTarget PingPong Color Texture",
                size,
                format,
                wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_SRC
                    | wgpu::TextureUsages::COPY_DST,
            ));
        }
        self.active_is_ping_pong = !self.active_is_ping_pong;
        let out = self.output.as_ref().unwrap();
        let ping_pong = self.ping_pong.as_ref().unwrap();
        if self.active_is_ping_pong {
            PostProcessWrite {
                source: &out.render_view,
                destination: &ping_pong.view,
            }
        } else {
            PostProcessWrite {
                source: &ping_pong.view,
                destination: &out.render_view,
            }
        }
    }

    pub(crate) fn depth_bind_group(&self) -> &wgpu::BindGroup {
        &self.output().depth_bind_group
    }

    pub(crate) fn clear_color(&self) -> wgpu::Color {
        self.output().clear_color
    }

    pub(crate) fn mark_dirty(&self) {
        self.output().texture_state.mark_dirty();
    }

    pub(crate) fn finalize(&self, encoder: &mut wgpu::CommandEncoder) {
        if !self.active_is_ping_pong {
            return;
        }
        let out = self.output();
        let ping_pong = self
            .ping_pong
            .as_ref()
            .expect("ping-pong buffer must exist when active");
        encoder.copy_texture_to_texture(
            ping_pong.texture.as_image_copy(),
            out.texture.as_image_copy(),
            out.size,
        );
    }
}

#[derive(Resource, Default)]
struct FrameEncoder(Option<wgpu::CommandEncoder>);

#[derive(SystemParam)]
pub struct RenderContext<'w> {
    encoder: ResMut<'w, FrameEncoder>,
}

impl RenderContext<'_> {
    pub fn encoder(&mut self) -> &mut wgpu::CommandEncoder {
        self.encoder
            .0
            .as_mut()
            .expect("frame encoder was not initialized")
    }
}

/// Always-present render profiler resource. GPU timer scopes are
/// **runtime-toggled** (`RANIM_PROFILE_GPU=1` at startup or
/// [`RenderProfiler::set_enabled`]): when off (the default) scope wrapping
/// is a pass-through and no queries are resolved or polled, so profiling
/// costs nothing; when on, each processed frame's scope tree is stored in
/// `last_frame_scopes`. `inner` is `None` when the device lacks timestamp
/// query support.
#[derive(Resource)]
pub struct RenderProfiler {
    pub(crate) inner: Option<wgpu_profiler::GpuProfiler>,
    enabled: std::sync::atomic::AtomicBool,
    /// GPU timer scopes of the most recent processed frame.
    pub(crate) last_frame_scopes: Option<Vec<wgpu_profiler::GpuTimerQueryResult>>,
}

impl RenderProfiler {
    pub(crate) fn new(_ctx: &WgpuContext) -> Self {
        Self {
            inner: wgpu_profiler::GpuProfiler::new(
                &_ctx.device,
                wgpu_profiler::GpuProfilerSettings::default(),
            )
            .ok(),
            enabled: std::sync::atomic::AtomicBool::new(
                std::env::var("RANIM_PROFILE_GPU").is_ok_and(|v| v != "0" && !v.is_empty()),
            ),
            last_frame_scopes: None,
        }
    }

    pub(crate) fn is_enabled(&self) -> bool {
        self.enabled.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub(crate) fn set_enabled(&self, on: bool) {
        self.enabled.store(on, std::sync::atomic::Ordering::Relaxed);
    }

    /// Run `f` with `pass` wrapped in a GPU timer scope labeled `label`.
    /// Pass-through while GPU timers are disabled or unsupported.
    pub fn scope_pass<R, T>(&self, label: &str, pass: &mut R, f: impl FnOnce(&mut R) -> T) -> T
    where
        R: wgpu_profiler::ProfilerCommandRecorder,
    {
        if !self.is_enabled() {
            return f(pass);
        }
        let Some(profiler) = self.inner.as_ref() else {
            return f(pass);
        };
        let mut scope = profiler.scope(label.to_string(), pass);
        f(&mut *scope)
    }
}

pub(crate) fn install_schedules(app: &mut SubApp) {
    app.update_schedule = Some(RenderUpdate.intern());
    app.init_resource::<FrameEncoder>()
        .init_schedule(RenderSchedule::Extract)
        .init_schedule(RenderSchedule::Prepare)
        .add_systems(RenderUpdate, render_update);
    app.configure_sets(
        RenderSchedule::View,
        (
            ViewPhase::Clear,
            ViewPhase::Compute,
            ViewPhase::Depth,
            ViewPhase::Color,
            ViewPhase::Resolve,
            ViewPhase::Transmissive,
            ViewPhase::PostProcess,
            ViewPhase::Overlay,
            ViewFinalize,
        )
            .chain(),
    );
    app.add_systems(RenderSchedule::View, clear.in_set(ViewPhase::Clear));
    app.add_systems(
        RenderSchedule::View,
        oit_resolve::resolve.in_set(ViewPhase::Resolve),
    );
    app.add_systems(RenderSchedule::View, finalize_target.in_set(ViewFinalize));

    app.add_systems(
        RenderGraph,
        (begin_frame, view_driver, submit, finish_frame).chain(),
    );
}

fn render_update(world: &mut World) {
    world.run_schedule(First);
    world.run_schedule(RenderSchedule::Extract);
    resolve_scene_order(world);
    world.run_schedule(RenderSchedule::Prepare);
    let _span = crate::cpu_probe::span("render_graph");
    world.run_schedule(RenderGraph);
}

fn begin_frame(ctx: Res<WgpuContext>, mut encoder: ResMut<FrameEncoder>) {
    encoder.0 = Some(
        ctx.device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default()),
    );
}

fn clear(mut render: RenderContext, target: Res<FrameTarget>, profiler: Res<RenderProfiler>) {
    let pass_desc = wgpu::RenderPassDescriptor {
        label: Some("Clear Pass"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            depth_slice: None,
            view: target.render_view(),
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(target.clear_color()),
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: target.depth_stencil_view(),
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Clear(1.0),
                store: wgpu::StoreOp::Store,
            }),
            stencil_ops: None,
        }),
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    };
    let encoder = render.encoder();
    let mut pass = encoder.begin_render_pass(&pass_desc);
    profiler.scope_pass("clear", &mut pass, |_| ());
}

fn finalize_target(mut render: RenderContext, target: Res<FrameTarget>) {
    target.finalize(render.encoder());
}

fn view_driver(world: &mut World) {
    world.run_schedule(RenderSchedule::View);
}

fn submit(
    ctx: Res<WgpuContext>,
    mut encoder: ResMut<FrameEncoder>,
    mut profiler: ResMut<RenderProfiler>,
) {
    let mut encoder = encoder.0.take().expect("frame encoder was not initialized");
    if profiler.is_enabled()
        && let Some(inner) = profiler.inner.as_mut()
    {
        inner.resolve_queries(&mut encoder);
    }
    ctx.queue.submit(Some(encoder.finish()));
}

fn finish_frame(
    target: Res<FrameTarget>,
    ctx: Res<WgpuContext>,
    mut profiler: ResMut<RenderProfiler>,
) {
    // Processing timer queries forces a device poll (a sync point), so it
    // only happens while GPU timers are explicitly enabled.
    if profiler.is_enabled()
        && let Some(inner) = profiler.inner.as_mut()
        && inner.end_frame().is_ok()
    {
        ctx.device
            .poll(wgpu::PollType::wait_indefinitely())
            .unwrap();
        if let Some(results) = inner.process_finished_frame(ctx.queue.get_timestamp_period()) {
            profiler.last_frame_scopes = Some(results);
        }
    }
    target.mark_dirty();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registered_phases_enforce_the_shared_view_order() {
        #[derive(Resource, Default)]
        struct ExecutionLog(Vec<&'static str>);

        let mut app = SubApp::new();
        app.init_resource::<ExecutionLog>();
        app.update_schedule = Some(RenderSchedule::View.intern());
        app.configure_sets(
            RenderSchedule::View,
            (
                ViewPhase::Clear,
                ViewPhase::Compute,
                ViewPhase::Depth,
                ViewPhase::Color,
                ViewPhase::Resolve,
                ViewPhase::Transmissive,
                ViewPhase::PostProcess,
                ViewPhase::Overlay,
                ViewFinalize,
            )
                .chain(),
        );
        // Deliberately register in reverse order.
        app.add_systems(
            RenderSchedule::View,
            (
                (|mut log: ResMut<ExecutionLog>| log.0.push("finalize")).in_set(ViewFinalize),
                (|mut log: ResMut<ExecutionLog>| log.0.push("overlay")).in_set(ViewPhase::Overlay),
                (|mut log: ResMut<ExecutionLog>| log.0.push("post_process"))
                    .in_set(ViewPhase::PostProcess),
                (|mut log: ResMut<ExecutionLog>| log.0.push("transmissive"))
                    .in_set(ViewPhase::Transmissive),
                (|mut log: ResMut<ExecutionLog>| log.0.push("resolve")).in_set(ViewPhase::Resolve),
                (|mut log: ResMut<ExecutionLog>| log.0.push("color")).in_set(ViewPhase::Color),
                (|mut log: ResMut<ExecutionLog>| log.0.push("depth")).in_set(ViewPhase::Depth),
                (|mut log: ResMut<ExecutionLog>| log.0.push("compute")).in_set(ViewPhase::Compute),
                (|mut log: ResMut<ExecutionLog>| log.0.push("clear")).in_set(ViewPhase::Clear),
            ),
        );
        app.update();
        assert_eq!(
            app.world().resource::<ExecutionLog>().0,
            [
                "clear",
                "compute",
                "depth",
                "color",
                "resolve",
                "transmissive",
                "post_process",
                "overlay",
                "finalize",
            ]
        );
    }

    #[test]
    fn render_update_runs_extraction_before_preparation_and_graph() {
        #[derive(Resource, Default)]
        struct ExecutionLog(Vec<&'static str>);

        let mut app = SubApp::new();
        install_schedules(&mut app);
        app.init_resource::<ExecutionLog>();
        app.add_systems(First, |mut log: ResMut<ExecutionLog>| {
            log.0.push("first");
        });
        app.add_systems(RenderSchedule::Extract, |mut log: ResMut<ExecutionLog>| {
            log.0.push("extract");
        });
        app.add_systems(RenderSchedule::Prepare, |mut log: ResMut<ExecutionLog>| {
            log.0.push("prepare");
        });
        // Replace only GPU execution; retain the installed update and prepare
        // schedules so this exercises their ordering without creating a device.
        app.add_schedule(Schedule::new(RenderGraph));
        app.add_systems(RenderGraph, |mut log: ResMut<ExecutionLog>| {
            log.0.push("graph")
        });

        app.update();
        app.update();
        assert_eq!(
            app.world().resource::<ExecutionLog>().0,
            ["first", "extract", "prepare", "graph"].repeat(2)
        );
    }
}
