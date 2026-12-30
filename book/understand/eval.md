#import "pele" as pele
#import "../_components/ranim/lib.not" as ranim;
# Eval：归一化进度与求值器

在 Ranim 中，一段动画“每一刻长什么样”与它“摆在时间轴的第几秒、播多快”完全解耦。

`ranim_core::animation::eval::Eval` 只回答前一个问题：**给定自身归一化进度 `alpha ∈ [0, 1]`，这一刻产出的值是什么？**

```rust
pub trait Eval {
    type Output;

    /// 在自身归一化进度 alpha 处求值。
    fn eval_alpha(&self, alpha: f64) -> Self::Output;

    /// 迭代式区段声明的内容步长 1/N（仅供 inspect 工具内省，不影响求值）。
    fn sim_step(&self) -> Option<f64> {
        None
    }
}
```

## 1. 纯查询契约与唯一进度坐标

`Eval` 遵循两条严格的设计约束：

1. **`&self` 上的纯查询**：无论顺播、倒退拖拽还是在同一帧反复采样，相同的 `alpha` 必须返回相同的 `Output`。求值器绝不依赖外部调用顺序来维持正确性。
2. **进度是唯一坐标（没有 `Time` 或 `fps`）**：`ranim_core::time` 只定义了两个 `f64` 类型别名：
   ```rust
   pub type Alpha = f64;       // 归一化进度 [0, 1]
   pub type DeltaAlpha = f64;  // 归一化进度步长 1/N
   ```
   求值器看不到全局场景秒数、渲染帧率（30 fps 或 60 fps）、起始时间或缓动函数。外层的运行节点 [`AnimNode`](./anim.md) 负责先将全局时间通过时间窗口与 `rate_func` 映射成局部 `alpha`，再调用 `eval_alpha(alpha)`。

因此，**内容定义与播放配置完全独立**：把一段动画从 `.with_duration(2.0)` 改成 `.with_duration(4.0).with_rate_func(smooth)`，只是改变了“哪个 `alpha` 在哪一秒被采样”，动画轨迹本身不会发生任何改变或数值漂移。

## 2. 构造求值器的四种方式

根据内容是否有闭式解析解、是否需要跨场景复用，Ranim 提供四种构造 `Eval` 的方式：

| 方式 | 适用场景 | 核心入口 |
|---|---|---|
| **`Static(value)`** | 固定不变的静态画面（以及零时长 `show` / `hide` 事件） | `item.show()` / `item.hide()` / `Static(item)` |
| **`Pure<F>`** | 任意可直接由 `alpha` 算出结果的闭式函数（参数曲线、仪表读数、程序化生成） | `Pure::new(\|alpha\| ...)` |
| **`Iterative<S, E>`** | 物理积分、粒子、混沌系统（三体、弹簧、布料碰撞）等只能逐步递推的状态演化 | `Iterative::from_fn(init, step).with_steps(N)` |
| **手写 `impl Eval`** | 需要携带多个预处理缓存字段的专用求值器（如内置 `MorphEval`、`WriteEval`） | 自定义结构体实现 `Eval` |

### 2.1 静态值：`Static`、`show()` 与 `hide()`

`Static<T>(pub T)` 对任意 `alpha` 都克隆返回内部值。prelude 中的 `StaticAnim` 为所有可入帧类型提供了零时长快捷方法：

- `item.show()`：零时长、enabled 的静态定义（配合 `AnimSequence::hold` 保持画面，或直接 `.with_duration(secs)` 持续输出）；
- `item.hide()`：零时长、disabled 的静态定义（在 `AnimSequence` 中截断前序保持状态）。

### 2.2 闭式函数：`Pure`

Rust 闭包是匿名类型，无法直接为其实现自定义 Trait，因此用 `Pure` 包装 `Fn(f64) -> T`：

```rust
use ranim::{items::vitem::geometry::Circle, prelude::*};

// 半径随 alpha 从 0.5 振荡增长到 2.5（闭包需满足 Clone）
let wave = Pure::new(|alpha: f64| {
    let r = 0.5 + 2.0 * alpha + 0.2 * (alpha * std::f64::consts::TAU * 3.0).sin();
    Circle::new(r)
})
.into_animation()
.with_duration(3.0);
```

### 2.3 步进模拟：`IterativeEval` 与 `Iterative`

没有闭式解的微分方程或碰撞模拟，按**“内容即离散进度序列 $x_0, x_1, dots, x_N$”**建模：

```rust
pub trait IterativeEval {
    type Output;

    /// 从当前状态向前推进一个固定内容步 delta_alpha = 1/N。
    fn step(&self, output: &mut Self::Output, alpha: f64, delta_alpha: f64);
}
```

`Iterative` 持有不可变的初始状态 `initial`、步数设置 `sim_step = 1/N`（由 `.with_steps(N)` 指定，默认 `1/120`）和步进器，并在内部 `RefCell<Snapshot>` 中记忆化当前积分位置，对外依然表现为纯净的 `Eval::eval_alpha(&self, target)`：

#pele.diagram(r#"""
flowchart LR
    Q["调用 eval_alpha(target)"] --> C{"比较 target 与缓存快照"}
    C -->|"target == cached"| O1["直接返回缓存克隆 O(1)"]
    C -->|"target &gt; cached（顺播）"| FW["从缓存位置继续调用 step()<br/>逐 1/N 推进到 target"]
    C -->|"target &lt; cached（倒退拖拽）"| RW["用 initial 重置快照<br/>从 0 重新积分到 target"]
"""#)

- **简单模拟直接用闭包 `Iterative::from_fn`**：将模拟自身的物理时长捕获为局部变量 `sim_secs`，用 `dt = sim_secs * delta_alpha` 换算物理时间步：

```rust
use ranim::prelude::*;

#[derive(Clone)]
struct SpringState {
    x: f64,
    v: f64,
}

let sim_secs = 4.0;
let spring = Iterative::from_fn(
    SpringState { x: 1.0, v: 0.0 },
    move |state: &mut SpringState, _alpha, delta_alpha| {
        let dt = sim_secs * delta_alpha;
        let acc = -12.0 * state.x - 0.8 * state.v;
        state.v += acc * dt;
        state.x += state.v * dt;
    },
)
.with_steps(480)
.into_animation()
.with_duration(sim_secs);
```

- **复杂模拟实现命名 `IterativeEval` 结构体**：当存在重力常数、网格连接表等较多参数时，将参数作为结构体字段。所有可变演化数据都放在 `Output` 中，保证重置回放100%确定性。
- **状态与几何分离**：上面的 `SpringState` 并不包含 `Circle` 或 `Line`。只需在纯 CPU 侧为 `SpringState` 实现 [`Lower`](./lower-and-extract.md)（把 `state.x` 展开成方块和弹簧折线，不需要任何渲染插件注册），就能将物理计算与视觉表现干净地分开（参考仓库的 `nbody` 与 `cloth_wrap` 示例）。

下面的交互演示同屏对比了左侧闭式解 `Pure`（李萨如轨迹）与右侧步进积分 `Iterative`（非线性阻尼单摆，随意拖拽进度条即可触发快照重置回放）：

#ranim.example("doc_eval", "pure_vs_iterative")

## 3. 从 `Eval` 进入 `Anim` 层

**实现 `Eval` 本身不会自动赋予动画默认播放时长**——因为求值器只定义 `[0, 1]` 进度空间，不知道自己应该播 1 秒还是 5 秒：

```rust,compile_fail
use ranim_core::prelude::*;

#[derive(Clone)]
struct Ramp;
impl Eval for Ramp {
    type Output = f64;
    fn eval_alpha(&self, alpha: f64) -> f64 { alpha }
}

// 编译错误：裸 Eval 未实现 Unplaced，不能直接配置播放窗口
let _ = Ramp.with_duration(2.0);
```

将 `Eval` 接入时间编排有三条明确路径：

1. **直接作为独立动画播放：`.into_animation()`（`EvalExt`）**
   要求求值器满足 `E: Eval + Clone + 'static` 且 `E::Output: Lower`（每次 `build` 会克隆出独立的运行实例并重置 `Iterative` 的积分缓存），将其包装为默认窗口 **1.0 秒**的 `EvalAnim<E>`，随后便可自由链式调用 `.with_duration(...)`、`.with_rate_func(...)`、`.with_scope(...)`、`.at(...)` 或放入 `seq!` / `stack!`。
2. **直接作为动态时间线修饰器：`.into_scope()`（`EvalExt`）**
   当求值器输出实现 [`ApplyScope`](./lower-and-extract.md)（如 `WorldTransform`、`VStyle`、`MStyle`、`BillboardMode`）且满足 `E: Eval + Clone + 'static` 时，调用 `.into_scope()` 会包装为动态 `ScopeDef`，可直接配置 `.at(...)` / `.with_duration(...)` / `.with_rate_func(...)` 并传给 `.with_scope(...)`。
3. **封装在可复用动画配方内部：`EvalRecipe<T>` 与 `AnimNode::from_eval`**
   编写自定义动画配方（如 `FadeIn`、`Morph`）时，单叶子配方优先实现 [`EvalRecipe<T>`](./anim.md)（提供 `prepare(&self, input: &T) -> Self::Eval` 与 `duration_secs`），只要输出满足 `Lower` 就会自动桥接到 `AnimRecipe<T>`；若需要直接构造复合子树或自定义时间壳，再实现 `AnimRecipe<T>` 并调用 `AnimNode::from_eval(eval, default_secs)`（此时求值器无需实现 `Clone`，且因为 `hold` 采用声明式时间钳位，叶子输出也不需要额外实现 `Clone`）。

此外，`EvalExt` 还为手写求值器提供了两个立即采样辅助方法：
- `eval.apply_alpha_to(&mut item, alpha)`：将进度 `alpha` 处的求值结果写入变量 `item` 并返回 `eval` 本身；
- `eval.apply_to(&mut item)`：等价于 `apply_alpha_to(&mut item, 1.0)`，适合在使用 `Pure` 编写过程式动画时顺手同步局部变量的末态。对于标准物件动画，优先使用下一章介绍的 `item.anim_mut(recipe)`。
