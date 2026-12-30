# Getting Started

```rust
use ranim::prelude::*;

use ranim::{
    cmd,
    color::palettes::manim,
    items::vitem::geometry::{Circle, Square},
};

#[scene]
#[output]
fn hello_ranim(r: &mut RanimScene) {
    let square = Square::new(2.0).vstyled().with_color(manim::BLUE_C);

    let circle = Circle::new(2.0).vstyled().with_color(manim::RED_C);

    r.play(square.show());
    r.play(circle.show().with_duration(2.0));

    r.play(
        CameraFrame::default()
            .show()
            .with_duration(r.duration_secs()),
    );
}

fn main() {
    let mut app = App::new();
    app.add_scene(hello_ranim::scene());
    cmd::run_cli(app.build()).unwrap();
}
```

Ranim 引擎的扩展与资源组织基于 Bevy 的 App，并通过 `AppExt` trait 提供了一些扩展方法：
- `fn add_scenes(&mut self, scenes: impl IntoIterator<Item = Scene>) -> &mut Self`
- `fn build(self) -> RanimApp;`
- ...

最终产生的 `RanimApp`，由 `ranim::cmd` 下的不同入口来消费：
- `fn run_cli(app: RanimApp) -> Result<()>`
- `fn run_app(app: RanimApp) -> anyhow::Result<()>`
- ...

一般的方法是通过 `cmd::run_cli` 来支持在 `cargo run` 时提供参数已执行不同的能力：
- `preview`：启动 egui 预览应用
  如果为 ranim 启用了 `subsecond` feature，那么可以配合 `dioxus-cli` 通过 `dx serve --desktop --args preview` 实现热重载预览
- `render <scene>`：按默认设置导出视频，或配合 `--at` / `--frame` / `--marks` 批量导出 PNG 静帧
- `inspect`：纯 CPU 检查注册场景（`scenes`）、动画定义树（`tree`）或指定时刻的求值实体（`frame`），不初始化 GPU

几何原语（如 `Square`、`Circle`）本身只存纯几何参数；调用 prelude 中的 `.vstyled()`
为其套上样式包装 `VStyled<T>` 后，即可链式调用 `.with_color(...)` / `.with_fill_color(...)` /
`.with_stroke_width(...)` 等方法（也可用 `With` trait 的 `.with(|x| ...)` 做就地修改）。

Ranim 用树组织动画：叶节点产生物件状态，组合节点安排子动画的时间。
定义树中的节点是 `AnimDefNode`，播放前会从定义构建用于求值的 `AnimNode`。
`RanimScene` 的根是并行容器 `AnimStack`，每次 `r.play(...)` 都向根加入一个子动画：

```text
AnimStack
├── square.show()
├── circle.show().with_duration(2.0)
└── CameraFrame::default().show().with_duration(2.0)
```

这三个子动画都从 0 秒开始，而不是依次播放。`show()` 默认时长为零，
所以正方形只在 0 秒处输出；圆显式显示两秒，使 `r.duration_secs()` 为 2 秒，
相机再用这个时长覆盖整个场景。


```rust
#[scene]
#[output]
fn hello_ranim(r: &mut RanimScene) {
    let square = Square::new(2.0).vstyled().with_color(manim::BLUE_C);

    let circle = Circle::new(2.0).vstyled().with_color(manim::RED_C);

    let mut content = AnimSequence::new();

    let mut vitem = VItem::from(square.clone());
    content
        .push(square.anim_ref(FadeIn).with_rate_func(smooth))
        .push(
            vitem
                .anim_mut(Morph::to(VItem::from(circle)))
                .with_rate_func(smooth),
        )
        .hold(1.0)
        .extend(seq![
            vitem.anim_ref(Unwrite).with_rate_func(smooth),
            vitem.anim_mut(Write).with_rate_func(smooth),
            vitem.anim_mut(FadeOut).with_rate_func(smooth),
        ]);

    r.play(
        CameraFrame::default()
            .show()
            .with_duration(content.cursor_sec()),
    );
    r.play(content);

    r.insert_time_mark(3.7, TimeMark::Capture("preview.png".to_string()));
}
```

`anim`、`anim_ref` 和 `anim_mut` 将物件与动画配方绑定，返回保存初始状态和配方的动画定义：

- `anim` 接管物件。
- `anim_ref` 克隆物件作为初始状态，原变量保持不变。
- `anim_mut` 先克隆初始状态，再立即把配方终态写回原变量，供后续动画继续使用。

因此，构造 `Morph` 后的 `vitem` 已经是圆，后面的动画都以圆为输入。
`Unwrite` 使用 `anim_ref` 保留完整的圆，供下一段 `Write` 重绘；
若用 `anim_mut`，变量会被写回为空路径。`.with_rate_func(smooth)` 设置平滑的进度变化，
不改变写回时机。

`Morph::to(target)` 在输入与目标之间插值，要求两端具有相同类型并支持对齐和插值。
这里把 `Square` 和 `Circle` 都转换成 `VItem`，以便在两种形状之间变换。
“降级为 `VItem`”指将具体几何类型转换为通用矢量路径：保留路径和样式，
不再保留正方形或圆的专用类型。`Morph` 对齐两端的路径数据，再过渡形状和颜色。

`AnimSequence` 按顺序安排动画：`push` 将动画放到当前游标处，再按时长推进游标；
`hold(1.0)` 将当前位置的画面保持一秒。`seq![a, b, c]` 是创建顺序容器的简写，
`extend` 将其中的动画接到 `content` 的末尾。本例依次淡入正方形、变成圆、保持一秒，
再擦除、重绘并淡出。`content.cursor_sec()` 返回整段序列的时长，供相机使用。

`insert_time_mark` 在场景的指定秒数处添加标记，不推进游标或改变场景时长。
这里的 `TimeMark::Capture` 声明在第 3.7 秒保存 `preview.png`。
`output` 命令会在成片渲染完成后保存截图；快速迭代时也可以用 `render <scene> --marks` 直接批量导出这些截图标记（而默认视频模式的 `render <scene>` 不处理截图标记）。

## 准备项目与 Prelude

Ranim 的场景由 `fn(&mut RanimScene)` 函数构造，可以写在 `src/lib.rs`、普通模块或独立的库 crate 中；宿主二进制用 `App` 显式注册场景与项目配置，`app.build()` 定稿后，native 下交给 `run_cli`，WASM 下包装为 `WasmApp` 并通过导出的 `app()` 供 JavaScript 使用。完整的 `lib` / `bin` 布局与构建命令见[项目入口：场景库与跨平台宿主](./project-entry.md)。

`Cargo.toml` 只需要 `ranim` 依赖：

```toml
[dependencies]
ranim = "0.3"
```

默认启用 `anims`、`items`、`cmd-preview`（依赖链为 `cmd-preview → cmd-app → cmd-render → render`）。
只需原生导出时，设置 `default-features = false` 并开启 `anims,cmd-render`。
`render` 本身只提供渲染器和 WASM 宿主，不包含内置物件或原生命令。

### Prelude 覆盖什么

`ranim::prelude::*` 覆盖日常编写动画与项目装配的核心 API：

- **动画定义与求值**：`AnimDef` / `AnimDefNode` / `AnimDefNodeContent`、`ItemAnimExt`、`EvalRecipe` / `AnimRecipe` / `AnimWriteBack`、`Eval` / `EvalExt` / `Unplaced` / `PlaybackExt`、`Pure` / `Iterative` / `IterativeEval` / `IterativeFn` / `Static` / `StaticAnim`；
- **时间容器与作用域**：`AnimSequence` / `AnimStack` / `AnimLagged` / `LaggedFill` / `AnimIterExt`、`seq!` / `stack!` / `lagged!`、`scope`（`scope::*` 构造器）/ `ScopeDef` / `IntoScopeDef` / `StaticScope`；
- **拍平与空间变换**：`Lower`（含 `#[derive(Lower)]`）/ `LowerContext` / `LowerScope` / `ApplyScope` / `LeafEmitter` / `WorldTransform`、`Transformed` / `TransformedExt`；
- **样式、颜色与内置修饰器**：`ClearColor`、`color` / `rgb8` / `rgba8` 等颜色函数、`StrokeWidthUnit`、`VStyle` / `VStyled` / `VStyledExt` / `StrokeDash` / `DashCap`、`MStyle` / `MStyled` / `MStyledExt`、`Billboard` / `BillboardExt` / `BillboardMode`、`CameraFrame`；
- **音频、场景与项目装配**：`Sound` / `AudioClip` / `AudioTrack`、`RanimScene` / `TimeMark`、`App` / `AppExt` / `Plugin`、`#[scene]` / `#[output]` / `#[wasm_demo_doc]`。

以下类型有意**不**放进 prelude，需要时显式导入：

```rust
use ranim_core::audio::AudioError;
use ranim_core::animation::build::{At, Paramed};
use ranim_core::animation::node::AnimNode;
use ranim_core::frame::EvaluatedFrame;
```

- `EvaluatedFrame`：读取求值结果或直接驱动渲染时使用；
- `AnimNode`：配方构建出的运行节点；Inspector 和 timeline 直接读取 `AnimDefNode` 定义树；
- `At` / `Paramed`：需要给返回值命名的 timing wrapper；
- `AudioError`：音频解码/文件错误处理。

### 用 Plugin 组织项目（可选）

`ranim::Plugin` 就是 bevy 的 `Plugin`。插件持有自己的配置，在 `build` 中安装项目能力——`build` 的签名是 `fn build(&self, app: &mut bevy_app::App)`；`ranim::App` 与 `bevy_app::App` 是同一类型，写成 `&mut App` 完全等价。场景注册等方法由 `AppExt` trait（prelude 已导出）在 App 上提供。场景变多、
需要跨二进制复用，或要携带自定义渲染配置时，把它们收进插件：

```rust
// 追加到 src/lib.rs
pub struct DemoScenesPlugin;

impl Plugin for DemoScenesPlugin {
    fn build(&self, app: &mut App) {
        app.add_scenes([hello::scene()]);
    }
}
```

二进制入口安装库导出的插件，场景定义仍留在 lib 中：

```rust
// src/main.rs（native）
use my_animation::DemoScenesPlugin;
use ranim::prelude::*;

fn main() {
    let mut app = App::new();
    app.add_plugins(DemoScenesPlugin);
    ranim::cmd::run_cli(app.build()).unwrap();
}
```

宿主既可以直接安装插件类型，也可以安装另一个 crate 的普通 Rust 工厂函数：

```rust
let mut app = App::new();
app.add_plugins(DemoScenesPlugin);

// 在另一个应用中使用这个 crate：
let mut app = App::new();
app.add_plugins(my_project::plugin());
```

插件在添加时执行构建，也可以通过 `app.add_plugins(...)` 继续安装依赖插件。
多个插件可写成元组，例如 `app.add_plugins((GeometryPlugin, TextPlugin))`。
带配置的插件直接构造，例如 `DemoPlugin { quality: 4 }`，不要求实现 `Default`。
项目资源就是 bevy world 资源：`app.insert_resource(...)` 存入，经 `app.world()` 读取；
多个项目互不共享全局注册表。类型需 `#[derive(Resource)]`（`ranim::Resource` 与
`ranim::bevy_ecs` 均已再导出）；在仅依赖 `ranim` 的外部 crate 中，只需补上
`use ranim::bevy_ecs;` 即可让派生宏展开，无需额外在 `Cargo.toml` 中添加 `bevy_ecs`：

```rust
use ranim::bevy_ecs;
use ranim::{App, Plugin, Resource};

#[derive(Resource)]
struct ProjectConfig(u32);
```

### 自定义渲染配置（可选）

渲染配置依赖 `ranim` 的 `render` feature（默认的 `cmd-preview` 会间接启用它）。启用 `items` 的项目未注册
`RenderSetup` 时，渲染与预览使用的默认配置等价于：

```rust
RenderSetup::new(|render_app| {
    render_app.add_plugins(RanimItemsPlugin);
})
```

`ranim_items::RanimItemsPlugin` 捆绑四个内置插件（`CameraFramePlugin`、`BillboardPlugin`、`VItemPlugin`、`MeshItemPlugin`），渲染底座自身还自动安装了 `WorldTransform` 与 `ClearColorPlugin`。`RanimItemsPlugin` 与这四个单件插件互斥：Bevy 插件在 App 内唯一，重复安装会 panic。

关闭 `items` 时默认配置为空，通用 `render` 不会引入内置物件；自定义渲染项目通过 `RenderSetup` 安装自己的插件。

所有标准容器（如 `Vec<Circle>`、元组、`Node`）、内置修改器（`Transformed<T, G>`、`VStyled`、`MStyled`、`Billboard`）以及派生了 `#[derive(Lower)]` 或手写纯 CPU `impl Lower` 的复合结构体，都会在求值时自动拍平到内置组件列中，**无需注册任何 `RenderSetup` 或 `ExtractPlugin`**。只有在你发明了全新的 GPU 叶子类型（`#[lower(leaf)]` + `ExtractComponent`）或需要插入自定义渲染 Pass / WESL 着色器时，才在插件中提供 `RenderSetup`：

```rust
use ranim::{
    items::RanimItemsPlugin,
    render::{RenderSetup, extract::ExtractPlugin},
};

pub struct ProjectPlugin;

impl Plugin for ProjectPlugin {
    fn build(&self, app: &mut App) {
        app.add_scenes([hello::scene()]);
        app.insert_resource(RenderSetup::new(|render_app| {
            render_app.add_plugins((
                RanimItemsPlugin,
                ExtractPlugin::<MyCustomLeaf>::default(),
            ));
        }));
    }
}
```

`RenderSetup` 是 bevy `Resource`，保存在项目 App 中，preview / output 从所属
App 取得并在每次安装渲染 SubApp 时重放，分辨率变化和后台导出也使用同一项目的
配置。保存 setup 不会初始化 GPU，纯 CPU 求值与 `inspect` 也不执行该回调。详见
[Lower 与 Extract](./understand/lower-and-extract.md)。

## Scene 的根是并行 Stack

`RanimScene::play` 等价于向根 `AnimStack` 执行 `push`：

```rust
r.play(camera);
r.play(content);
```

这两个动画共享局部 0 秒并行播放，互不覆盖。`play` 不维护全局 cursor，也不会根据 item 值查找并修改之前加入的动画。

需要顺序播放时，先使用 `AnimSequence` 组织一条完整状态序列，再将 Sequence 加入 Scene。

## 使用 `AnimSequence`

`AnimSequence` 维护自己的 cursor：

| 方法 | 行为 |
| --- | --- |
| `push(animation)` | 在当前 cursor 加入动画，并按其 duration 推进 cursor |
| `forward(secs)` | 只推进 cursor，空白区间没有输出 |
| `forward_to(sec)` | 将 cursor 推进到指定绝对时间 |
| `hold(secs)` | 保持 cursor 处的 Sequence 状态并推进 cursor |
| `hold_to(sec)` | 将当前状态保持到指定绝对时间 |
| `cursor_sec()` | 返回当前 Sequence 时长/cursor |

最小完整项目是仓库中的独立示例 `examples/getting_started.rs`；Sequence 的状态切换见下文。

### `hold`、`forward` 与 `.with_scope(...)`

`forward` 表示明确的空白时间；`hold` 通过声明式延长上一个片段的 `hold_after` 区间来保持终态（不会拷贝快照，也不打断实体身份）。Ranim 不会隐式认为一个动画结束后物件仍然存在。

```rust
sequence
    .push(square.anim_ref(FadeIn))
    .hold(1.0)    // 保持淡入后的终态
    .forward(0.5) // 接下来 0.5 秒没有该 Sequence 的输出
    .push(circle.anim_ref(FadeIn));
```

除了在物件上套用修改器，你还可以直接在任意动画或整条轨道外层追加 `.with_scope(...)`（如 `scope::rotate(...)`、`scope::shift(...)`、`VStyle` 或 `BillboardMode`），在不改动内部几何的情况下对整棵动画子树施加静态或随时间变化的变换与样式；详见 [Anim：定义、编排与时空作用域](./understand/anim.md)。

### `show` 与 `hide`

`show()` 和 `hide()` 是用于 Sequence 状态切换的零时长事件。cursor 上出现状态事件时，后续 `hold` 使用这些事件组成新的完整状态快照，不再继承左侧状态。

```rust
sequence
    .push(square.show())
    .hold(1.0)
    .push(square.hide())
    .hold(1.0);
```

`hide` 不会跨 Sequence 查找同一个 item。需要独立显示/隐藏的内容应放在独立 Sequence 中，再通过根 Stack 并行组合。

## 并行组合

固定数量的并行动画可以使用 `stack!`：

```rust
let scene = stack![
    background.show().with_duration(total_secs),
    content,
    camera.show().with_duration(total_secs),
];
r.play(scene);
```

运行时动态生成的动画使用 `AnimStack`：

```rust
let mut layers = AnimStack::new();
for animation in animations {
    layers.push(animation);
}
r.play(layers);
```

`AnimStack` 的 duration 是最长子动画的 duration。较短子动画结束后不会自动保持到 Stack 结束。

## 类型转换与动画参数

`FadeIn`、`Morph`、`Write` 等配方描述动画做什么，通过 prelude 中的 `ItemAnimExt`
绑定初始状态：

- `item.anim(recipe)` 接管输入。
- `item.anim_ref(recipe)` 克隆输入，不修改原值，也不长期借用它。
- `item.anim_mut(recipe)` 先克隆原值，再**立即**将配方终态写回；要求
  `AnimWriteBack<T>`，便于从这个终态继续构造下一段动画。

返回的 `AnimDef<T, R>` 保留 `initial` 和 `recipe`；播放或 `build(&self)` 不会再次
写回原变量。所有权、快照、写回顺序和连续构造示例见
[动画系统的「输入绑定」一节](./understand/anim.md#输入绑定)。

有些动画只对更底层的 `VItem` 实现。几何 item 可以通过 `VItem::from` 或 `.into()` 转换：

```rust
let mut vitem = VItem::from(square);
content.push(vitem.anim_mut(Morph::to(VItem::from(circle))));
```

多个独立 Sequence 的组合示例：

```rust
let mut square_track = seq![square.show()];
square_track.hold(2.0);

let mut circle_track = seq![circle.show()];
circle_track.hold(1.0).push(circle.hide()).hold(1.0);

r.play(square_track);
r.play(circle_track);
```

## Scene 与 Output 属性

`#[scene]` 支持：

- `name = "..."`：设置注册的场景名称，默认使用函数名。
- `clear_color = "..."`：设置 CSS 格式的静态默认清屏颜色，默认 `#333333ff`。若需要在播放过程中动态渐变、切换或叠加透明背景色，可直接把 [`ClearColor`](./items/modifiers.md) 当作普通物件放进时间线。

每个 `#[output]` 定义一个输出；一个 Scene 可以声明多个 output：

- `width`、`height`：输出像素尺寸，默认 1920x1080。
- `fps`：帧率，默认 60。
- `format`：`mp4`、`webm`、`mov` 或 `gif`。
- `dir`：输出目录，默认 `./output`。
- `name`：输出文件名前缀；未设置时使用 Scene 名称。
- `save_frames`：是否保存逐帧图片，默认 `false`。

没有写 `#[output]` 时会使用默认输出配置。

## 预览与渲染

`run_cli` 已把常用流程做成子命令；需要在 Rust 代码里直接驱动时，创建 App、
注册场景，再选择场景（`app.scene(name)` 返回克隆的描述符）：

```rust
let mut app = App::new();
app.add_scenes([hello::scene()]); // 或安装项目插件：app.add_plugins(my_project::plugin())
let scene = app.scene("hello").expect("hello is registered");

// 项目的渲染装配：读取 RenderSetup 资源，未注册时回退到默认配置
let setup = app
    .world()
    .get_resource::<ranim::render::RenderSetup>()
    .cloned()
    .unwrap_or_else(|| {
        ranim::render::RenderSetup::new(|render_app| {
            render_app.add_plugins(ranim::items::RanimItemsPlugin);
        })
    });

// 需要 cmd-render feature，渲染场景声明的所有输出；2 是 readback 缓冲数量。
ranim::cmd::render_scene(&scene, &setup, 2);
// 需要 cmd-preview feature，预览 app 接管定稿后的项目（RanimApp），项目资源全程可用。
ranim::cmd::preview_scene(app.build(), scene);
```

### WASM 预览宿主

WASM 的入口同样来自宿主装配，不限制场景源码的位置：场景可以继续放在 lib 中，
入口从库中取得描述符或 Plugin，再导出 `app() -> WasmApp`。
本节展示仓库 example 的写法；普通项目的 `src/lib.rs` + `src/main.rs` 完整示例见
[项目入口](./project-entry.md)。

命令行入口 `run_cli` 只面向原生目标（需要 `cmd-render` feature）。仓库的 example
把平台入口与共享装配放在两个文件中：

```text
examples/arc/
├── main.rs    # 唯一 bin target：native CLI / WASM 空 main 和 app() 导出
└── scenes.rs  # 共享场景、ScenesPlugin 与 RenderSetup
```

`main.rs` 声明 `mod scenes`。原生 `main()` 创建 App、安装 `scenes::ScenesPlugin`
后调用 `ranim::cmd::run_cli(app.build()).unwrap()`；WASM 下则提供空 `main()`，并在同一文件中
导出 `app()`，使用同一套装配，把定稿后的项目交给 JavaScript：

```rust
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn app() -> ranim::wasm::WasmApp {
    use ranim::prelude::*;

    let mut app = App::new();
    app.add_plugins(scenes::ScenesPlugin);
    ranim::wasm::WasmApp::new(app.build())
}
```

在根 `Cargo.toml` 中只声明一个 example，两种平台都使用它：

```toml
[[example]]
name = "arc"
path = "examples/arc/main.rs"
required-features = ["anims", "render"]
```

`required-features` 声明共享能力，场景所需的 `typst`、`gltf` 等 feature 也在其中。
原生 CLI 还需 `cmd-render`，egui 预览由 `cmd-preview` 提供；两者默认均启用。
关闭 default 的原生导出使用 `anims,cmd-render`，WASM 使用 `anims,render`。
原生未开启 `cmd-render` 时，入口给出编译错误，提示启用该 feature。

`main.rs` 用函数级 `cfg` 切换入口；`app()` 导出也只在 WASM 下编译：

```rust
mod scenes;

#[cfg(not(target_arch = "wasm32"))]
fn main() { /* 创建项目，ranim::cmd::run_cli(app.build()).unwrap() */ }

#[cfg(target_arch = "wasm32")]
fn main() {}
```

WASM bin 和 `cdylib` 在该平台都生成 `.wasm` 模块，且都支持 wasm-bindgen 导出。
bin 需要 `main()`，wasm-bindgen 将它接入模块初始化；这里的空函数立即返回，
模块与导出函数继续存在。加载模块不会自动装配项目或启动预览，JavaScript
在 `await init()` 后显式调用 `app()` 创建项目，再调用 `createPreview` 申请 GPU。
`cdylib` 无需 `main()`，但绑定运行时初始化和显式的 `#[wasm_bindgen(start)]`
仍会在加载时执行。本项目没有声明自动启动应用的函数。
独立项目仍可选择 `[lib] crate-type = ["cdylib"]`，开启 `ranim/render` 并直接依赖
`wasm-bindgen`；库入口直接声明 `mod scenes` 并导出 `app()` 即可。

```bash
cargo build --example arc --target wasm32-unknown-unknown --no-default-features --features anims,render
wasm-bindgen --target web --out-dir pkg --out-name arc target/wasm32-unknown-unknown/debug/examples/arc.wasm
```

页面初始化模块后，显式选择场景并启动预览：

```html
<canvas id="preview" width="1280" height="720"></canvas>
<script type="module">
  import init, { app } from "./pkg/arc.js";
  await init();
  const project = app();
  console.log(project.sceneNames());
  const canvas = document.getElementById("preview");
  const preview = await project.createPreview(canvas, "arc");
  project.free();
  preview.renderAt(1.5);
  // 页面卸载预览时：preview.dispose(); preview.free();
</script>
```

`sceneNames()` 返回以换行分隔的注册场景名。`createPreview` 的 Promise 等待
GPU 与场景初始化；返回的会话提供 `duration`、`renderAt(seconds)`、
`resize(width, height)`（物理像素）与 `dispose()`。播放时钟由 Web 端管理，
WASM 不自行启动事件循环。每个 `WasmApp` 创建一次预览；需要新的预览时重新
调用 `app()`。

仓库的 `cargo examples build [EXAMPLES...]` 会完成编译、`wasm-bindgen`
和 `wasm-opt`。视口与控制条源码分别位于 `web/ranim-viewport.js`
和 `web/ranim-controls.js`，网站通过 Notist SSG 的 `files` 协议发布这些模块；为 rustdoc 等其他
输出目录构建时，会从 `web/` 复制这两个组件及其音频、timeline 和主题模块到输出根目录。
`<ranim-viewport>` 负责 canvas 和播放时钟，`<ranim-controls>` 通过 `for`
绑定同一 DOM 根中的视口 ID，可放在页面任意位置；同一视口也能绑定多个
控制条。JavaScript 可以用 `controls.target = viewport` 显式绑定，包括跨
Shadow DOM 的组合。网站和 rustdoc 都用这两个组件，无需 egui：

```html
<script type="module" src="./ranim-viewport.js"></script>
<script type="module" src="./ranim-controls.js"></script>
<ranim-viewport id="arc-view" src="./examples/arc/pkg/ranim_example.js" scene="arc"></ranim-viewport>
<ranim-controls for="arc-view"></ranim-controls>
```

进度条右侧的展开按钮会打开动画 timeline，显示与原生 egui 相同来源的动画树和
时间片段；点击片段只选中并查看详情，点击或拖动上方时间刻度才改变进度。
还可折叠子轨道、缩放时间轴。给控制条添加
`timeline-expanded`，或设置 `controls.timelineExpanded = true` 可默认展开。
视口在会话就绪时读取一次 `WasmPreview.timeline()`，通过 `viewport.timeline`
提供元数据；播放时只更新指针，不会反复跨 WASM 读取整棵动画树。

场景有声音时，视口在初始化时读取一次 `WasmPreview.audio()` 的预混音声道，
点击播放后通过 Web Audio 播放，画面时间跟随音频输出时钟。播放、暂停和拖动
进度条会同时控制声音；暂停中定位保持安静，播放中定位从新位置继续。
切换场景或卸载视口会关闭音频设备，无声音场景仍按墙钟播放。
控制条的扬声器按钮可调音量或静音；同一视口的多个控制条共享设置，切换场景
后保留音量。自定义宿主可设置 `viewport.volume`（0–1）和 `viewport.muted`，
并监听 `volumechange`。

### 命令行：预览与渲染

项目二进制的 `run_cli` 提供全部命令行入口：

```bash
cargo run -- preview
cargo run -- output
cargo run -- output hello
cargo run -- render hello
cargo run -- render hello --at 0.5,1.5 -o shots/
cargo run -- render hello --marks -o captures/
```

不渲染、只查询场景信息时使用 `inspect`：

```bash
cargo run -- inspect scenes
cargo run -- inspect tree
cargo run -- inspect frame hello --at 1.0
```

`tree` 的 Scene 名称在只有一个 Scene 时可以省略；`frame` 必须指定 Scene 名称，`--at` 为采样时间（秒）。需要完整几何数据时给 `frame` 加 `--verbose`，机器可读输出加 `--format json`。

`preview` 可以接收一个可选 Scene 名称；`output` 可以接收零个或多个 Scene 名称，并渲染它们声明的所有 `#[output(...)]`；`render` 接收恰好一个 Scene 名称，默认使用固定参数（`1920x1080`、60 fps、mp4）快速渲染视频，传入可重复/逗号分隔的 `--at`、`--frame` 或 `--marks` 时则在单次 GPU 流程内批量导出 PNG 静帧。完整说明见[命令行入口](./cli.md)。

在本仓库中运行示例：

```bash
cargo run --example getting_started -- preview
cargo run --example getting_started --no-default-features --features anims,cmd-render -- output
```

带 `required-features`（如 `typst`、`gltf`）的示例需要同时开启对应 feature。
