# VItem 矢量族

`ranim_items::vitem` 模块提供所有基于二维轮廓与二次贝塞尔路径的矢量物件。

虽然矢量图形本质上是平面路径，但它们的控制点与外挂变换都位于完整的三维空间中，可以任意摆放、倾斜、搭配 [`Billboard`](../modifiers.md) 始终朝向相机，或与三维网格穿插遮挡（渲染原理见 [内置管线剖析：`RenderVPath` 与 `RenderVStyle`](../../understand/render/vitem.md)）。

## 家族成员与选用建议

- **[`VItem`（`VPath` + `VStyled<T>`）](./vitem.md)** —— 纯几何路径 `VPath` 与可组合样式 `VStyle` / `VStyled<T>`，别名 `VItem = VStyled<VPath>` 支持逐段颜色/线宽、屏幕像素线宽、GPU 虚线描边（`StrokeDash`）、部分截取（`Create` / `Write`）与异构形状自动对齐（`Morph`）。当你需要把圆变成正方形，或使用手写描边动画时，通过 `VItem::from(...)` 转为 `VItem`。
- **[几何原语与锚点](./geometry.md)** —— `Circle`、`Arc`、`ArcBetweenPoints`、`Ellipse`、`EllipticArc`、`Square`、`Rectangle`、`RegularPolygon`、`Parallelogram`、`Polygon`、`Line` 共 11 种纯几何原语。语义清晰、构造轻量；搭配 `.vstyled()` 附加样式、搭配 `.transformed(...)` 附加位姿即可直接渲染并支持同类型参数 `Morph`，无需提前展开为 `VItem`。
- **[`SvgItem` 与场景树 `Node`](./svg.md)** —— 解析 SVG 字符串生成保留 `<g>` 层级与元素 ID 的矢量放置树，支持 $O(1)$ 整树移动旋转与按 ID 局部改色。
- **[文字与公式物件](./text.md)**（需 `typst` feature）—— 纯文本单字体原语 `TextItem` 与通用富排版/数学公式/代码块物件 `TypstItem`（基于纯内存 `ranim-typst`，支持物理 `pt` 尺度、`<label>` 局部切片与标签优先 `Morph`）。
