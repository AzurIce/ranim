# `MeshItem`（`Mesh` + `MStyled<T>`）

网格族与矢量族对称地将纯几何与样式拆分为 `Mesh`、`MStyle`、`MStyled<T>`，并保留 `pub type MeshItem = MStyled<Mesh>` 作为便捷别名。`Mesh` 中的顶点、法线、UV 以及 `MStyle::colors` 均使用 `PointVec<T>(SmallVec<[T; 1]>)`（统一纯色 `len == 1` 栈上内联零堆分配，逐顶点色自动按顶点数对齐/展开），支持不同顶点数网格之间的自动对齐（`Alignable`）与插值（`Interpolatable`）：

```rust
pub struct Mesh {
    /// 局部空间顶点坐标
    pub points: PointVec<DVec3>,
    /// 三角形索引（每 3 个下标构成一个面片）
    pub triangle_indices: Vec<u32>,
    /// 逐顶点平滑法线；全零时自动回退为面法线（flat shading）
    pub vertex_normals: PointVec<DVec3>,
    /// 逐顶点纹理坐标（[0, 1] x [0, 1] 约定；Surface 与 glTF 导入会自动填充）
    pub vertex_uvs: PointVec<DVec2>,
}

pub struct MStyle {
    /// 统一（len == 1 内联）或逐顶点 RGBA 颜色
    pub colors: PointVec<Rgba>,
    /// 为 true 时忽略顶点法线，强制使用每三角形面法线着色（默认 false）
    pub flat_shading: bool,
}

pub struct MStyled<T> {
    pub inner: T,
    pub style: MStyle,
}

pub type MeshItem = MStyled<Mesh>;
```

`MStyle` 与 `MStyled<T>` 提供链式样式方法：`.with_color(...)` / `.with_fill_color(...)`、`.with_vertex_colors(...)`、`.with_opacity(...)` / `.with_fill_opacity(...)` 以及 `.with_flat_shading(bool)` / `.set_flat_shading(bool)`。

## 1. 构造与网格辅助函数

```rust
use ranim::{
    color::palettes::manim,
    glam::dvec3,
    items::mesh::{MeshItem, compute_smooth_normals, generate_grid_indices},
    prelude::*,
};

// 1. 直接由顶点与三角形索引构造四面体（默认零法线 → 硬边 flat shading）
let tetra = MeshItem::from_indexed_vertices(
    vec![
        dvec3(1.0, 1.0, 1.0),
        dvec3(1.0, -1.0, -1.0),
        dvec3(-1.0, 1.0, -1.0),
        dvec3(-1.0, -1.0, 1.0),
    ],
    vec![0, 1, 2, 0, 3, 1, 0, 2, 3, 1, 3, 2],
)
.with_color(manim::BLUE_C);
```

模块还公开了两个构建自定义网格的底层工具函数：
- `generate_grid_indices(nu, nv) -> Vec<u32>`：为行主序排列的 `nu × nv` 网格顶点生成 `6 * (nu - 1) * (nv - 1)` 个三角形索引；
- `compute_smooth_normals(&points, &triangle_indices) -> Vec<DVec3>`：计算按面片顶角权重累加并归一化的逐顶点平滑法线（自动跳过退化零面积三角形）。

## 2. 外挂位姿 vs 烘入变换与变形

`MeshItem` 自身不嵌变换矩阵，提供两种明确的空间操作方式：

1. **刚体运动与缩放：优先使用 `Transformed<MeshItem, G>` 或时间线 `.with_scope(...)`**
   移动或旋转高分辨率网格时，用 `tetra.transformed(Rigid::IDENTITY)` 外挂位姿（或在时间线外层加 `.with_scope(scope::rotate(...))`）——动画求值期间不拷贝、不改写数万个顶点，`Lower` 自动把位姿写入 `WorldTransform` 列，由默认 `MeshItemPlugin` 直接在 GPU 顶点阶段乘模型矩阵，无需任何额外 `RenderSetup`。
2. **原地烘入仿射变换或跨拓扑 `Morph`**：
   `MeshItem` 实现了 `ApplyTransform<G>`（`G: Into<DAffine3>`），直接调用 `.shift(...)` / `.rotate_on_axis(...)` / `.scale(...)` 会原地变换所有顶点，并自动按线性部分的**逆转置矩阵**重算法线向量。
   当对两个 `MeshItem` 执行 `Morph` 时，`PointVec` 会先将顶点、颜色与法线补齐到相同长度做线性插值，而离散的 `triangle_indices` 在进度 `t = 0.5` 处从源拓扑切换到目标拓扑（参考 `examples/mesh_morph`）。
