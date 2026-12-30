#import "pele" as pele
# Render：求值帧、提取与 Schedule 管线

Ranim 的核心层（`ranim-core`）完全不依赖 GPU，场景与动画逻辑也不驻留在 ECS World 中。渲染器（`ranim-render`）则是一个**独立的 Bevy `SubApp`**——它只在帧边界接收类型化的求值结果 `EvaluatedFrame`，在内部渲染世界中完成实体提取、全局排序、GPU 缓冲准备与多阶段绘制编码。

#pele.diagram(r#"""
flowchart LR
    subgraph Main["项目主层（无 GPU 耦合）"]
        S["SealedRanimScene<br/>SceneEvaluator::sample_at"] --> EF["EvaluatedFrame<br/>按 TypeId 保存完整 Output"]
        RS["RenderSetup Resource<br/>可重放的渲染插件配置"]
    end
    subgraph Sub["独立渲染 SubApp（RanimRenderApp）"]
        EX["RenderSchedule::Extract<br/>ExtractPlugin&lt;T&gt;"] --> SO["resolve_scene_order<br/>生成连续 SceneOrder"]
        SO --> PR["RenderSchedule::Prepare<br/>打包上传 GPU Buffer"]
        PR --> VW["RenderSchedule::View<br/>Clear → Compute → Depth → Color → Resolve → Transmissive → PostProcess → Overlay"]
    end
    EF <-->|"swap 零拷贝交换批次"| EX
    RS -.->|"每次初始化 GPU 时重放安装"| Sub
"""#)

## 1. 宿主装配与两种驱动方式

渲染层没有单体的 `Renderer` 结构体，而是围绕 `bevy_app::SubApp` 提供两套入口：

### 挂入项目 App：`install_render_app`

交互预览宿主使用 `ranim_render::install_render_app` 构建渲染 `SubApp`，应用项目的 `RenderSetup` 插件配置，并以 `RanimRenderApp` 标签挂进项目 `App`：

```rust
ranim_render::install_render_app(&mut app, &ctx, width, height, oit_layers, setup);
```

安装时会自动设置 Bevy `SubApp` 的 extract 钩子：每次主 `App::update()` 结束后，主世界的 `EvaluatedFrame` 与渲染世界的 `EvaluatedFrame` 直接通过 `std::mem::swap` 交换——零克隆传输数据，且两边各自复用已分配的批次内存。

### 独立手动驱动：`build_render_app` + `RenderAppExt`

离线视频导出（`RenderWorker`）与浏览器 WASM 预览不需要完整的主世界更新循环，因此直接构建独立的 `SubApp` 并使用扩展 Trait `RenderAppExt` 逐帧驱动：

```rust
use ranim_render::{RenderAppExt, build_render_app};

let mut render_app = build_render_app(&ctx, width, height, oit_layers);
render_app.add_plugins(setup);
render_app.finish();
render_app.cleanup();

// 临时将 frame 交换进渲染世界执行一次完整渲染调度，完成后归还 frame 及其批次容量：
render_app.render_frame(&mut render_textures, clear_color, &mut frame);
```

## 2. `RenderSetup` 与内置物件插件

`ranim_render::RenderSetup` 同时实现了 Bevy `Resource` 与 `Plugin`（`is_unique = false`）。它只保存一个 `|render_app: &mut App| { ... }` 装配闭包，**注册进主 `App` 时不创建任何 GPU 对象**——纯 CPU 的 `inspect` 命令完全不会触发它；而在预览切换分辨率或开启多个后台导出线程时，每个 GPU 实例都会重放同一份 `RenderSetup`。

内置物件的渲染实现全部位于 `ranim-items`（需开启 `render` feature），由三个互不耦合的插件组成，并由 **`RanimItemsPlugin`** 捆绑为一：

| 插件 | 注册的默认帧输入类型 | 安装的 GPU 管线与系统 |
|---|---|---|
| `CameraFramePlugin` | `CameraFrame` | `Prepare` 阶段计算视图/投影矩阵与深度偏置步长，更新 `ViewportGpuPacket` |
| `VItemPlugin` | `VPath`、`VStyle`（涵盖 `VItem`、全部 `geometry` 原语、`VStyled<T>`、`SvgItem`、`TextItem`、`TypstItem`） | `VItemsBuffer`；`Prepare` 合并上传；`ViewPhase::{Compute, Depth, Color}` SDF 矢量管线 |
| `MeshItemPlugin` | `Mesh`、`MStyle`（涵盖 `MeshItem`、`MStyled<T>`、`Surface`、`Sphere`） | `MeshItemsBuffer`；`Prepare` 合并上传；`ViewPhase::{Depth, Color}` 3D 网格管线 |

> [!WARNING]
> `RanimItemsPlugin` 与上述三个单件插件在同一个渲染 `SubApp` 中互斥（Bevy 默认要求同一 Plugin 类型唯一，重复添加会 panic）。自定义 `RenderSetup` 时，要么直接添加 `RanimItemsPlugin` 再追加额外的 `ExtractPlugin<T>`，要么只按需挑选单件插件。

启用顶层 `ranim` 的 `items` feature 且未显式插入 `RenderSetup` 时，预览与导出默认回退到仅含 `RanimItemsPlugin` 的配置；关闭 `items` 时默认配置为空，渲染宿主本身不硬编码任何具体图元。

## 章节导航

- **[Lower 与 Extract：拍平求值帧与同步渲染世界](../lower-and-extract.md)**：嵌套物件与时间线的 CPU 拍平、SoA `EvaluatedFrame` 存储结构、三阶段 `ExtractPhase` 以及 `ExtractComponent` / `ExtractPlugin<C>` 契约。
- **[Schedule 渲染管线与自定义扩展](./schedule.md)**：`RenderSchedule` 与 8 阶段 `ViewPhase` 的完整生命周期、渲染世界内置资源、`ShaderRegistry`（WESL）着色器扩展，以及光照 / 透射 / 后处理三轴扩展指南。
- **[内置管线剖析：`RenderVPath` 与 `RenderVStyle`](./vitem.md)** 与 **[`RenderMesh` 与 `RenderMStyle`](./mesh_item.md)**：剖析内置矢量与三维网格插件是如何构建在这套 Schedule 之上的。
