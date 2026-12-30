#import "pele" as pele
# Schedule 渲染管线与自定义扩展

当渲染 `SubApp` 执行一次 `update()` 时，内部根调度 `RenderUpdate` 按严格的阶段顺序驱动整个渲染世界。所有渲染插件（无论是内置的 `VItemPlugin`、`MeshItemPlugin`、`BillboardPlugin` 还是用户自定义管线）都通过公开的 **`RenderSchedule`**、**`ExtractPhase`** 与 **`ViewPhase`** 枚举挂载系统。

## 1. 单帧渲染调度全景

#pele.diagram(r#"""
flowchart TB
    F["bevy_app::First"] --> EX["RenderSchedule::Extract（3 个有序 ExtractPhase）"]
    EX --> PR["RenderSchedule::Prepare<br/>合成 ClearColor、更新 ViewportGpuPacket、按 SceneOrder 上传 GPU Buffer"]
    PR --> RG["RenderGraph（帧编码器生命周期）"]

    subgraph EX_INNER["RenderSchedule::Extract 内部阶段（ExtractPhase）"]
        direction LR
        E1["1. SyncEntities<br/>sync_frame_entities<br/>Entity 生灭与 SceneOrder"] --> E2["2. ExtractComponents<br/>各 ExtractPlugin&lt;C&gt;<br/>按列增量同步与清理陈旧组件"]
        E2 --> E3["3. PostExtract<br/>跨组件后处理<br/>例如 BillboardPlugin 覆写 RenderTransform"]
    end

    EX --> EX_INNER

    subgraph RG_INNER["RenderGraph 内部串联步骤"]
        direction TB
        B["begin_frame：创建 wgpu::CommandEncoder"] --> V["RenderSchedule::View（8 个公共 ViewPhase + 私有 ViewFinalize）"]
        V --> S["submit：解析 profiler 查询并提交队列"]
        S --> FN["finish_frame：可选 GPU 计时轮询 + 标记输出纹理 dirty"]
    end

    RG --> RG_INNER

    subgraph VP["RenderSchedule::View 内的公共阶段（ViewPhase）"]
        direction LR
        C1["1. Clear<br/>清屏与深度重置"] --> C2["2. Compute<br/>前置计算着色器"]
        C2 --> C3["3. Depth<br/>不透明深度预写"]
        C3 --> C4["4. Color<br/>着色 + OIT 收集"]
        C4 --> C5["5. Resolve<br/>OIT 排序合成"]
        C5 --> C6["6. Transmissive<br/>折射/透射材质"]
        C6 --> C7["7. PostProcess<br/>全屏乒乓后处理"]
        C7 --> C8["8. Overlay<br/>HUD/屏幕叠加层"]
    end
"""#)

### 为什么所有插件共享有序的 `ViewPhase`？

Ranim 同时支持 2D/3D 矢量路径（SDF）、3D 三角网格以及任意用户自定义管线（折射材质、后处理、屏幕叠加层）。如果每个插件各自独立清屏、独立跑完深度和半透明混合，不同图元类型之间的前后穿插与半透明交叠就会出错。

通过将 `RenderSchedule::View` 拆为八个全局串联（`.chain()`）的公共 `ViewPhase`（末尾附带私有 `ViewFinalize`）：

1. **`ViewPhase::Clear`（内置）**：将 `FrameTarget::render_view()` 清为当前帧的 `target.clear_color()`，共享深度附件（`Depth32Float`）清为 `1.0`；
2. **`ViewPhase::Compute`**：执行绘制前所需的 GPU 计算（例如 `VItemPlugin` 在此计算控制点平面投影、屏幕紧包围盒以及虚线弧长）；
3. **`ViewPhase::Depth`**：**所有图元插件先只写共享深度缓冲**（不透明片元写入深度，半透明片元跳过）。进入下一阶段时，深度缓冲里已经是全场景所有不透明几何的精确最近表面；
4. **`ViewPhase::Color`**：各图元插件读取共享深度缓冲绘制颜色——不透明片元直接写入 `FrameTarget::render_view()`；半透明片元通过原子操作压入 `ResolutionInfo` 的共享 OIT k-buffer 存储缓冲；
5. **`ViewPhase::Resolve`（内置）**：全屏 Pass 读取每个像素收集到的半透明片元层，剔除被不透明深度遮挡的层，按深度从后往前做 `OVER` 混合并叠合到颜色附件上，随后清零像素计数缓冲；
6. **`ViewPhase::Transmissive`**：绘制依赖已合成背景颜色的折射/透射材质（如磨砂玻璃、水面）。插件可调用 `FrameTarget::snapshot_color` 抓取场景颜色，并以只读深度附件配合 `FrameTarget::depth_texture_view` 在同一 Pass 内兼顾前景遮挡与背景深度采样；
7. **`ViewPhase::PostProcess`**：可组合的全屏后处理阶段（暗角、辉光、色调映射等）。各插件通过 `FrameTarget::post_process_write` 获取 `(source, destination)` 乒乓视图，彼此无需协调中间纹理；若触发了奇数次乒乓切换，末尾私有 `ViewFinalize` 会自动将结果拷回调用方输出纹理；
8. **`ViewPhase::Overlay`**：位于后处理之后的屏幕空间叠加层（HUD、字幕、水印），不受后处理滤镜影响。

### 动态 `ClearColor` 的合成规则

`build_render_app` 默认安装了 `ClearColorPlugin`，支持把 `ranim_core::color::ClearColor` 当作普通动画物件放进场景时间线（可以做颜色渐变、透明度切换或多层背景叠合）：

1. 在 `ExtractPhase::ExtractComponents`，`ExtractPlugin::<ClearColor>` 将当前帧所有活跃的 `ClearColor` 实体提取到渲染世界；
2. 在 `RenderSchedule::Prepare`，`prepare_clear_color` 查询 `Query<(&SceneOrder, &ClearColor)>` 并调用 `resolve_clear_color`：
   - 若本帧没有活跃的 `ClearColor`，`FrameTarget` 自动回退到宿主传入的静态默认值（即 `#[scene(clear_color = ...)]`）；
   - 若只有一个 `ClearColor`（包括半透明或完全透明的 `ClearColor::TRANSPARENT`），原样保留其 RGBA 值，支持透明底图与透明视频导出；
   - 若同时存在多个活跃 `ClearColor`，按 `SceneOrder` 升序在线性 sRGB 空间依次做标准 alpha-over 混合（后声明的叠在先声明的上方）；
3. 最终结果写入 `FrameTarget`（并同步记录在 `ResolvedClearColor` Resource 中），供紧随其后的 `ViewPhase::Clear` 清屏使用。

### OIT 收集与 sRGB 编码细节

在 `ViewPhase::Color` 中，所有支持半透明的内置管线都会调用 `ranim_render::frame::output_color_or_oit(frag_pos, color, depth)`：

- 当 `color.a >= 0.99` 时直接输出到颜色和深度附件；
- 当 `color.a < 0.99` 时，原子递增 `pixel_count[pixel_idx]`，在 `oit_layers` 上限内将颜色和深度写入 `oit_colors`（`u32`）与 `oit_depths`（`f32`），然后 `discard`；
- **为什么写入 OIT 时要做 sRGB 编码**：`oit_colors` 用 `pack4x8unorm` 将四通道压缩进 1 个 `u32`（每通道 8 bit）。如果直接把线性光 RGB 压进 8 bit，暗部精度不足会出现明显色带。因此 `pack_color` 在打包前先把 `rgb` 做 `linear_to_srgb` 编码（`alpha` 保持线性），到了 `ViewPhase::Resolve` 的 `ranim_render::oit_resolve` 着色器里，再通过 `unpack_color` 做 `srgb_to_linear` 解码，回到线性空间做从后向前的 alpha-over 混合。

## 2. 渲染世界内置资源与系统参数速查

在 `RenderSchedule` 的任意系统中，可以直接通过 Bevy ECS 参数注入以下基础设施（均位于 `ranim_render`，且 `ranim_render` 已重导出 `bevy_app`、`bevy_ecs`、`bytemuck`、`wgpu`）：

| 资源 / SystemParam | 类型与主要接口 | 用途 |
|---|---|---|
| **`Res<WgpuContext>`** | `ctx.device` / `ctx.queue` / `ctx.adapter` | 访问当前渲染实例的 wgpu 设备与命令队列 |
| **`Res<ShaderRegistry>`** | `register_default` / `register` / `create_shader_module` / `set_feature` | 运行时 WESL 着色器模块注册表与按需链接器；支持跨 crate `import` 与内置插槽覆写 |
| **`Res<PipelinesPool>`** | `get_or_init::<P>(&ctx)` / `get_or_init_with(\|\| ...)` | 按类型懒初始化并缓存管线对象（依赖 `ShaderRegistry` 或 `LightingBindings` 时使用 `get_or_init_with`） |
| **`Res<RenderDimensions>`** | `width: u32`, `height: u32` | 当前渲染目标的像素宽高 |
| **`ResMut<FrameTarget>`** | `render_view()` / `color_format()`<br/>`depth_stencil_view()` / `depth_texture_view()`<br/>`snapshot_color(&ctx, enc)` / `post_process_write(&ctx)`<br/>`clear_color()` / `set_clear_color(...)` / `reset_clear_color()` | 当前帧的颜色与深度视图、背景抓取快照（GrabPass）、后处理乒乓缓冲及清屏色管理 |
| **`Res<ResolutionInfo>`** | `resolution.bind_group()`（惯例为 `@group(0)`） | 屏幕尺寸/OIT 层数 Uniform，以及 3 个可读写 OIT Storage Buffers（像素计数、打包颜色、深度） |
| **`Res<ViewportGpuPacket>`** | `viewport.bind_group()` / `viewport.uniform_buffer()`<br/>`ViewportUniform::as_bind_group_layout_entry(0)` | 由 `CameraFramePlugin` 在 `Prepare` 更新：相机 `proj` / `view` / `inv_view_proj`、`cam_pos`、半视口尺寸与 `SceneOrder` 深度偏置步长 |
| **`Option<Res<LightingBindings>>`** | `lighting.layout()` / `lighting.bind_group()`（`@group(1)`） | 可选的自定义光照绑定组资源；存在时替代默认 `@group(1)`（要求 `@binding(0)` 保留相机 Uniform，`@binding(1..)` 挂载自定义光源） |
| **`RenderContext<'w>`** | `render.encoder() -> &mut CommandEncoder` | 在 `View` 阶段获取当前帧唯一的命令编码器，用于 `begin_compute_pass` 或 `begin_render_pass` |
| **`Res<RenderProfiler>`** | `profiler.scope_pass("label", &mut pass, \|pass\| ...)` | 为 Compute / Render Pass 包裹运行时开关的 GPU 计时域（关闭时零开销直通，开启时显示在 Preview 的 GPU Profiler 面板中） |
| **`SceneOrder` / `RenderTransform`**（组件） | `Query<(&SceneOrder, &MyComponent, Option<&RenderTransform>)>` | 由 `SyncEntities` 与内置 `ExtractPlugin<WorldTransform>` 自动挂到共享 Entity 上；`Prepare` 系统应显式按 `order.0` 排序后再上传 |

## 3. 由浅入深的三层扩展方式

根据需求复杂度，扩展 Ranim 渲染能力有三个递进层级：

### Level 1：纯 CPU `Lower` 组合现有图元（零 GPU 代码，无需 `RenderSetup`）

如果自定义物件或物理模拟状态最终能用内置的曲线、几何原语或三维网格表达，**不需要写任何 ECS 系统、Shader，甚至不需要配置 `RenderSetup`**。只需在纯 CPU 侧派生 `#[derive(Lower)]` 或手写 `impl Lower` 展开为内置图元（完整示例见仓库 `example-packages/render_plugin`）：

```rust
use ranim::{
    glam::DVec3,
    items::{mesh::Sphere, vitem::geometry::Line},
    prelude::*,
};

#[derive(Clone)]
pub struct Pendulum {
    pub bob_pos: DVec3,
}

impl Lower for Pendulum {
    fn lower(self, ctx: &mut LowerContext<'_>) {
        ctx.with_id(0usize, |ctx| {
            Line::new(DVec3::ZERO, self.bob_pos).lower(ctx);
        });
        ctx.with_id(1usize, |ctx| {
            Sphere::new(0.2)
                .transformed(Translation(self.bob_pos))
                .lower(ctx);
        });
    }
}
```

写完后直接把 `Pendulum` 放进场景时间线即可——外层的 `Transformed`、`VStyled`、`MStyled`、`Billboard` 和时间线 `.with_scope(...)` 都会自动向下生效，由默认的 `RanimItemsPlugin` 开箱即用绘制。

### Level 2：自定义叶子组件 + `ExtractComponent` + `Prepare` 上传

当你需要维护专属的渲染世界组件或全局 Uniform 时，给 CPU 类型加上 `#[derive(Lower)]` 与 `#[lower(leaf)]`，实现 `ExtractComponent`，并通过 `ExtractPlugin<C>` 接入 `ExtractPhase::ExtractComponents`。外部 crate 仅依赖 `ranim` 时，补充 `use ranim::bevy_ecs;` 即可展开 `#[derive(Component)]` / `#[derive(Resource)]`：

```rust
use ranim::bevy_ecs;
use ranim::bevy_ecs::prelude::*;
use ranim::prelude::*;
use ranim::render::{
    RenderTransform, SceneOrder,
    extract::{ExtractComponent, ExtractPlugin},
    schedule::RenderSchedule,
    utils::WgpuContext,
};

#[derive(Clone, PartialEq, Lower)]
#[lower(leaf)]
pub struct GlowMarker {
    pub intensity: f32,
}

#[derive(Component, Clone, PartialEq)]
pub struct RenderGlowMarker {
    pub intensity: f32,
}

impl ExtractComponent for GlowMarker {
    type Target = RenderGlowMarker;

    fn extract(&self) -> Self::Target {
        RenderGlowMarker {
            intensity: self.intensity,
        }
    }
}

fn prepare_glow_markers(
    ctx: Res<WgpuContext>,
    mut gpu_buf: ResMut<GlowGpuBuffer>,
    // RenderTransform 由内置 ExtractPlugin<WorldTransform>（及 BillboardPlugin）自动提供
    query: Query<(&SceneOrder, &RenderGlowMarker, Option<&RenderTransform>)>,
) {
    let mut markers: Vec<_> = query.iter().collect();
    markers.sort_by_key(|(order, _, _)| order.0);
    gpu_buf.upload(&ctx, &markers);
}
```

`ExtractPlugin::<GlowMarker>::default()` 会自动按 `FrameEntities` 增量同步 `RenderGlowMarker`、保留 Bevy `Changed<RenderGlowMarker>` 追踪并在实体失去该组件时自动移除。如果还需要像 `BillboardPlugin` 一样在所有组件列都提取完毕后做跨实体二次计算，把系统挂到 `RenderSchedule::Extract` 的 `.in_set(ExtractPhase::PostExtract)` 即可。

### Level 3：挂载自定义 WGSL/WESL 管线到 `ViewPhase`

若要引入全新的着色器（例如自定义粒子点云、体积光线步进或专用 SDF 图元），只需再实现 `GpuResource` 管线对象，并将绘制系统挂入 `RenderSchedule::View` 的对应 `ViewPhase`：

```rust
use ranim::bevy_ecs::{prelude::*, schedule::IntoScheduleConfigs};
use ranim::{App, Plugin};
use ranim::render::{
    extract::ExtractPlugin,
    primitives::viewport::ViewportGpuPacket,
    resource::{GpuResource, PipelinesPool},
    schedule::{FrameTarget, RenderContext, RenderProfiler, RenderSchedule, ViewPhase},
    utils::WgpuContext,
    wgpu,
};

/// 1. 实现 GpuResource，交由 PipelinesPool 按类型懒初始化并缓存
pub struct GlowPipeline(wgpu::RenderPipeline);

impl GpuResource for GlowPipeline {
    fn new(ctx: &WgpuContext) -> Self {
        // 使用 ctx.device 创建 shader module、pipeline layout 与 wgpu::RenderPipeline ...
        todo!()
    }
}

/// 2. 在 ViewPhase::Color 阶段编码 RenderPass
fn draw_glow_color(
    mut render: RenderContext,
    ctx: Res<WgpuContext>,
    pipelines: Res<PipelinesPool>,
    target: Res<FrameTarget>,
    viewport: Res<ViewportGpuPacket>,
    gpu_buf: Res<GlowGpuBuffer>,
    profiler: Res<RenderProfiler>,
) {
    if gpu_buf.is_empty() {
        return;
    }
    let pipeline = pipelines.get_or_init::<GlowPipeline>(&ctx);
    let mut pass = render.encoder().begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("Glow Color Pass"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target.render_view(),
            resolve_target: None,
            depth_slice: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Load, // 保留 Clear 与其他管线已绘制的内容
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: target.depth_stencil_view(),
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Load, // 读取 ViewPhase::Depth 已写入的全场景深度
                store: wgpu::StoreOp::Store,
            }),
            stencil_ops: None,
        }),
        ..Default::default()
    });

    // 包裹在 scope_pass 中，Preview 的 GPU Profiler 面板即可直接看到 "glow::color" 耗时
    profiler.scope_pass("glow::color", &mut pass, |pass| {
        pass.set_pipeline(&pipeline.0);
        pass.set_bind_group(0, viewport.bind_group(), &[]);
        pass.set_bind_group(1, gpu_buf.bind_group(), &[]);
        pass.draw(0..4, 0..gpu_buf.count());
    });
}

/// 3. 封装为标准 Bevy Plugin，安装到项目的 RenderSetup 中
pub struct GlowPlugin;

impl Plugin for GlowPlugin {
    fn build(&self, render_app: &mut App) {
        let ctx = render_app.world().resource::<WgpuContext>().clone();
        render_app
            .insert_resource(GlowGpuBuffer::new(&ctx))
            .add_plugins(ExtractPlugin::<GlowMarker>::default())
            .add_systems(RenderSchedule::Prepare, prepare_glow_markers)
            .add_systems(
                RenderSchedule::View,
                draw_glow_color.in_set(ViewPhase::Color),
            );
    }
}
```

如果你的自定义管线存在不透明几何，按同样方式再注册一个只写 `target.depth_stencil_view()` 的系统到 `.in_set(ViewPhase::Depth)` 即可与全场景图元实现双向深度遮挡。

## 4. WESL 模块化着色器与三轴渲染扩展

所有内置着色器均采用 **WESL**（WGSL Extended Shading Language）组织在各 crate 根目录的 `shaders/` 下，并在运行时统一注册进 `ShaderRegistry` Resource（命名空间与 Cargo crate 1:1 对应：`ranim_render::*`、`ranim_items::*`）：

- **复用引擎模块**：下游着色器可直接 `import ranim_render::view::{cam_uniforms, camera_world_pos, world_pos_from_depth};`、`import ranim_render::fullscreen::{FullscreenVertexOutput, fullscreen_vertex};` 或 `import ranim_items::mesh::base::MeshSurface;`；在 crate 根目录放置 `wesl.toml` 声明 `[dependencies]` 即可获得 `wgsl-analyzer` 零报错静态检查与跨包跳转。
- **顺序无关的插槽覆写**：内置着色器一律使用 `shaders.register_default(path, src)` 注册；插件调用 `shaders.register(path, src)` 即可覆写对应模块，无论插件在 `RanimItemsPlugin` 之前还是之后添加，用户覆写始终生效。

在此基础上，外部插件可以沿三条独立方向扩展管线（完整综合样例见仓库 `examples/frosted_wire_glass`）：

1. **自定义光照系统**：插入 `LightingBindings` 接管 `@group(1)`（`@binding(0)` 复用 `ViewportGpuPacket::uniform_buffer()`，`@binding(1..)` 挂载自定义光源缓冲，把 `@group(3)` 完整留给材质），并调用 `shaders.register("ranim_items::mesh::shading", ...)` 替换 `shade(surface: MeshSurface) -> vec4<f32>`，即可零侵入切换整个场景的 3D 网格光照模型。
2. **自定义透射 / 折射材质**：将绘制系统挂入 `ViewPhase::Transmissive`，先用 `target.snapshot_color(&ctx, encoder)` 抓取已合成的背景（同时包含 3D `MeshItem` 与 2D `VItem`/OIT），再在 Render Pass 中使用**只读深度附件**（`depth_ops: None` + `depth_write_enabled: Some(false)`）并绑定 `target.depth_texture_view()`，即可在单次 Pass 中同时完成前景硬件深度遮挡与背景光学深度重建（`world_pos_from_depth`）。
3. **可组合全屏后处理**：将全屏 Pass 挂入 `ViewPhase::PostProcess` 并调用 `target.post_process_write(&ctx)` 读写乒乓缓冲；多个后处理插件可直接叠加，引擎私有 `ViewFinalize` 会在需要时自动回写最终输出纹理。

下一节剖析的两个内置插件正是这套 Schedule 与 `ShaderRegistry` 的完整生产级实现。
