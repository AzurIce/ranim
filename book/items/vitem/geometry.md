# 几何原语与锚点

`ranim_items::vitem::geometry` 提供 11 种纯几何平面形状类型与专用语义锚点。所有原语均不携带样式字段，既能直接作为帧输出以默认样式渲染，也能通过 `.vstyled()` 附加样式（支持同类型 `Morph`），或随时通过 `VPath::from(shape)` / `VItem::from(...)` 展开为通用贝塞尔路径。

## 1. 几何原语一览表

按照 [规范局部原语设计](../../understand/item.md)，凡是以原点为中心的参数化形状均不包含世界坐标位置字段，在场景中摆放时统一使用 `.transformed(...)`：

| 类型 | 构造入口 | 几何基准与固有编辑方法 | `ApplyTransform` 直接吸收范围 | 转换链 |
|---|---|---|---|---|
| **`Circle`** | `Circle::new(radius)` | 原点中心，XY 平面；`circle.scale(k)` 缩放固有半径 | 无（用 `Transformed` 定位） | `Circle → Arc / Ellipse / EllipticArc → VItem` |
| **`Arc`** | `Arc::new(angle, radius)` | 原点圆心，从 `(radius, 0, 0)` 逆时针扫过 `angle`；`start()` / `end()` / `scale(k)` | 无（用 `Transformed` 定位） | `Arc → EllipticArc → VItem` |
| **`ArcBetweenPoints`** | `ArcBetweenPoints::new(start, end, angle)` | 局部空间过 `start`、`end` 且张角为 `angle` 的圆弧；`center()` / `scale_at(k, anchor)` | **`Similarity`**（支持 `shift` / `rotate_*` / `scale_uniform`） | `ArcBetweenPoints → VItem` |
| **`Ellipse`** | `Ellipse::new(dvec2(rx, ry))` | 原点中心，X/Y 半轴为 `rx`、`ry` | 无（用 `Transformed` 定位） | `Ellipse → EllipticArc → VItem` |
| **`EllipticArc`** | `EllipticArc::new(start_angle, angle, radius)` | 原点中心，从 `start_angle` 扫过 `angle` 的椭圆弧 | 无（用 `Transformed` 定位） | `EllipticArc → VItem` |
| **`Square`** | `Square::new(size)` | 原点中心，边长 `size`；`sq.scale(k)` 缩放固有边长 | 无（用 `Transformed` 定位） | `Square → Rectangle / RegularPolygon / Parallelogram / Polygon → VItem` |
| **`Rectangle`** | `Rectangle::new(width, height)` | 原点中心；`width()` / `height()`，`rect.scale_axes(dvec2(sx, sy))` 编辑固有宽高 | 无（用 `Transformed` 定位） | `Rectangle → Parallelogram / Polygon → VItem` |
| **`RegularPolygon`** | `RegularPolygon::new(sides, radius)` | 原点中心，外接圆半径 `radius`（`sides >= 3`）；`points()` / `outer_circle()` / `inner_circle()` | 无（用 `Transformed` 定位） | `RegularPolygon → Polygon / VPath / VItem` |
| **`Parallelogram`** | `Parallelogram::new((u, v))`<br/>`from_origin_and_axes(origin, (u, v))` | 顶点依次为 `origin`、`+u`、`+u+v`、`+v`；`vertices()` | **`DAffine3`**（支持任意平移、旋转、非均匀缩放与剪切） | `Parallelogram → Polygon / VItem` |
| **`Polygon`** | `Polygon::new(points)` | 任意顶点数（`>= 3`）闭合多边形；自动按顶点长度补齐对齐（`Alignable`） | **`DAffine3`** | `Polygon → VItem` |
| **`Line`** | `Line::new(start, end)` | 两端点线段，附加两端外延/内缩量 `pub extrude: [f64; 2]`；`invert()` / `points_with_extrude()` | **`DAffine3`**（自动按方向拉伸率同步缩放 `extrude`） | `Line → VItem` |

> [!TIP]
> 全部 11 个矢量原语均已实现 `Alignable` 与 `From<Shape> for VPath` / `VItem`（以及 `From<VStyled<Shape>> for VItem`）。需要修改颜色、透明度、线宽或虚线时，使用 prelude 中的 `.vstyled()`（或 `.with_vstyle(style)`）包装，例如 `Circle::new(1.0).vstyled().with_fill_color(manim::BLUE_C).with_stroke_width(0.04)`；且 `.vstyled()` 与 `.transformed(...)` 的嵌套顺序完全等价。

## 2. 包围盒安全契约与语义锚点（`Aabb`、`Locate<T>` 与 `AabbPoint`）

### 空几何安全契约

动画中随时会出现空几何（如 `VPath::empty()`、空 `Vec` 或 `Create` 的起始帧）。因此 `Aabb::aabb()`、`aabb_size()`、`aabb_center()` 以及 `Locate::locate(&self, target)` 全部返回 `Option`：

- 空几何返回 `None`，不会伪造 `[0, 0, 0]` 污染合并包围盒，也不会 panic；
- 对切片或 `Vec` 求包围盒时，空元素自动跳过；
- `move_anchor_to`、`scale_to` 等高层定位辅助方法遇到空几何时安全地什么都不做（no-op）。

### `AabbPoint` 方向常量

`AabbPoint(DVec3)` 按包围盒半尺寸比例定位点，内置中心与 **8 个平面方向常量**：

| 常量 | 归一化偏移 | 位置 |
|---|---|---|
| `AabbPoint::CENTER` | `(0, 0, 0)` | 包围盒中心 |
| `AabbPoint::LEFT` / `AabbPoint::RIGHT` | `(-1, 0, 0)` / `(+1, 0, 0)` | 左边中点 / 右边中点 |
| `AabbPoint::TOP` / `AabbPoint::BOTTOM` | `(0, +1, 0)` / `(0, -1, 0)` | 上边中点 / 下边中点 |
| `AabbPoint::TOP_LEFT` / `AabbPoint::TOP_RIGHT` | `(-1, +1, 0)` / `(+1, +1, 0)` | 左上角 / 右上角 |
| `AabbPoint::BOTTOM_LEFT` / `AabbPoint::BOTTOM_RIGHT` | `(-1, -1, 0)` / `(+1, -1, 0)` | 左下角 / 右下角 |

### 几何专属锚点

除通用的 `DVec3`、`Centroid` 与 `AabbPoint` 外，`geometry` 模块还提供三类专用锚点：

- **`geometry::anchor::Origin`**：定位圆心或局部基准原点（支持 `Circle`、`Arc`、`ArcBetweenPoints`——返回推导圆心 `center()`、`Ellipse`、`EllipticArc`、`TextItem`）；
- **`geometry::anchor::Focus::{Pos, Neg}`**：定位椭圆或椭圆弧在长半轴正/负方向上的焦点 $plus.minus sqrt(|r_x^2 - r_y^2|)$（对圆与圆弧退化为圆心）；
- **线段比例锚点 `f64`**：`f64` 实现了 `Locate<Line>`，例如 `0.0.locate(&line)` 为起点、`0.5.locate(&line)` 为中点、`1.0.locate(&line)` 为终点。

`Centroid`、`Origin` 与 `Focus` 均已对 `Transformed<T, G>` 实现穿透转发：先在 `inner` 的局部空间算出特征点，再乘上外层位姿变换返回世界坐标：

```rust
use ranim::{
    glam::{DAffine3, dvec2, dvec3},
    items::vitem::geometry::{Ellipse, anchor::Focus},
    prelude::*,
};

let placed = Ellipse::new(dvec2(5.0, 3.0))
    .transformed(DAffine3::from_translation(dvec3(2.0, 0.0, 0.0)));

// 局部正焦点 (4, 0, 0) 经平移后位于 (6, 0, 0)：
assert_eq!(Focus::Pos.locate(&placed), Some(dvec3(6.0, 0.0, 0.0)));
```
