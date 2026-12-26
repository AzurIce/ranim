#import "pele" as pele
# Schedule 渲染管线与自定义扩展

当渲染 `SubApp` 执行一次 `update()` 时，内部根调度 `RenderUpdate` 按严格的阶段顺序驱动整个渲染世界。所有渲染插件（无论是内置的 `VItemPlugin`、`MeshItemPlugin` 还是用户自定义管线）都通过公开的 **`RenderSchedule`** 与 **`ViewPhase`** 枚举挂载系统。

## 1. 单帧渲染调度全景

#pele.diagram(r#"""
flowchart TB
    F["bevy_app::First"] --> EX["RenderSchedule::Extract<br/>各 ExtractPlugin&lt;T&gt; 将帧批次提取为 ECS 组件/资源"]
    EX --> SO["resolve_scene_order（内置）<br/>将 SourceOrder (order, part) 归一为连续 SceneOrder(0..N)"]
    SO --> PR["RenderSchedule::Prepare<br/>准备相机 ViewportGpuPacket、按 SceneOrder 合并上传图元 GPU 缓冲"]
    PR --> RG["RenderGraph（内置帧编码器生命周期）"]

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

1. **`ViewPhase::Clear`（内置）**：统一将 `FrameTarget` 的颜色附件清为场景 `clear_color`，共享深度附件（`Depth32Float`）清为 `1.0`；
2. **`ViewPhase::Compute`**：执行绘制前所需的 GPU 计算（例如 `VItemPlugin` 在此计算每条贝塞尔路径的投影与屏幕空间紧包围盒）；
3. **`ViewPhase::Depth`**：**所有图元插件先只写共享深度缓冲**（不透明片元写入深度，半透明片元跳过）。当进入下一阶段时，深度缓冲里已经是全场景所有不透明几何的精确最近表面；
4. **`ViewPhase::Color`**：各图元插件读取共享深度缓冲绘制颜色——不透明片元直接写入 `FrameTarget::render_view()`；半透明片元先测试不被前方不透明几何遮挡，再通过原子操作压入 `ResolutionInfo` 的共享 OIT k-buffer 存储缓冲；
5. **`ViewPhase::Resolve`（内置）**：全屏 Pass 读取每个像素收集到的半透明片元层，按深度从后往前做 `OVER` 混合并叠合到颜色附件上；
6. **`ViewPhase::Transmissive`**：绘制依赖已合成背景颜色的折射/透射材质（如磨砂玻璃、水面）。插件可调用 `FrameTarget::snapshot_color` 抓取场景颜色，并以只读深度附件配合 `FrameTarget::depth_texture_view` 在同一 Pass 内兼顾前景遮挡与背景深度采样；
7. **`ViewPhase::PostProcess`**：可组合的全屏后处理阶段（暗角、辉光、色调映射等）。各插件通过 `FrameTarget::post_process_write` 获取 `(source, destination)` 乒乓视图，彼此无需协调中间纹理；若总计触发了奇数次乒乓切换，末尾私有 `ViewFinalize` 会自动将结果拷回调用方输出纹理；
8. **`ViewPhase::Overlay`**：位于后处理之后的屏幕空间叠加层（HUD、字幕、水印），不受后处理滤镜影响。

因此，**只要你的自定义管线遵守对应 `ViewPhase` 约定，就能与内置 `VItem` / `MeshItem` 及其他扩展插件无缝协作**，且无需关心插件之间的注册先后顺序。

## 2. 渲染世界内置资源与系统参数速查

在 `RenderSchedule` 的任意系统中，可以直接通过 Bevy ECS 参数注入以下基础设施（均位于 `ranim_render`，且 `ranim_render` 已 re-export `bevy_app`、`bevy_ecs`、`bytemuck`、`wgpu`）：

| 资源 / SystemParam | 类型与主要接口 | 用途 |
|---|---|---|
| **`Res<WgpuContext>`** | `ctx.device` / `ctx.queue` / `ctx.adapter` | 访问当前渲染实例的 wgpu 设备与命令队列 |
| **`Res<ShaderRegistry>`** | `register_default` / `register` / `create_shader_module` / `set_feature` | 运行时 WESL 着色器模块注册表与按需链接器；支持跨 crate `import` 与内置插槽覆写 |
| **`Res<PipelinesPool>`** | `get_or_init::<P>(&ctx)` / `get_or_init_with(\|\| ...)` | 按类型懒初始化并缓存管线对象（依赖 `ShaderRegistry` 或 `LightingBindings` 时使用 `get_or_init_with`） |
| **`Res<RenderDimensions>`** | `width: u32`, `height: u32` | 当前渲染目标的像素宽高 |
| **`ResMut<FrameTarget>`** | `render_view()` / `color_format()`<br/>`depth_stencil_view()` / `depth_texture_view()`<br/>`snapshot_color(&ctx, enc)` / `post_process_write(&ctx)` | 当前帧的颜色与深度视图、背景抓取快照（GrabPass）及后处理乒乓缓冲管理 |
| **`Res<ResolutionInfo>`** | `resolution.bind_group()`（惯例为 `@group(0)`） | 屏幕尺寸/OIT 层数 Uniform，以及 3 个可读写 OIT Storage Buffers（像素计数、打包颜色、深度） |
| **`Res<ViewportGpuPacket>`** | `viewport.bind_group()` / `viewport.uniform_buffer()`<br/>`ViewportUniform::as_bind_group_layout_entry(0)` | 由 `CameraFramePlugin` 在 `Prepare` 更新：相机 `proj` / `view` / `inv_view_proj`、`cam_pos`、半视口尺寸与 `SceneOrder` 深度偏置步长 |
| **`Option<Res<LightingBindings>>`** | `lighting.layout()` / `lighting.bind_group()`（`@group(1)`） | 可选的自定义光照绑定组资源；存在时替代默认 `@group(1)`（要求 `@binding(0)` 保留相机 Uniform，`@binding(1..)` 挂载自定义光源） |
| **`RenderContext<'w>`** | `render.encoder() -> &mut CommandEncoder` | 在 `View` 阶段获取当前帧唯一的命令编码器，用于 `begin_compute_pass` 或 `begin_render_pass` |
| **`Res<RenderProfiler>`** | `profiler.scope_pass("label", &mut pass, \|pass\| ...)` | 为 Compute / Render Pass 包裹运行时开关的 GPU 计时域（关闭时零开销直通，开启时自动显示在 Preview 的 GPU Profiler 面板中） |
| **`SceneOrder`**（组件） | `Query<(&SceneOrder, &MyComponent)>` | 由框架在 `Extract` 与 `Prepare` 之间自动生成；`Prepare` 系统应显式按 `order.0` 排序后再打包上传，切勿依赖 ECS Query 迭代顺序 |

## 3. 由浅入深的三层扩展方式

根据需求复杂度，扩展 Ranim 渲染能力有三个递进层级：

### Level 1：组合现有图元（零 GPU 代码，覆盖 90% 场景）

如果自定义物件或模拟状态最终可以用圆、线段、曲线或三角网格表达，**不需要写任何 ECS 系统或 Shader**——只需实现 `Extract` 委托给内置物件，并在项目的 `RenderSetup` 中注册 `ExtractPlugin<MyType>`（完整示例见仓库 `example-packages/render_plugin`）：

```rust
use ranim::{
    glam::DVec3,
    items::{RanimItemsPlugin, mesh::Sphere, vitem::geometry::Line},
    prelude::*,
    render::{RenderSetup, extract::{Extract, ExtractContext, ExtractPlugin}},
};

#[derive(Clone)]
pub struct Pendulum {
    pub bob_pos: DVec3,
}

impl Extract for Pendulum {
    fn extract(&self, ctx: &mut ExtractContext<'_>) {
        Line::new(DVec3::ZERO, self.bob_pos).extract(ctx);
        ctx.with_transform(Translation(self.bob_pos).into(), |ctx| {
            Sphere::new(0.2).extract(ctx);
        });
    }
}

// 在项目初始化或 Plugin::build 中注册：
app.insert_resource(RenderSetup::new(|render_app| {
    render_app.add_plugins((
        RanimItemsPlugin,
        ExtractPlugin::<Pendulum>::default(),
    ));
}));
```

### Level 2：自定义渲染组件 + `Prepare` 阶段上传

当你需要维护专属的渲染世界组件或全局 Uniform（例如内置的 `CameraFramePlugin`）时，在 `Extract` 中使用 `ctx.entity::<MyRenderComp>()` 写入组件，并在 `RenderSchedule::Prepare` 中查询整理数据上传到 GPU 缓冲。外部 crate 仅依赖 `ranim` 时，只需补充 `use ranim::bevy_ecs;` 即可让 `#[derive(Component)]` / `#[derive(Resource)]` 正常展开，无需额外在 `Cargo.toml` 中添加 `bevy_ecs`：

```rust
use ranim::bevy_ecs;
use ranim::bevy_ecs::prelude::*;
use ranim::render::{
    extract::{Extract, ExtractContext, ExtractPlugin},
    schedule::RenderSchedule,
    utils::WgpuContext,
    world::SceneOrder,
};

#[derive(Clone, PartialEq, Component)]
pub struct GlowMarker {
    pub pos: [f32; 3],
    pub intensity: f32,
}

impl Extract for GlowMarker {
    fn extract(&self, ctx: &mut ExtractContext<'_>) {
        let mut entity = ctx.entity::<GlowMarker>();
        // 比对后再写入，保留 Changed<GlowMarker> 增量检测
        if entity.get::<GlowMarker>() != Some(self) {
            entity.insert(self.clone());
        }
    }
}

fn prepare_glow_markers(
    ctx: Res<WgpuContext>,
    mut gpu_buf: ResMut<GlowGpuBuffer>,
    query: Query<(&SceneOrder, &GlowMarker)>,
) {
    let mut markers: Vec<_> = query.iter().collect();
    markers.sort_by_key(|(order, _)| order.0); // 显式按场景顺序排列
    gpu_buf.upload(&ctx, &markers);
}
```

### Level 3：挂载自定义 WGSL 管线到 `ViewPhase`

若要引入全新的着色器（例如自定义粒子点云、体积光线步进或专用 SDF 图元），只需再实现 `GpuResource` 管线对象，并将绘制系统挂入 `RenderSchedule::View` 的对应 `ViewPhase`：

```rust
use bevy_app::{App, Plugin};
use bevy_ecs::{prelude::*, schedule::IntoScheduleConfigs};
use ranim_render::{
    primitives::viewport::ViewportGpuPacket,
    resource::{GpuResource, OUTPUT_TEXTURE_FORMAT, PipelinesPool},
    schedule::{FrameTarget, RenderContext, RenderProfiler, RenderSchedule, ViewPhase},
    utils::WgpuContext,
};

/// 1. 实现 GpuResource，交由 PipelinesPool 按类型懒初始化并缓存
pub struct GlowPipeline(wgpu::RenderPipeline);

impl GpuResource for GlowPipeline {
    fn new(ctx: &WgpuContext) -> Self {
        // 使用 ctx.device 创建 shader module、pipeline layout（目标格式 OUTPUT_TEXTURE_FORMAT，
        // 深度格式 Depth32Float）与 wgpu::RenderPipeline ...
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

在此基础上，外部插件可以沿三条正交轴扩展管线（完整综合样例见仓库 `examples/frosted_wire_glass`）：

1. **自定义光照系统**：插入 `LightingBindings` 接管 `@group(1)`（`@binding(0)` 复用 `ViewportGpuPacket::uniform_buffer()`，`@binding(1..)` 挂载自定义光源缓冲，把 `@group(3)` 完整留给材质），并调用 `shaders.register("ranim_items::mesh::shading", ...)` 替换 `shade(surface: MeshSurface) -> vec4<f32>`，即可零侵入切换整个场景的 3D 网格光照模型。
2. **自定义透射 / 折射材质**：将绘制系统挂入 `ViewPhase::Transmissive`，先用 `target.snapshot_color(&ctx, encoder)` 抓取已合成的背景（同时包含 3D `MeshItem` 与 2D `VItem`/OIT），再在 Render Pass 中使用**只读深度附件**（`depth_ops: None` + `depth_write_enabled: Some(false)`）并绑定 `target.depth_texture_view()`，即可在单次 Pass 中同时完成前景硬件深度遮挡与背景光学深度重建（`world_pos_from_depth`）。
3. **可组合全屏后处理**：将全屏 Pass 挂入 `ViewPhase::PostProcess` 并调用 `target.post_process_write(&ctx)` 读写乒乓缓冲；多个后处理插件可直接叠加，引擎私有 `ViewFinalize` 会在需要时自动回写最终输出纹理。

下一节剖析的两个内置插件正是这套 Schedule 与 `ShaderRegistry` 的完整生产级实现。
