# `VItem`（`VPath` + `VStyled<T>`）

矢量族将纯几何路径与样式解耦：`VPath` 仅存二次贝塞尔点列，`VStyle` 持有样式并作为 `LowerScope` 修改器由 `VStyled<T>` 附加到任意原语、路径或容器上。`ranim_items::vitem::VItem` 是 `VStyled<VPath>` 的类型别名，任何几何原语或 `VStyled<Shape>` 都可以通过 `VItem::from(...)` 转换为它：

```rust
pub struct VPath {
    pub vpoints: VPointVec, // 二次贝塞尔控制点列
}

pub struct VStyle {
    pub normal: Option<DVec3>,               // 局部投影平面法向；None 时渲染期自动推导
    pub fill_rule: FillRule,                 // NonZero（默认）/ EvenOdd
    pub stroke_width_unit: StrokeWidthUnit,  // World（默认）/ Pixels
    pub stroke_dash: Option<StrokeDash>,     // 可选的 GPU 虚线描边模式（不影响填充）
    pub stroke_widths: PointVec<Width>,      // SmallVec<[Width; 1]>：单值栈上内联，多值逐锚点
    pub stroke_rgbas: PointVec<Rgba>,        // SmallVec<[Rgba; 1]>
    pub fill_rgbas: PointVec<Rgba>,          // SmallVec<[Rgba; 1]>
}

pub struct VStyled<T> {
    pub inner: T,
    pub style: VStyle,
}

pub type VItem = VStyled<VPath>;
```

`VStyled<T>` 与 `Transformed<T, G>` 一致，**不实现 `Deref` / `DerefMut`**——通过 `.inner` / `.style` 显式访问内部几何与样式，并可对任意 `T` 调用 `.vstyled()` / `.with_vstyle(style)` 进行包裹（容器级包裹会自动把 `VStyle` 透传到全部子叶，内层 `VStyled` 整块覆盖外层并在兄弟分支恢复）。

## 1. 二次贝塞尔点列与 `PathBuilder`

`vpoints` 按 **`[anchor₀, handle₀, anchor₁, handle₁, anchor₂, ...]`** 交替排列：每三个连续点 `(aᵢ, hᵢ, aᵢ₊₁)` 定义一段二次贝塞尔曲线（直线段的 `handle` 取两端点中点；子路径断开处通过连续重复两个相同的 anchor 点标记）。

除了用 `VItem::from_vpoints(vec![...])` 直接传入点列外，手写复杂路径推荐使用 `ranim::core::utils::bezier::PathBuilder`（三次贝塞尔会自动细分拟合成二次贝塞尔段）：

```rust
use ranim::{
    color::palettes::manim,
    core::utils::bezier::PathBuilder,
    glam::dvec3,
    items::vitem::VItem,
    prelude::*,
};

let mut builder = PathBuilder::new();
builder
    .move_to(dvec3(-2.0, -1.0, 0.0))
    .line_to(dvec3(2.0, -1.0, 0.0))
    .quad_to(dvec3(2.0, 1.5, 0.0), dvec3(0.0, 1.5, 0.0))
    .close_path();

let shape = VItem::from_vpoints(builder.vpoints().to_vec()).with(|v| {
    v.set_stroke_color(manim::YELLOW_C)
        .set_stroke_width(0.03)
        .set_fill_color(manim::BLUE_C.with_alpha(0.4));
});
```

样式通道（`stroke_widths`、`stroke_rgbas`、`fill_rgbas`）底层均为 `PointVec<T>(SmallVec<[T; 1]>)`：单一颜色或线宽（`len == 1`，默认描边宽度 `DEFAULT_STROKE_WIDTH = 0.02`、白色描边、透明填充）直接栈上内联零堆分配；需要渐变色或可变线宽时再存入多元素逐锚点数组，渲染时自动按段数（`vpoints.len().div_ceil(2)`）展开。

常用固有方法：
- `vpoints()` / `vpoints_mut()`：借用底层 `VPointVec`；
- `close()`：若首尾未闭合，追加直线段闭合路径；
- `put_start_and_end_on(start, end)`：通过旋转与缩放将路径首尾精确对齐到给定的两个三维点；
- `with_normal(n)` / `set_normal(n)`：显式覆盖局部投影平面法向；
- `shrink()`：将所有控制点坍缩到包围盒中心。

## 2. 虚线描边、像素线宽与填充规则

### GPU 虚线描边（`StrokeDash` 与 `DashCap`）

`VStyle` 与 `VStyled<T>` 支持直接在 GPU 着色器中渲染解析虚线，不会拆分几何点列，也不影响闭合填充：

```rust
use ranim::{
    color::palettes::manim,
    items::vitem::geometry::Circle,
    prelude::*,
};

// 1. 常规虚线（世界坐标单位）与圆角端帽
let dashed = Circle::new(1.5)
    .vstyled()
    .with_stroke_color(manim::YELLOW_C)
    .with_stroke_width(0.04)
    .with_stroke_dash(StrokeDash::new(0.25, 0.15).with_cap(DashCap::Round));

// 2. 点状虚线（dash = 0.0 + DashCap::Round，按 gap 控制圆点中心距）
let dotted = Circle::new(1.0)
    .vstyled()
    .with_stroke_dash(StrokeDash::dotted(0.2).with_offset(0.05));
```

- **构造与修改**：`StrokeDash::new(dash, gap)`、`StrokeDash::dotted(gap)`、`.with_offset(offset)`（支持任意正负相位偏移，便于制作“蚂蚁线”循环流动）、`.with_cap(DashCap::{Butt, Round, Square})`；在 `VStyle` / `VStyled<T>` 上可通过 `.with_stroke_dash(...)` / `.set_stroke_dash(...)`（接受 `StrokeDash` 或 `Option<StrokeDash>`）、`.with_stroke_dash_offset(...)`、`.with_stroke_dash_cap(...)` 链式编辑。
- **平滑实线↔虚线插值**：`Option<StrokeDash>` 在 `None` 与 `Some(...)` 之间插值时，会保持周期不变、让空隙从每个虚线段的中心平滑张开或闭合，因此用 `Morph` 或 `scope::lerp` 在实线与虚线之间过渡不会出现生硬跳变（完整示例见 `examples/dashed_stroke`）。

### 屏幕像素线宽（`StrokeWidthUnit::Pixels`）

默认 `StrokeWidthUnit::World` 将线宽和虚线长度按局部世界坐标解释（镜头拉远线条变细）。需要坐标轴网格、标注引线或 HUD 边框在任意缩放与三维透视角度下保持恒定像素粗细时，切换到像素单位：

```rust
let hairline = Circle::new(2.0)
    .vstyled()
    .with_stroke_width_px(2.0) // 等价于设 StrokeWidthUnit::Pixels + width = 2.0
    .with_stroke_dash(StrokeDash::new(12.0, 6.0)); // 虚线长度同样按屏幕像素解释
```

### 填充规则（`FillRule`）

- **`FillRule::NonZero`**（默认）：非零绕数规则，标准外轮廓与反向内孔按方向决定内外；
- **`FillRule::EvenOdd`**：奇偶规则，射线交叉次数为奇数即判定为内部——适合自交图形（如五角星中心留空）或无需关心内外环绕向的镂空轮廓，通过 `.with_fill_rule(FillRule::EvenOdd)` 切换。

## 3. 平面法向约定

渲染 `VItem` 时要求同一路径的控制点共面。**绝大多数情况下保持默认的 `normal: None` 即可**：
- 为 `None` 时，渲染阶段每次直接从当前帧的控制点推导平面法向，两个不同朝向平面之间的 `Morph` 中间帧法向始终贴合当前点集；
- 仅当所有点共线或重合导致法向存在旋转自由度歧义，或者你有意将非共面 3D 点集投影到特定平面时，才使用 `with_normal(...)` 显式指定。

## 4. 完整的动画与变换能力

`VItem` 实现了矢量动画所需的全套核心 Trait：
- **任意形状变形（`Morph`）**：`VPointVec` 与 `PointVec` 实现了子路径感知的 `Alignable` 与 `Interpolatable`——即使正方形只有 4 段而圆有 8 段，或两端包含不同数量的子路径，构建 `Morph` 时也会自动细分补齐并平滑过渡；
- **描边生长与书写（`Create` / `UnCreate` / `Write` / `Unwrite`）**：实现了 `Partial`、`Empty`、`FillColor`、`StrokeColor`、`StrokeWidth`；
- **仿射空间变换（`ApplyTransform<G>`）**：可直接调用 `.shift(...)`、`.rotate_on_axis(...)`、`.scale(...)`、`.move_to(...)`、`.with_origin(...)` 原地改写控制点，也可使用 `.apply_point_map(...)` / `.apply_complex_map(...)` 做非线性弯曲；若只需刚体位姿移动且不希望重写点数据，包裹 `Transformed<VItem, Rigid>` 或在外层时间线使用 `.with_scope(...)` 即可。
