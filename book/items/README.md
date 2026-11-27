# 内置物件（`ranim-items`）

`ranim-items` 提供编写动画时直接使用的内置物件类型（默认随 `ranim` 的 `items` feature 启用，重导出在 `ranim::items`）。

与渲染世界的 GPU 组件不同，内置逻辑物件统一使用双精度 **`f64`（`DVec3` / `DAffine3`）** 描述几何，并实现了对应的动画能力 Trait，可直接通过 `anim` / `anim_ref` / `anim_mut` 绑定到 [内置动画配方](../anims.md)。

## 模块组成与能力矩阵

| 物件 / 家族 | 模块路径 | 几何空间与变换吸收（`ApplyTransform`） | 原生支持的常用配方 | 默认 `RanimItemsPlugin` 覆盖 |
|---|---|---|---|---|
| **[`CameraFrame`](./camera.md)** | `items::camera` | 视图/投影参数（吸收 `DAffine3`） | `Morph`、`Orbit` | 裸 `CameraFrame` |
| **[`VItem`](./vitem/vitem.md)** | `items::vitem` | 二次贝塞尔路径（吸收 `DAffine3`） | `Fade*`、`Morph`、`Create`/`UnCreate`、`Write`/`Unwrite`、`Rotate` | 裸 `VItem` 与 `Vec<VItem>` |
| **[几何原语](./vitem/geometry.md)** | `items::vitem::geometry` | 规范局部原语用 `Transformed` 定位；`Polygon`/`Line`/`Parallelogram` 吸收 `DAffine3`，`ArcBetweenPoints` 吸收 `Similarity` | 全部实现 `Interpolatable` + `Opacity`（支持 `Fade*`）；同型 `Square`/`Rectangle`/`RegularPolygon`/`Polygon` 支持 `Morph`；`Write`/`Create` 需先转 `VItem` | 全部 10 种裸原语类型 |
| **[`SvgItem` / `Node`](./vitem/svg.md)** | `items::vitem::svg`<br/>`items::hierarchy` | 层级放置树（`SvgItem` 吸收 `DAffine3`；`Node` 包裹 `Transformed` 定位） | `SvgItem` 支持 `Fade*`（需 `Morph`/`Write` 时转 `Vec<VItem>` 或使用 `Node<VItem>` 树） | 裸 `SvgItem`（直接输出 `Node` 需注册 `ExtractPlugin`） |
| **[`TextItem` / `TypstText`](./vitem/text.md)** | `items::vitem::{text, typst}`<br/>（需 `typst` feature） | `TextItem` 为规范局部原语；`TypstText` 吸收 `DAffine3` | `TypstText` 按字符 diff 实现 `Alignable`，原生支持跨公式 **`Morph`** 与 `Fade*` | 裸 `TextItem` 与 `TypstText` |
| **[`MeshItem`](./mesh/mesh_item.md)** | `items::mesh` | 三维三角网格（吸收 `DAffine3` 并逆转置更新法线） | `Fade*`、`Morph`、`Rotate` | 裸 `MeshItem` |
| **[`Surface`](./mesh/surface.md) / [`Sphere`](./mesh/sphere.md)** | `items::mesh` | `Surface` 吸收 `DAffine3`；`Sphere` 为规范局部原语 | 同分辨率 `Surface` / `Sphere` 支持参数级 `Fade*`（拓扑变形转 `MeshItem` 后 `Morph`） | 裸 `Surface` 与 `Sphere` |
| **[`GltfTree`](./mesh/gltf.md)** | `items::mesh::gltf`<br/>（需 `gltf` feature） | `Node<MeshItem>` 层级网格树 | 整树或单节点 `Transformed` 位姿插值、`Fade*`、`Morph` | 需为输出的树类型注册 `ExtractPlugin` |

## 调试辅助：`VisualizeAabbItem<T>`

`ranim_items::debug::VisualizeAabbItem<T>(pub T)` 可包裹任意实现了 `Aabb + Extract` 的物件：提取时除了正常绘制内部物件外，还会自动根据 `aabb()` 追加一个黄色线框矩形，方便在调试排版或锚点时直观查看包围盒边界（需为 `VisualizeAabbItem<T>` 注册 `ExtractPlugin`，示例见仓库 `examples/aabb`）。
