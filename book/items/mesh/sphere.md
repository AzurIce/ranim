# `Sphere` 球体

`ranim_items::mesh::Sphere` 是球心固定在局部原点 `(0, 0, 0)` 的规范局部球体原语：

```rust
use ranim::{
    color::palettes::manim,
    glam::dvec3,
    items::mesh::{MeshItem, Sphere, Surface},
    prelude::*,
};

// 默认分辨率 (101, 51)，通过 .mstyled() 附加颜色、.transformed(...) 放置球心位置：
let ball = Sphere::new(0.8)
    .with_resolution((48, 24))
    .mstyled()
    .with_color(manim::RED_C)
    .transformed(Translation(dvec3(2.0, 0.0, 0.5)));
```

## 构造、平滑法线与转换

- **构造器**：`Sphere::new(radius)` 或单位球 `Sphere::unit()`（等价于 `Sphere::new(1.0)`）。球面按经度 `u ∈ [0, 2π]`、极角 `v ∈ [0, π]` 参数化（公开了 `Sphere::points_uv_func(u, v, r)` 与 `normals_uv_func(u, v)`）。
- **开启光滑着色**：`From<Sphere> for Surface` 默认生成零法线（多面体经纬格外观）；若需要光滑球面高光，先转为 `Surface` 调用 `.with_smooth_normals()`：
  ```rust
  let smooth_ball = Surface::from(Sphere::new(1.0))
      .with_smooth_normals()
      .mstyled()
      .with_color(manim::BLUE_C);
  ```
- **渲染配置**：裸 `Sphere` 与 `Surface` 均已包含在默认的 `MeshItemPlugin` 中；若像上例那样直接将 `Transformed<Sphere, Translation>` 作为帧输出，需在 `RenderSetup` 中注册 `ExtractPlugin::<Transformed<Sphere, Translation>>::default()`（或先转为 `MeshItem` 烘入位移）。
