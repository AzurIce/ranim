# 内置物件（`ranim-items`）

`ranim-items` 提供编写动画时直接使用的内置物件与修饰器（默认随 `ranim` 的 `items` feature 启用，重导出在 `ranim::items`）。

与渲染世界的 GPU 组件不同，内置逻辑物件统一使用双精度 **`f64`（`DVec3` / `DAffine3`）** 描述几何，并实现了对应的动画能力 Trait，可直接通过 `anim` / `anim_ref` / `anim_mut` 绑定到 [内置动画配方](../anims.md)。所有内置物件、容器（`Vec`、元组、`Node`）与修饰器（`Transformed`、`VStyled`、`MStyled`、`Billboard`）均通过 `Lower` 自动拍平，由默认的 `RanimItemsPlugin`（及渲染底座自带的 `WorldTransform` / `ClearColorPlugin`）开箱即用渲染。

## 模块组成与能力矩阵

| 物件 / 修饰器 | 模块路径 | 几何空间与变换吸收（`ApplyTransform`） | 原生支持的常用配方 / 用法 | 默认渲染覆盖 |
|---|---|---|---|---|
| **[`CameraFrame`](./camera.md)** | `items::camera`（prelude） | 视图/投影参数（吸收 `DAffine3`） | `Morph`、`Orbit`、外挂 `Transformed` / `.with_scope(...)` | `CameraFramePlugin` 自动覆盖 |
| **[`Billboard<T>`](./modifiers.md)** | `items::billboard`（prelude） | 朝向相机修饰器（`ViewPlane` / `Spherical` / `Cylindrical`），切分内外变换 | `.billboard()` / `.billboard_with(mode)`、时间线 `.with_scope(mode)` | `BillboardPlugin` 自动覆盖 |
| **[`ClearColor`](./modifiers.md)** | `core::color`（prelude） | 全局帧背景清屏色（按 `SceneOrder` alpha-over 合成） | `.show()`、`Morph`、`FadeIn` / `FadeOut`、`ClearColor::TRANSPARENT` | `ClearColorPlugin` 自动覆盖 |
| **[`VItem`](./vitem/vitem.md)** | `items::vitem` | `VStyled<VPath>` 二次贝塞尔路径（吸收 `DAffine3`），支持虚线与像素线宽 | `Fade*`、`Morph`、`Create`/`UnCreate`、`Write`/`Unwrite`、`Rotate` | `VItemPlugin` 自动覆盖 |
| **[几何原语](./vitem/geometry.md)** | `items::vitem::geometry` | 规范局部原语用 `Transformed` 定位；`Polygon`/`Line`/`Parallelogram` 吸收 `DAffine3`，`ArcBetweenPoints` 吸收 `Similarity` | 全部 11 种原语支持参数插值与 `.vstyled()`；`Write`/`Create` 需先转 `VItem` | 全部 11 种原语自动降级到 `VPath` |
| **[`SvgItem` / `Node`](./vitem/svg.md)** | `items::vitem::svg`<br/>`items::hierarchy` | 层级放置树（`SvgItem` 吸收 `DAffine3`；`Node` 包裹 `Transformed` 定位） | 原生支持 `Fade*`、`Create`、`Write` 与 `Morph` | `VItemPlugin` 自动覆盖 |
| **[`TextItem` / `TypstItem`](./vitem/text.md)** | `items::vitem::{text, typst}`<br/>（需 `typst` feature） | `TextItem` 为规范局部原语；`TypstItem` 吸收 `DAffine3` | 两者均原生支持 `Fade*`、`Create`、`Write` 与 **`Morph`**（`TypstItem` 支持 `<label>` 优先配对） | `VItemPlugin` 自动覆盖 |
| **[`MeshItem`](./mesh/mesh_item.md)** | `items::mesh` | `MStyled<Mesh>` 三维三角网格（吸收 `DAffine3` 并逆转置更新法线），支持 `flat_shading` | `Fade*`、`Morph`、`Rotate` | `MeshItemPlugin` 自动覆盖 |
| **[`Surface`](./mesh/surface.md) / [`Sphere`](./mesh/sphere.md)** | `items::mesh` | `Surface` 吸收 `DAffine3`；`Sphere` 为规范局部原语（默认解析平滑法线） | 支持 `.mstyled()`、参数插值与 `Fade*`（拓扑变形转 `MeshItem` 后 `Morph`） | `MeshItemPlugin` 自动覆盖 |
| **[`GltfTree`](./mesh/gltf.md)** | `items::mesh::gltf`<br/>（需 `gltf` feature） | `Node<MeshItem>` 层级网格树（自动 Y-up 转 Z-up） | 整树或单节点 `Transformed` 位姿插值、`.with_scope(...)`、`Fade*`、`Morph` | `MeshItemPlugin` 自动覆盖（零注册） |

## 调试辅助：`VisualizeAabbItem<T>`

`ranim_items::debug::VisualizeAabbItem<T>(pub T)` 可包裹任意实现了 `Aabb + Lower` 的物件：降级时除了正常展开内部物件外，还会自动根据 `aabb()` 追加一个黄色线框矩形（空几何时安全跳过），无需任何 `RenderSetup` 注册即可在画面中直观查看包围盒边界（示例见仓库 `examples/aabb`）。
