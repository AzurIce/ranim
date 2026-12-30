#import "pele" as pele
# 内置管线剖析：`RenderMesh` 与 `RenderMStyle`

`ranim_items::mesh::MeshItemPlugin` 是三维三角网格的合批渲染插件。与 `VItemPlugin` 共存于同一个渲染 `SubApp` 时，二者通过共享的 `ViewPhase::Depth`、`ViewPhase::Color` 与 `ViewPhase::Resolve` 实现三维网格与矢量图形之间的精确穿插遮挡和半透明混合。

## 1. 平行渲染组件：`RenderMesh` 与 `RenderMStyle`

定义于 `ranim_items::mesh::render`（需开启 items 的 `render` feature）：

```rust
pub struct RenderMesh {
    /// 局部空间顶点坐标
    pub points: Vec<Vec3>,
    /// 三角形顶点索引（每 3 个构成一个面片）
    pub triangle_indices: Vec<u32>,
    /// 逐顶点法线；全零或为空时自动回退到面法线（flat shading）
    pub vertex_normals: Vec<Vec3>,
    /// 逐顶点纹理坐标（@location(4)，为空或不足时补 Vec2::ZERO）
    pub vertex_uvs: Vec<Vec2>,
}

pub struct RenderMStyle {
    /// 统一（len == 1 栈上内联）或逐顶点颜色
    pub colors: PointVec<Rgba>,
    /// 为 true 时忽略顶点法线，强制使用每三角形面法线着色（默认 false）
    pub flat_shading: bool,
}
```

- **几何、样式、变换三组件解耦**：逻辑层 [`Mesh` / `MeshItem`](../../items/mesh/mesh_item.md)、`Surface`、`Sphere` 与 `MStyled<T>` 在 `Lower` 阶段降级为 `Mesh`、`MStyle`、`WorldTransform` 列，提取到同一 ECS 实体的 `RenderMesh`、`Option<&RenderMStyle>` 与 `Option<&RenderTransform>` 上。对网格做刚体运动或缩放时，使用 `Transformed<..., G>` 可避免在 CPU 上逐帧变换成千上万个顶点；
- **平滑着色与硬边平面着色切换**：着色器 `ranim_items::mesh::base::resolve_normal` 综合几何顶点法线与样式开关两层信息决定最终法线：
  - 当样式显式开启 `flat_shading: true`（由 `prepare_mesh_items` 编码进 `MeshMeta::flags` 的 `MESH_FLAG_FLAT_SHADING` 位），或者网格未提供有效顶点法线（`vertex_normals` 为空或全零）时，片元着色器使用屏幕空间偏导 `cross(dpdx(world_pos), dpdy(world_pos))` 计算三角形几何面法线，呈现利落的多面体硬边效果；
  - 当 `flat_shading` 为 `false` 且几何带有非零 `vertex_normals`（例如默认自带解析平滑法线的 `Sphere`，或调用了 `with_smooth_normals()` 的网格）时，顶点着色器按 `transform` 线性部分的逆转置（伴随矩阵）变换顶点法线，并在片元中插值归一化，得到平滑高光过渡。

## 2. 在 `RenderSchedule` 上的挂载链路

#pele.diagram(r#"""
flowchart LR
    EX["Extract<br/>Mesh / MStyle / WorldTransform 列<br/>（含 PostExtract 的 Billboard 矩阵覆写）"] --> PR["Prepare<br/>按 SceneOrder 排序合并顶点与索引<br/>展开 PointVec 并写入 MeshMeta（order + flat_shading 标志）"]
    PR --> DP["ViewPhase::Depth<br/>单次 draw_indexed<br/>不透明面片写共享深度缓冲"]
    DP --> CL["ViewPhase::Color<br/>单次 draw_indexed<br/>光照着色 + 半透明面片写入共享 OIT"]
"""#)

1. **`RenderSchedule::Extract`**：`MeshItemPlugin` 注册 `ExtractPlugin::<Mesh>` 与 `ExtractPlugin::<MStyle>` 两个单组件提取器——`Mesh`、`MeshItem`、`MStyled<T>`、`Surface`、`Sphere`、`Node<MeshItem>` 与 `Transformed<..., G>` 在 `Lower` 阶段统一写入 `Mesh`、`MStyle`、`WorldTransform` 列。
2. **`RenderSchedule::Prepare`（`prepare_mesh_items`）**：查询 `(&SceneOrder, &RenderMesh, Option<&RenderMStyle>, Option<&RenderTransform>)`（缺省样式回退零分配的 `RenderMStyle::default()`），按 `SceneOrder` 升序将所有网格的顶点、展开后的逐顶点颜色、法线、UV 以及重映射后的全局三角形索引合并进 `MeshItemsBuffer`，并为每个实例写入 `transform` 与 `MeshMeta { order, flags }`（其中 `flags` 第 0 位编码 `MESH_FLAG_FLAT_SHADING`）。
3. **`ViewPhase::Depth` & `ViewPhase::Color`**：分别以 `mesh::depth` 和 `mesh::color` 计时域发起单次合批 `draw_indexed(0..total_indices, 0, 0..1)`。因为所有插件的 `Depth` 均先于 `Color` 执行，三维球体能够准确遮挡后方的矢量文字，半透明布料曲面也能与半透明矢量圆盘在 `ViewPhase::Resolve` 中按真实像素深度正确混合。

## 3. 可插拔着色与自定义光照

`MeshItemColorPipeline` 的片元着色通过 WESL 模块 `ranim_items::mesh::shading` 暴露统一入口：

```wgsl
fn shade(surface: MeshSurface) -> vec4<f32>
```

其中 `MeshSurface`（定义于 `ranim_items::mesh::base`）打包了 `world_pos`、`world_normal`（已经由 `resolve_normal` 按 `flat_shading` 与顶点法线结算完毕）、`base_color`、`uv` 与 `mesh_id`。当渲染世界中安装了 `LightingBindings` Resource 时，`MeshItemColorPipeline` 会自动将其绑定到 `@group(1)`（替代仅含相机的默认绑定组）；因此外部光照插件只需提供 `LightingBindings` 并通过 `ShaderRegistry::register("ranim_items::mesh::shading", ...)` 覆写着色函数，即可为全部 `MeshItem` 替换光照模型（完整范例见 `examples/frosted_wire_glass`）。
