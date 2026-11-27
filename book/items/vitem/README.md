# VItem 矢量族

`ranim_items::vitem` 模块提供所有基于二维轮廓与二次贝塞尔路径的矢量物件。

虽然矢量图形本质上是平面路径，但它们的控制点与外挂变换都位于完整的三维空间中，可以任意摆放、倾斜或与三维网格穿插遮挡（渲染原理见 [内置管线剖析：RenderVItem](../../understand/render/vitem.md)）。

## 家族成员与选用建议

- **[`VItem`](./vitem.md)** —— 通用二次贝塞尔矢量路径，支持逐段颜色/线宽、部分截取（`Create` / `Write`）与异构形状自动对齐（`Morph`）。当你需要把圆变成正方形，或使用手写描边动画时，统一通过 `VItem::from(...)` 转为 `VItem`。
- **[几何原语与锚点](./geometry.md)** —— `Circle`、`Arc`、`ArcBetweenPoints`、`Ellipse`、`EllipticArc`、`Square`、`Rectangle`、`RegularPolygon`、`Parallelogram`、`Line`。语义清晰、构造轻量；如果动画只涉及同类型参数变化（如圆半径缩放）、淡入淡出或刚体位姿移动（包裹 `Transformed`），直接保留原语类型即可，无需提前转为 `VItem`。
- **[`SvgItem` 与场景树 `Node`](./svg.md)** —— 解析 SVG 字符串生成保留 `<g>` 层级与元素 ID 的矢量放置树，支持 $O(1)$ 整树移动旋转与按 ID 局部改色。
- **[文字与公式物件](./text.md)**（需 `typst` feature）—— 单行字体排版 `TextItem` 与完整数学公式/代码高亮排版 `TypstText`（内置字符级 diff 对齐，可直接做公式推导 `Morph`）。
