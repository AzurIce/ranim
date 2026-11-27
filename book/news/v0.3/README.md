#import "../../_components/issue.not": issue;
#import "../../_components/pele/lib.not" as pele;
#import "../../_components/typst/lib.not" as typst;
# v0.3

> **Status: Draft（发布候选）** — 覆盖 #issue("166")–#issue("216")；v0.3.0 发布时冻结。

v0.3 的主线是**把动画编排、求值、几何变换、渲染提取与项目宿主从“耦合在固定管线里的命令”彻底重塑为正交、可组合的代数与分层架构**：

- **动画层**告别命令式 `Timeline`，以 `AnimSequence` / `AnimStack` / `AnimLagged` 声明式组合容器取而代之（#issue("170")、#issue("183")），并进一步将**保留式动画定义**（`AnimDef<T, R>` = 初始状态快照 + 配方，经 `anim` / `anim_ref` / `anim_mut` 绑定）与**封闭运行时树**（`AnimNode`）分离（#issue("209")、#issue("216")）；
- **求值与音频层**将视觉叶子收敛为对自身归一化进度 `alpha` 的单一纯查询 `Eval::eval_alpha`，统一闭式函数（`Pure`）与有状态步进物理模拟（`Iterative`）（#issue("177")、#issue("186")），并在同一棵运行树上引入纯 Rust 解码、seal 期一次性混音烘焙的**音频平面**（`Sound`，#issue("209")）；
- **几何与物件层**按 Erlangen 纲领建立类型化变换群阶梯与外挂包装器 `Transformed<T, G>`，将几何原语收敛为原点中心的**规范局部原语**（*"placement lives in `Transformed` only"*），并推广为场景图层级 `hierarchy::Node`——支撑按 ID 寻址的分层 `SvgItem` 与 glTF/GLB 3D 场景导入（#issue("166")、#issue("196")–#issue("202")）；
- **渲染与宿主层**移除封闭的 `CoreItem` 与 `Renderer` 结构体，求值帧 `EvaluatedFrame` 原样保留完整 `Eval::Output`，由独立的 Bevy 渲染 `SubApp` 经值级 `Extract` 与 `ExtractPlugin<T>` 递归消费；项目统一组装为 `bevy_app::App` → `RanimApp`，同一个二进制 target 在原生端运行 CLI（`preview` / `output` / `render` / `app` / `inspect`）与内置进度轴 Profiler（#issue("210")），在 Web 端导出 `WasmApp` 交由轻量 `<ranim-viewport>` / `<ranim-controls>` Web 组件驱动，gzip 后 WASM 体积从 5.07 MiB 降至 0.58 MiB（#issue("175")、#issue("190")、#issue("192")、#issue("215")）。

## 新增

- **可组合动画编排与保留式定义树**（#issue("170")、#issue("183")、#issue("209")、#issue("216")）
  - 组合容器 `AnimSequence`（`seq!`）、`AnimStack`（`stack!`）、`AnimLagged`（`lagged!`，构建期物化 `[前填充][动画][后填充]` 轨道）与迭代器扩展 `AnimIterExt::{into_stack, into_seq, into_lagged}`
  - 播放参数包装器 `Paramed<A>`（`with_duration` / `with_rate_func` / `with_linear_rate` / `with_enabled`）与终端放置包装器 `At<A>`（`.at(sec)`）
  - 保留式定义 `AnimDef<T, R> { initial, recipe }`、配方协议 `AnimRecipe<T>` / `AnimWriteBack<T>` 与 `ItemAnimExt::{anim, anim_ref, anim_mut}` 输入绑定；定义树 `AnimDefNode` 可通过 `build(&self) -> AnimNode` 重复构建独立运行实例并支持 `Any` downcast
  - 只读场景浏览器与定义树检视器 `ranim::cmd::run_app`（CLI `app` 子命令，随 `cmd-app` feature 开启）
- **单一 `Eval` 求值协议与迭代式动画**（#issue("177")、#issue("183")、#issue("186")）
  - `Eval::eval_alpha(&self, alpha: f64) -> Self::Output` 纯进度查询；`ranim_core::time` 收敛为 `Alpha` / `DeltaAlpha`
  - 核心求值适配器 `Pure::new(|alpha| ...)` 与 `Iterative::from_fn(initial, step_fn).with_steps(N)`（内部记忆化快照，支持前进积分、回退重放与同进度 $O(1)$ 查询）
  - 新增物理与模拟示例：`iterative_spring`、`nbody`、`cloth_wrap`
- **音频平面**（#issue("209")）
  - `AudioClip` / `AudioTrack` / `Sound` 音频叶子与视觉动画同树编排，支持 gain、fade、源轴区间裁剪 `with_play_secs(start..end)` 以及 `with_duration` / `with_rate_func` 变速
  - `audio-decode` feature：基于 `symphonia` + `rubato` 的纯 Rust 音频解码（WAV/MP3/FLAC/AAC/Ogg Vorbis）与 48 kHz 立体声 FFT 重采样
  - `RanimScene::seal` 期一次性 `bake_audio` 混音；原生 preview（`rodio`）、Web Audio 同步播放与导出端 `ffmpeg` 二次音视频封装；新增 `audio_demo` 并升级 `midi_visualizer`
- **类型化变换系统、规范局部原语与场景图层级**（#issue("166")、#issue("196")–#issue("200")、#issue("202")）
  - `Transformed<T, G>` 包装器、`TransformGroup` / `ApplyTransform<G>` 与变换群阶梯（`Translation` → `Rigid` → `Similarity` → `DAffine3`，`Diag` → `DAffine3`），编译期语义闭包约束的 `.bake()`
  - 规范局部原语：几何形状移除定位字段，placement 统一由 `Transformed` 表达
  - `RenderVItem` 携带局部几何与 `transform: Mat4`，GPU per-item transforms storage buffer；`VItem` 法向投影取代 `Basis2d`（per-instance 平面数据缩减 33%）
  - 场景图层级 `hierarchy::Node<I, G>`、可按元素 ID 寻址的分层 `SvgItem`，以及 `gltf` feature 下的 glTF/GLB 3D 场景树导入（`gltf_showcase` 示例）
- **完整求值帧、值级 `Extract` 与插件化 Bevy 渲染 `SubApp`**（#issue("175")、#issue("181")、#issue("182")、#issue("185")、#issue("201")、#issue("215")）
  - `ranim_core::frame::EvaluatedFrame` 按具体 `TypeId` 保存完整 `Eval::Output`（容器、异构元组、`Node`、`Transformed<T, G>`、自定义状态原样入帧）
  - 值级提取协议 `ranim_render::extract::Extract` 与显式泛型插件 `ExtractPlugin<T>`
  - `build_render_app` / `install_render_app` / `RenderAppExt` 构建与驱动独立 Bevy 渲染 `SubApp`（`RanimRenderApp`），公开 `RenderSchedule` 与 `ViewPhase` 调度枚举；内置物件渲染拆分为 `RanimItemsPlugin`（`CameraFramePlugin` / `VItemPlugin` / `MeshItemPlugin`）与项目 `RenderSetup` Resource
  - 按全局 `SceneOrder` 施加深度偏置解决共面 z-fighting（#issue("201")，`z_fighting` 示例）；公开 `RenderWorker` / `RenderThreadHandle` API（#issue("181")）；`Output::name_template` 导出名模板（#issue("182")）
- **跨平台项目宿主、Web 组件、CLI `inspect` 与内置 Profiler**（#issue("187")、#issue("190")、#issue("192")、#issue("210")、#issue("215")）
  - `ranim::App` / `ranim::Plugin` 直接再导出 `bevy_app::App` / `Plugin`；`AppExt` 提供 `add_scene(s)` 与 `.build() -> RanimApp` 定稿
  - 单二进制 target 双平台宿主：原生调用 `ranim::cmd::run_cli(app.build())`，WASM 导出 `app() -> WasmApp`，由零构建依赖的 `<ranim-viewport>` 与 `<ranim-controls>` Web 组件（可展开时间线 + Web Audio + `#[wasm_demo_doc]` rustdoc 实时预览）驱动
  - 实验性 `subsecond` feature：通过 `dx serve --hotpatch` 在场景构造函数边界热重建场景
  - CLI 拆分 `output`（正式多路交付 + Capture 截图）与 `render <scene>`（单场景默认 1080p60 快速冒烟），新增纯 CPU 无 GPU 的 `inspect scenes | tree | frame`（支持 `--format json`）
  - 运行时开关的 GPU/CPU/Upload Profiler 基础设施与 Preview 内置进度轴 Profiler 面板（#issue("210")）

## BREAKING CHANGES

| 领域 | v0.2 | v0.3 |
|---|---|---|
| 动画编排 | `r.insert_with(\|t\| t.play(...).forward(...))` | `seq![...]` / `stack![...]` / `lagged![...]` + `r.play(anim)` |
| 动画构造与写回 | `item.fade_in()` / `item.morph_to(dst)` | `item.anim(FadeIn)` / `item.anim_ref(FadeIn)` / `item.anim_mut(Morph::to(dst))` |
| 自定义动画配方 | `AnimationCell<T>` / `Eval<T>` | `AnimRecipe<T>::build(&self, &T) -> AnimNode`（写回另实现 `AnimWriteBack<T>`） |
| 叶子求值协议 | `Eval<T>::eval_alpha(&self, alpha) -> T` | 关联类型 `Eval::Output` + `eval_alpha(&self, alpha) -> Self::Output` |
| 自定义求值器播放 | 直接 `.with_duration(...)` | 可克隆求值器先 `.into_animation()`，或在配方内 `AnimNode::from_eval(eval, dur)` |
| 几何原语定位 | `Circle::new(r).with_center(p)`、`VItem.with_basis(...)` | 规范局部原语 + `.transformed(Translation(p))`；`VItem.with_normal(...)` |
| 网格与变换 | `MeshItem` 用 `f32` 并内嵌 `transform: Mat4` | `MeshItem` 统一为 `f64`（`DVec3`）局部坐标，变换外挂在 `Transformed<MeshItem, G>` |
| 求值到渲染提取 | `ranim_core::Extract<Target = CoreItem>` | 求值帧保留完整 `Eval::Output`；渲染侧实现 `ranim_render::extract::Extract` 并注册 `ExtractPlugin<T>` |
| 项目入口与 CLI | 外部 `ranim-cli` 动态加载用户 `cdylib` | 项目二进制自身组装 `App::new()` → `app.add_scenes([...])` → `ranim::cmd::run_cli(app.build())` |
| Feature 划分 | `render`（含导出）、`preview`、`profiling` | `render` → `cmd-render` → `cmd-app` → `cmd-preview`；移除 `profiling`（改为运行时开关），`typst` / `gltf` / `audio-decode` 按需开启 |
| 命令行渲染语义 | `ranim render` 渲染所有 `#[output]` | `output [scenes...]` 渲染所有 `#[output]` 与截图；`render <scene>` 仅做单场景默认 1080p60 快速导出 |

---

## 可组合动画编排与保留式定义树

相关 PR：#issue("170")（`AnimSequence` / `AnimStack`）、#issue("183")（`AnimLagged` 与容器重组）、#issue("209")（运行时分层）、#issue("216")（保留式定义 `AnimDef` 与运行期 `AnimNode` 分离）

### 从 `Timeline` 到 `AnimSequence`、`AnimStack` 与 `AnimLagged`

在 v0.2 中，场景通过 `Vec<Timeline>` 组织动画：每条 `Timeline` 是一条独占推进的线性轨道，串行动画靠手动拨动游标同步，并行动画靠新建 `Timeline` 实现，整段编排很难作为一等公民被复用、嵌套或克隆。

v0.3 弃用了 `Timeline`，将动画编排建立在三个可任意嵌套的代数容器与两个轻量包装器之上：

- **`AnimSequence`（`seq![...]`）**：维护局部游标，按顺序紧接排布未固定起点的子定义（`Unplaced`），提供 `.push(...)`、`.hold(secs)`（采样并保持当前状态）、`.forward(secs)`（插入空白区间）与 `.extend(...)`；
- **`AnimStack`（`stack![...]`）**：并行叠加子定义（普通 `Unplaced` 从局部 0 秒开始，`At<A>` 按指定偏移放置），`RanimScene` 的根 `r.root` 本身就是一个 `AnimStack`；
- **`AnimLagged`（`lagged![ratio; ...]`）**：按 `start_i = start_{i-1} + lag_ratio · d_{i-1}` 交错排布一组 `Unplaced` 子定义（`0.0` 等价于同时开始，`1.0` 等价于首尾相接），配套迭代器收集 `AnimIterExt::{into_stack, into_seq, into_lagged}`；
- **`Paramed<A>` 与 `At<A>`**：动画自身的时长、速率曲线与开关属于 `Paramed<A>`（由 `PlaybackExt` 的 `.with_duration()` / `.with_rate_func()` / `.with_enabled()` 配置，仍实现 `Unplaced`）；只有调用 `.at(offset_sec)` 放置到父时间轴上时才包裹为终端类型 `At<A>`（不再实现 `Unplaced`，从类型层面禁止在固定位置后再改播放参数或塞入 `AnimSequence`）。

以“正方形依次淡入、变形为圆、淡出；同时文字在 0.5 秒处开始写入再擦除”为例：

```rust
// v0.2：命令式操作两条 Timeline
let _vitem = r.insert_with(|t| {
    t.play(item.fade_in())
        .play(item.morph_to(VItem::from(Circle::new(2.0))))
        .play(item.fade_out());
});
let _text = r.insert_with(|t| {
    t.forward(0.5).play(text.write()).play(text.unwrite());
});

// v0.3：声明式组合，整段动画可复刻、平移或调速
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
];
// 连续播放两遍，第二遍整体加速为 2 秒：
r.play(seq![choreo.clone(), choreo.with_duration(2.0)]);
```

`AnimLagged` 在转换为定义节点时，会为每个子项显式物化出 `[前填充][动画][后填充]` 的 `AnimSequence` 轨道（由 `with_leading` / `with_trailing` 控制 `LaggedFill::{Hold, Empty}`，默认均为 `Hold`）。预览时间线上看到的就是实际生效的保持区间，不存在隐藏的求值钳制规则：

#pele.diagram(r#"""
gantt
    dateFormat X
    axisFormat %s
    title AnimLagged 轨道物化示意（lag_ratio = 0.2，默认 Hold 填充，单位 0.2s）
    section child a
    动画 :a1, 0, 5
    后填充（末态 Hold） :a2, 5, 7
    section child b
    前填充（初态 Hold） :b0, 0, 1
    动画 :b1, 1, 6
    后填充（末态 Hold） :b2, 6, 7
    section child c
    前填充（初态 Hold） :c0, 0, 2
    动画 :c1, 2, 7
"""#)

### 定义期与运行期分离：`AnimDef`、`AnimRecipe` 与 `AnimNode`

#issue("216") 进一步把动画树拆成**开放的定义层**与**封闭的运行层**：

#pele.diagram(r#"""
flowchart LR
    I["初始状态 T + 配方 R<br/>anim / anim_ref / anim_mut"] --> D["AnimDef&lt;T, R&gt;<br/>保留 initial 与 recipe"]
    D -->|"Paramed / At / seq! / stack! / lagged!"| DN["AnimDefNode<br/>Children | Leaf(Box&lt;dyn DynAnimDef&gt;)"]
    DN -->|"build(&amp;self)<br/>不消费定义"| RN["AnimNode<br/>Children | Leaf(Anim | Audio)"]
    DN --> UI["Inspector / Preview 时间线<br/>CLI inspect tree / WASM 控制条"]
    RN --> EV["SceneEvaluator 逐帧求值<br/>seal 期 bake_audio"]
"""#)

一份动画定义由**初始状态快照**与**动画配方**组成：

```rust
pub struct AnimDef<T, R> {
    pub initial: T,
    pub recipe: R,
}

pub trait AnimRecipe<T> {
    fn build(&self, input: &T) -> AnimNode;
}

pub trait AnimWriteBack<T>: AnimRecipe<T> {
    fn end_value(&self, input: &T) -> T;
}
```

- **三种显式输入绑定（`ItemAnimExt`）**：取代了旧版在每个物件上为每种动画挂载 `.fade_in()` / `.morph_to()` 并隐式改写原变量的做法：
  - `item.anim(recipe)`：按值接管 `item` 所有权，零多余克隆；
  - `item.anim_ref(recipe)`：克隆 `item` 作为 `initial` 快照，原变量保持不变；
  - `item.anim_mut(recipe)`：先克隆修改前的 `item` 作为 `initial` 快照，再**立即**调用 `AnimWriteBack::end_value` 将配方终态写回 `item`。写回发生在构造期且受 `R: AnimWriteBack<T>` 编译期检查，后续链式动画自然从最新状态接续，无需运行时维护可变物件表。
- **可重复构建与类型还原**：`AnimDefNode::build(&self) -> AnimNode` 只借用定义树，不消费 `initial` 或 `recipe`。通过 `DynAnimDef::downcast_mut::<AnimDef<T, R>>()` 修改已保存的输入或配方参数后，再次 `build()` 即可得到新的运行树。
- **工具链直读定义树**：`AnimationInfo` 副本树被移除。Preview 时间线、只读场景浏览器（`ranim app`）、`inspect tree` 和 WASM 前端统一直接读取 `AnimDefNode` 定义树，展示作者编写的配方层级而非运行时展开后的内部节点。试试 `composable_choreography` example：

![Preview App 时间轴控件展示 `composable_choreography` 的层级定义轨道（#issue("170")）](assets/composable-choreography.png)

---

## 单一 `Eval` 求值协议与迭代式动画

相关 PR：#issue("177")（有状态迭代区段引入）、#issue("183")（统一协议）、#issue("186")（纯 `eval_alpha` 收敛）

v0.2 的动画求值器只能表达**闭式函数**（由进度直接算出状态），无法表达弹簧振子、N 体引力、布料碰撞等依赖逐步积分的**有状态系统**。v0.3 用单一求值协议统一了两类动画，并将坐标彻底收敛为归一化进度。

### 进度是唯一坐标：`Eval::eval_alpha`

`Time` / `DeltaTime` 结构体已从核心移除，`ranim_core::time` 只保留 `Alpha` 与 `DeltaAlpha` 两个 `f64` 类型别名。所有视觉执行器实现同一个单方法 trait：

```rust
pub trait Eval {
    type Output;

    /// 在归一化进度 alpha ∈ [0, 1] 处求值。
    fn eval_alpha(&self, alpha: f64) -> Self::Output;
}
```

- **纯查询契约**：`eval_alpha` 是 `&self` 上的纯查询——无论顺播、倒退还是反复拖拽同一帧，相同的 `alpha` 永远返回相同的 `Output`；
- **时间与内容解耦**：求值器看不到全局秒数或帧率，时间窗口与 `rate_func` 全部由外层 `AnimNode` 映射为 `alpha` 后再传入；
- **“内容即序列”**：迭代动画的内容是作者通过 `.with_steps(N)` 声明的进度点序列 $x_0, dots, x_N$（默认步长 $Delta alpha = 1 / 120$）。修改 `.with_duration(...)` 或 `.with_rate_func(...)` 只改变“哪个进度在何时可见”，不会改变物理积分轨迹本身。

### `Pure` 与 `Iterative` 适配器

*ranim-core* 在 `animation::eval` 下提供两类标准适配器：

- **闭式闭包 `Pure::new(|alpha| ...)`**：将匿名闭包 `Fn(f64) -> T` 包装为 `Eval`；
- **步进积分 `Iterative::new` / `Iterative::from_fn(initial, step_fn)`**：包装 `IterativeEval::step(&self, state: &mut Output, alpha, delta_alpha)`。内部通过 `RefCell<Snapshot>` 记忆化当前积分进度——前进时逐 `sim_step` 推进，回退时从 `initial` 快照重置重放，同位置重复查询为 $O(1)$：

```rust
let sim_secs = 4.0;
let spring = Iterative::from_fn(
    SpringState { x: 1.0, v: 0.0 },
    move |state: &mut SpringState, _alpha, delta_alpha| {
        let dt = sim_secs * delta_alpha;
        let acc = -K * state.x - C * state.v;
        state.v += acc * dt;
        state.x += state.v * dt;
    },
)
.with_steps(240)
.into_animation()
.with_duration(sim_secs);
```

当模拟状态与渲染几何不同构时（例如 N 体模拟中的质点状态与历史轨迹、布料模拟中的质点弹簧网格与碰撞球体），求值器直接输出完整的模拟状态结构，再在渲染侧为其实现值级 `Extract` 生成几何。试试 `iterative_spring`、`nbody` 与 `cloth_wrap` example：

![`nbody` 示例：通过 `Iterative` 求值器进行 velocity Verlet 三体引力积分，输出状态在渲染侧提取为圆盘与渐隐轨迹（#issue("177") / #issue("186")）](assets/nbody.png)

![`cloth_wrap` 示例：零重力布料弹簧网格、自碰撞与运动球体碰撞模拟，提取为平滑法线曲面（#issue("177") / #issue("186")）](assets/cloth-wrap.png)

---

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

- **纯 Rust 解码与归一化（`audio-decode` feature）**：`AudioClip::from_file` / `from_bytes` 使用 `symphonia` 解码 WAV、MP3、FLAC、AAC/M4A 与 Ogg Vorbis，并经 `rubato` 的 FFT 重采样器统一归一为 48 kHz 双声道立体声 PCM，解码全程不依赖外部 `ffmpeg` 二进制（`from_bytes` 在 WASM 下同样可用）；
- **统一速率语义**：`AudioTrack` 负责内容级整形（增益、淡入淡出与源轴区间裁剪 `with_play_secs(range)`）；播放变速则统一交给节点层的 `.with_duration(...)`（磁带式线性重采样，音高随窗口缩放）与 `.with_rate_func(...)`（非线性时间弯曲）；
- **Seal 期双阶段混音（`bake_audio`）**：音频不进入逐帧视觉求值管线，而是在 `RanimScene::seal` 时一次性烘焙为立体声缓冲区：
  1. **全线性路径预混**：沿树下行组合全局时间到内容时间的仿射映射 $t = a + b x$，一旦叶子路径全为线性速率，直接反解出精确的输出采样区间，在单个对 SIMD 友好的紧循环中完成混音；
  2. **非线性路径 Residual 森林**：处于非线性 `rate_func` 之下的音频路径被收集并合并公共祖先前缀，压缩成仅约 40 字节/节点的 `Residual` 森林后再按采样走遍，既保证与逐点求值逐位一致，又避免重复遍历线性与静默分支。
- **全平台播放与封装**：原生预览通过 `rodio` 播放并以音频设备时钟作为主时钟；Web 预览通过 `WasmPreview.audio()` 一次性读取预混声道，由 Web Audio API 的 `getOutputTimestamp` 驱动画面同步；离线导出在视频编码后经 `ffmpeg` 封装音轨（MP4/MOV 使用 AAC，WebM 使用 libopus，GIF 自动丢弃音频）。试试 `audio_demo` 与 `midi_visualizer` example：

![`midi_visualizer` 示例：解析 MIDI 音符渲染钢琴卷帘，同时在合成音轨上通过音频平面实现声画同步（#issue("209")）](assets/midi-visualizer.png)

---

## 类型化变换系统、规范局部原语与场景图层级

相关 PR：#issue("166")（VItem 法向投影）、#issue("196")（`Transformed<T, G>` 与变换群）、#issue("197")（规范局部原语）、#issue("198")（变换贯穿渲染管线）、#issue("200")（`Partial`/`Empty` 转发）、#issue("202")（场景图层级 `Node`、分层 `SvgItem` 与 glTF 导入）

### `Transformed<T, G>`、变换群阶梯与编译期 `bake()`

此前变换行为散落在各具体类型中：`MeshItem` 内嵌 `Mat4`，`VItem` 直接改写控制点坐标，“修改形状固有参数”与“在空间中摆放物件”在类型层面混为一谈。v0.3 按 Klein 的 Erlangen 纲领将模型变换组织为显式的变换群阶梯，并通过 `Transformed<T, G>` 将外部位姿与物件固有数据分离：

#pele.diagram(r#"""
flowchart LR
    T["Translation<br/>纯平移 T(3)"] --> R["Rigid<br/>刚体变换 SE(3)"]
    R --> S["Similarity<br/>等比相似变换 Sim(3)"]
    S --> A["DAffine3<br/>一般仿射变换 Aff(3)<br/>模型变换端点"]
    D["Diag<br/>轴向非均匀缩放"] --> A
"""#)

```rust
pub struct Transformed<T, G> {
    pub inner: T,
    pub transform: G,
}
```

- **同族组合，跨族显式升级**：`compose_outer`（左乘 $H F$）与 `compose_inner`（右乘 $F H$）要求新变换可无损 `Into` 当前存储群 `G`，不会隐式把 `Transformed<T, Rigid>` 加宽为 `DAffine3`；需要更一般的变换时通过 `.map_transform(...)` 或 `Into` 显式升级，让类型加宽点在源码中一目了然；
- **编译期语义闭包 `bake(self) -> T`**：仅当 `T: ApplyTransform<G>` 成立（即类型 `T` 的表示对该变换群封闭）时才可调用 `.bake()`。点集与网格（`VItem` / `Polygon` / `Line` / `MeshItem` / `Surface`）可吸收任意 `DAffine3`，而语义形状则保持为外挂 wrapper；
- **规范局部原语（*"Placement lives in `Transformed` only"*，#issue("197")）**：`Square`、`Rectangle`、`Circle`、`Sphere`、`Arc`、`Ellipse`、`EllipticArc`、`TextItem` 等全部移除 `center` / `axes` / `p0` / `origin` 等定位字段，收敛为以原点为中心的规范局部原语（净删约 1000 行 per-type 定位管线）：

```rust
// v0.2：定位混在形状参数中
// let circle = Circle::new(2.0).with_center(pos);

// v0.3：规范局部形状 + 类型化外挂位姿
let circle = Circle::new(2.0).transformed(Translation(pos));
```

### 变换贯穿渲染管线与插值契约

#issue("198") 将外挂变换一路保持到 GPU 顶点阶段：

#pele.diagram(r#"""
flowchart LR
    U["用户层<br/>Transformed&lt;T, G&gt;<br/>位姿在 wrapper，inner 恒定"] -->|"完整 Eval::Output"| F["EvaluatedFrame"]
    F -->|"值级 Extract<br/>ctx.with_transform 累积矩阵"| K["RenderVItem / RenderMeshItem<br/>局部几何 + transform: Mat4"]
    K -->|"storage buffer"| G["GPU vertex stage<br/>局部重建后乘 transforms[instance]"]
"""#)

- **位姿插值 vs 形态 morph**：对 `Transformed<T, G>` 插值时，`inner` 与 `transform: G` 各自独立插值（例如 `Rigid` 采用旋转 slerp + 平移 lerp，刚体全程不发生线性混合坍缩）；需要经典 Manim 式的世界空间逐点变形时，先 `.bake()` 到裸 `VItem` / `MeshItem` 再做 `Morph`；
- **法向量的逆转置变换**：线性部分为 $A$ 的仿射变换作用于显式法向量时，按逆转置（cofactor）变换，保证非均匀缩放与剪切下法向依然垂直于切平面：

#typst.math<Block>(r#"""
bold(n)' = frac(A^(-T) bold(n), norm(A^(-T) bold(n)))
"""#)

- **`VItem` 法向投影取代 `Basis2d`（#issue("166")）**：基于“**带宽贵于 ALU**”原则，`VItem` 移除正交基 `Basis2d`，改持单个可选法向 `normal: Option<DVec3>`（留空时由点列按 Newell 法自动推导）。GPU 侧每实例的 `PlaneData` 从 3 个 `vec4` 缩减为 2 个（节省 33% 带宽），平面正交基 `u/v` 由 compute 与 vertex 阶段共用的 WGSL `basis_from_normal()` 现场确定性生成。

### 场景图层级 `hierarchy::Node`、分层 `SvgItem` 与 glTF 导入

#issue("202") 将“位姿只存在于 `Transformed`”推广到树结构 `ranim_items::hierarchy::Node`：

```rust
pub struct Node<I, G = DAffine3> {
    pub id: Option<String>,
    pub item: Option<I>,
    pub children: Vec<Transformed<Node<I, G>, G>>,
}
```

- **位姿住在边上**：`Node` 只描述结构（`id`、可选 payload `item` 与子节点列表），每个子节点的局部变换都由边上的 `Transformed` 承载。渲染提取、插值、对齐（缺席分支自动以透明克隆补齐）、`Partial`/`Empty`、包围盒、质心与按 ID 寻址（`by_id` / `by_ids` / `by_id_path`）全部由 `Transformed` 的递归代数自然组合；
- **分层 `SvgItem`**：`SvgItem` 重构为 `Transformed<Node<VItem>, DAffine3>`，`<g>` 映射为内部节点、`<path>` 映射为叶子，保留 SVG 元素 ID（如 `svg.by_id("stripes")?.set_fill_color(...)`）。对整棵 SVG 树做旋转或平移只需组合根矩阵，无需重写成百上千个贝塞尔控制点（以 138 条路径的 Ghostscript Tiger 为例，整树旋转耗时从 4.57 µs 降至 18.9 ns，提速约 **250×**；平移降至 9.5 ns，提速约 **500×**）；
- **glTF / GLB 3D 导入（`gltf` feature）**：`node_tree_from_path` / `node_tree_from_gltf` 将 glTF 2.0 场景导入为 `GltfTree`（`Node<MeshItem>` 树 + 节点索引映射），自动将 glTF 的 Y-up 坐标系转换为 Ranim 的 Z-up 坐标系，并支持按节点名（`by_id`）与文档索引（`node(idx)`）双寻址。试试 `gltf_showcase` example：

![`gltf_showcase` 示例：导入多个分层 glTF/GLB 3D 工业模型并按节点树独立驱动位姿与着色（#issue("202")）](assets/gltf-showcase.png)

---

## 完整求值帧、值级 `Extract` 与插件化渲染 SubApp

相关 PR：#issue("175")（Bevy ECS 渲染调度）、#issue("181")（公开渲染 worker API）、#issue("182")（输出名模板）、#issue("185")（容器与元组提取）、#issue("201")（scene-order 深度偏置）、#issue("215")（完整帧保留、值级 `Extract` 与插件化渲染 `SubApp`）

### `EvaluatedFrame` 与值级 `Extract`

v0.2 中，`ranim-core` 定义了封闭的 `CoreItem` 枚举，所有物件必须在求值阶段提前压平为 `CoreItem` 才能入帧。v0.3 彻底删除了 `CoreItem`：

- **完整输出原样入帧**：动画叶子的 `Eval::Output`（只要满足 `Clone + Send + Sync + 'static`）直接按具体 `TypeId` 存入 `ranim_core::frame::EvaluatedFrame` 的类型化批次。无论是 `Vec<Circle>`、异构元组 `(Circle, Vec<Line>)`、`Node<MeshItem>`、`Transformed<T, G>` 还是下游 crate 私有的物理状态结构体，在求值帧中都保持完整结构，`ranim-core` 完全不感知渲染器；
- **值级 `ranim_render::extract::Extract`**：渲染侧通过 `fn extract(&self, ctx: &mut ExtractContext<'_>)` 借用帧数据并更新渲染 World。容器（`Vec<T>`、数组、`Option<T>`、1..=15 元组）、`Node` 与 `Transformed<T, G>` 均提供递归实现，自定义类型只需几行代码即可委托给现有图元：

```rust
use ranim_items::vitem::geometry::Circle;
use ranim_render::extract::{Extract, ExtractContext};

#[derive(Clone)]
struct Marker {
    radius: f64,
}

impl Extract for Marker {
    fn extract(&self, ctx: &mut ExtractContext<'_>) {
        Circle::new(self.radius).extract(ctx);
    }
}
```

- **持久实体复用与 `SceneOrder` 深度偏置（#issue("201")）**：`ctx.entity::<Bundle>()` 按 `(输入类型, FrameItemId, 递归输出子序号)` 复用持久渲染实体，值未变时跳过写入以保留 Bevy `Changed<T>` 增量语义，并在输入消失时自动清理旧实体。每次领取实体都会记录 `SourceOrder { order, part }`，提取阶段结束后统一排序为连续的全局 `SceneOrder`，GPU 管线再按 `SceneOrder` 施加微小深度偏置——共面图形的遮挡自此严格遵循场景插入顺序，彻底消除光栅化舍入导致的闪烁。试试 `z_fighting` example：

![`z_fighting` 示例：多个共面图形在倾斜视角下按场景插入顺序稳定遮挡，无共面闪烁（#issue("201")）](assets/z-fighting.png)

### `Renderer` 溶解为 Bevy `SubApp` 与显式 `ExtractPlugin<T>`

原有的 `Renderer` 结构体与手写 `RenderGraph` 已溶解为标准的 Bevy `SubApp` 架构：

```text
render SubApp update: First → Extract → resolve SceneOrder → Prepare → View (render graph)
  ├─ RenderSchedule::Extract : 各 ExtractPlugin<T> 读取对应批次并写入渲染实体
  ├─ RenderSchedule::Prepare : 按 SceneOrder 准备、上传 GPU 缓冲并更新 BindGroup
  └─ RenderSchedule::View    : Clear → Compute → Depth → Color → Resolve (OIT)
```

- **构建与驱动**：`ranim_render::build_render_app(ctx, width, height, oit_layers)` 创建裸渲染 `SubApp`；`install_render_app` 应用项目的 `RenderSetup` 后以 `RanimRenderApp` 标签挂入项目 `App`；`RenderAppExt` 为 `SubApp` 提供 `render_frame(&mut textures, clear_color, &mut frame)` 手动驱动与 GPU profiler 访问器；
- **物件渲染归位 `ranim-items`**：`RenderVItem`、`RenderMeshItem` 及各自的 GPU 缓冲与管线迁入 `ranim-items`（`render` feature），由 `CameraFramePlugin`、`VItemPlugin`、`MeshItemPlugin` 封装并捆绑为 `RanimItemsPlugin`；
- **按精确帧类型注册 `ExtractPlugin<T>`**：启用 `items` 的项目默认使用 `RanimItemsPlugin`（覆盖裸内置物件与 `Vec<VItem>`）。若动画直接输出未被默认覆盖的组合或自定义类型（如 `Transformed<Circle, Translation>` 或 `(Circle, Vec<Line>)`），在项目 `App` 中插入 `RenderSetup` Resource 显式注册对应完整类型的 `ExtractPlugin<T>`：

```rust
app.insert_resource(RenderSetup::new(|render_app| {
    render_app.add_plugins((
        RanimItemsPlugin,
        ExtractPlugin::<Transformed<Circle, Translation>>::default(),
        ExtractPlugin::<Marker>::default(),
    ));
}));
```

此外，底层双线程渲染管线 `RenderWorker`、`RenderThreadHandle` 与 `Output::name_template`（支持 `{name}_{width}x{height}_{fps}` 占位符）均已公开（#issue("181")、#issue("182")）。

---

## 跨平台项目宿主、Web 组件、CLI `inspect` 与内置 Profiler

相关 PR：#issue("187")（WASM 示例构建）、#issue("190")（`output` / `render` 拆分）、#issue("192")（`inspect` 子命令与 Agent 工作流）、#issue("210")（运行时开关的 Profiler 与面板）、#issue("215")（`bevy_app::App` 跨平台宿主与 Web 组件）、#issue("216")（`cmd-app` 场景浏览器）

### `bevy_app::App` 统一宿主与单二进制双平台入口

v0.3 告别了外部 `ranim-cli` + `linkme`/`inventory` 全局静态收集 + `libloading` 动态库加载的旧模式。现在每个项目本身就是一个普通的 Cargo 包（可采用标准的 `src/lib.rs` 场景库 + `src/main.rs` 宿主二进制布局）：

- `#[scene]` 为场景函数生成同名模块下的描述符工厂 `my_scene::scene() -> Scene`；
- `ranim::App` 与 `ranim::Plugin` 直接再导出 `bevy_app::App` / `Plugin`；`AppExt` 提供 `app.add_scenes([...])` 与定稿方法 `app.build() -> RanimApp`（断言插件 Ready 并执行一次 `finish()` / `cleanup()`）；
- **同一个 bin target 同时服务 Native 与 WASM**：

```rust
use ranim::prelude::*;

fn project() -> ranim::RanimApp {
    let mut app = App::new();
    app.add_scenes([hello::scene()]);
    app.build()
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    ranim::cmd::run_cli(project()).unwrap();
}

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn app() -> ranim::wasm::WasmApp {
    ranim::wasm::WasmApp::new(project())
}
```

- **原生 WebGPU Web 组件（`<ranim-viewport>` 与 `<ranim-controls>`）**：WASM 端不再把整套 egui 桌面窗口搬进浏览器，而是只编译 `render` 宿主，由仓库 [`web/`](https://github.com/AzurIce/ranim/tree/main/web) 目录下零前端构建依赖的原生 ES Module Web Components 驱动 canvas 渲染、Web Audio 音频同步与可折叠的层级时间线。同一套组件被官方网站与 `#[wasm_demo_doc]` 的 rustdoc API 文档共享；经过 `wasm-opt -Oz` 与 gzip 后，单示例 WASM 体积从 **5.07 MiB 降至 0.58 MiB（缩减 88.5%）**。
- **实验性 `subsecond` 热补丁**：启用 `subsecond` feature 后，可通过 `dx serve --hotpatch --desktop --features subsecond --args preview` 在 `Scene::new` 构造函数边界热更新场景代码，保留窗口、GPU 上下文与当前播放进度。

### 面向开发者与 Coding Agent 的 CLI 分层

`ranim::cmd::run_cli` 根据启用的 feature（`render → cmd-render → cmd-app → cmd-preview`）提供五类子命令：

- **`preview [SCENE]`**（`cmd-preview`）：交互式预览窗口，含时间线、导出面板、深度可视化与 Profiler；
- **`app`**（`cmd-app`）：只读场景浏览器与 `AnimDefNode` 定义树检视器，在 UI 线程按需惰性构建场景定义，可查看节点时间窗口、速率曲线与配方类型；
- **`output [SCENES...]`** 与 **`render <SCENE>`**（#issue("190")）：`output` 批量渲染所有声明的 `#[output(...)]` 并处理 `TimeMark::Capture` 截图，用于正式交付；`render <scene>` 忽略 `#[output]` 与截图，用默认 1080p60 MP4 快速渲染单个场景一次，用于快速冒烟；
- **`inspect scenes | tree | frame`**（#issue("192")）：**纯 CPU、零 GPU 初始化**的分层自检命令，全部支持 `--format json`：
  - `inspect scenes`：不执行构造函数，列出已注册场景与输出配置；
  - `inspect tree [scene]`：输出保留式定义树的层级结构、父局部时间区间、`rate_func`、`enabled` 与迭代步长 `sim_step`；
  - `inspect frame <scene> --at <sec>`：采样指定时刻的 `EvaluatedFrame`（JSON schema v2），报告每项完整输出的 `order`、`input_type`、来源根动画及内置类型的 CPU 几何投影。

这套分层让没有桌面环境的 Coding Agent 能够遵循 `inspect scenes → inspect tree → inspect frame → render → output` 的工作流，把绝大部分结构、时序与坐标问题在昂贵的 GPU 渲染之前查清（配套的 Agent 实战案例已独立为 [`ranim-one-shot`](https://github.com/AzurIce/ranim-one-shot) 仓库）。

### 运行时开关的 Profiler 与进度轴面板

#issue("210") 彻底移除了旧的 `puffin` 依赖栈与编译期 `profiling` feature，改为**常驻编译、默认零开销、运行时随时开关**的三层性能探针，并在 Preview App 顶栏内置了 **Profiler** 面板：

- **GPU pass 计时（`wgpu-profiler`）**：覆盖全部六个渲染阶段（`clear`、`vitem::compute`、`vitem::depth`、`vitem::color`、`mesh::depth`、`mesh::color`、`oit::resolve`）。默认由 `AtomicBool` 门控直通，零 query 零 poll 开销；勾选面板中的 **GPU timers**、设置 `RANIM_PROFILE_GPU=1` 或调用 `render_app.set_gpu_timers_enabled(true)` 即可实时开启；
- **叶级 CPU 耗时（`cpu_probe`）**：记录 `eval`、`extract`、`prepare_vitems`、`prepare_mesh_items`、`render_graph`、`depth_visual` 等互不重叠的叶子阶段，单 span 开销仅约 50 ns，帧总耗时即各叶子之和；
- **缓冲区上传统计（`upload_probe`）**：开启 **Track uploads** 或 `RANIM_PROFILE_UPLOAD=1` 时，按 buffer label 统计每帧 `write_buffer` 的字节数、调用次数与 CPU 耗时；
- **场景进度轴性能图**：面板横轴直接对应场景时间线（每个逻辑帧一个采样桶），播放或拖拽图表时实时填充并堆叠着色各 GPU pass / CPU span 耗时，点击图表任意峰值位置即可直接 seek 到对应画面定位性能瓶颈：

![Preview 内置的 GPU/CPU Profiler 面板：上方为按 pass 堆叠着色的场景进度轴耗时曲线（支持点击/拖拽 seek），下方为 CPU spans、GPU passes 占比与 Buffer uploads 开关（#issue("210")）](assets/profiler-panel.png)
