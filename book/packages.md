#import "pele" as pele
# Packages

```text
.
├── src/                        # ranim - 顶层 facade crate（含 App/Plugin 项目装配与命令行入口）
├── packages/
│   ├── ranim-core/             # 核心动画引擎（求值、组合、Lower、通用变换与动画 trait）
│   ├── ranim-macros/           # proc-macro（#[scene]、#[output]、#[derive(Lower)] 等）
│   ├── ranim-items/            # 内置物件、相机、Billboard 与可选的物件渲染插件
│   ├── ranim-typst/            # 纯内存 Typst 排版编译与矢量路径收集
│   ├── ranim-anims/            # 内置动画配方（淡入淡出、变形、书写、旋转等）
│   ├── ranim-render/           # 通用渲染宿主与调度（wgpu / Bevy SubApp）
│   └── ranim-examples/         # rustdoc 聚合库，库入口在 examples/ 中
├── examples/                   # 各例子的 native / WASM 双入口与共享场景
├── example-packages/
│   ├── app/                    # 标准场景库 + 宿主二进制示例
│   └── render_plugin/          # 自定义 Lower / 渲染扩展与 RenderSetup 示例
├── benches/                    # 性能基准测试
└── xtasks/xtask-examples/      # 示例构建自动化
```

#pele.diagram(r#"""
graph BT
    macros["ranim-macros"]
    core["ranim-core"] --> macros
    typst["ranim-typst"] --> core
    items["ranim-items"] --> core
    items -. "render feature" .-> render
    items -. "typst feature" .-> typst
    anims["ranim-anims"] --> core
    render["ranim-render"] --> core
    ranim["ranim"] --> core
    ranim --> items
    ranim --> anims
    ranim --> render
    ranim -. "typst feature" .-> typst
"""#)

顶层 `ranim` 是 facade crate：`ranim::app` 模块是不依赖 GPU 的项目装配层——
`ranim::App` 与 `ranim::Plugin` 分别是 `bevy_app::App` / `bevy_app::Plugin`
的直接重导出；场景注册与选择（`add_scene` / `add_scenes` / `scenes` /
`scene(name)` / `first_scene()`，选择返回克隆的 `Scene`，场景存于 `Scenes`
resource）由 `ranim::AppExt` trait 在 App 上提供（prelude 已导出）——插件的
`build` 与 `RenderSetup::new` 闭包收到的 `&mut bevy_app::App` 和 `&mut App`
是同一类型。项目资源是普通 Bevy resource（`insert_resource` 存入、`world()`
读取）。`ranim::AppExt` 的 `build(self) -> RanimApp`
接管构建中的 App 并定稿为 `ranim::RanimApp`：断言插件 Ready，执行一次 Bevy 的
`finish()` / `cleanup()`。`RanimApp` 是项目的会话期形态，`Deref` /
`DerefMut` 到 Bevy `App`——update、渲染 SubApp 安装、资源访问与场景选择
照常工作，但不再是插件构建目标；`run_cli`、`preview_scene` 和
`WasmApp::new` 接收它，离线渲染 worker 则接收选定的 `Scene` 与项目的
`RenderSetup`。`ranim::cmd` 提供命令行入口自由函数
`run_cli(app: RanimApp) -> Result<()>`（native + `cmd-render` 门控：安装 tracing、
解析进程参数并分发 preview / output / render / app / inspect，执行错误返回给
调用者）与渲染、预览 API（`render_scene`、`preview_scene`）。项目二进制在
`main` 中创建 App、注册场景，`build()` 定稿后调用
`ranim::cmd::run_cli(app.build()).unwrap()`。同一个 bundled example 在 WASM 平台编译为 bin，
导出 `app() -> ranim::wasm::WasmApp`，由 JavaScript 调用
`await project.createPreview(canvas, name)` 获得会话，再以 `renderAt(seconds)`
驱动。Web 预览只需要 `render`，直接向 canvas 呈现；native 的 `cmd-preview`
使用 egui/eframe。

每个 bundled example 的 `main.rs` 同时提供原生 CLI 与 WASM `app()` 导出，按 target 编译，
通过 `mod scenes` 共享场景注册与渲染装配；WASM `main()` 为空，应用由 JS 显式创建。`ranim-examples` 仅引用这些模块生成 rustdoc；网站和 rustdoc 直接加载
各 example 自己的 WASM 模块。

`ranim-core` 在纯 CPU 侧通过 `Lower` 与 `LowerContext` 将任意嵌套物件与时间线作用域拍平写入 SoA 布局的 `EvaluatedFrame`（`entities` 实体列表 + 按 `TypeId` 分列的组件数组），完全不依赖 `ranim-render` 或 GPU。

`ranim-render` 围绕独立的 Bevy `SubApp` 构建渲染运行时：`build_render_app(ctx, width, height, oit_layers)` 创建包含共享帧缓冲、视口、OIT 基础设施、调度系统以及内置 `ExtractPlugin::<WorldTransform>` 和 `ClearColorPlugin` 的渲染 `SubApp`；`install_render_app` 在其上重放项目的 `RenderSetup` 并以 `RanimRenderApp` 标签挂进项目 App，每次主循环结束后零拷贝 swap 交换 `EvaluatedFrame`；`RenderAppExt` 为离线与 WASM 场景提供 `render_frame` 手动驱动与 GPU profiler 访问器。公共调度由 `RenderSchedule::{Extract, Prepare, View}`、三阶段 `ExtractPhase::{SyncEntities, ExtractComponents, PostExtract}` 以及 8 阶段 `ViewPhase::{Clear, Compute, Depth, Color, Resolve, Transmissive, PostProcess, Overlay}` 组成，单组件提取协议为 `ExtractComponent` 与 `ExtractPlugin<C>`。

`ranim-items` 通过可选的 `render` feature 提供四个内置渲染插件——`CameraFramePlugin`、`BillboardPlugin`、`VItemPlugin` 与 `MeshItemPlugin`——并由 `RanimItemsPlugin` 捆绑为一（四插件与 `RanimItemsPlugin` 在同一渲染 `SubApp` 中互斥）。顶层 `ranim` 的 `render` feature 仅在 `items` 已启用时经由 `ranim-items?/render` 启用它，不会主动拉入内置物件。项目未注册 `RenderSetup` 时，开启 `items` 会自动使用 `RanimItemsPlugin`，关闭 `items` 则为空配置。因为容器（`Vec`、元组、`Node`）、修改器（`Transformed`、`VStyled`、`MStyled`、`Billboard`）与派生 `#[derive(Lower)]` 的复合结构体全部拍平进内置组件列，普通项目与复合输出均开箱即用，只有在添加自定义 GPU 叶子、自定义渲染 Pass 或覆写 WESL 着色器时才需配置 `RenderSetup`。详见[Lower 与 Extract](./understand/lower-and-extract.md)。
