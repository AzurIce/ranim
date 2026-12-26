# 几何原语与锚点

`ranim_items::vitem::geometry` 提供 10 种常用平面几何类型与专用语义锚点。所有类型字段公开、开销极小，既能直接作为帧输出交由默认 `VItemPlugin` 渲染，也能随时通过 `VItem::from(shape)` 展开为通用贝塞尔路径。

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
| **`RegularPolygon`** | `RegularPolygon::new(sides, radius)` | 原点中心，外接圆半径 `radius`（`sides >= 3`）；`points()` / `outer_circle()` / `inner_circle()` | 无（用 `Transformed` 定位） | `RegularPolygon → Polygon`（再 `→ VItem`） |
| **`Parallelogram`** | `Parallelogram::new((u, v))`<br/>`from_origin_and_axes(origin, (u, v))` | 顶点依次为 `origin`、`+u`、`+u+v`、`+v`；`vertices()` | **`DAffine3`**（支持任意平移、旋转、非均匀缩放与剪切） | `Parallelogram → Polygon / VItem` |
| **`Polygon`** | `Polygon::new(points)` | 任意顶点数（`>= 3`）闭合多边形；自动按顶点长度补齐对齐（`Alignable`） | **`DAffine3`** | `Polygon → VItem` |
| **`Line`** | `Line::new(start, end)` | 两端点线段，附加两端外延/内缩量 `pub extrude: [f64; 2]`；`invert()` / `points_with_extrude()` | **`DAffine3`**（自动按方向拉伸率同步缩放 `extrude`） | `Line → VItem` |

> [!TIP]
> 除 `Arc`、`ArcBetweenPoints`、`EllipticArc`、`Line` 这四类纯线条原语只实现 `StrokeColor` 外，其余闭合形状均同时实现 `FillColor` 与 `StrokeColor`（因而可直接调用 `.set_color(...)` 同时设置描边与填充色；注意闭合原语默认 `fill_rgba` 为透明，需要填充时调用 `.set_fill_color(color)` 或 `.set_fill_opacity(alpha)`）。

## 2. 语义锚点（`Locate<T>`）

除了全通用的三维点 `DVec3`、质心 `Centroid` 与包围盒相对锚点 `AabbPoint(dvec3(x, y, z))`（如 `AabbPoint::CENTER`、`AabbPoint(DVec3::X)` 表示包围盒右边缘中点）外，`geometry` 模块还提供了三类几何专属锚点：

- **`geometry::anchor::Origin`**：定位圆心或局部基准原点（支持 `Circle`、`Arc`、`ArcBetweenPoints`——返回推导圆心 `center()`、`Ellipse`、`EllipticArc`、`TextItem`）；
- **`geometry::anchor::Focus::{Pos, Neg}`**：定位椭圆或椭圆弧在长半轴正/负方向上的焦点 $plus.minus sqrt(|r_x^2 - r_y^2|)$（对圆与圆弧退化为圆心）；
- **线段比例锚点 `f64`**：`f64` 实现了 `Locate<Line>`，例如 `0.0.locate(&line)` 为起点、`0.5.locate(&line)` 为中点、`1.0.locate(&line)` 为终点。

其中 `Centroid`、`Origin` 与 `Focus` 均已对 `Transformed<T, G>` 实现穿透转发：先在 `inner` 的局部空间算出特征点，再乘上外层位姿变换返回世界坐标：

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
