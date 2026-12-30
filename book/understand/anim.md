#import "pele" as pele
#import "../_components/ranim/lib.not" as ranim;
# Anim：定义、编排与时空作用域

Ranim 的一个场景就是一棵动画树。为了同时满足“像写普通代码一样顺序推进状态”“让预览器和 CLI 无损查看作者写的轨道结构”以及“在运行时高效求值并烘焙音频”，动画系统分为**定义树（`AnimDefNode`）**与**运行树（`AnimNode`）**两层。

两棵树共用完全一致的四种节点结构——`Stack`、`Sequence`、`Scoped`、`Leaf`——并且运行时求值直接携带 [`LowerContext`](./lower-and-extract.md) 向下遍历，让时间编排与空间嵌套共享同一套实体身份与作用域栈：

#pele.diagram(r#"""
flowchart TB
    B["输入快照 T + 动画配方 R<br/>item.anim(r) / anim_ref(r) / anim_mut(r)"] --> D["AnimDef&lt;T, R&gt;<br/>保留 initial 与 recipe"]
    D --> P["Paramed&lt;A&gt; / At&lt;A&gt; / .with_scope(scope)<br/>播放参数覆盖、时间放置与作用域修饰"]
    P --> C["AnimSequence / AnimStack / AnimLagged<br/>seq! / stack! / lagged! 排布窗口与声明式 hold"]
    C -->|"Into&lt;AnimDefNode&gt;"| DN["保留定义树 AnimDefNode<br/>Stack | Sequence | Scoped | Leaf(Box&lt;dyn DynAnimDef&gt;)"]
    DN -->|"直接借用读取"| T1["Preview 时间线 / ranim app<br/>CLI inspect tree / WASM 控制条"]
    DN -->|"build(&amp;self)（不消费定义）"| RN["运行树 AnimNode<br/>Stack | Sequence | Scoped | Leaf(Anim | Audio)"]
    RN -->|"eval_at(sec, &amp;mut LowerContext)"| T2["SoA EvaluatedFrame（实体表 + 组件列）"]
    RN -->|"RanimScene::seal 一次性烘焙"| T3["48kHz 立体声音频缓冲"]
"""#)

## 1. 动画配方与输入写回（`EvalRecipe`、`AnimRecipe`、`AnimWriteBack`）

**一份动画定义 = 初始状态快照 + 动画配方：**

```rust
pub struct AnimDef<T, R> {
    pub initial: T,
    pub recipe: R,
}
```

Ranim 将配方的三个职责拆成三个独立的 Trait：

```rust
/// 1. 叶子配方（最常用）：从初始快照准备具体的 Eval，不擦除输出类型
pub trait EvalRecipe<T> {
    type Eval: Eval;

    fn prepare(&self, input: &T) -> Self::Eval;

    /// 默认局部播放时长（秒），默认 1.0
    fn duration_secs(&self) -> f64 {
        1.0
    }
}

/// 2. 通用配方：直接构建任意 AnimNode（复合子树、音频或自定义时间壳）
pub trait AnimRecipe<T> {
    fn build(&self, input: &T) -> AnimNode;
}

/// 3. 终态写回：独立于求值输出与 Lower 约束，专供 anim_mut 写回原变量
pub trait AnimWriteBack<T> {
    fn end_value(&self, input: &T) -> T;
}
```

- **`EvalRecipe<T>` 自动桥接到 `AnimRecipe<T>`**：只要 `R::Eval: 'static` 且 `<R::Eval as Eval>::Output: Lower`，框架会自动为 `R` 实现 `AnimRecipe<T>`，内部调用 `AnimNode::from_eval(self.prepare(input), self.duration_secs())`。写单叶子动画配方时，直接实现 `EvalRecipe<T>` 最省事，也方便其他配方在编译期继续组合它的具体 `Eval` 类型。
- **`AnimWriteBack<T>` 与求值输出解耦**：有些配方（比如只负责触发一次性效果的自定义动画）不需要改写原变量，只需实现 `EvalRecipe` / `AnimRecipe` 就能用在 `anim` 和 `anim_ref` 上；只有额外实现了 `AnimWriteBack<T>` 的配方才允许传给 `anim_mut`。
- **`build(&self)` 不消费定义**：配方结构体只存干净的作者参数（比如 `FadeIn` 是空结构体，`Morph<T>` 只存 `pub target: T`），对齐点列或透明副本都在 `build` 时计算。同一份 `AnimDefNode` 可以编辑后再反复 `build()`，互不影响。

### 编写一个自定义动画配方

下面实现一个 `Jump` 配方，让物件向上跳起 `height` 再落回原位：

```rust
use ranim::{
    core::animation::{AnimWriteBack, EvalRecipe, eval::Eval},
    glam::DVec3,
    prelude::*,
};

pub struct Jump {
    pub height: f64,
}

pub struct JumpEval<T> {
    base: T,
    height: f64,
}

impl<T: ShiftTransform + Clone> Eval for JumpEval<T> {
    type Output = T;

    fn eval_alpha(&self, alpha: f64) -> T {
        let offset = 4.0 * alpha * (1.0 - alpha) * self.height;
        self.base.clone().with(|item| {
            item.shift(DVec3::Y * offset);
        })
    }
}

impl<T> EvalRecipe<T> for Jump
where
    T: ShiftTransform + Clone,
{
    type Eval = JumpEval<T>;

    fn prepare(&self, input: &T) -> JumpEval<T> {
        JumpEval {
            base: input.clone(),
            height: self.height,
        }
    }

    fn duration_secs(&self) -> f64 {
        0.8
    }
}

impl<T: Clone> AnimWriteBack<T> for Jump {
    fn end_value(&self, input: &T) -> T {
        input.clone()
    }
}
```

只要 `T: ShiftTransform + Clone + Lower + 'static`，`Jump` 就能像内置配方一样直接配合 `item.anim(Jump { height: 1.2 })`、`anim_ref`、`anim_mut` 使用。

## 输入绑定

prelude 导出的 `ItemAnimExt` 提供三种绑定方式，返回同一种 `AnimDef<T, R>`，区别只在**如何拿到初始快照**以及**是否把终态写回原变量**：

| 方法 | `initial` 快照来源 | 对原变量 `item` 的影响 | 编译期约束 |
|---|---|---|---|
| **`item.anim(recipe)`** | 直接按值移动 `item` | 原变量所有权转移（零克隆） | `R: AnimRecipe<T>` |
| **`item.anim_ref(recipe)`** | `item.clone()` | 原变量保持不变，不保留借用 | `T: Clone`, `R: AnimRecipe<T>` |
| **`item.anim_mut(recipe)`** | 写回前的 `item.clone()` | **立即**将 `recipe.end_value(&initial)` 写回 `item` | `T: Clone`, `R: AnimRecipe<T> + AnimWriteBack<T>` |

使用 `anim_mut` 时记住三点：

1. **写回发生在调用 `anim_mut` 当下**，不是 `r.play(...)` 时，也不是逐帧求值时；返回值不借用 `item`。
2. **多段连续动作自然衔接**：每调用一次 `anim_mut`，`item` 立刻变成该段结束时的状态，下一段紧接着从新状态出发：
   ```rust
   let mut sq = VItem::from(Square::new(2.0));
   let step1 = sq.anim_mut(Morph::by(&sq, |s| { s.shift(DVec3::X * 2.0); }));
   // 此时 sq 已经位于 X = 2.0：
   let step2 = sq.anim_mut(Morph::by(&sq, |s| { s.shift(DVec3::Y * 2.0); }));
   r.play(seq![step1, step2]);
   ```
3. **后续播放参数不回改写回结果**：追加 `.with_duration(3.0)`、`.with_rate_func(smooth)` 或 `.with_enabled(false)` 只影响运行期播放，不会撤销已经写回 `item` 的值。对于 `Unwrite` / `UnCreate` 这类终态为空的配方，如果之后还要复用原图形，请改用 `anim_ref`。

## 2. 播放参数、时间放置与 `Scoped` 修饰

### `Paramed<A>` 与 `At<A>`

所有尚未固定父时间起点的定义都实现 `Unplaced`，并自动获得 `PlaybackExt` 的配置方法：

```rust
let configured = sq
    .anim_ref(FadeIn)
    .with_duration(2.0)     // 覆盖主体播放时长
    .with_rate_func(smooth) // 覆盖缓动曲线（可用 .with_linear_rate() 重置回线性）
    .with_enabled(true);    // 控制是否参与输出
```

需要固定到父容器的指定秒数时，调用 `Unplaced::at(offset_sec)` 得到终端包装器 `At<A>`：

```rust
let placed = configured.at(1.5); // 类型为 At<Paramed<AnimDef<...>>>
```

**`At<A>` 故意不实现 `Unplaced`**：
- 它不能再调用 `.with_duration(...)`，避免“先偏移还是先改时长”的歧义；
- 它也不能被 `push` 进由游标自动排布的 `AnimSequence`，只能放进并行容器 `AnimStack` 或根 `RanimScene`。

### 时间线修饰节点：`Scoped` 与 `.with_scope(...)`

除了把 `Transformed`、`VStyled`、`MStyled`、`Billboard` 套在物件类型上，你还可以用 `PlaybackExt::with_scope(scope)` 直接把任意 [`ApplyScope`](./lower-and-extract.md) 挂到时间线节点上——哪怕里面是一整个 `seq!` 或 `stack!`：

```rust
use std::f64::consts::TAU;
use ranim::{
    color::palettes::manim,
    items::vitem::geometry::{Circle, Square},
    prelude::*,
};

let mut group = stack![
    Circle::new(0.8).vstyled().with_color(manim::BLUE_C).show().with_duration(4.0),
    Square::new(1.0)
        .vstyled()
        .with_color(manim::YELLOW_C)
        .transformed(Translation(dvec3(2.0, 0.0, 0.0)))
        .show()
        .with_duration(4.0),
]
// 第 0.5s~2.5s 整组绕原点旋转一圈，结束后保持终态
.with_scope(
    scope::rotate(TAU, DVec3::Z, DVec3::ZERO)
        .at(0.5)
        .with_duration(2.0)
        .with_rate_func(smooth),
)
// 第 2.5s~3.5s 整组再向右平移 2 个单位
.with_scope(
    scope::shift(dvec3(2.0, 0.0, 0.0))
        .at(2.5)
        .with_duration(1.0)
        .with_rate_func(smooth),
);
```

多次链式调用 `.with_scope(...)` 会由内向外嵌套 `Scoped` 节点；运行时 `LowerContext` 会按 `LowerScope::compose` 或 `ApplyScope::apply_scope` 自动合成它们，**既不改动任何叶子的几何顶点，也不打断叶子的渲染实体 ID**。

#### `IntoScopeDef` 与 `scope::*` 构造器

`.with_scope(...)` 接受任意实现 `IntoScopeDef` 的值：

- **直接传静态修改器值**：任何 `ApplyScope + Clone + 'static` 都可以直接传入，如 `VStyle`、`MStyle`、`BillboardMode::Spherical`、`WorldTransform`；
- **传闭包或求值器**：`Pure::new(|alpha| ...)`、`eval.into_scope()` 或 `ScopeEval(eval)`；
- **使用 `ranim::prelude::scope::*` 构造 `ScopeDef`**：

| 构造器 | 作用 |
|---|---|
| `scope::constant(s)` | 包装任意静态 `ApplyScope` 为 `ScopeDef`（方便继续配 `.at` / `.with_duration`） |
| `scope::eval(e)` | 用任意产出 `ApplyScope` 的 `Eval` 构造动态作用域 |
| `scope::lerp(from, to)` | 在两个 `Interpolatable + ApplyScope` 值之间插值（如 `VStyle`、`MStyle`、`BillboardMode`、`WorldTransform`） |
| `scope::transform(tf)` | 静态 `WorldTransform`（接受 `Translation`、`Rigid`、`Similarity`、`Diag`、`DAffine3`） |
| `scope::shift(delta)` | 动态平移 `0 -> delta`（接受 `DVec3` 或 `Translation`） |
| `scope::scale(factor, pivot)` / `scope::scale_uniform(f, pivot)` | 绕指定锚点 `pivot` 从 `1` 缩放到 `factor` |
| `scope::rotate(angle, axis, pivot)` | 绕过 `pivot` 的轴 `axis` 从 `0` 旋转到 `angle` 弧度 |
| `scope::transform_lerp(from, to)` / `scope::transform_eval(e)` | 通用变换插值或由变换求值器驱动 `WorldTransform` |

#### `ScopeDef` 的独立时间窗口

每个 `ScopeDef` 在所在 `Scoped` 节点的局部内容时间轴上拥有独立窗口，支持链式配置 `.at(offset_sec)`、`.with_duration(secs)`、`.with_rate_func(rate)`、`.with_linear_rate()`、`.with_hold_after(bool)` 与 `.with_name(name)`：

- **未配置窗口的静态作用域**（如直接传 `BillboardMode::ViewPlane`）：在子节点整个生命期内始终生效；
- **窗口开始之前（`sec < start`）**：不压入作用域（保持单位/无修改状态）；
- **窗口之内（`start..end`）**：按局部归一化进度（及可选缓动函数）求值并包住子节点；
- **窗口结束之后（`sec > end`）**：默认 `hold_after == true`，持续以 `alpha = 1.0` 的终态生效；若显式设 `.with_hold_after(false)`，结束后自动撤回作用域。

## 3. 实体身份、声明式 `hold` 与三大组合容器

### `Stack` 与 `Sequence` 的身份语义

时间树中两种容器不只是排布时间的区别，它们在 `LowerContext` 里的 **ID 派生规则**有明确分工：

| 容器 | 对应运行节点 | `LowerContext` 身份规则 | 设计目的 |
|---|---|---|---|
| **`AnimStack`**（`stack!`） | `NodeContent::Stack` | 每个子轨道用 `ctx.with_id(idx, ...)` 隔离身份 | 并行兄弟轨道按槽位序号各自拥有独立实体；其他轨道进入或离开时间窗口时，剩余轨道的实体 ID 绝不漂移 |
| **`AnimSequence`**（`seq!`） | `NodeContent::Sequence` | 直接透传父 `FrameItemId` | 同一物件在一条序列里连续经历淡入、停顿、变形、淡出时，渲染世界持续复用同一个 Entity，不销毁重建 |

### 声明式 `hold`：`time_range()` 与 `active_range()` 分离

每个 `AnimDefNode` 和 `AnimNode` 都把**动画主体窗口**与**前后保持边际**分开存储：

- **`time_range()`**（`play_start..play_end`）：动画主体自身播放的时间区间；
- **`hold_before`** / **`hold_after`**：主体开始前与结束后的保持时长（秒）；
- **`active_range()`**（`(play_start - hold_before)..(play_end + hold_after)`）：节点真正在画面上活跃的总时间区间。

求值时，节点先把局部时间 `sec` 钳位到 `[time_range.start, time_range.end]` 再归一化并过 `rate_func`：
- 落在 `hold_before` 期间：钳位在起点，稳定停留在 `alpha = rate(0.0)`；
- 落在 `hold_after` 期间：钳位在终点，稳定停留在 `alpha = rate(1.0)`。

这样实现停顿完全不需要提前采样快照，也没有额外的静态叶子节点：
1. 实体 ID 在动画主体和保持段之间天然连续；
2. 不要求叶子输出额外实现 `Clone` 供快照拷贝；
3. 如果你编辑了定义树中的配方参数，重新 `build()` 后保持段自动反映最新终态；
4. 包在外层的动态 `Scoped` 修饰器（比如持续自转或淡变样式）在 `hold` 期间依然活生生地运转。

### 3.1 顺序容器：`AnimSequence`（`seq!`）

`AnimSequence` 维护局部游标 `cursor_sec`，只接受 `Unplaced` 子定义，按顺序把每项的 `active_range` 首尾相接排开：

```rust
let mut track = AnimSequence::new();
track
    .push(sq.anim_ref(FadeIn)) // time_range: [0.0, 1.0)
    .hold(1.5)                 // 给上一项累加 hold_after = 1.5 -> active_range: [0.0, 2.5)
    .forward(0.5)              // [2.5, 3.0) 留出空白，cursor -> 3.0
    .push(sq.anim(FadeOut));   // [3.0, 4.0)，cursor -> 4.0
```

- **`hold(secs)` / `hold_to(sec)` vs `forward(secs)` / `forward_to(sec)`**：动画播完后不会隐式常驻。`forward` 只把游标往后移留出空白；`hold` 则找到当前游标处启用的最后一个有效子定义，把 `secs` 直接加到它的 `hold_after` 上，连续多次 `hold` 会自然累加。
- **`show()` 与 `hide()` 的边界规则**：二者都是零时长静态定义。在 `AnimSequence` 里出现 `show()` 或 `hide()` 时，序列转换会自动关闭前一片段的右端点并去掉被覆盖的零时长点，因此 `seq![sq.show()].hold(1.0).push(sq.hide()).hold(1.0)` 前 1 秒显示、后 1 秒为空；`hide()` 只影响当前这条序列，绝不会干扰其他并行轨道。

### 3.2 并行容器：`AnimStack`（`stack!`）与根 `RanimScene`

`AnimStack` 同时接纳 `Unplaced`（置于局部 `0.0`）与 `At<A>`（置于指定偏移），总时长为所有子项 `active_range().end` 的最大值。

`RanimScene` 的根 `r.root` 本身就是一个 `AnimStack`，`r.play(anim)` 等价于 `r.root.push(anim)`：

```rust
let content = seq![sq.anim_ref(FadeIn), sq.anim(FadeOut)];

// 相机覆盖整个场景时长：
r.play(CameraFrame::default().show().with_duration(content.cursor_sec()));
r.play(content);
```

多次 `r.play(...)` 默认都从 **0 秒并行开始**、各自独立拥有顶层 `source_id`。不同物件各自写成一条 `AnimSequence`，最后一起 `play` 到根 `AnimStack` 即可。

### 3.3 交错容器：`AnimLagged`（`lagged!`）与迭代器收集

`AnimLagged` 按前一项有效时长的比例交错排布一组 `Unplaced` 动画：第 $i$ 项起点为 $t_i = t_(i-1) + r dot d_(i-1)$（$r = 0.0$ 同时开始，$r = 1.0$ 首尾相接）。

转换为 `AnimDefNode` 时，`AnimLagged` 直接产出**单个 `Stack` 节点**，并把每个子项窗口前后的空余时间写成该子项自身的声明式 `hold_before` / `hold_after`（由 `.with_leading(...)` / `.with_trailing(...)` 控制 `LaggedFill::{Hold, Empty}`，默认两端均为 `Hold`；零时长子项不加 `hold_before`）：

```rust
// 用迭代器批量生成交错淡入：
let reveal = items
    .iter_mut()
    .map(|item| item.anim_mut(FadeIn).with_rate_func(smooth))
    .into_lagged(0.2);

r.play(reveal);
```

因为直接落成单层 `Stack` 加声明式保持边际，每个交错子项的 `with_id(idx)` 身份全程稳定，且在时间轴工具里能清楚区分“动画主体区间”和“前后保持区间”。

除 `.into_lagged(ratio)` 外，`AnimIterExt` 还提供 `.into_stack()` 与 `.into_seq()`（以及标准 `collect::<AnimStack>()` / `collect::<AnimSequence>()`）。若希望交错元素在播完后消失，可设 `.with_trailing(LaggedFill::Empty)`，或让子项以 `hide()` 结尾。

下面的交互预览同屏展示了三排容器（上排 `AnimSequence` 顺序四步、中排 `AnimStack` 并行四项、下排 `AnimLagged` 交错淡入淡出），并默认展开底部的动画时间轴面板以对照轨道结构：

#ranim.example("doc_anim", "containers", true)

## 4. 音频叶子、运行树与内省边界

### 音频叶子：`Sound`

`Sound::new(clip)` 是音频平面的定义叶子，用法与视觉动画完全一致，支持 `.with_gain(...)`、`.with_fade_in(...)`、`.with_fade_out(...)`、源轴裁剪 `.with_play_secs(start..end)`，以及外层的 `seq!` / `stack!` / `.at()` / `.with_duration()`（磁带式变速）/ `.with_rate_func()`。

在音频烘焙时，系统**严格只读取每个节点的主体 `time_range`**，绝不把 `hold_before` / `hold_after` 算进发声区间——视觉画面定格保持不会拉长或重播声音；而 `Scoped` 节点会被透明穿过，保留其时间重映射。

### 运行树 `AnimNode` 与 `SceneEvaluator`

调用 `RanimScene::seal(self) -> SealedRanimScene` 时，系统完整保留 `definition: AnimStack`，同时调用 `AnimDefNode::build(&self)` 编译出独立的运行树 `Vec<AnimNode>`：

```text
NodeContent
├── Stack(Vec<AnimNode>)                      ──► 子项各自 ctx.with_id(idx, ...) 并行求值
├── Sequence(Vec<AnimNode>)                   ──► 透传父 ID 顺序求值
├── Scoped { scope: ScopeTrack, child }       ──► 压入作用域后求值 child
└── Leaf(LeafContent)
    ├── Anim(Box<dyn EvalDyn>)                ──► eval_alpha(alpha).lower(ctx)
    └── Audio(Box<AudioTrack>)                ──► seal 时 bake_audio 一次性烘焙为 48kHz 立体声
```

每帧采样时，`SceneEvaluator::sample_at(sec, &mut frame)` 复用内部 `LowerScopeBuf` 构造 `LowerContext`，依次遍历顶层动画调用 `cell.eval_at(sec, &mut ctx)`，一步到位把所有活跃叶子拍平写进 `EvaluatedFrame`。

### 内省与持久化边界

`SealedRanimScene::definition()` 直接暴露保留的定义树（含 `Stack` / `Sequence` / `Scoped` / `Leaf` 形态、主体 `time_range`、`hold_before` / `hold_after`、`active_range` 以及 `ScopeDef`）。`ranim app`、Preview 底部时间线、CLI `inspect tree` 和 WASM 控制条全部直接读取这棵定义树。

对 `Leaf(Box<dyn DynAnimDef>)` 调用 `downcast_ref::<AnimDef<T, R>>()` / `downcast_mut`，或对 `ScopeDef::definition()` 做 downcast，可在重新 `build()` 前以强类型方式检查或修改参数。但保留定义不等于通用场景文件序列化：未知自定义类型或闭包不会做字段反射，`anim_name()` / `scope_name()` 返回的 Rust 类型名仅用于展示。
