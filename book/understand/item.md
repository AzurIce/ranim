#import "pele" as pele
# Item：数据、动画能力与局部原语

在 Ranim 中，**不存在一个所有物件都必须实现的 `trait Item` 基类**。

一个“物件（Item）”只是一个普通的 Rust 值。它能参与哪些操作，完全取决于它在各个阶段按需实现了哪些正交的 Trait：

1. **成为动画求值输出**：只需满足 `Clone + Send + Sync + 'static`；
2. **使用内置动画配方**：按需实现插值、对齐、透明度或部分切片等能力 Trait（支持宏派生）；
3. **在空间中定位与变换**：区分固有局部几何与外挂的 [`Transformed<T, G>`](./transformed.md)；
4. **被 GPU 渲染**：在开启渲染时实现值级 [`Extract`](./render/extract.md)。

## 1. 入帧基准线：任何值都可以是动画输出

动画求值叶子的输出约束只有：

```rust
E::Output: Clone + Send + Sync + 'static
```

- `Clone` 供 `AnimSequence::hold` 和 `AnimLagged` 的边缘静态填充捕获并重放快照；
- `Send + Sync + 'static` 供求值帧 [`EvaluatedFrame`](./render/extract.md) 存入类型擦除批次并跨线程送往渲染 Worker。

这意味着求值输出**不必**是单个内置图形：
- 可以是标准容器或异构元组，如 `Vec<Circle>`、`(Square, Vec<Line>)`；
- 可以是层级场景树 `Node<MeshItem>`；
- 也可以是物理模拟的内部状态（例如 `SpringState` 或三体模拟的 `NBodyState`），甚至无需在纯 CPU 测试和 `inspect` 中引入任何渲染依赖。

## 2. 动画与样式能力 Trait（`ranim_core::traits`）

内置动画配方（[`ranim-anims`](../anims.md)）不针对具体图形硬编码，而是对细粒度的能力 Trait 泛型化。`ranim-macros` 为绝大多数字段级转发提供了同名 `#[derive(...)]` 宏：

| Trait | 核心方法 | 解锁的内置配方 / 用途 | 可派生（`ranim_macros`） |
|---|---|---|---|
| `Interpolatable` | `lerp(&self, target, t) -> Self` | 所有过渡动画的基础（数值、向量、四元数、颜色、数组、元组、`Vec<T>` 已内置实现） | `#[derive(Interpolatable)]` |
| `Alignable` | `is_aligned` / `align_with(&mut self, &mut other)` | 在插值前将两端结构对齐到相同拓扑长度（如不同点数的 `VItem`、不同字符的 `TextItem` / `TypstItem`）；配合 `Interpolatable` 解锁 **`Morph`** | `#[derive(Alignable)]` |
| `Opacity` | `set_opacity(&mut self, opacity)` | 配合 `Interpolatable` 解锁 **`FadeIn` / `FadeOut`** | `#[derive(Opacity)]` |
| `Partial` + `Empty` | `get_partial(range)` / `get_partial_closed(range)` / `empty()` | 截取 `[0, 1]` 范围内的部分几何与空占位；配合 `Interpolatable` 解锁 **`Create` / `UnCreate`** | `#[derive(Partial, Empty)]` |
| `FillColor` / `StrokeColor` / `StrokeWidth` | 读写填充色、描边色与线宽（同时实现前两者自动获得 `Color::set_color`） | 样式编辑；配合 `CreationRequirement` 解锁先描边后填充的 **`Write` / `Unwrite`** | `#[derive(Fill, Stroke)]`（聚合派生） |
| `Aabb` + `Locate<A>` | `aabb() -> Option<[DVec3; 2]>` / `locate(&self, &T) -> Option<DVec3>` | 计算轴对齐包围盒与语义锚点（`AabbPoint`、`Centroid`、`Origin`、`Focus`），供排版（`ArrangeSlice` / `AlignSlice`）与定点旋转使用 | 手动或委托内部几何 |
| `ApplyTransform<G>` | `apply(&mut self, transform: G)` | 将变换群 `G` 原地烘入物件数据；自动派生 `ShiftTransform`、`RotateTransform`、`UniformScaleTransform`、`ScaleTransform`，并配合 `Locate` 解锁 **`Rotate`** | 派生细粒度 `ShiftTransform` 等 |
| `PointsFunc` | `apply_points_func`（附带 `apply_point_map` / `apply_complex_map` 等扩展） | 直接对底层 `DVec3` 控制点做非线性映射或复平面变换 | `#[derive(PointsFunc)]` |

### 自定义组合 Item 示例

把多个现有物件组合成一个新语义物件时，直接派生所需能力即可接入全部内置动画：

```rust
use ranim::{
    anims::{fading::FadeIn, morph::Morph},
    color::palettes::manim,
    items::vitem::{VItem, geometry::{Circle, Line}},
    prelude::*,
};
use ranim_macros::{Alignable, Interpolatable, Opacity};

#[derive(Clone, Interpolatable, Alignable, Opacity)]
pub struct LabeledPin {
    pub head: VItem,
    pub stem: VItem,
}

impl LabeledPin {
    pub fn new(height: f64) -> Self {
        let head = VItem::from(
            Circle::new(0.25)
                .vstyled()
                .with_color(manim::RED_C)
                .with_fill_opacity(0.8),
        )
        .with(|v| {
            v.shift(ranim::glam::DVec3::Y * height);
        });
        let stem = VItem::from(Line::new(
            ranim::glam::DVec3::ZERO,
            ranim::glam::DVec3::Y * (height - 0.25),
        ));
        Self { head, stem }
    }
}

// LabeledPin 现在可以直接使用 FadeIn、FadeOut 与 Morph：
let mut pin = LabeledPin::new(1.5);
let intro = seq![
    pin.anim_ref(FadeIn),
    pin.anim_mut(Morph::to(LabeledPin::new(2.5))),
];
```

若该类型需要直接送入渲染器，再为其实现 4 行代码的 [`Extract`](./render/extract.md) 委托给 `self.head` 和 `self.stem`，并在 `RenderSetup` 中注册 `ExtractPlugin::<LabeledPin>::default()` 即可。

## 3. 规范局部原语 vs 自由点集/网格

Ranim 的内置几何物件按**“数据自身能否闭合承载空间变换”**分为两类：

#pele.diagram(r#"""
flowchart LR
    subgraph C["规范局部原语（Canonical Local Primitives）"]
        C1["Circle / Ellipse / Arc / EllipticArc<br/>Square / Rectangle / RegularPolygon<br/>Sphere / TextItem"]
    end
    subgraph P["点集与网格数据（Point &amp; Mesh Data）"]
        P1["VItem / Polygon / Line / Parallelogram<br/>MeshItem / Surface / TypstItem"]
    end
    C -->|"From / Into 采样展开"| P
    C -->|"外挂位姿 .transformed(G)"| W["Transformed&lt;T, G&gt;"]
    P -->|"外挂位姿 .transformed(G)<br/>或直接 .apply(G) 烘入顶点"| W
"""#)

### 规范局部原语：定位只存在于 `Transformed`

`Circle`、`Square`、`Rectangle`、`Sphere`、`TextItem` 等参数化形状只保存**以局部原点为基准的固有几何参数**（例如 `Circle { radius, ... }`、`Rectangle { size, ... }`），不包含 `center`、`origin` 或旋转轴字段。

这样设计的原因在于**几何语义闭包**：
- 对一个 `Circle` 施加非均匀缩放或剪切，几何上得到的是椭圆而非圆；如果强行在 `Circle` 上提供通用空间变换，要么丢失拉伸变形，要么只能偷偷退化类型。
- 把形状固有参数留在 `T` 内、把空间位姿外挂在 [`Transformed<T, G>`](./transformed.md) 上，`Circle::new(2.0).transformed(Translation(pos))` 既保留了清晰的圆参数（可对半径做 `Interpolatable` 插值），又能在渲染侧施加任意平移、旋转乃至仿射拉伸。

因此，裸的规范局部原语不实现 `ApplyTransform`（不能直接调用 `.shift(...)` 或 `.rotate_on_z(...)`）。要移动或旋转它们，有两种明确路径：

1. **外挂变换（推荐，保留原语类型与刚体位姿路径）**：
   ```rust
   let mut sq = Square::new(2.0).transformed(Rigid::IDENTITY);
   sq.rotate_on_z(0.5).shift(dvec3(2.0, 0.0, 0.0));
   ```
2. **降级为点集/网格（需要逐点变形 Morph 时）**：
   ```rust
   let mut vitem = VItem::from(Square::new(2.0));
   vitem.rotate_on_z(0.5).shift(dvec3(2.0, 0.0, 0.0));
   ```

### 多部件层级：`hierarchy::Node`

当物件由多层子部件构成（如 SVG 分组或 glTF 3D 模型装配体）时，`ranim_items::hierarchy::Node<I, G>` 将这一法则推广到树上：节点自身只存 `id` 与局部 `item: Option<I>`，每个子节点的局部到父级位姿统一存放在边上的 `Transformed<Node<I, G>, G>` 中。详见 [SvgItem 与场景树 Node](../items/vitem/svg.md)。
