#import "../../_components/pele/lib.not" as pele;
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
        B["begin_frame：创建 wgpu::CommandEncoder"] --> V["RenderSchedule::View（5 个按序 chain 的 ViewPhase）"]
        V --> S["submit：解析 profiler 查询并提交队列"]
        S --> FN["finish_frame：可选 GPU 计时轮询 + 标记输出纹理 dirty"]
    end

    RG --> RG_INNER

    subgraph VP["RenderSchedule::View 内的公共阶段（ViewPhase）"]
        direction LR
        C1["1. Clear<br/>清空颜色与深度附件"] --> C2["2. Compute<br/>前置计算着色器"]
        C2 --> C3["3. Depth<br/>所有管线不透明深度预写"]
        C3 --> C4["4. Color<br/>不透明着色 + 透明片元写入 OIT"]
        C4 --> C5["5. Resolve<br/>全屏排序合成 OIT 半透明层"]
    end
"""#)

### 为什么所有插件共享 `Compute → Depth → Color → Resolve`？

Ranim 同时支持 2D/3D 矢量路径（SDF）、3D 三角网格以及任意用户自定义管线。如果每个插件各自独立清屏、独立跑完深度和半透明混合，不同图元类型之间的前后穿插与半透明交叠就会出错。

通过将 `RenderSchedule::View` 拆为五个全局串联（`.chain()`）的 `ViewPhase`：

1. **`ViewPhase::Clear`（内置）**：统一将 `FrameTarget` 的颜色附件清为场景 `clear_color`，共享深度附件（`Depth32Float`）清为 `1.0`；
2. **`ViewPhase::Compute`**：执行绘制前所需的 GPU 计算（例如 `VItemPlugin` 在此计算每条贝塞尔路径的投影与屏幕空间紧包围盒）；
3. **`ViewPhase::Depth`**：**所有图元插件先只写共享深度缓冲**（不透明片元写入深度，半透明片元跳过）。当进入下一阶段时，深度缓冲里已经是全场景所有不透明几何的精确最近表面；
4. **`ViewPhase::Color`**：各图元插件读取共享深度缓冲绘制颜色——不透明片元直接写入 `FrameTarget::render_view()`；半透明片元先测试不被前方不透明几何遮挡，再通过原子操作压入 `ResolutionInfo` 的共享 OIT k-buffer 存储缓冲；
5. **`ViewPhase::Resolve`（内置）**：全屏 Pass 读取每个像素收集到的半透明片元层，按深度从后往前做 `OVER` 混合并叠合到颜色附件上。

因此，**只要你的自定义管线遵守 `Depth` 与 `Color` 阶段约定，它就能自动与内置的 `VItem` 和 `MeshItem` 实现像素级准确的相互遮挡与跨管线半透明合成**，且无需关心插件之间的注册先后顺序。

## 2. 渲染世界内置资源与系统参数速查

在 `RenderSchedule` 的任意系统中，可以直接通过 Bevy ECS 参数注入以下基础设施（均位于 `ranim_render`）：

| 资源 / SystemParam | 类型与主要接口 | 用途 |
|---|---|---|
| **`Res<WgpuContext>`** | `ctx.device` / `ctx.queue` / `ctx.adapter` | 访问当前渲染实例的 wgpu 设备与命令队列 |
| **`Res<PipelinesPool>`** | `pipelines.get_or_init::<P>(&ctx) -> Arc<P>` | 按类型懒初始化并缓存实现了 `GpuResource` 的管线或布局对象 |
| **`Res<RenderDimensions>`** | `width: u32`, `height: u32` | 当前渲染目标的像素宽高 |
| **`Res<FrameTarget>`** | `target.render_view()`（`Rgba8UnormSrgb`）<br/>`target.depth_stencil_view()`（`Depth32Float`） | 当前帧的颜色渲染目标视图与共享深度模板视图 |
| **`Res<ResolutionInfo>`** | `resolution.bind_group()`（惯例为 `@group(0)`） | 包含屏幕尺寸/OIT 层数 Uniform，以及 3 个可读写 OIT Storage Buffers（像素计数、打包颜色、深度） |
| **`Res<ViewportGpuPacket>`** | `viewport.bind_group()`（惯例为 `@group(1)`） | 由 `CameraFramePlugin` 在 `Prepare` 阶段更新：相机 `proj` / `view` 矩阵、半视口尺寸与 `SceneOrder` 深度偏置步长 |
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

当你需要维护专属的渲染世界组件或全局 Uniform（例如内置的 `CameraFramePlugin`）时，在 `Extract` 中使用 `ctx.entity::<MyRenderComp>()` 写入组件，并在 `RenderSchedule::Prepare` 中查询整理数据上传到 GPU 缓冲：

```rust
use bevy_ecs::prelude::*;
use ranim_render::{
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

如果你的自定义管线存在不透明几何，按同样方式再注册一个只写 `target.depth_stencil_view()` 的系统到 `.in_set(ViewPhase::Depth)` 即可与全场景图元实现双向深度遮挡。下一节剖析的两个内置插件正是这一模式的完整生产级实现。
