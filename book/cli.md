# 命令行入口

CLI 是 Ranim 项目的 **native 二进制入口**，不是场景定义本身。
场景定义在 `src/lib.rs` 或独立库 crate 中；二进制选择要暴露的场景，组装成一个 Bevy App（`ranim::App` 是 `bevy_app::App` 的重导出）。WASM 不运行这套 CLI，而是由宿主导出 `app() -> WasmApp` 供 JavaScript 创建预览。两种入口与场景库的完整关系见[项目入口](./project-entry.md)。

native 的 `main` 装配 `App` 后调用 `app.build()`（`AppExt`，prelude 导出）定稿插件构建——执行 Bevy 的 `finish()` / `cleanup()` 得到 `ranim::RanimApp`——再交给 `ranim::cmd::run_cli`（native + `cmd-render` feature 门控）。它负责初始化 tracing 日志、解析命令行参数并分发子命令：

```rust
use ranim::prelude::*;
use my_animation::hello; // 场景定义来自本包的 src/lib.rs，也可以来自其他库

fn main() {
    let mut app = App::new();
    app.add_scenes([hello::scene()]);
    ranim::cmd::run_cli(app.build()).unwrap();
}
```

```text
<project> <command>
├── preview   启动交互预览 app（需要 cmd-preview feature）
├── output    渲染场景声明的所有 #[output(...)]（成片输出）
├── render    按默认设置渲染一个场景的视频，或批量导出指定时刻/帧号/截图标记的 PNG
├── app       浏览和检查已注册场景（需要 cmd-app feature）
└── inspect   纯 CPU 检查场景 / 动画定义树 / 单帧求值实体（不初始化 GPU）
```

在自己的项目中通过 `cargo run -- <command>` 调用；在本仓库中运行示例：

```bash
cargo run --example <example> -- <command> ...
```

默认 feature 包含 `cmd-preview`，开启全部五类子命令；关闭 default 并只开启 `cmd-render` 时，CLI 仅包含 `output`、`render` 和 `inspect`。带 `required-features`（如 `typst`、`gltf`）的示例需同时开启对应 feature。仓库为 dev profile 配置了 `opt-level = 1`、依赖 `opt-level = 3`，日常调试与迭代通常无需切到 `--release`。

## 项目装配

子命令只能看到 App 中显式注册的场景；在 `main` 或插件的 `build` 中通过 `add_scene` / `add_scenes` 注册（完整示例见[快速上手](./getting_started.md)）：

```rust
fn main() {
    let mut app = App::new();
    app.add_scenes([hello::scene()]);
    ranim::cmd::run_cli(app.build()).unwrap();
}
```

渲染装配是完全可选的：

- 启用 `items` feature 且不注册 `RenderSetup` 时，预览与渲染默认安装 `ranim_items::RanimItemsPlugin`（包含相机、广告牌、矢量与三维网格四套内置插件，加上渲染底座自带的 `WorldTransform` 与 `ClearColorPlugin`）。
- 因为所有容器（`Vec`、元组、`Node`）、修改器（`Transformed`、`VStyled`、`MStyled`、`Billboard`）以及派生了 `#[derive(Lower)]` 或手写纯 CPU `impl Lower` 的复合类型，在求值时都会直接拍平进标准组件列，**它们全部开箱即用，不需要注册任何 `RenderSetup` 或 `ExtractPlugin`**。
- 只有当你引入全新的自定义渲染叶子（`#[lower(leaf)]` + `ExtractComponent`）、自定义渲染 Pass / WESL 着色器覆写，或者关闭 `items` feature 自建渲染管线时，才需要在插件中插入 `RenderSetup`：

```rust
use ranim::render::{RenderSetup, extract::ExtractPlugin};

pub struct ProjectPlugin;

impl Plugin for ProjectPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(ScenesPlugin);
        app.insert_resource(RenderSetup::new(|render_app| {
            render_app.add_plugins((
                RanimItemsPlugin,
                ExtractPlugin::<MyCustomLeaf>::default(),
            ));
        }));
    }
}
```

`RenderSetup` 会在每次创建渲染 `SubApp` 时重放；`inspect` 只运行纯 CPU 逻辑，不会触发任何 GPU 初始化。运行成功但找不到场景时，请检查 `main` 或插件的 `build` 是否显式调用了 `add_scene` / `add_scenes`。

## `preview [SCENE]`

启动交互预览 app。需要 `cmd-preview` feature（它启用 `cmd-render`）；省略 `[SCENE]` 时默认预览第一个已注册场景。适合编写场景时的实时交互调试与时间线检查。

## `output [SCENES...]`

渲染每个选中场景声明的**所有** `#[output(...)]`；不传场景名时渲染全部已注册场景。这是交付前的正式成片验收命令。

`#[output(...)]` 可用属性（默认值：`1920x1080`、60 fps、mp4、`dir = "./output"`、`save_frames = false`）：

```rust
#[output(
    width = 1920,            // 像素宽
    height = 1080,           // 像素高
    fps = 60,                // 帧率
    format = "mp4",          // mp4 / webm / mov / gif
    dir = "./output",        // 输出目录（相对路径基于当前工作目录）
    name = "my_video",       // 可选，覆盖 {name}（默认用场景名）
    name_template = "{name}_{width}x{height}_{fps}", // 输出文件主名模板
    save_frames = false,     // 是否同时保存 PNG 帧序列
)]
```

一个场景可以声明多个 `#[output(...)]`（例如同时导出 mp4 与 gif）。以 `dir = "./output"`、场景名 `hello` 为例，输出路径为：

```text
output/hello_1920x1080_60.mp4            视频：<dir>/<模板展开的主名>.<ext>
output/hello_1920x1080_60-frames/NNNN.png 帧序列（save_frames = true 时）
output/hello_1920x1080_60/<filename>     TimeMark::Capture 截图
```

场景中通过 `r.insert_time_mark(sec, TimeMark::Capture("x.png".to_string()))` 声明的截图，会在主视频渲染完成后统一导出。

- `--buffer-count <N>`（默认 `2`）：控制 GPU readback 缓冲数量，数值越大吞吐并行度越高，显存占用也越高。
- 需要 GPU 与 ffmpeg；PATH 中找不到 ffmpeg 时会尝试在当前目录查找或自动下载。

## `render <SCENE>`

`render` 有两种模式：不带静态帧选择器时导出默认设置视频；带上 `--at`、`--frame` 或 `--marks` 中任意一个时进入单帧 / 批量 PNG 导出模式。

### 快速默认视频模式

```bash
cargo run -- render hello --buffer-count 2
```

使用固定默认参数（`1920x1080`、60 fps、mp4）快速渲染一次，输出到 `./output/<scene>_1920x1080_60.mp4`。该模式不读取 `#[output(...)]` 声明，也不处理 `TimeMark::Capture`；正式成片验收请使用 `output`。

### 单帧与多帧批量导出 PNG（`--at`、`--frame`、`--marks`）

```bash
# 单帧导出到指定文件
cargo run -- render hello --at 1.5 -o check.png
cargo run -- render hello --frame 90

# 逗号分隔或重复传参，在一次 GPU 初始化内批量导出多张 PNG
cargo run -- render hello --at 0.0,1.5,3.0 -o shots/
cargo run -- render hello --frame 0,30 --frame 60 -o shots

# 导出场景中所有 TimeMark::Capture 标记（可与 --at / --frame 混用）
cargo run -- render hello --marks -o captures/
cargo run -- render hello --at 1.0 --frame 30 --marks -o review/
```

三个选择器可以自由重复、用逗号分隔，也可以在同一条命令里组合使用，整个批次共享一次场景构建与同一个 GPU 上下文（1920×1080 PNG，无需 ffmpeg，且与 `--buffer-count` 互斥）：

- **`--at <SECONDS>`**：采样精确场景时刻（秒），接受 `[0, total_secs]` 范围内的有限值；默认文件名为 `<scene>_at_<sec>s.png`。
- **`--frame <INDEX>`**：按默认 60 fps 计算从 0 开始的帧号（例如第 90 帧对应 1.5 秒），帧号越界会报错；默认文件名为 `<scene>_frame_<NNNN>.png`。
- **`--marks`**：导出场景时间线上登记的每一条 `TimeMark::Capture("<filename>")`（要求相对路径，禁止绝对路径或 `..`）。
- **`-o` / `--output <PATH>`**（仅在指定了 `--at` / `--frame` / `--marks` 时可用，默认写入 `./output`）：
  - **仅导出单张 `--at` 或单张 `--frame`（不含 `--marks`）**：既可传 `.png` 文件路径（如 `-o check.png`），也可传目录路径（已存在目录、以路径分隔符结尾或无扩展名，此时写入该目录下的默认文件名）；
  - **导出多张图或包含 `--marks`**：`-o` 必须是**输出目录**（自动创建），传入 `.png` 文件路径或已有普通文件会报错。

每张 PNG 写出后都会在标准输出打印路径，方便脚本或看图工具直接读取。

## `inspect`

纯 CPU 检查，不创建 GPU 上下文，可在无 GPU 环境中运行。所有子命令都支持 `--format text|json`（默认 `text`；JSON 顶层包含 `schema_version`，适合自动化脚本解析）。

### `inspect scenes`

```bash
cargo run --example hello_ranim --no-default-features --features anims,cmd-render -- inspect scenes
```

列出 App 中注册的场景、`clear_color` 及 `#[output(...)]` 摘要（尺寸、fps、格式、输出目录、`name_template`、`save_frames`），不调用场景构造函数。JSON `schema_version` 为 `1`。

### `inspect tree [SCENE]`

```bash
cargo run --example hello_ranim --no-default-features --features anims,cmd-render -- inspect tree hello_ranim --format json
```

构建场景定义并输出层级 `AnimDefNode` 定义树（不展开配方内部构建出的运行子树，也不烘焙音频）。当项目只有一个场景时 `[SCENE]` 可省略。

JSON 输出为 **`schema_version: 2`**，顶层包含 `scene`、`total_secs`、`time_marks` 与 `tree`。每个节点记录：

- `path`：DFS 路径索引；
- `kind`：节点形态——`"stack"`、`"sequence"`、`"scoped"`、`"anim"` 或 `"audio"`；
- `anim_name`：作者侧类型名；
- `range`：动画主体窗口 `[play_start, play_end]`（**父节点局部坐标**）；
- `hold_before` / `hold_after`：主体前后的声明式保持时长；
- `active_range`：包含保持边际的总活跃窗口 `[start - hold_before, end + hold_after]`；
- `content_duration_secs`、`rate_func`（已知曲线名或 `"custom"`）、`enabled`、`children`；
- `scope`（仅 `"scoped"` 节点输出）：`{ name, is_static, range?, rate_func, hold_after }`（未设窗口的静态作用域省略 `range`）；
- `sim_step`（仅迭代动画叶子输出）：`with_steps(N)` 声明的进度步长 `1/N`。

示例 JSON 片段：

```json
{
  "schema_version": 2,
  "scene": "demo",
  "total_secs": 3.5,
  "time_marks": [],
  "tree": [
    {
      "path": [0],
      "kind": "scoped",
      "anim_name": "ranim_core::animation::scope::RotateScope",
      "range": [0.0, 3.5],
      "hold_before": 0.0,
      "hold_after": 0.0,
      "active_range": [0.0, 3.5],
      "content_duration_secs": 3.5,
      "rate_func": "linear",
      "enabled": true,
      "scope": {
        "name": "ranim_core::animation::scope::RotateScope",
        "is_static": false,
        "range": [0.5, 2.5],
        "rate_func": "smooth",
        "hold_after": true
      },
      "children": [
        {
          "path": [0, 0],
          "kind": "sequence",
          "anim_name": "ranim_core::animation::compose::sequence::AnimSequence",
          "range": [0.0, 3.5],
          "hold_before": 0.0,
          "hold_after": 0.0,
          "active_range": [0.0, 3.5],
          "content_duration_secs": 3.5,
          "rate_func": "linear",
          "enabled": true,
          "children": [
            {
              "path": [0, 0, 0],
              "kind": "anim",
              "anim_name": "ranim_anims::fading::FadeIn",
              "range": [0.0, 1.0],
              "hold_before": 0.0,
              "hold_after": 2.5,
              "active_range": [0.0, 3.5],
              "content_duration_secs": 1.0,
              "rate_func": "linear",
              "enabled": true,
              "children": []
            }
          ]
        }
      ]
    }
  ]
}
```

### `inspect frame <SCENE> --at <sec>`

```bash
cargo run --example hello_ranim --no-default-features --features anims,cmd-render -- inspect frame hello_ranim --at 1.5 --verbose
```

在 `<sec>` 采样场景，直接检查拍平后的 SoA `EvaluatedFrame` 实体表与各组件列（JSON `schema_version: 2`）。

`items` 数组中的每一项对应 `EvaluatedFrame::entities()` 里的一个逻辑实体：

- **`order`**：绘制顺序（与渲染世界的 `SceneOrder(order)` 严格一致）；
- **`id` / `animation_id` / `part`**：确定性 `FrameItemId`（包含容器与 `Stack` 派生的嵌套子 ID）；
- **`input_type`**：该实体的主组件类型名（如 `VPath`、`Mesh`、`CameraFrame` 或自定义叶子类型）；
- **`kind`**：`"vitem"`、`"mesh"`、`"camera"` 或 `"opaque"`；
- **`source`**：回溯到顶层根动画轨道 `{ path: [animation_id], kind, anim_name, range }`（其中 `range` 为根节点的 `active_range`）；
- **`billboard`**（可选，仅当实体携带 `BillboardState` 时出现）：`{ mode: "view_plane" | "spherical" | "cylindrical(x, y, z)", outer_transform: [f32; 16] }`；
- **`data`**：按 `kind` 汇总世界空间几何与样式数据（默认打印点数、颜色、线宽、包围盒、相机参数等摘要；加 `--verbose` 追加完整控制点、三角形索引、顶点色与顶点法线）。未内置检查适配的自定义叶子以 `kind: "opaque"` 保留元数据，无需 GPU 或对应渲染插件。

因为 `Lower` 已经把 `Vec`、`Node`、`SvgItem`、`TypstItem` 等组合拆平为独立实体，`inspect frame` 输出的条目数量与 `order` 顺序直接对应渲染侧实体与绘制层级；只需注意 `source` 指向的是顶层根动画轨道，不会下钻到轨道内部的具体叶子节点。

## 推荐工作流

```text
inspect scenes       确认场景注册与输出配置
      │
inspect tree         确认 Stack / Sequence / Scoped 结构、hold 与时间窗口
      │
inspect frame        在关键时刻确认拍平后的实体、几何、z-order、样式与 billboard（纯 CPU）
      │
render --at/--marks  批量导出关键时刻 PNG，对照实际渲染画面
      │
render               快速导出默认 mp4 冒烟看整体动效
      │
output               最终验收：全部 #[output(...)] 成片、帧序列与 Capture 截图
```

能用纯 CPU `inspect` 定位清楚的问题，先在几毫秒内查清，再交给 GPU 批量导出 PNG 或成片。
