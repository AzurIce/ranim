#import "pele" as pele
# Render：渲染世界与 Schedule 管线

Ranim 的核心层（`ranim-core`）完全不依赖 GPU，场景与动画逻辑也不驻留在 ECS World 中。渲染器（`ranim-render`）是一个**独立的 Bevy `SubApp`**——它只在帧边界接收已经由 CPU 拍平的 SoA [`EvaluatedFrame`](../lower-and-extract.md)，在渲染世界中完成三阶段实体与组件同步、GPU 缓冲准备与多阶段绘制编码。

#pele.diagram(r#"""
flowchart LR
    subgraph Main["项目主层（纯 CPU）"]
        S["SealedRanimScene<br/>SceneEvaluator::sample_at"] --> EF["SoA EvaluatedFrame<br/>entities + 按 TypeId 分列的组件数组"]
        RS["RenderSetup Resource<br/>可重放的渲染插件配置"]
    end
    subgraph Sub["独立渲染 SubApp（RanimRenderApp）"]
        EX["RenderSchedule::Extract<br/>SyncEntities → ExtractComponents → PostExtract"] --> PR["RenderSchedule::Prepare<br/>打包上传 GPU Buffer"]
        PR --> VW["RenderSchedule::View<br/>Clear → Compute → Depth → Color → Resolve → Transmissive → PostProcess → Overlay"]
    end
    EF <-->|"swap 零拷贝交换帧缓冲"| EX
    RS -.->|"每次初始化 GPU 时重放安装"| Sub
"""#)

## 1. 宿主装配与两种驱动方式

渲染层没有单体的 `Renderer` 结构体，而是围绕 `bevy_app::SubApp` 提供两套入口：

### 挂入项目 App：`install_render_app`

交互预览宿主使用 `ranim_render::install_render_app` 构建渲染 `SubApp`，重放项目的 `RenderSetup` 插件配置，并以 `RanimRenderApp` 标签挂进项目 `App`：

```rust
ranim_render::install_render_app(&mut app, &ctx, width, height, oit_layers, setup);
```

安装时会自动设置 Bevy `SubApp` 的 extract 钩子：每次主 `App::update()` 结束后，主世界的 `EvaluatedFrame` 与渲染世界的 `EvaluatedFrame` 直接通过 `std::mem::swap` 交换——零克隆传输数据，两边各自复用已分配的底层列容量。

### 独立手动驱动：`build_render_app` + `RenderAppExt`

离线视频导出（`RenderWorker`）与浏览器 WASM 预览不需要完整的主世界更新循环，因此直接调用 `build_render_app` 构建独立 `SubApp`，再通过 `RenderAppExt` 逐帧驱动：

```rust
use ranim_render::{RenderAppExt, build_render_app};

let mut render_app = build_render_app(&ctx, width, height, oit_layers);
render_app.add_plugins(setup);
render_app.finish();
render_app.cleanup();

// 临时将 frame 交换进渲染世界执行一次完整渲染调度，完成后归还 frame 及其列容量：
render_app.render_frame(&mut render_textures, clear_color, &mut frame);
```

### `build_render_app` 默认自动安装的基础设施

无论项目是否启用 `items` feature，`build_render_app` 都会自动安装所有渲染管线共享的核心资源与插件：

- **核心资源**：`WgpuContext`、`RenderDimensions`、`ResolutionInfo`（含共享 OIT 存储缓冲）、`ViewportGpuPacket`、`RenderProfiler`、`ShaderRegistry::with_builtins()`、`FrameTarget`、`PipelinesPool` 与 `EvaluatedFrame`；
- **调度与实体生命周期**：`FrameEntitiesPlugin`（建立 `ExtractPhase::{SyncEntities, ExtractComponents, PostExtract}` 三阶段顺序并运行 `sync_frame_entities`）、`RenderSchedule::{Extract, Prepare, View}` 以及内置的 `ViewPhase::Clear` / `ViewPhase::Resolve` / 末尾 `ViewFinalize`；
- **通用组件提取**：`ExtractPlugin::<WorldTransform>::default()`（将 `WorldTransform` 同步为所有图元共享的 `RenderTransform`）与 `ClearColorPlugin`（同步动态 `ClearColor` 并在 `Prepare` 阶段按 `SceneOrder` 合成当前帧清屏色）。

## 2. `RenderSetup` 与内置物件插件

`ranim_render::RenderSetup` 同时实现了 Bevy `Resource` 与 `Plugin`（`is_unique = false`）。它只保存一个 `|render_app: &mut App| { ... }` 装配闭包，**注册进主 `App` 时不创建任何 GPU 对象**——纯 CPU 的 `inspect` 命令完全不会触发它；而在预览切换分辨率或开启多个后台导出线程时，每个 GPU 实例都会重放同一份 `RenderSetup`。

内置物件的渲染实现位于 `ranim-items`（需开启 `render` feature），由四个独立插件组成，并由 **`RanimItemsPlugin`** 捆绑为一：

| 插件 | 提取的 CPU 组件列 | 渲染世界组件与 GPU 管线 |
|---|---|---|
| `CameraFramePlugin` | `CameraFrame` | `Prepare` 阶段结合 `Option<&RenderTransform>` 计算视图/投影矩阵与深度偏置步长，更新 `ViewportGpuPacket` |
| `BillboardPlugin` | `BillboardState` | 在 `ExtractComponents` 提取 `RenderBillboard`；在 `ExtractPhase::PostExtract` 读取当前相机并原地覆写 `RenderTransform` |
| `VItemPlugin` | `VPath`、`VStyle`（覆盖 `VItem`、全部 `geometry` 原语、`VStyled<T>`、`SvgItem`、`TextItem`、`TypstItem`） | 提取 `RenderVPath` / `RenderVStyle`；`VItemsBuffer` 合并上传；`ViewPhase::{Compute, Depth, Color}` SDF 矢量管线 |
| `MeshItemPlugin` | `Mesh`、`MStyle`（覆盖 `MeshItem`、`MStyled<T>`、`Surface`、`Sphere`） | 提取 `RenderMesh` / `RenderMStyle`；`MeshItemsBuffer` 合并上传；`ViewPhase::{Depth, Color}` 3D 网格管线 |

> [!WARNING]
> `RanimItemsPlugin` 与上述四个单件插件在同一个渲染 `SubApp` 中互斥（Bevy 默认要求同一 Plugin 类型唯一，重复添加会 panic）。自定义 `RenderSetup` 时，要么直接添加 `RanimItemsPlugin` 再追加你自己的扩展插件，要么按需挑选单件插件。

因为 `Lower` 会在 CPU 侧把任意容器（`Vec`、元组、`Node`）、修改器（`Transformed`、`VStyled`、`MStyled`、`Billboard`）和派生了 `#[derive(Lower)]` 的复合结构体全部拍平到上述标准组件列中，**普通场景与复合自定义类型都不需要配置 `RenderSetup`**。启用顶层 `ranim` 的 `items` feature 且未显式插入 `RenderSetup` 时，预览与导出默认安装 `RanimItemsPlugin`；关闭 `items` 时默认配置为空，渲染宿主本身不硬编码任何具体图元。

## 章节导航

- **[Lower 与 Extract：拍平求值帧与同步渲染世界](../lower-and-extract.md)**：嵌套物件与时间线的 CPU 拍平、SoA `EvaluatedFrame` 存储结构、三阶段 `ExtractPhase` 以及 `ExtractComponent` / `ExtractPlugin<C>` 契约。
- **[Schedule 渲染管线与自定义扩展](./schedule.md)**：`RenderSchedule` 与 8 阶段 `ViewPhase` 的完整生命周期、动态 `ClearColor` 与 OIT 编码、渲染世界内置资源、`ShaderRegistry`（WESL）着色器与三轴扩展指南。
- **[内置管线剖析：`RenderVPath` 与 `RenderVStyle`](./vitem.md)** 与 **[`RenderMesh` 与 `RenderMStyle`](./mesh_item.md)**：剖析内置矢量与三维网格插件是如何构建在这套 Schedule 之上的。
