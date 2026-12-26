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
    /// 逐顶点法线；全零或为空时自动回退到 flat shading
    pub vertex_normals: Vec<Vec3>,
    /// 逐顶点纹理坐标（@location(4)，默认 [0, 1]^2）
    pub vertex_uvs: Vec<Vec2>,
}

pub struct RenderMStyle {
    /// 统一（len == 1 栈上内联）或逐顶点颜色
    pub colors: PointVec<Rgba>,
}
```

- **几何、样式、变换三组件解耦**：逻辑层 [`Mesh` / `MeshItem`](../../items/mesh/mesh_item.md)、`Surface`、`Sphere` 与 `MStyled<T>` 在 `Lower` 阶段降级为 `Mesh`、`MStyle`、`WorldTransform` 列，提取到同一 ECS 实体的 `RenderMesh`、`Option<&RenderMStyle>` 与 `Option<&RenderTransform>` 上。对网格做刚体运动或缩放时，使用 `Transformed<..., G>` 可避免在 CPU 上逐帧变换成千上万个顶点；
- **平滑着色与平面着色自动切换**：当 `vertex_normals` 提供了非零法线（如调用了 `Surface::with_smooth_normals()`）时，顶点着色器按 `transform` 的伴随矩阵（cofactor）变换法线做平滑光照；若 `vertex_normals` 全零（默认），片元着色器使用屏幕空间偏导 `dpdx` / `dpdy` 计算面片几何法线，呈现利落的多面体硬边效果（flat shading）。

## 2. 在 `RenderSchedule` 上的挂载链路

#pele.diagram(r#"""
flowchart LR
    EX["Extract<br/>Mesh / MStyle / WorldTransform 列<br/>──► RenderMesh + Option&lt;&amp;RenderMStyle&gt; + Option&lt;&amp;RenderTransform&gt;"] --> PR["Prepare<br/>按 SceneOrder 排序合并顶点与索引<br/>展开 PointVec 写入 MeshItemsBuffer（附 mesh_id）"]
    PR --> DP["ViewPhase::Depth<br/>单次 draw_indexed<br/>不透明面片写共享深度缓冲"]
    DP --> CL["ViewPhase::Color<br/>单次 draw_indexed<br/>光照着色 + 半透明面片写入共享 OIT"]
"""#)

1. **`RenderSchedule::Extract`**：`MeshItemPlugin` 注册 `ExtractPlugin::<Mesh>` 与 `ExtractPlugin::<MStyle>` 两个单组件提取器——`Mesh`、`MeshItem`、`MStyled<T>`、`Surface`、`Sphere`、`Node<MeshItem>` 与 `Transformed<..., G>` 在 `Lower` 阶段统一写入 `Mesh`、`MStyle`、`WorldTransform` 列。
2. **`RenderSchedule::Prepare`（`prepare_mesh_items`）**：查询 `(&SceneOrder, &RenderMesh, Option<&RenderMStyle>, Option<&RenderTransform>)`（缺省样式回退零分配的 `RenderMStyle::default()`），按 `SceneOrder` 升序将所有网格的顶点、通过 `PointVec::write_to_vec` 展开后的颜色、法线、重映射后的全局三角形索引合并进 `MeshItemsBuffer`，并为每个顶点记录所属 `mesh_id`（索引对应的 `transform` 矩阵与 `scene_order` 深度偏置）。
3. **`ViewPhase::Depth` & `ViewPhase::Color`**：分别以 `mesh::depth` 和 `mesh::color` 计时域发起单次合批 `draw_indexed(0..total_indices, 0, 0..1)`。因为所有插件的 `Depth` 均先于 `Color` 执行，三维球体能够准确遮挡后方的矢量文字，半透明布料曲面也能与半透明矢量圆盘在 `ViewPhase::Resolve` 中按真实像素深度正确混合。

## 3. 可插拔着色与自定义光照

`MeshItemColorPipeline` 的片元着色通过 WESL 模块 `ranim_items::mesh::shading` 暴露统一入口：

```wgsl
fn shade(surface: MeshSurface) -> vec4<f32>
```

其中 `MeshSurface`（定义于 `ranim_items::mesh::base`）打包了 `world_pos`、`world_normal`、`base_color`、`uv` 与 `mesh_id`。当渲染世界中安装了 `LightingBindings` Resource 时，`MeshItemColorPipeline` 会自动将其绑定到 `@group(1)`（替代仅含相机的默认绑定组）；因此外部光照插件只需提供 `LightingBindings` 并通过 `ShaderRegistry::register("ranim_items::mesh::shading", ...)` 覆写着色函数，即可为全部 `MeshItem` 替换光照模型（完整范例见 `examples/frosted_wire_glass`）。
