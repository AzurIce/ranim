# Billboard 与动态清屏色

除了具体的矢量和网格几何外，Ranim 还内置了两类跨物件通用的能力：让任意三维内容始终朝向相机的 **`Billboard`** 修饰器，以及可以在时间线上动态动画化、分层叠合的 **`ClearColor`** 全局背景色。

## 1. `Billboard`：让三维物件始终朝向相机

定义于 `ranim_items::billboard`（`Billboard`、`BillboardExt`、`BillboardMode` 均已在 `ranim::prelude::*` 重导出）。

在三维环绕动画里，文字标注、公式说明、图标或发光圆盘如果跟随场景一起旋转，经常会侧过来变成一条细线甚至左右镜像。给它们套上 `Billboard` 后，渲染器会在 `ExtractPhase::PostExtract` 读取当前帧的相机方位，把最终的面向相机矩阵直接写回 `RenderTransform`——因此 **所有内置物件（`VItem`、`TextItem`、`TypstItem`、`MeshItem`、`Sphere`）以及任何读取 `RenderTransform` 的自定义渲染插件都自动支持**。

### 三种朝向模式（`BillboardMode`）

| 模式 | 朝向行为 | 适用场景 |
|---|---|---|
| **`BillboardMode::ViewPlane`**（默认） | 严格平行于相机成像平面（屏幕对齐），平行投影与透视投影下行为一致且无极点奇异 | 3D 场景文字标签、公式注释、数据卡片 |
| **`BillboardMode::Spherical`** | 局部 `+Z` 始终指向相机眼点（`cam_pos - anchor`）；在平行投影或过渡相机下按 `camera.perspective_blend` 平滑混入 `ViewPlane`，极点自动回退 | 粒子光点、星体光晕、需要正对视线的球形精灵 |
| **`BillboardMode::Cylindrical(axis)`** | 锁定给定世界轴 `axis` 为局部 `+Y`（如 Z-up 场景传 `DVec3::Z`，Y-up 场景传 `DVec3::Y`），只绕该轴水平旋转面向相机；零轴自动回退 `ViewPlane` | 竖立的树木、柱状路标、立牌 |

### 两种用法：物件级包装与时间线级 `.with_scope(...)`

`BillboardMode` 实现了 `ApplyScope` 与 `IntoScopeDef`，因此既可以包在物件值上，也可以直接挂到整条时间线轨道上：

```rust
use ranim::{
    color::palettes::manim,
    glam::dvec3,
    items::vitem::text::TextItem,
    prelude::*,
};

// 方式 A：包裹物件值（.billboard() 默认 ViewPlane，.billboard_with(...) 指定模式）
let label = TextItem::new("Earth", 0.4)
    .with(|t| { t.set_fill_color(manim::WHITE); })
    .billboard_with(BillboardMode::Spherical)
    .transformed(Translation(dvec3(4.0, 0.0, 1.0)));

// 方式 B：直接挂在时间线节点上（不改变内部物件类型，适合整组动画与轨道公转）
let label_track = seq![TextItem::new("Earth", 0.4).anim_mut(FadeIn)]
    .with_scope(BillboardMode::ViewPlane)
    .with_scope(scope::transform(Translation(dvec3(4.0, 0.0, 1.0))));
```

`BillboardMode` 同样实现了 `Interpolatable`（两个 `Cylindrical` 轴之间线性插值，跨模式在 `t = 0.5` 切换），可配合 `scope::lerp(mode_a, mode_b)` 或 `Morph` 使用。

### 外层与内层 `Transformed` 的精确边界

`Billboard` 把内外两侧的变换切分成两个清晰的空间：

- **外层变换**（包在 `Billboard` 外面的 `.transformed(...)` 或外层 `.with_scope(scope::transform/rotate/shift(...))`）：决定广告牌在世界空间中的**锚点位置与缩放**，其外层旋转分量会被相机朝向矩阵替换；
- **内层变换**（包在 `Billboard` 里面的 `.transformed(...)` 或内层 `.with_scope(...)`）：留在**面向相机之后的广告牌局部平面**内生效——适合做局部居中偏移、面内自旋或局部缩放。

```rust
// 先在广告牌局部平面内向上偏移 0.8 单位，再面向相机，最后跟随行星放到世界坐标 (4, 0, 0)：
let planet_tag = tag
    .transformed(Translation(dvec3(0.0, 0.8, 0.0)))
    .billboard()
    .transformed(Translation(dvec3(4.0, 0.0, 0.0)));
```

即使外层整个 `stack!` 带着行星和标签一起做公转（如 `examples/solar_system`），标签的锚点也会精确绕轨道移动，而文字本身始终端正面向镜头。

## 2. 动态 `ClearColor`：可动画化的背景清屏色

定义于 `ranim_core::color::ClearColor`（已在 `ranim::prelude::*` 重导出）。它不需要铺一张覆盖全屏的矩形，直接作为普通动画物件放到时间线上，由渲染底座自动安装的 `ClearColorPlugin` 读取并在 `ViewPhase::Clear` 生效。

### 构造与动画过渡

`ClearColor` 实现了 `Lower`、`Interpolatable`、`Alignable` 与 `Opacity`，可直接配合 `.show()`、`Morph::to(...)`、`FadeIn` / `FadeOut` 使用：

```rust
use ranim::{
    anims::{fading::FadeIn, morph::Morph},
    prelude::*,
};

// 常用构造方式
let dark = ClearColor::from_css("#181B22");
let light = ClearColor::from_rgb8(244, 245, 247);
let translucent = ClearColor::from_rgba8(24, 27, 34, 180);
let clear_bg = ClearColor::TRANSPARENT; // rgba(0, 0, 0, 0)，用于透明底导出

// 场景中把背景从深色平滑过渡到浅色：
let mut bg = dark;
let mut bg_track = seq![
    bg.show().with_duration(1.0),
    bg.anim_mut(Morph::to(light)).with_duration(1.5).with_rate_func(smooth),
];
bg_track.hold(1.0);
r.play(bg_track);
```

### 优先级、多层合成与透明导出

1. **与 `#[scene(clear_color = "...")]` 的优先级**：
   - 当某一帧**没有任何活跃的 `ClearColor`** 时，渲染器自动回退到场景宏声明的静态默认值（未声明时默认 `#333333ff`）；
   - 一旦帧中存在活跃的 `ClearColor`，动态值即覆盖该帧清屏色；当对应片段结束后（未 `hold`），下一帧自动恢复为静态默认色。
2. **多条 `ClearColor` 同时活跃时的合成规则**：
   - 按 `SceneOrder` 升序（即场景代码中 `r.play(...)` 的先后顺序）在线性 sRGB 空间依次做标准 alpha-over 混合；
   - 后声明的**不透明** `ClearColor` 会完全盖住先声明的底层背景（非常适合章节过场卡）；后声明的**半透明** `ClearColor`（比如用 `FadeIn` 从透明淡入）则会平滑叠合在原有背景之上。
3. **透明背景导出**：
   - 当帧中只存在单个半透明或完全透明的 `ClearColor::TRANSPARENT` 时，渲染器会原样保留其 RGBA 值清屏，配合 `format = "webm"` / `"mov"` 或 PNG 截图导出带 Alpha 通道的透明底画面。
