# `Sphere` 球体

`ranim_items::mesh::Sphere` 是球心固定在局部原点 `(0, 0, 0)` 的规范局部球体原语：

```rust
use ranim::{
    color::palettes::manim,
    glam::dvec3,
    items::mesh::Sphere,
    prelude::*,
};

// 默认分辨率 (101, 51)，通过 .mstyled() 附加颜色、.transformed(...) 放置球心位置：
let ball = Sphere::new(0.8)
    .with_resolution((48, 24))
    .mstyled()
    .with_color(manim::RED_C)
    .transformed(Translation(dvec3(2.0, 0.0, 0.5)));
```

## 构造、法线着色与转换

- **构造器**：`Sphere::new(radius)` 或单位球 `Sphere::unit()`（等价于 `Sphere::new(1.0)`）。球面按经度 `u ∈ [0, 2π]`、极角 `v ∈ [0, π]` 参数化（公开了 `Sphere::points_uv_func(u, v, r)` 与 `Sphere::normals_uv_func(u, v)`）。
- **默认解析平滑法线与硬边切换**：`Sphere` 降级为 `Mesh` 或转换为 `Surface` 时，默认直接按球面解析式 `Sphere::normals_uv_func(u, v)` 生成单位向外平滑法线（经度接缝与南北两极均无断层），开箱即呈现光滑球面高光。若刻意需要硬边多面体外观，直接通过样式开关打开 `flat_shading` 即可：
  ```rust
  let faceted_ball = Sphere::new(1.0)
      .with_resolution((16, 10))
      .mstyled()
      .with_color(manim::BLUE_C)
      .with_flat_shading(true);
  ```
- **零配置渲染**：`Sphere`、`MStyled<Sphere>`、`Surface` 以及套在任意 `Transformed<..., G>` 或容器内的球体，都会在 `Lower` 阶段自动降级到 `Mesh`、`MStyle`、`WorldTransform` 列，由默认 `MeshItemPlugin` 直接渲染，无需额外配置 `RenderSetup`。
