#import "../../_components/issue.not": issue;
#import "pele" as pele
#import "typst" as typst
# v0.3

> **Status: Draft（发布候选）** — 覆盖 #issue("166")–#issue("231")；v0.3.0 发布时冻结。

v0.3 的主线是**把动画编排、求值、几何与样式、渲染管线与项目宿主重塑为分层清晰、可自由组合的统一架构**：

- **动画与时空统一层**告别命令式 `Timeline`，以 `AnimSequence` / `AnimStack` / `AnimLagged` 与保留式定义树（`AnimDef<T, R>` + `EvalRecipe<T>` + `AnimWriteBack<T>`）取代（#issue("170")、#issue("183")、#issue("209")、#issue("216")），并在 #issue("231") 中用 `Stack` / `Sequence` / `Scoped` / `Leaf`、`.with_scope(...)`、声明式 `hold_before` / `hold_after` 与贯穿 `AnimNode::eval_at` 的 `LowerContext` 打通空间嵌套与时间编排；
- **求值与音频层**将视觉叶子收敛为对归一化进度 `alpha` 的单一纯查询 `Eval::eval_alpha`，统一闭式函数（`Pure`）与步进物理模拟（`Iterative`）（#issue("177")、#issue("186")），并在同一棵运行树上引入纯 Rust 解码、seal 期一次性烘焙的**音频平面**（`Sound`，#issue("209")）；
- **几何、样式、排版与修饰器层**建立类型化变换群阶梯与 `Transformed<T, G>`、规范局部原语、场景树 `hierarchy::Node` 与 glTF 导入（#issue("166")、#issue("196")–#issue("202")）；进一步将几何与样式拆分为 `VPath` / `VStyled` 与 `Mesh` / `MStyled`（#issue("226")），补齐屏幕空间线宽、GPU 虚线 `StrokeDash`、`FillRule`、`MStyle::flat_shading`、`Sphere` 解析平滑法线、`Billboard` 朝向相机修饰器、动态 `ClearColor`、空几何安全 `Option` 包围盒与 `AabbPoint` 方向常量，并引入纯内存 `ranim-typst` 与三层排版体系（#issue("219")、#issue("220")、#issue("222")、#issue("224")、#issue("227")–#issue("230")）；
- **拍平、渲染与宿主层**移除封闭的 `CoreItem` 与单体 `Renderer`：纯 CPU `Lower` / `LowerScope` / `ApplyScope` 将任意嵌套结构拍平进 SoA `EvaluatedFrame`，独立的 Bevy 渲染 `SubApp` 经三阶段 `ExtractPhase`、8 阶段 `ViewPhase`、WESL 模块化 `ShaderRegistry` 与 sRGB OIT 完成绘制（#issue("175")、#issue("201")、#issue("215")、#issue("217")、#issue("221")、#issue("225")）；项目统一组装为 `bevy_app::App` → `RanimApp`，单二进制服务原生 CLI（含多帧 `render --at/--frame/--marks`、`inspect` v2 与内置进度轴 Profiler）与轻量 `<ranim-viewport>` / `<ranim-controls>` Web 组件，gzip 后 WASM 体积从 5.07 MiB 降至 0.58 MiB（#issue("187")、#issue("190")、#issue("192")、#issue("210")、#issue("218")、#issue("223")）。

## 新增

- **时空统一编排与保留式定义树**（#issue("170")、#issue("183")、#issue("209")、#issue("216")、#issue("225")、#issue("231")）
  - 四形态树结构 `Stack`（`with_id(idx)` 隔离兄弟身份）/ `Sequence`（透传父 ID）/ `Scoped`（时间线修饰节点）/ `Leaf`，定义树 `AnimDefNode` 与运行树 `AnimNode` 结构一一对应
  - 组合容器 `AnimSequence`（`seq!`）、`AnimStack`（`stack!`）、`AnimLagged`（`lagged!`）与迭代器扩展 `AnimIterExt::{into_stack, into_seq, into_lagged}`；声明式 `hold_before` / `hold_after` 与 `time_range()` / `active_range()` 分离，零快照拷贝
  - 时间线作用域修饰器 `.with_scope(...)`、`ScopeDef` / `IntoScopeDef`、`ApplyScope` 与内置 `scope::{constant, eval, lerp, transform, shift, scale, scale_uniform, rotate, transform_lerp, transform_eval}`
  - 保留式定义 `AnimDef<T, R>`、叶子配方 `EvalRecipe<T>`、通用配方 `AnimRecipe<T>`、解耦的 `AnimWriteBack<T>` 与 `ItemAnimExt::{anim, anim_ref, anim_mut}`；只读场景浏览器 `ranim app`（`cmd-app`）
- **单一 `Eval` 求值协议、迭代模拟与音频平面**（#issue("177")、#issue("183")、#issue("186")、#issue("209")）
  - `Eval::eval_alpha(&self, alpha) -> Self::Output` 纯查询，支持 `EvalExt::{into_animation, into_scope}`；`Pure::new` 与 `Iterative::from_fn(initial, step_fn).with_steps(N)`（支持 `iterative_spring`、`nbody`、`cloth_wrap`）
  - `AudioClip` / `AudioTrack` / `Sound` 与视觉动画同树编排；`audio-decode`（`symphonia` + `rubato` 纯 Rust 解码与 48 kHz 重采样）；`seal` 期一次性 `bake_audio` 混音（严格按主体 `time_range`，不受视觉 `hold` 影响）
- **几何与样式拆分、视觉增强与修饰器**（#issue("166")、#issue("196")–#issue("202")、#issue("219")、#issue("222")、#issue("224")、#issue("226")、#issue("228")–#issue("230")）
  - `Transformed<T, G>` 变换群阶梯（`Translation` → `Rigid` → `Similarity` → `DAffine3`，`Diag` → `DAffine3`）、规范局部原语、`hierarchy::Node<I, G>`、分层 `SvgItem` 与 glTF/GLB 导入（`gltf` feature）
  - 几何与样式解耦：`VPath` + `VStyle` / `VStyled<T>`（`VItem = VStyled<VPath>`）与 `Mesh` + `MStyle` / `MStyled<T>`（`MeshItem = MStyled<Mesh>`）
  - 矢量增强：`StrokeWidthUnit::Pixels`（`.with_stroke_width_px(...)`）与屏幕空间雅可比导数 AA、`FillRule::{NonZero, EvenOdd}`、`vitem_plane_from_points` 零面积防幽灵填充、GPU 解析虚线 `StrokeDash` / `DashCap`（含 `cs_arc_lengths` 与实线↔虚线平滑插值，`dashed_stroke` 示例）
  - 网格增强：`MStyle::flat_shading` 样式级硬边开关与 `Sphere` 默认解析平滑法线
  - `Billboard<T>` / `BillboardMode::{ViewPlane, Spherical, Cylindrical}`（双槽位 `ApplyScope` + `BillboardPlugin` 在 `PostExtract` 覆写 `RenderTransform`，`solar_system` 示例升级）与动态 `ClearColor`（按 `SceneOrder` 线性 alpha-over 合成、透明底导出）
  - `Aabb::aabb` / `Locate::locate` 返回 `Option` 防空几何错误，新增 `AabbPoint` 8 个平面方向常量
- **纯内存 Typst 与三层排版体系**（#issue("220")、#issue("227")）
  - 新增 `ranim-typst` crate：纯内存编译，无需外部 `typst` CLI，内置共享字体/字形轮廓/LRU 缓存与 `register_font_bytes`（支持 WASM 字体注入）
  - 统一 `TextItem`（纯文本单字体原语）、`TypstItem`（物理 `pt`、真实基线、`<label>` 优先 `Morph`、`text_item` / `typst_timer` 示例）与 `SvgItem`
- **`Lower` 拍平、SoA `EvaluatedFrame`、三阶段 `Extract` 与 WESL 渲染扩展**（#issue("175")、#issue("181")、#issue("182")、#issue("201")、#issue("215")、#issue("217")、#issue("221")、#issue("225")）
  - 纯 CPU `Lower` / `LowerScope` / `ApplyScope` 与 `#[derive(Lower)]` / `#[lower(leaf)]`，容器、修改器与复合结构体零 `RenderSetup` 渲染
  - SoA `EvaluatedFrame`（`entities` + 类型分列 `columns`）与三阶段 `ExtractPhase::{SyncEntities, ExtractComponents, PostExtract}`、`ExtractComponent` / `ExtractPlugin<C>`、`FrameEntities`
  - 独立 Bevy 渲染 `SubApp`（`build_render_app` 自动安装 `WorldTransform` 与 `ClearColorPlugin`；`RanimItemsPlugin` 捆绑 `CameraFramePlugin`、`BillboardPlugin`、`VItemPlugin`、`MeshItemPlugin`）；`SceneOrder` 深度偏置消除共面闪烁（`z_fighting` 示例）
  - WESL 模块化 `ShaderRegistry`、8 阶段 `ViewPhase`（新增 `Transmissive` / `PostProcess` / `Overlay`）、`LightingBindings` 与光照/透射/后处理三轴扩展（`frosted_wire_glass` 示例）；OIT `pack4x8unorm` sRGB 编解码与 `ranim::bevy_ecs` 重导出
- **跨平台宿主、Web 组件、多帧 CLI、`inspect` v2 与内置 Profiler**（#issue("187")、#issue("190")、#issue("192")、#issue("210")、#issue("215")、#issue("218")、#issue("223")、#issue("231")）
  - `ranim::App` / `ranim::Plugin` 与单二进制双平台宿主（Native CLI + WASM `app() -> WasmApp` + `<ranim-viewport>` / `<ranim-controls>` Web 组件 + 实验性 `subsecond` 热补丁）
  - CLI `render <scene>` 支持可重复/逗号分隔的 `--at`、`--frame` 与 `--marks` 批量 PNG 导出；`inspect tree` 升级至 `schema_version: 2`（含 `stack`/`sequence`/`scoped`、hold 与 `scope`），`inspect frame` 呈现 SoA 实体与 `billboard` 元数据
  - 运行时开关的 GPU/CPU/Upload Profiler 与 Preview 进度轴性能面板；网站迁移至 `cargo examples site` 动态扩展管线

## BREAKING CHANGES

| 领域 | v0.2 | v0.3 |
|---|---|---|
| 动画编排 | `r.insert_with(\|t\| t.play(...).forward(...))` | `seq![...]` / `stack![...]` / `lagged![...]` + `.with_scope(...)` + `r.play(anim)` |
| 动画构造与写回 | `item.fade_in()` / `item.morph_to(dst)` | `item.anim(FadeIn)` / `item.anim_ref(FadeIn)` / `item.anim_mut(Morph::to(dst))` |
| 自定义动画配方 | `AnimationCell<T>` / `Eval<T>` | 叶子实现 `EvalRecipe<T>`（自动桥接 `AnimRecipe<T>`）；写回独立实现 `AnimWriteBack<T>` |
| 叶子求值协议 | `Eval<T>::eval_alpha(&self, alpha) -> T` | 关联类型 `Eval::Output: Lower` + `eval_alpha(&self, alpha) -> Self::Output` |
| 自定义求值器播放 | 直接 `.with_duration(...)` | 可克隆求值器调 `.into_animation()` 或 `.into_scope()`，或在配方内构建 |
| 几何原语与样式 | `Circle::new(r).with_center(p)`、`VItem.with_basis(...)` | 规范局部原语 + `.vstyled()` / `.mstyled()` + `.transformed(...)`；`VItem = VStyled<VPath>`、`MeshItem = MStyled<Mesh>` |
| 包围盒与定位 | `Aabb::aabb() -> [DVec3; 2]`、`Locate::locate() -> DVec3` | 统一返回 `Option` 防空几何错误；新增 `AabbPoint` 8 个平面方向常量 |
| 网格与法线 | `MeshItem` 用 `f32` 且内嵌 `Mat4`；`Sphere` 默认零法线 | `Mesh` 统一 `f64` 局部坐标、外挂 `Transformed`；`Sphere` 默认解析平滑法线，硬边用 `MStyle::flat_shading` |
| 求值到渲染提取 | `ranim_core::Extract<Target = CoreItem>` | CPU 侧 `Lower` / `#[derive(Lower)]` 拍平进 SoA `EvaluatedFrame`；渲染侧 `ExtractComponent` + `ExtractPlugin<C>` |
| 项目入口与 CLI | 外部 `ranim-cli` 动态加载用户 `cdylib` | 项目二进制自身组装 `App::new()` → `app.add_scenes([...])` → `ranim::cmd::run_cli(app.build())` |
| Feature 划分 | `render`（含导出）、`preview`、`profiling` | `render` → `cmd-render` → `cmd-app` → `cmd-preview`；移除 `profiling`（改为运行时开关），`typst` / `gltf` / `audio-decode` 按需开启 |
| 命令行渲染语义 | `ranim render` 渲染所有 `#[output]` | `output [scenes...]` 渲染所有 `#[output]` 与截图；`render <scene>` 快速导出默认视频或用 `--at`/`--frame`/`--marks` 批量导出 PNG |

## 时空统一编排与保留式定义树

相关 PR：#issue("170")（`AnimSequence` / `AnimStack`）、#issue("183")（`AnimLagged` 与容器重组）、#issue("209")（运行时分层）、#issue("216")（保留式定义 `AnimDef` 与运行期 `AnimNode` 分离）、#issue("225")（`EvalRecipe`）、#issue("231")（时空统一、`Scoped` 修饰器、`Stack`/`Sequence` 身份与声明式 `hold`）

### `AnimSequence`、`AnimStack`、`AnimLagged` 与 `.with_scope(...)`

v0.3 告别命令式 `Timeline`，将动画编排建立在可任意嵌套的组合容器与时间线作用域之上：

- **`AnimSequence`（`seq![...]`）**：维护局部游标，顺序排布 `Unplaced` 子定义，提供 `.push(...)`、`.hold(secs)`（声明式累加前一项的 `hold_after`）、`.forward(secs)`（空白区间）与 `.extend(...)`。运行时直接透传父 `FrameItemId`，让同一物件在多段动作与保持区间之间持续复用同一个渲染实体；
- **`AnimStack`（`stack![...]`）**：并行叠加 `Unplaced` 与 `At<A>`，每个子轨道通过 `ctx.with_id(idx, ...)` 拥有独立稳定的实体 ID，兄弟轨道的进出场绝不互相漂移。`RanimScene::root` 本身就是一个 `AnimStack`；
- **`AnimLagged`（`lagged![ratio; ...]`）**：按 `start_i = start_{i-1} + lag_ratio · d_{i-1}` 交错排布一组 `Unplaced` 子定义，转换为单层 `Stack` 并将边缘填充（`LaggedFill::{Hold, Empty}`）直接记在每个子项的 `hold_before` / `hold_after` 上，零快照拷贝；
- **`Scoped` 修饰节点（`.with_scope(...)`）**：任意时间线节点外层都可以挂载静态或随时间变化的 `ApplyScope` 修饰器（`scope::rotate` / `shift` / `scale` / `transform` / `lerp`、或直接传 `VStyle` / `MStyle` / `BillboardMode`），拥有独立局部时间窗口与 `hold_after` 行为，在不改动叶子顶点和实体 ID 的前提下统一驱动整组轨道。

```rust
let choreo = stack![
    seq![
        item.anim_ref(FadeIn),
        item.anim_mut(Morph::to(VItem::from(Circle::new(2.0)))),
        item.anim_mut(FadeOut),
    ],
    seq![
        text.anim_ref(Write),
        text.anim_mut(Unwrite),
    ]
    .at(0.5),
]
.with_scope(
    scope::rotate(std::f64::consts::TAU, DVec3::Z, DVec3::ZERO)
        .at(0.5)
        .with_duration(2.0)
        .with_rate_func(smooth),
);
r.play(choreo);
```

### 定义树与运行树同构：`AnimDefNode` 与 `AnimNode`

#pele.diagram(r#"""
flowchart LR
    I["初始状态 T + 配方 R<br/>anim / anim_ref / anim_mut"] --> D["AnimDef&lt;T, R&gt;<br/>保留 initial 与 recipe"]
    D -->|"Paramed / At / .with_scope / seq! / stack! / lagged!"| DN["AnimDefNode<br/>Stack | Sequence | Scoped | Leaf"]
    DN -->|"build(&amp;self)<br/>不消费定义"| RN["AnimNode<br/>Stack | Sequence | Scoped | Leaf(Anim | Audio)"]
    DN --> UI["Inspector / Preview 时间线<br/>CLI inspect tree v2 / WASM 控制条"]
    RN -->|"eval_at(sec, &amp;mut LowerContext)"| EV["SoA EvaluatedFrame + seal 期 bake_audio"]
"""#)

- **配方分层**：叶子配方实现 `EvalRecipe<T>`（只需准备具体 `Eval` 与 `duration_secs`），只要 `Eval::Output: Lower` 便自动桥接到 `AnimRecipe<T>`；终态写回 `AnimWriteBack<T>` 与求值输出完全解耦，供 `item.anim_mut(recipe)` 在构造期立即写回原变量；
- **声明式 `hold`**：每个节点分离主体窗口 `time_range()` 与总活跃窗口 `active_range() = (start - hold_before)..(end + hold_after)`。求值时对 `time_range` 做时间钳位，不拷贝快照、编辑定义树后自动联动、且保持期间外层动态 `Scoped` 修饰器持续生效；
- **工具链直读定义树**：Preview 时间线、只读场景浏览器（`ranim app`）、CLI `inspect tree` 与 WASM 前端统一直接读取 `AnimDefNode`，清楚区分动画主体段、保持段与 `Scoped` 修饰节点。试试 `composable_choreography` example：

![Preview App 时间轴控件展示 `composable_choreography` 的层级定义轨道（#issue("170") / #issue("231")）](assets/composable-choreography.png)

## 单一 `Eval` 求值协议与迭代式动画

相关 PR：#issue("177")（迭代区段引入）、#issue("183")（统一协议）、#issue("186")（纯 `eval_alpha` 收敛）、#issue("225")（`Lower` 入帧）、#issue("231")（`EvalExt::into_scope`）

v0.3 用单一求值协议统一了闭式函数与有状态物理积分，并将坐标彻底收敛为归一化进度 `Alpha` / `DeltaAlpha`：

```rust
pub trait Eval {
    type Output;

    /// 在归一化进度 alpha ∈ [0, 1] 处求值（播放要求 Output: Lower）。
    fn eval_alpha(&self, alpha: f64) -> Self::Output;
}
```

- **纯查询契约与内容序列**：`eval_alpha` 是 `&self` 上的纯查询；`Pure::new(|alpha| ...)` 封装闭式闭包，`Iterative::from_fn(initial, step_fn).with_steps(N)` 通过内部 `RefCell<Snapshot>` 记忆化离散进度序列 $x_0, dots, x_N$，顺播递增、倒退重置重放、同进度查询为 $O(1)$；
- **状态与几何分离**：物理模拟（如 `SpringState`、`NBodyState`、`ClothState`）只需在纯 CPU 侧手写 `impl Lower` 展开为内置几何，无需引渲染依赖或注册插件；输出实现 `ApplyScope` 的求值器还可直接调用 `.into_scope()` 作为动态时间线修饰器。试试 `iterative_spring`、`nbody` 与 `cloth_wrap` example：

![`nbody` 示例：通过 `Iterative` 求值器进行 velocity Verlet 三体引力积分，输出状态经纯 CPU `Lower` 展开为圆盘与渐隐轨迹（#issue("177") / #issue("186") / #issue("225")）](assets/nbody.png)

![`cloth_wrap` 示例：零重力布料弹簧网格、自碰撞与运动球体碰撞模拟，展开为平滑法线曲面（#issue("177") / #issue("186") / #issue("225")）](assets/cloth-wrap.png)

## 音频平面：声画同树编排与纯 Rust 烘焙

相关 PR：#issue("209")（closes #issue("124")）

音频在 v0.3 中成为与视觉动画并列的一等叶子 `Sound`，共享同一套时间组合词汇：

```rust
let mut scene = RanimScene::new();
scene.play(seq![
    square.anim_ref(FadeIn),
    Sound::new(AudioClip::from_file("narration.wav")?)
        .with_gain(0.8)
        .with_fade_in(0.25)
        .with_play_secs(0.5..3.5),
    square.anim_mut(Write),
]);
```

- **纯 Rust 解码与归一化（`audio-decode` feature）**：`AudioClip::from_file` / `from_bytes` 使用 `symphonia` 解码 WAV/MP3/FLAC/AAC/Ogg Vorbis，并经 `rubato` 的 FFT 重采样为 48 kHz 立体声 PCM（`from_bytes` 在 WASM 同样可用）；
- **Seal 期双阶段混音（`bake_audio`）**：音频烘焙严格只读取主体 `time_range`（不随视觉 `hold_before` / `hold_after` 拉长或重播），全线性路径经仿射映射 $t = a + b x$ 直接紧循环预混，非线性速率路径压缩为轻量 `Residual` 森林按采样求值；
- **全平台播放与封装**：原生预览用 `rodio` 音频时钟驱动画面；Web 预览通过 `WasmPreview.audio()` 与 Web Audio `getOutputTimestamp` 同步；离线导出自动封装音轨（MP4/MOV 用 AAC，WebM 用 libopus，GIF 自动丢弃）。试试 `audio_demo` 与 `midi_visualizer` example：

![`midi_visualizer` 示例：解析 MIDI 音符渲染钢琴卷帘，同时在合成音轨上通过音频平面实现声画同步（#issue("209")）](assets/midi-visualizer.png)

## 几何、样式拆分、排版与修饰器

相关 PR：#issue("166")、#issue("196")–#issue("202")、#issue("219")、#issue("220")、#issue("222")、#issue("224")、#issue("226")–#issue("230")

### `Transformed<T, G>`、规范局部原语与场景树 `Node`

v0.3 将外部空间位姿抽象为显式的变换群阶梯 `Translation` → `Rigid` → `Similarity` → `DAffine3`（及 `Diag` → `DAffine3`），通过 `Transformed<T, G>` 与形状固有参数解耦：

#pele.diagram(r#"""
flowchart LR
    T["Translation<br/>纯平移 T(3)"] --> R["Rigid<br/>刚体变换 SE(3)"]
    R --> S["Similarity<br/>等比相似变换 Sim(3)"]
    S --> A["DAffine3<br/>一般仿射变换 Aff(3)<br/>模型变换端点"]
    D["Diag<br/>轴向非均匀缩放"] --> A
"""#)

- **编译期语义闭包**：`compose_outer` / `compose_inner` 不隐式加宽存储群；`.bake()` 仅在 `T: ApplyTransform<G>` 成立时可用；法向量按线性部分 $A$ 的逆转置变换：

#typst.math<Block>(r#"""
bold(n)' = frac(A^(-T) bold(n), norm(A^(-T) bold(n)))
"""#)

- **规范局部原语与场景树 `hierarchy::Node`**：`Circle`、`Square`、`Sphere`、`TextItem` 等移除定位字段；`Node<I, G>` 将子节点位姿统一挂在边上的 `Transformed<Node<I, G>, G>` 中，支撑按元素 ID 寻址的分层 `SvgItem`（138 路径 Ghostscript Tiger 整树旋转提速约 250×）与 `gltf` feature 下的 glTF/GLB 三维模型导入（自动 Y-up 转 Z-up）。配合 `.with_scope(scope::rotate(...))`，整棵模型树零顶点改写即可旋转展示：

![`gltf_showcase` 示例：导入多个分层 glTF/GLB 3D 工业模型并通过嵌套 `Scoped` 变换驱动旋转与摆放（#issue("202") / #issue("231")）](assets/gltf-showcase.png)

### 几何与样式拆分、视觉增强与空几何安全

- **`VPath` / `VStyled` 与 `Mesh` / `MStyled`（#issue("226")）**：矢量与网格统一将纯几何本体（`VPath`、`Mesh`）与可沿子树透传的样式修改器（`VStyle`、`MStyle`）拆开，`VItem = VStyled<VPath>`、`MeshItem = MStyled<Mesh>`；裸几何原语降级为纯 `VPath` / `Mesh`，不覆盖外层样式；
- **矢量渲染增强（#issue("166")、#issue("219")、#issue("224")、#issue("228")）**：`VItem` 改持单个可选法向 `normal: Option<DVec3>`（每实例平面数据缩减 33%）；支持 `StrokeWidthUnit::Pixels` 屏幕像素线宽与基于屏幕雅可比矩阵 `J = [dpdx, dpdy]` 的无中心线伪影抗锯齿；支持 `FillRule::{NonZero, EvenOdd}` 与 `vitem_plane_from_points` 零面积防幽灵细线；新增 GPU 解析虚线 `StrokeDash` / `DashCap::{Butt, Round, Square}`（`cs_arc_lengths` 按子路径计算弧长，支持实线↔虚线平滑插值，见 `dashed_stroke` 示例）；
- **三维网格着色增强（#issue("229")）**：`Sphere` 默认生成解析平滑法线（经度接缝与两极连续），`MStyle` 新增 `flat_shading: bool` 样式开关可按需强制硬边多面体着色；
- **空几何安全与方向锚点（#issue("222")、#issue("224")）**：`Aabb::aabb` 与 `Locate::locate` 统一返回 `Option`，空几何安全返回 `None`；`AabbPoint` 新增 `LEFT` / `RIGHT` / `TOP` / `BOTTOM` / `TOP_LEFT` / `TOP_RIGHT` / `BOTTOM_LEFT` / `BOTTOM_RIGHT` 8 个平面方向常量。

### 纯内存 `ranim-typst` 与三层排版体系

#issue("220") 与 #issue("227") 引入纯内存编译后端 `ranim-typst`（零外部 `typst` 进程，内置字体表、`1em` 字形轮廓与 LRU 编译缓存，支持 `register_font_bytes` 在 WASM 注入字体），并建立清晰的三层排版分工：纯文本单字体原语 `TextItem`、物理 `pt` 尺度与 `<label>` 优先 `Morph` 的 `TypstItem`（见 `text_item` / `typst_timer` 示例）、以及层级 `SvgItem`。

### `Billboard` 与动态 `ClearColor`

- **`Billboard<T>`（#issue("230")）**：支持 `BillboardMode::{ViewPlane, Spherical, Cylindrical(axis)}`，既可 `.billboard()` 包装物件，也可直接 `.with_scope(BillboardMode::...)` 挂在时间线上；通过双槽位 `ApplyScope` 清晰切分外层世界锚点/缩放与内层广告牌局部空间，并由 `BillboardPlugin` 在 `ExtractPhase::PostExtract` 原地覆写 `RenderTransform`，所有图元管线自动支持（见 `solar_system` 示例）；
- **动态 `ClearColor`（#issue("219")）**：可直接作为普通物件放进时间线做渐变与淡入淡出，多条目按 `SceneOrder` 在线性 sRGB 空间 alpha-over 合成，单条 `ClearColor::TRANSPARENT` 原样保留支持透明底导出，无活跃条目时回退 `#[scene(clear_color = ...)]`。

## `Lower`、SoA `EvaluatedFrame`、三阶段 `Extract` 与 WESL 渲染扩展

相关 PR：#issue("175")、#issue("181")、#issue("182")、#issue("185")、#issue("201")、#issue("215")、#issue("217")、#issue("221")、#issue("225")

### CPU `Lower` 与三阶段 `ExtractPhase`

v0.3 删除了封闭的 `CoreItem` 枚举与单体 `Renderer`，用纯 CPU `Lower` 与三阶段 `Extract` 贯通求值与 Bevy 渲染 `SubApp`：

#pele.diagram(r#"""
flowchart LR
    T["AnimNode::eval_at<br/>携带 LowerContext"] -->|"Lower / LowerScope / ApplyScope"| F["SoA EvaluatedFrame<br/>entities + 按 TypeId 分列 columns"]
    F --> E1["ExtractPhase::SyncEntities<br/>FrameEntities + SceneOrder"]
    E1 --> E2["ExtractPhase::ExtractComponents<br/>ExtractPlugin&lt;C&gt; 增量同步 + 清理陈旧组件"]
    E2 --> E3["ExtractPhase::PostExtract<br/>BillboardPlugin 等跨组件后处理"]
    E3 --> P["RenderSchedule::Prepare &amp; View<br/>8 阶段 ViewPhase"]
"""#)

- **零配置复合类型**：标准容器（`Vec`、数组、`Option`、1–15 元组、`Node`）、内置修改器（`Transformed`、`VStyled`、`MStyled`、`Billboard`）与派生 `#[derive(Lower)]` 的复合结构体全部在 CPU 拍平进标准组件列，无需任何 `RenderSetup`；只有自定义 GPU 叶子才加 `#[lower(leaf)]` 并实现 `ExtractComponent` + 注册 `ExtractPlugin<C>`；
- **渲染 `SubApp` 与内建插件**：`build_render_app` 默认自动安装 `FrameEntitiesPlugin`、`ExtractPlugin::<WorldTransform>` 与 `ClearColorPlugin`；`RanimItemsPlugin` 捆绑 `CameraFramePlugin`、`BillboardPlugin`、`VItemPlugin`、`MeshItemPlugin` 四个插件；`SceneOrder` 深度偏置彻底消除共面 z-fighting（#issue("201")）：

![`z_fighting` 示例：多个共面图形在倾斜视角下按场景插入顺序稳定遮挡，无共面闪烁（#issue("201")）](assets/z-fighting.png)

### WESL 着色器注册表、8 阶段 `ViewPhase` 与 sRGB OIT

- **WESL 三轴扩展（#issue("217")）**：所有内置着色器迁至 WESL 并统一注册进 `ShaderRegistry`（支持顺序无关的插槽覆写）；`ViewPhase` 扩展为 8 阶段（`Clear → Compute → Depth → Color → Resolve → Transmissive → PostProcess → Overlay`），配套 `LightingBindings`、`FrameTarget::snapshot_color`（GrabPass 只读深度）与 `FrameTarget::post_process_write`（乒乓缓冲），支持自定义光照、透射折射与全屏后处理（见 `frosted_wire_glass` 示例）；
- **OIT sRGB 编码（#issue("221")）**：`pack_color` 在 `pack4x8unorm` 存入 8-bit OIT 存储缓冲前先将 RGB 编码至 sRGB，`oit_resolve` 通过 `unpack_color` 解码回线性空间排序混合，消除半透明暗部色带；同时顶层 `ranim::bevy_ecs` 重导出让外部 crate 直接派生 `Component` / `Resource`。

## 跨平台项目宿主、Web 组件、多帧 CLI 与内置 Profiler

相关 PR：#issue("187")、#issue("190")、#issue("192")、#issue("210")、#issue("215")、#issue("216")、#issue("218")、#issue("223")、#issue("231")

### `bevy_app::App` 统一宿主与轻量 Web 组件

每个项目都是标准 Cargo 包：`#[scene]` 生成描述符工厂 `my_scene::scene()`，`App` / `Plugin` 重导出自 `bevy_app`，同一个 bin target 在原生端调用 `ranim::cmd::run_cli(app.build())`，在 WASM 端导出 `app() -> WasmApp` 交由零前端构建依赖的 `<ranim-viewport>` 与 `<ranim-controls>` Web 组件驱动（支持可展开时间线、Web Audio 与 `#[wasm_demo_doc]`）；gzip 后单示例 WASM 体积从 **5.07 MiB 降至 0.58 MiB（缩减 88.5%）**。开启 `subsecond` feature 还支持 `dx serve --hotpatch` 在场景构造函数边界热重建场景。网站示例画廊同步迁至 `cargo examples site` 动态扩展管线（#issue("218")）。

### 多帧 CLI 渲染与 `inspect` v2

- **`preview` / `app` / `output`**：交互预览、只读场景定义树浏览器与正式多路交付；
- **`render <SCENE>`（#issue("190")、#issue("223")）**：不带选择器时导出默认 1080p60 MP4；带上可重复或逗号分隔的 `--at`、`--frame` 以及 `--marks` 时，在单次 GPU 初始化内批量导出多张 PNG（多图或 `--marks` 时 `-o` 作为输出目录）；
- **`inspect scenes | tree | frame`（#issue("192")、#issue("231")）**：纯 CPU 零 GPU 自检；`inspect tree` 升级至 `schema_version: 2`（输出 `stack`/`sequence`/`scoped`/`anim`/`audio`、`range`/`hold_before`/`hold_after`/`active_range` 与 `scope` 窗口元数据），`inspect frame` 输出拍平后的 SoA 实体顺序与 `billboard` 元数据。

### 运行时开关的 Profiler 与进度轴面板

#issue("210") 移除了编译期 `profiling` feature，改为常驻编译、默认零开销的三层运行时探针（`wgpu-profiler` GPU 计时、`cpu_probe` 叶级 CPU 耗时、`upload_probe` 缓冲上传统计）与 Preview 顶栏内置的进度轴 **Profiler** 面板，点击曲线峰值即可直接 seek 到对应画面定位瓶颈：

![Preview 内置的 GPU/CPU Profiler 面板：上方为按 pass 堆叠着色的场景进度轴耗时曲线（支持点击/拖拽 seek），下方为 CPU spans、GPU passes 占比与 Buffer uploads 开关（#issue("210")）](assets/profiler-panel.png)
