#import "./_components/ranim/lib.not" as ranim;
# 内置动画配方（`ranim-anims`）

`ranim-anims`（默认随 `ranim` 的 `anims` feature 启用，重导出于 `ranim::anims`）提供常用的具名动画配方。

所有内置配方均实现了 [`EvalRecipe<T>`](./understand/anim.md)（自动桥接到 `AnimRecipe<T>`）与 [`AnimWriteBack<T>`](./understand/anim.md#输入绑定)，因此统一通过 prelude 中的 **`item.anim(recipe)`**、**`item.anim_ref(recipe)`** 或 **`item.anim_mut(recipe)`** 绑定输入，**默认时长均为 `1.0` 秒、默认速率函数均为 `linear`**（可通过 `.with_duration(...)` 与 `.with_rate_func(...)` 覆盖）。

## 配方速查总表

| 配方类型 | 所在模块与构造方式 | 要求的物件能力 Trait | `anim_mut` 写回终态（`end_value`） |
|---|---|---|---|
| **`FadeIn`** | `anims::fading::FadeIn` | `Opacity + Interpolatable + Clone` | 原输入 `input.clone()`（保持原不透明度） |
| **`FadeOut`** | `anims::fading::FadeOut` | `Opacity + Interpolatable + Clone` | `input` 克隆后调用 `set_opacity(0.0)` |
| **`Morph<T>`** | `anims::morph::Morph::to(target)`<br/>`Morph::by(&input, \|t\| ...)` | `Alignable + Interpolatable + Clone` | 目标状态 `target.clone()` |
| **`Create`** | `anims::creation::Create` | `Partial + Empty + Interpolatable + Clone` | 原输入 `input.clone()` |
| **`UnCreate`** | `anims::creation::UnCreate` | `Partial + Empty + Interpolatable + Clone` | 空物件 `T::empty()` |
| **`Write`** | `anims::creation::Write` | `Create` 约束 + `StrokeWidth + StrokeColor + FillColor` | 原输入 `input.clone()` |
| **`Unwrite`** | `anims::creation::Unwrite` | `Write` 相同约束 | 空物件 `T::empty()` |
| **`Rotate<A>`** | `anims::rotating::Rotate::new(angle, axis)`<br/>`Rotate::at(angle, axis, locator)` | `RotateTransform + ShiftTransformExt + Clone`，且 `A: Locate<T>` | 绕锚点旋转 `angle` 弧度后的物件 |
| **`Orbit`** | `anims::camera::Orbit::new(target, angle)` | 仅限 `CameraFrame` | 在 Z-up 球坐标下绕 `target` 水平公转 `angle` 后的相机 |

下面的交互预览依次演示了左列 `Create → Rotate`、中列 `Write → Morph`（正六边形变形为圆）与右列 `FadeIn → UnCreate`：

#ranim.example("doc_anim", "recipes")

## 各家族行为细节

### 1. 淡入与淡出：`FadeIn` / `FadeOut`

- `FadeIn` 在构建运行节点时克隆一份 `set_opacity(0.0)` 的全透明副本作为起点，向原始输入插值；`FadeOut` 则从原始输入向全透明副本插值。
- 适用于几乎所有内置物件（几何原语、`VItem`、`SvgItem`、`TextItem`、`TypstItem`、`MeshItem`、`Surface`、`Sphere` 以及它们的 `Transformed` 包装或 `Vec<T>`）。

### 2. 对齐变形：`Morph`

- **`Morph::to(target)`**：直接指定目标值；
- **`Morph::by(&item, |dst| { ... })`**：克隆一份 `item` 立即交由闭包原地修改得到目标 `target`（闭包在创建配方时只执行一次，不存入定义树，方便后续重复 `build` 与检视）。
- 在 `build` 时若 `!src.is_aligned(&dst)`，会自动调用 `align_with` 对齐两端结构；在进度端点 `alpha == 0.0` 和 `alpha == 1.0` 处直接返回原始未对齐的 `src` 与 `dst`，避免引入多余细分点。
- 若要在两种不同几何原语（如 `Square` 与 `Circle`）之间变形，先用 `VItem::from(...)` 统一转为 `VItem`；关于刚体位姿插值与逐点世界坐标变形的区别，见 [`Transformed` 插值契约](./understand/transformed.md#4-插值契约-位姿插值-vs-形态-morph)。

### 3. 渐进生长与描边书写：`Create` / `UnCreate` / `Write` / `Unwrite`

主要面向 `VItem`（以及包裹了 `VItem` 的 `Transformed<VItem, G>` 或 `Node<VItem>`）：
- **`Create` / `UnCreate`**：全程使用 `get_partial_closed(0.0..progress)` 按比例逐步揭示或擦除路径（含描边与填充）；
- **`Write` / `Unwrite`**：分两阶段模拟手写笔迹——`Write` 在前半程 `[0, 0.5]` 先用无填充轮廓（若原线宽为 0 则临时赋予默认线宽 `0.02`）按 `get_partial` 画出外框，后半程 `[0.5, 1.0]` 再平滑浮现填充色并恢复原线宽；`Unwrite` 则先褪去填充再擦除轮廓。
- **注意 `anim_mut` 与 `anim_ref` 的选择**：`UnCreate` 和 `Unwrite` 的终态是 `T::empty()`。如果你擦除后还想在后面重新画出同一个图形，擦除那一步应使用 `item.anim_ref(Unwrite)` 以免原变量被清空。

### 4. 定点弧线旋转与相机环绕：`Rotate` / `Orbit`

- **为什么不直接用 `Morph` 做旋转？** 对点集类型（如裸 `VItem`）使用 `Morph` 旋转 $pi$ 弧度时，控制点会沿弦线走直线穿过中心缩成一点再展开；而 `Rotate` 在每一帧按 `angle * alpha` 实时绕锚点做真正的圆弧旋转（默认锚点为 `AabbPoint::CENTER`，可通过 `Rotate::at(angle, axis, Origin)` 或任意 `DVec3` 指定旋转中心）。
- **`Rotate` 配方 vs 时间线 `.with_scope(scope::rotate(...))` 如何选用？**
  - 需要把旋转后的几何状态经 `anim_mut` 写回变量（例如旋转完紧接着对同一变量做局部点集 `Morph`），且对象实现了 `RotateTransform` 时，用 **`Rotate`** 配方；
  - 想让一整条 `seq!` / `stack!` 轨道、裸规范原语（如 `Circle` / `Sphere`）、`Node<MeshItem>` 场景树或带 `Billboard` 标签的异构编组一起公转/自转，且零顶点改写时，优先在外层时间线挂 **`.with_scope(scope::rotate(angle, axis, pivot))`**（同时支持叠加 `scope::shift`、`scope::scale` 与独立时间窗口，见 [Anim：定义、编排与时空作用域](./understand/anim.md)）。
- **`Orbit::new(target, angle)`**：读取 `CameraFrame` 当前相对于 `target` 的球坐标极角 `phi`、距离 `distance` 与初始方位角 `theta0`，在保持仰角和距离不变的前提下将方位角推进 `angle` 弧度。
