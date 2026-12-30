# `Surface` 参数曲面

`ranim_items::mesh::Surface` 通过在二维矩形参数域 `[u_min, u_max] × [v_min, v_max]` 上按 `(nu, nv)` 分辨率均匀采样参数方程 $(u, v) mapsto (x, y, z)$ 生成三维曲面网格：

```rust
use ranim::{
    color::palettes::manim,
    glam::dvec3,
    items::mesh::Surface,
    prelude::*,
};

let wave_surface = Surface::from_uv_func(
    |u, v| dvec3(u, v, 0.5 * (u * 2.0).sin() * (v * 2.0).cos()),
    (-3.0, 3.0), // u 范围
    (-3.0, 3.0), // v 范围
    (64, 64),    // 网格采样数 (nu, nv)，均需 >= 2
)
.with_fill_by_z(&[
    (manim::BLUE_D, -0.5),
    (manim::TEAL_C, 0.0),
    (manim::YELLOW_C, 0.5),
])
.with_smooth_normals();
```

## 核心特性与方法

- **局部坐标保持原样**：`vertices` 按行主序存储（下标 `i * nv + j` 对应第 `i` 个 `u` 采样与第 `j` 个 `v` 采样），不会对采样结果做隐式的自动居中。若要在场景中整体摆放曲面，使用 `wave_surface.transformed(Translation(...))` 外挂位姿。
- **着色与法线控制**：
  - `with_fill_by_z(&[(color, z_val), ...]) -> MStyled<Surface>`：根据每个顶点的 `z` 坐标在按升序排列的色阶表之间线性插值着色并包裹为 `MStyled<Surface>`（非常适合地形与函数图像，见 `examples/perlin_terrain`）；
  - `with_vertex_colors(colors) -> MStyled<Surface>` 或 `.mstyled().with_color(color)`：逐顶点自定义或统一纯色；
  - `with_smooth_normals()` / `update_smooth_normals(&mut self)`：计算平滑法线（`MStyled<Surface>` 同样支持链式 `.with_smooth_normals()`；若在自定义求值器中动态修改了 `surface.vertices`，调用 `update_smooth_normals()` 即可刷新光照法线，见 `examples/cloth_wrap`）；需要临时切换为多面体硬边效果时，可在 `MStyled<Surface>` 上设置 `.with_flat_shading(true)`。
- **降级与转换**：裸 `Surface` 与 `MStyled<Surface>` 在 `Lower` 阶段自动降级为 `Mesh` / `MStyle` 列，由默认 `MeshItemPlugin` 直接渲染；若要与其他非参数网格做不同分辨率的 `Morph` 变形，通过 `MeshItem::from(surface)` 转为通用 `MeshItem`。
