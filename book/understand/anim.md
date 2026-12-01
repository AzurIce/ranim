#import "../_components/pele/lib.not" as pele;
#import "../_components/ranim/lib.not" as ranim;
# Anim：保留式定义、绑定与编排

Ranim 的一个场景就是一棵动画树。为了同时支持“像写代码一样顺序演化物件状态”“让预览器与 Inspector 无损检视作者意图”以及“在运行时高效求值与烘焙音频”，动画系统分为**定义期（开放）**与**运行期（封闭）**两层：

#pele.diagram(r#"""
flowchart TB
    B["输入快照 T + 动画配方 R<br/>item.anim(r) / anim_ref(r) / anim_mut(r)"] --> D["AnimDef&lt;T, R&gt;<br/>保留 initial 与 recipe"]
    D --> P["Paramed&lt;A&gt; / At&lt;A&gt;<br/>播放参数覆盖与父坐标放置"]
    P --> C["AnimSequence / AnimStack / AnimLagged<br/>seq! / stack! / lagged! 排布子窗口"]
    C -->|"Into&lt;AnimDefNode&gt;"| DN["开放定义树 AnimDefNode<br/>Children | Leaf(Box&lt;dyn DynAnimDef&gt;)"]
    DN -->|"直接借用读取"| T1["Inspector (ranim app) / Preview 时间线<br/>CLI inspect tree / WASM 控制条"]
    DN -->|"build(&amp;self)（不消费定义）"| RN["封闭运行树 AnimNode<br/>Children | Leaf(Anim | Audio)"]
    RN --> T2["SceneEvaluator::sample_at 逐帧求值<br/>RanimScene::seal 一次性 bake_audio"]
"""#)

## 1. 动画定义与自定义配方（`AnimDef` & `AnimRecipe`）

**一份动画定义 = 初始状态快照 + 动画配方：**

```rust
pub struct AnimDef<T, R> {
    pub initial: T,
    pub recipe: R,
}

pub trait AnimRecipe<T> {
    /// 从初始快照构建独立的运行节点（不消耗输入或配方）。
    fn build(&self, input: &T) -> AnimNode;
}

pub trait AnimWriteBack<T>: AnimRecipe<T> {
    /// 计算配方的终态值，供 anim_mut 立即写回原变量。
    fn end_value(&self, input: &T) -> T;
}
```

- **派生状态留到 `build` 期计算**：配方结构体只存干净的参数（例如 `FadeIn` 是空结构体，`Morph<T>` 只存 `pub target: T`）。淡入所需的透明起点副本、变形所需的拓扑对齐点列（`align_with`），都在调用 `build(&self, input)` 时才生成并放入运行求值器；
- **`build(&self)` 不消费定义**：同一份 `AnimDef` 或 `AnimDefNode` 可以反复 `build()`。修改 `definition.initial` 或 `definition.recipe` 后再次构建，会生成采用新参数的独立运行树，此前已构建的运行实例不受影响。

### 编写一个自定义动画配方

只需实现 `AnimRecipe<T>`（若希望支持 `anim_mut`，再实现 `AnimWriteBack<T>`），自定义动画就能获得与内置动画完全一致的绑定方法：

```rust
use ranim::{
    core::animation::{AnimRecipe, AnimWriteBack, eval::pure::Pure, node::AnimNode},
    glam::DVec3,
    prelude::*,
};

/// 让物件向上跳跃 height 再落回原位的配方（终态与初态相同）。
pub struct Jump {
    pub height: f64,
}

impl<T> AnimRecipe<T> for Jump
where
    T: ShiftTransform + Clone + Send + Sync + 'static,
{
    fn build(&self, input: &T) -> AnimNode {
        let base = input.clone();
        let h = self.height;
        let eval = Pure::new(move |alpha: f64| {
            let offset = 4.0 * alpha * (1.0 - alpha) * h;
            base.clone().with(|item| {
                item.shift(DVec3::Y * offset);
            })
        });
        AnimNode::from_eval(eval, 0.8) // 默认自然窗口 0.8 秒
    }
}

impl<T: Clone> AnimWriteBack<T> for Jump
where
    Self: AnimRecipe<T>,
{
    fn end_value(&self, input: &T) -> T {
        input.clone()
    }
}
```

## 输入绑定

prelude 导出的 `ItemAnimExt` 提供三种将物件绑定到配方的方法。它们都返回同一种 `AnimDef<T, R>`，唯一区别是**如何取得初始快照 `initial`** 以及**是否将终态写回原变量**：

| 方法 | `initial` 快照来源 | 对原变量 `item` 的影响 | 编译期约束 |
|---|---|---|---|
| **`item.anim(recipe)`** | 直接按值移动 `item` | 原变量所有权转移（零额外克隆） | `R: AnimRecipe<T>` |
| **`item.anim_ref(recipe)`** | `item.clone()` | 原变量保持不变，不保留借用 | `T: Clone`, `R: AnimRecipe<T>` |
| **`item.anim_mut(recipe)`** | 写回前的 `item.clone()` | **立即**将 `recipe.end_value(&initial)` 写入 `item` | `T: Clone`, `R: AnimWriteBack<T>` |

### `anim_mut` 的即时写回与连续构造

`item.anim_mut(recipe)` 的语义等价于：

```rust
let definition = AnimDef::new(item.clone(), recipe);
item = definition.recipe.end_value(&definition.initial);
```

注意三个关键事实：

1. **写回发生在调用 `anim_mut` 的那一刻**，不是 `r.play(...)` 时，也不是逐帧求值时；返回值不持有对 `item` 的可变借用。
2. **连续构造自然衔接**：每一段 `anim_mut` 都会把 `item` 推进到该段动画结束时的状态，下一段动画紧接着读取的就是更新后的状态，场景内部因此完全不需要维护一张全局可变物件表：
   ```rust
   let mut sq = VItem::from(Square::new(2.0));
   let step1 = sq.anim_mut(Morph::by(&sq, |s| { s.shift(DVec3::X * 2.0); }));
   // 此时 sq 已经位于 X = 2.0：
   let step2 = sq.anim_mut(Morph::by(&sq, |s| { s.shift(DVec3::Y * 2.0); }));
   // step1 从 (0,0) 移到 (2,0)；step2 从 (2,0) 移到 (2,2)。
   r.play(seq![step1, step2]);
   ```
3. **写回与后续播放参数无关**：在返回的 `AnimDef` 上追加 `.with_duration(3.0)`、`.with_rate_func(smooth)` 或 `.with_enabled(false)` 只影响运行期求值，不会推迟、重算或撤销已经完成的变量写回。对于 `Unwrite` / `UnCreate` 这类终态为空路径的配方，若后续还要继续使用原图形，请用 `item.anim_ref(Unwrite)` 保留原变量。

## 2. 播放覆盖与放置边界：`Paramed<A>` 与 `At<A>`

所有尚未固定父时间起点的定义都实现 `Unplaced`，并自动获得 `PlaybackExt` 的播放覆盖方法：

```rust
let configured = sq
    .anim_ref(FadeIn)
    .with_duration(2.0)     // 覆盖自然窗口时长
    .with_rate_func(smooth) // 覆盖进度缓动曲线（可用 .with_linear_rate() 显式重置回线性）
    .with_enabled(true);    // 控制是否参与输出
```

当需要将一段动画固定到父容器的指定秒数时，调用 `Unplaced::at(offset_sec)` 得到终端包装器 `At<A>`：

```rust
let placed = configured.at(1.5); // 类型为 At<Paramed<AnimDef<...>>>
```

**`At<A>` 有意不实现 `Unplaced`**：
- 它不能再调用 `.with_duration(...)`（防止“先偏移再改时长”引发歧义——播放参数必须在放置之前配置）；
- 它也不能被 `push` 进由游标自动排布位置的 `AnimSequence`（只能放入并行容器 `AnimStack` 或根 `RanimScene`）。

转换为类型擦除的 `AnimDefNode` 后，这些配置存为 `Option` 覆盖字段（`None` 表示保留配方自身的默认设置）。对 `AnimDefNode` 的 `Leaf(Box<dyn DynAnimDef>)` 调用 `downcast_ref::<AnimDef<T, R>>()` / `downcast_mut` 可在构建运行树前检查或二次编辑输入与配方。

## 3. 组合容器代数：`seq!`、`stack!` 与 `lagged!`

`ranim_core::animation::compose` 提供三种排布子定义的容器，它们最终都通过 `Into<AnimDefNode>` 生成只含 `Children(Vec<AnimDefNode>)` 的分支节点——容器本身是构造期排布规则，不会往运行时引入额外的节点变体。

### 3.1 顺序容器：`AnimSequence`（`seq!`）

`AnimSequence` 维护局部 `cursor_sec`，只接受 `Unplaced` 子定义：

```rust
let mut track = AnimSequence::new();
track
    .push(sq.anim_ref(FadeIn)) // [0.0, 1.0)，cursor -> 1.0
    .hold(1.5)                 // [1.0, 2.5) 采样并保持 1.0s 处的画面，cursor -> 2.5
    .forward(0.5)              // [2.5, 3.0) 空白无输出，cursor -> 3.0
    .push(sq.anim(FadeOut));   // [3.0, 4.0)，cursor -> 4.0
```

- **`hold(secs)` / `hold_to(sec)` vs `forward(secs)` / `forward_to(sec)`**：动画结束后不会隐式常驻画面。`forward` 只推进游标留出空白；`hold` 会在当前游标处临时 `build` 采样最后一个有效子定义，将得到的完整 `Eval::Output` 存为静态区间，播放时按原类型重放。
- **`show()` 与 `hide()` 的边界规则**：二者都是零时长定义。在 `AnimSequence` 末尾出现 `show()` 或 `hide()` 时，Sequence 会自动关闭前一片段的右端点并消解被覆盖的零时长点，因此 `seq![sq.show()].hold(1.0).push(sq.hide()).hold(1.0)` 前一秒显示、后一秒为空，且 `hide()` 只作用于当前这条 `AnimSequence`，绝不会跨轨道隐藏其他并行动画。

### 3.2 并行容器：`AnimStack`（`stack!`）与根 `RanimScene`

`AnimStack` 同时接纳 `Unplaced`（置于局部 `0.0`）与 `At<A>`（置于指定偏移），总时长为所有子窗口终点的最大值。

`RanimScene` 的根 `r.root` 本身就是一个 `AnimStack`，`r.play(anim)` 等价于 `r.root.push(anim)`：

```rust
let mut content = seq![sq.anim_ref(FadeIn), sq.anim(FadeOut)];

// 相机需要覆盖整个场景时长，显式延长到 content 结束：
r.play(CameraFrame::default().show().with_duration(content.cursor_sec()));
r.play(content);
```

多次 `r.play(...)` 默认都从 **0 秒并行开始**，互相独立。需要独立生命周期的不同物件各自写成一条 `AnimSequence`，最后并行 `play` 到根 `AnimStack` 中即可。

### 3.3 交错容器：`AnimLagged`（`lagged!`）与迭代器收集

`AnimLagged` 按前一项时长的比例交错排布一组 `Unplaced` 动画：第 $i$ 项起点为 $t_i = t_(i-1) + r dot d_(i-1)$（$r = 0.0$ 同时开始，$r = 1.0$ 首尾相接）。

转换时，每个子元素会被显式物化为一条 `[前填充][子动画][后填充]` 的 `AnimSequence` 轨道（由 `.with_leading(...)` / `.with_trailing(...)` 配置 `LaggedFill::{Hold, Empty}`，默认两端均为 `Hold`）：

```rust
// 用迭代器批量生成交错淡入：
let reveal = items
    .iter_mut()
    .map(|item| item.anim_mut(FadeIn).with_rate_func(smooth))
    .into_lagged(0.2);

r.play(reveal);
```

除 `.into_lagged(ratio)` 外，`AnimIterExt` 还提供 `.into_stack()` 与 `.into_seq()`（以及标准 `collect::<AnimStack>()` / `collect::<AnimSequence>()`）。若希望交错元素在各自播放完毕后消失而非保持末态，可将 `.with_trailing(LaggedFill::Empty)` 传入，或让子项以 `hide()` 结尾。

下面的交互预览同屏展示了三排容器（上排 `AnimSequence` 顺序四步、中排 `AnimStack` 并行四项、下排 `AnimLagged` 交错淡入淡出），并默认展开了底部的动画时间轴面板以对照其轨道结构：

#ranim.example("doc_anim", "containers", true)

## 4. 音频叶子、运行树与内省边界

### 音频叶子：`Sound`

`Sound::new(clip)` 是音频平面的定义叶子，用法与视觉动画完全对称，支持 `.with_gain(...)`、`.with_fade_in(...)`、`.with_fade_out(...)`、源轴裁剪 `.with_play_secs(start..end)`，以及外层的 `seq!` / `stack!` / `.at()` / `.with_duration()`（磁带式变速）/ `.with_rate_func()`。

### 封闭运行核心：`AnimNode` 与 `SceneEvaluator`

调用 `RanimScene::seal(self) -> SealedRanimScene` 时，系统在完整保留 `definition: AnimStack` 的同时，调用 `AnimDefNode::build(&self)` 编译出独立的运行树 `Vec<AnimNode>`，其内容只有两种形态：

```text
NodeContent
├── Children(Vec<AnimNode>)
└── Leaf(LeafContent)
    ├── Anim(Box<dyn EvalDyn>)   ──► SceneEvaluator::sample_at(sec, &mut frame) 逐帧求值
    └── Audio(Box<AudioTrack>)   ──► seal 时 bake_audio 一次性烘焙为 48kHz 立体声缓冲
```

### 检查与持久化的边界

`SealedRanimScene::definition()` 直接暴露保留的定义树。`ranim app`（只读场景浏览器）、Preview 底部时间线、CLI `inspect tree` 和 WASM 控制条全部直接读取这棵定义树——一个配方即使在运行时展开成多层子树，在工具中依然清晰显示为一个作者级叶子节点。

需要注意：**保留定义不等于通用场景序列化**。`DynAnimDef` 基于 `Any` 提供已知类型的编译期 downcast，不会对未知用户结构体或闭包做字段反射，`anim_name()` 返回的 Rust 类型名也仅用于展示，并非跨版本稳定的文件持久化身份。
