# `CameraFrame`

`ranim_items::camera::CameraFrame`（已重导出于 `ranim::prelude::*`）描述场景的观察视角。在 Ranim 中，**相机没有特殊的动画轨道**——它和图形一样是普通的求值输出，通过 `r.play(...)` 放入动画树中驱动运镜。

> [!IMPORTANT]
> **单相机契约**：开启渲染时，每一个渲染帧中必须提取出**恰好一个**活跃的 `CameraFrame`（零个或多个都会触发断言 panic）。确保相机动画的时间区间覆盖整个场景时长（例如 `.with_duration(r.duration_secs())`）。

## 1. 字段与默认 2D 视图

```rust
pub struct CameraFrame {
    pub pos: DVec3,              // 相机世界坐标位置
    pub up: DVec3,               // 上方向单位向量
    pub facing: DVec3,           // 视线朝向单位向量
    pub near: f64,               // 近裁剪面
    pub far: f64,                // 远裁剪面
    pub perspective_blend: f64,  // 平行投影 (0.0) ↔ 透视投影 (1.0) 连续混合系数
    pub frame_height: f64,       // 平行投影模式下的视口世界高度
    pub scale: f64,              // 平行投影模式下的视野缩放倍率
    pub fovy: f64,               // 透视模式下的纵向视场角（弧度）
}
```

`CameraFrame::default()` 给出标准的 **2D 平面平行视图**：
- 位于原点 `(0, 0, 0)`，视线朝 `-Z`，上方为 `+Y`（右手系：`+X` 向右、`+Y` 向上、`+Z` 朝屏幕外）；
- `perspective_blend = 0.0`（纯平行投影），`near = -1000.0`，`far = 1000.0`；
- `frame_height = 8.0`（纵坐标范围为 `[-4.0, 4.0]`；在 16:9 画布下横坐标范围约为 `[-7.11, 7.11]`），与输出像素分辨率无关。

## 2. 3D 球坐标定位与平行/透视平滑切换

进入 3D 场景时，通常采用 Z-up 球坐标定位相机：

```rust
use std::f64::consts::PI;
use ranim::{glam::DVec3, prelude::*};

// 创建看向原点、perspective_blend 自动设为 1.0、up 固定为 +Z 的透视相机：
// phi：与 +Z 轴的极角（0 为正俯视，PI / 2 为水平平视）
// theta：XY 平面内自 +X 逆时针旋转的方位角
let mut cam = CameraFrame::from_spherical(PI / 3.0, PI / 4.0, 8.0);

// 重新围绕指定目标点定位，或仅转动视线看向目标点：
cam.set_spherical(PI / 3.0, PI / 2.0, 10.0, DVec3::new(0.0, 0.0, 1.0));
cam.look_at(DVec3::ZERO);
```

`projection_matrix(aspect_ratio)` 在平行投影矩阵与透视投影矩阵（透视近平面下限自动钳制到 `0.1`）之间按 `perspective_blend` 线性混合。因此只需把 `perspective_blend` 从 `0.0` 插值到 `1.0`，就能做出“2D 平面图形平滑升维进入 3D 透视空间”的经典运镜（参考 `examples/perspective_blend`）。

其他实用方法：
- `set_view_matrix(mat)` / `with_view_matrix(mat)`：直接从视图矩阵反解并设置 `pos`、`up` 与 `facing`；
- `center_canvas_in_frame(center, width, height, up, normal, aspect_ratio)`：在透视模式下自动计算相机位置与朝向，使空间中的一块矩形画布恰好撑满屏幕。

## 3. 运镜动画：`Morph`、`Orbit` 与外部变换

`CameraFrame` 实现了 `Interpolatable`、`Alignable` 与 `ApplyTransform<G>`（支持平移与旋转）：

```rust
use std::f64::consts::{PI, TAU};
use ranim::{anims::{camera::Orbit, morph::Morph}, glam::DVec3, prelude::*};

let mut cam = CameraFrame::default();
let mut camera_track = AnimSequence::new();

camera_track
    // 1. 从默认 2D 平面视图平滑过渡到 3D 球坐标透视视角
    .push(cam.anim_mut(Morph::to(CameraFrame::from_spherical(PI / 3.0, 0.0, 7.0))))
    // 2. 绕原点在水平方向匀速环绕一周（Z-up）
    .push(cam.anim_mut(Orbit::new(DVec3::ZERO, TAU)).with_duration(4.0))
    // 3. 在剩余时间内保持末态视角
    .hold(1.0);

r.play(camera_track);
```

将相机包裹在 `Transformed<CameraFrame, G>` 中，或者在相机时间线外层挂载 `.with_scope(scope::transform / rotate / shift(...))` 时，`Lower` 会把外层变换同步到同一实体的 `WorldTransform` 列，由默认 `CameraFramePlugin` 自动组合生效，无需在 `RenderSetup` 中额外注册任何插件。
