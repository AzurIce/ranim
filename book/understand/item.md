#import "pele" as pele
#import "item_tree": item_tree, object, modifier, container

# Item：数据、能力与三层组织

在 Ranim 中，**不存在一个所有物件都必须实现的 `trait Item` 基类**。

一个“物件（Item）”就是普通的 Rust 值。它能参与哪些环节，完全取决于它按需实现了哪些独立的 Trait：

1. **进入动画时间线与求值帧**：输出类型实现 [`Lower`](./lower-and-extract.md)；
2. **使用内置动画配方**：按需实现插值、对齐、透明度、颜色或部分切片等能力 Trait（支持 `#[derive(...)]`）；
3. **控制外观与空间摆放**：在几何本体之外按需套用修改器（`Transformed`、`VStyled`、`MStyled`、`Billboard`）；
4. **组织多个物件**：用标准容器、`hierarchy::Node` 或派生 `#[derive(Lower)]` 的自定义结构体组合。

## 1. 入帧基准线：`E::Output: Lower`

任何动画叶子只要满足下面这一条约束，就能直接进入 `AnimNode` 和 `EvaluatedFrame`：

```rust
E::Output: Lower
```

当一帧在某时刻求值完成时，引擎直接调用 `output.lower(ctx)` 把它拍平写入 CPU 侧的 [`EvaluatedFrame`](./lower-and-extract.md)（若使用 `Static`、`show()` / `hide()` 或 `anim_ref` / `anim_mut`，这些辅助方法会额外按需约束 `Clone`）。

因为 `ranim-core` 已经为常见基础类型、容器与变换内置了 `Lower`，求值输出不必是单个内置图形：
- 可以是列表、可选值、定长数组或异构元组，如 `Vec<Circle>`、`(Square, Vec<Line>)`、`Option<Sphere>`；
- 可以是层级场景树 `Node<VItem>` / `Node<MeshItem>`；
- 可以是物理模拟的纯数据状态（如 `SpringState`、`NBodyState`），在纯 CPU 侧手写 `impl Lower` 即可展开成内置几何，全程不引入 wgpu 或 `bevy_ecs` 依赖。

## 2. 三层组织：本体、修改器与组织层

无论是内置库还是用户自定义类型，Ranim 里的物件值都自然分成三种角色：

| 角色 | 常见内置类型 | 职责 |
|---|---|---|
| #object[物体本体] | `VPath`、`Mesh`、`Circle`、`Square`、`Sphere`、`Surface`、`CameraFrame`、`ClearColor` | 承载纯几何参数、曲线/网格数据或场景全局元素；降级时发射为叶子实体（裸参数原语降级为纯几何 `VPath` / `Mesh`，不注入默认样式） |
| #modifier[修改器] | `Transformed<T, G>`、`VStyled<T>`（`VStyle`）、`MStyled<T>`（`MStyle`）、`Billboard<T>`（`BillboardMode`） | 包在任意物件或整棵子树外面，在降级时向内透传、叠加或覆盖；同时也可直接挂到时间线的 `.with_scope(...)` 上 |
| #container[组织层] | `Vec<T>`、`Option<T>`、`[T; N]`、1–15 元组、`Box<T>`、`hierarchy::Node<I, G>`、复合结构体 | 把多个子元素装成列表、树或语义组合；降级时逐个展开并派生跨帧稳定的子 ID |

日常最常用的两个带样式物件，本身就是“修改器包着几何本体”的类型别名：

```rust
pub type VItem = VStyled<VPath>;
pub type MeshItem = MStyled<Mesh>;
```

四个内置修改器各自解决一类通用需求，可以按任意顺序嵌套：

- **`Transformed<T, G>`**（`.transformed(tf)`）：给子树施加类型化空间变换（`Translation` / `Rigid` / `Similarity` / `Diag` / `DAffine3`），嵌套时左乘叠加，详见 [`Transformed<T, G>`](./transformed.md)；
- **`VStyled<T>`**（`.vstyled()` / `.with_vstyle(style)`）：给子树赋予矢量样式 `VStyle`（填充色、描边色、线宽与单位、`FillRule`、`StrokeDash`、投影法线），内层覆盖外层；
- **`MStyled<T>`**（`.mstyled()` / `.with_mstyle(style)`）：给子树赋予网格样式 `MStyle`（统一色或逐顶点色、`flat_shading` 开关），内层覆盖外层；
- **`Billboard<T>`**（`.billboard()` / `.billboard_with(mode)`）：让子树始终面向当前相机（`ViewPlane` / `Spherical` / `Cylindrical(axis)`），外层变换定锚点与缩放，内层变换留在广告牌局部平面内。

关于这套嵌套树如何经 `Lower` 拍平、再由三阶段 `Extract` 同步到 Bevy Render World，详见 [Lower 与 Extract](./lower-and-extract.md)。

## 3. 能力 Trait 与 `#[derive(Lower)]`

内置动画配方（[`ranim-anims`](../anims.md)）不针对具体图形硬编码，而是对细粒度的能力 Trait 泛型化。`ranim-macros` 为常见字段转发提供了同名派生宏：

| Trait | 核心方法 | 解锁的能力 / 内置配方 | 派生宏（`ranim_macros`） |
|---|---|---|---|
| `Lower` | `lower(self, ctx: &mut LowerContext)` | 进入时间线与 `EvaluatedFrame`；复合类型无需任何渲染插件注册 | `#[derive(Lower)]`（默认按字段展开；加 `#[lower(leaf)]` 直接发射自身） |
| `Interpolatable` | `lerp(&self, target, t) -> Self` | 所有过渡动画的基础（数值、向量、四元数、颜色、数组、元组、`Vec<T>` 已内置实现） | `#[derive(Interpolatable)]` |
| `Alignable` | `is_aligned` / `align_with(&mut self, &mut other)` | 插值前将两端对齐到相同长度（如不同点数的 `VItem`、不同字形的 `TextItem` / `TypstItem`）；配合 `Interpolatable` 解锁 **`Morph`** | `#[derive(Alignable)]` |
| `Opacity` | `set_opacity(&mut self, opacity)` | 配合 `Interpolatable` 解锁 **`FadeIn` / `FadeOut`** | `#[derive(Opacity)]` |
| `Partial` + `Empty` | `get_partial(range)` / `get_partial_closed(range)` / `empty()` | 截取 `[0, 1]` 部分几何与空占位；配合 `Interpolatable` 解锁 **`Create` / `UnCreate`** | `#[derive(Partial, Empty)]` |
| `FillColor` / `StrokeColor` / `StrokeWidth` | 读写填充色、描边色与线宽（同时实现前两者自动获得 `Color::set_color`） | 样式编辑；配合 `CreationRequirement` 解锁 **`Write` / `Unwrite`** | `#[derive(Fill, Stroke)]` |
| `Aabb` + `Locate<A>` | `aabb() -> Option<[DVec3; 2]>` / `locate(&self, target) -> Option<DVec3>` | 计算包围盒与语义锚点，供排版（`ArrangeSlice` / `AlignSlice`）与定点旋转使用 | 手动实现或委托内部几何 |
| `ApplyTransform<G>` | `apply(&mut self, transform: G)` | 将变换群 `G` 原地烘入物件数据；配合 `Locate` 解锁 **`Rotate`** | `#[derive(ShiftTransform, RotateTransform, ScaleTransform)]` |
| `PointsFunc` | `apply_points_func`（附带 `apply_point_map` / `apply_complex_map`） | 对底层 `DVec3` 控制点做非线性映射或复平面变换 | `#[derive(PointsFunc)]` |

### 包围盒与锚点的空几何安全契约（`Aabb`、`Locate` 与 `AabbPoint`）

一个物件在动画过程中随时可能为空（比如 `Create` 在 `alpha = 0` 时产生的 `VPath::empty()`、空的 `Vec<VItem>` 或尚未生成顶点的 `Mesh::empty()`）。因此 `ranim_core::anchor` 中的定位接口一律返回 `Option`：

```rust
pub trait Aabb {
    fn aabb(&self) -> Option<[DVec3; 2]>;
    fn aabb_size(&self) -> Option<DVec3> { ... }
    fn aabb_center(&self) -> Option<DVec3> { ... }
}

pub trait Locate<T: ?Sized> {
    fn locate(&self, target: &T) -> Option<DVec3>;
}
```

- 空几何直接返回 `None`，不会伪造 `[0, 0, 0]` 污染合并结果，也不会 panic；
- 合并 `[T]` 或 `Vec<T>` 的包围盒时，空元素会被自动跳过，只保留真实几何的极值；
- `move_anchor_to`、`scale_to` 等高层定位辅助方法遇到空几何时会安全地什么都不做（no-op）。

围绕包围盒定位时，除了 `AabbPoint::CENTER`（原点 `(0, 0, 0)`），`AabbPoint` 还内置了 **8 个平面方向常量**，对应包围盒的四边中点与四角：

| 常量 | 归一化偏移 `DVec3` | 对应位置 |
|---|---|---|
| `AabbPoint::LEFT` / `AabbPoint::RIGHT` | `(-1, 0, 0)` / `(+1, 0, 0)` | 左边中点 / 右边中点 |
| `AabbPoint::TOP` / `AabbPoint::BOTTOM` | `(0, +1, 0)` / `(0, -1, 0)` | 上边中点 / 下边中点 |
| `AabbPoint::TOP_LEFT` / `AabbPoint::TOP_RIGHT` | `(-1, +1, 0)` / `(+1, +1, 0)` | 左上角 / 右上角 |
| `AabbPoint::BOTTOM_LEFT` / `AabbPoint::BOTTOM_RIGHT` | `(-1, -1, 0)` / `(+1, -1, 0)` | 左下角 / 右下角 |

三维场景下需要指定前后表面时，可以直接构造 `AabbPoint(dvec3(x, y, z))`（各轴取 `-1.0..=1.0`）。

### 自定义组合 Item 与自定义叶子（纯 CPU `Lower`，零渲染配置）

把多个已有物件拼成一个新语义物件时，只需在 `#[derive(...)]` 里加上 `Lower`——不需要写任何渲染代码，也不用往 `RenderSetup` 注册 `ExtractPlugin`：

```rust
use ranim::{
    anims::{fading::FadeIn, morph::Morph},
    color::palettes::manim,
    items::vitem::{VItem, geometry::{Circle, Line}},
    prelude::*,
};
use ranim_macros::{Alignable, Interpolatable, Opacity};

#[derive(Clone, Lower, Interpolatable, Alignable, Opacity)]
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
            v.shift(DVec3::Y * height);
        });
        let stem = VItem::from(Line::new(
            DVec3::ZERO,
            DVec3::Y * (height - 0.25),
        ));
        Self { head, stem }
    }
}

// LabeledPin 可以直接参与 FadeIn、Morph、Transformed、Billboard，
// 并由内置 VItemPlugin 开箱即用直接渲染：
let mut pin = LabeledPin::new(1.5);
let intro = seq![
    pin.anim_ref(FadeIn),
    pin.anim_mut(Morph::to(LabeledPin::new(2.5))),
];
```

`#[derive(Lower)]` 为 `LabeledPin` 生成的展开逻辑等价于按字段顺序调用 `ctx.with_id(0, |ctx| self.head.lower(ctx))` 和 `ctx.with_id(1, |ctx| self.stem.lower(ctx))`（对枚举还会先用变体索引派生一层 ID）。所以无论把 `LabeledPin` 放进 `Vec`、包上 `Transformed` 还是挂到时间线 `.with_scope(...)` 下，外层变换和样式都会自动透传到 `head` 和 `stem`。

只有当你发明了一种内置渲染管线还不认识的新 GPU 图元时，才给结构体加上 `#[lower(leaf)]`，让它把自己直接作为独立列发进 `EvaluatedFrame`，再配合 `ExtractComponent` 与 `ExtractPlugin` 接入自定义渲染管线：

```rust
#[derive(Clone, Lower)]
#[lower(leaf)]
pub struct PointCloud {
    pub positions: Vec<DVec3>,
}
```

## 4. 规范局部原语 vs 自由点集/网格

Ranim 的内置几何本体按**“数据自身能否闭合承载空间变换”**分为两类：

#pele.diagram(r#"""
flowchart LR
    subgraph C["规范局部原语（Canonical Local Primitives）"]
        C1["Circle / Ellipse / Arc / EllipticArc<br/>Square / Rectangle / RegularPolygon<br/>Sphere / TextItem"]
    end
    subgraph P["自由点集与网格（Point &amp; Mesh Data）"]
        P1["VPath / VItem / Polygon / Line / Parallelogram<br/>Mesh / MeshItem / Surface / TypstItem"]
    end
    C -->|"From / Into 采样展开"| P
    C -->|"外挂位姿 .transformed(G)"| W["Transformed&lt;T, G&gt;"]
    P -->|"外挂位姿 .transformed(G)<br/>或直接 .apply(G) 烘入顶点"| W
"""#)

### 规范局部原语：定位交给 `Transformed`

`Circle`、`Square`、`Rectangle`、`Sphere`、`TextItem` 等参数化形状只保存**以局部原点为基准的固有几何参数**（例如 `Circle { radius }`、`Rectangle { size }`），不存 `center` 或旋转轴字段。

原因很简单——**几何语义闭合**：对一个 `Circle` 做非均匀缩放得到的是椭圆而不是圆；如果强行在 `Circle` 上提供通用变换，要么丢失拉伸，要么只能偷偷换类型。把固有参数留在 `T` 内、把空间位姿外挂在 [`Transformed<T, G>`](./transformed.md) 上，`Circle::new(2.0).transformed(Translation(pos))` 既能对半径做精确插值，又能施加任意平移、旋转乃至仿射拉伸。

因此，裸的规范局部原语不实现 `ApplyTransform`（不能直接调 `.shift(...)` 或 `.rotate_on_z(...)`）。要移动或旋转它们，有两条清晰路径：

1. **外挂变换（推荐，保留原语类型与零拷贝位姿路径）**：
   ```rust
   let mut sq = Square::new(2.0).vstyled().transformed(Rigid::IDENTITY);
   sq.rotate_on_z(0.5).shift(dvec3(2.0, 0.0, 0.0));
   ```
2. **展开为自由点集/网格（需要逐点变形 `Morph` 时）**：
   ```rust
   let mut vitem = VItem::from(Square::new(2.0));
   vitem.rotate_on_z(0.5).shift(dvec3(2.0, 0.0, 0.0));
   ```

### 多部件层级：`hierarchy::Node`

当物件由多层子部件构成（如 SVG 分组或 glTF 3D 模型装配体）时，`ranim_items::hierarchy::Node<I, G>` 把同一套做法推广到树上：节点自身只存 `id` 与局部 `item: Option<I>`，每个子节点的局部到父级位姿统一存在边上的 `Transformed<Node<I, G>, G>` 里。`Node<I, G>` 已内置 `Lower` 实现，可直接进入时间线并由内置插件渲染。详见 [SvgItem 与场景树 Node](../items/vitem/svg.md)。
