# MeshItem 网格族

`ranim_items::mesh` 模块提供真正的三维三角网格物件。与平面投影的 `VItem` 不同，网格物件拥有完整的三维拓扑、统一或逐顶点颜色（`MStyle`）与逐顶点光照法线，并在渲染阶段与矢量物件共享深度缓冲与 OIT 半透明合成（渲染架构见 [内置管线剖析：`RenderMesh` 与 `RenderMStyle`](../../understand/render/mesh_item.md)）。

## 家族成员与选用建议

- **[`MeshItem`（`Mesh` + `MStyled<T>`）](./mesh_item.md)** —— 纯几何网格 `Mesh` 与可组合样式 `MStyle` / `MStyled<T>`（别名 `MeshItem = MStyled<Mesh>`）。需要构建自定义多面体，或在两个不同拓扑的三维网格之间做 `Morph` 变形（如圆盘变成环面）时使用它。
- **[`Surface` 参数曲面](./surface.md)** —— 在二维参数域 `(u, v)` 上均匀采样函数 `Fn(f64, f64) -> DVec3` 生成规则网格，内置按高度色谱上色（`with_fill_by_z`）与顶角加权平滑法线计算（`with_smooth_normals`）。
- **[`Sphere` 球体](./sphere.md)** —— 原点中心的规范局部球体原语，默认带解析平滑法线，可一键转为 `Surface` 或 `MeshItem`。
- **[glTF 场景导入](./gltf.md)**（需 `gltf` feature）—— 导入 `.glb` / `.gltf` 三维模型文件为可按节点名或索引寻址的 `Node<MeshItem>` 场景树。

## 着色模式速记

网格着色由**几何顶点法线**与**样式开关 `MStyle::flat_shading`** 共同决定：

- **光滑曲面（Smooth Shading）**：`flat_shading` 为 `false`（默认）且网格提供非零 `vertex_normals`（如默认带解析平滑法线的 `Sphere`，或调用了 `.with_smooth_normals()` / `compute_smooth_normals` 的 `Surface` 与 `MeshItem`），顶点法线插值后产生连续平滑高光；
- **全零法线自动回退（Flat Shading）**：当网格未填充顶点法线（`vertex_normals` 为空或全零）时，片元着色器自动按屏幕偏导计算每个三角形面片的几何法线，呈现棱角分明的硬边效果；
- **样式级强制硬边（`MStyle::flat_shading = true`）**：对任何已含平滑法线的网格（如 `Sphere` 或平滑 `Surface`）调用 `.with_flat_shading(true)`，可在不破坏顶点法线数据的前提下强制忽略顶点法线、改用面法线着色，且支持直接在时间线 `.with_scope(MStyle::default().with_flat_shading(true))` 上切换。
