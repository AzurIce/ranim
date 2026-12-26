# MeshItem 网格族

`ranim_items::mesh` 模块提供真正的三维三角网格物件。与平面投影的 `VItem` 不同，网格物件拥有完整的三维拓扑、统一或逐顶点颜色（`MStyle`）与逐顶点光照法线，并在渲染阶段与矢量物件共享深度缓冲与 OIT 半透明合成（渲染架构见 [内置管线剖析：`RenderMesh` 与 `RenderMStyle`](../../understand/render/mesh_item.md)）。

## 家族成员与选用建议

- **[`MeshItem`（`Mesh` + `MStyled<T>`）](./mesh_item.md)** —— 纯几何网格 `Mesh` 与可组合样式 `MStyle` / `MStyled<T>`（别名 `MeshItem = MStyled<Mesh>`）。需要构建自定义多面体，或在两个不同拓扑的三维网格之间做 `Morph` 变形（如圆盘变成环面）时使用它。
- **[`Surface` 参数曲面](./surface.md)** —— 在二维参数域 `(u, v)` 上均匀采样函数 `Fn(f64, f64) -> DVec3` 生成规则网格，内置按高度色谱上色（`with_fill_by_z`）与顶角加权平滑法线计算（`with_smooth_normals`）。
- **[`Sphere` 球体](./sphere.md)** —— 原点中心的规范局部球体原语，可一键转为 `Surface` 或 `MeshItem`。
- **[glTF 场景导入](./gltf.md)**（需 `gltf` feature）—— 导入 `.glb` / `.gltf` 三维模型文件为可按节点名或索引寻址的 `Node<MeshItem>` 场景树。

## 着色模式速记

- **硬边多面体（Flat Shading）**：保持默认的零法线（`vertex_normals` 全零），片元着色器自动通过屏幕偏导计算每个三角形面片的几何法线，棱角分明；
- **光滑曲面（Smooth Shading）**：对 `Surface` 调用 `.with_smooth_normals()`（或对任意网格调用 `compute_smooth_normals(&points, &indices)` 赋给 `vertex_normals`），获得连续平滑的高光过渡。
