#import "pele" as pele
# 内置管线剖析：`RenderVPath` 与 `RenderVStyle`

`ranim_items::vitem::VItemPlugin` 是基于 [Schedule 渲染管线](./schedule.md) 实现的矢量 SDF 合批渲染插件。它将所有二阶贝塞尔路径打包进一组连续 Storage Buffer，每帧只需 **1 次 Compute Pass（点投影 + 按需虚线弧长）+ 1 次 Depth Instanced Draw + 1 次 Color Instanced Draw** 即可完成任意数量矢量图元的渲染。

## 1. 平行渲染组件：`RenderVPath` 与 `RenderVStyle`

定义于 `ranim_items::vitem::render`（需开启 items 的 `render` feature）：

```rust
pub struct RenderVPath {
    /// 局部空间控制点列：(x, y, z, is_closed)
    pub points: Vec<Vec4>,
}

pub struct RenderVStyle {
    /// 局部空间的投影平面法向；None 时由渲染器按点列推导
    pub normal: Option<Vec3>,
    /// 闭合子路径填充规则（NonZero / EvenOdd）
    pub fill_rule: FillRule,
    /// 描边线宽与虚线参数的计量单位（World / Pixels）
    pub stroke_width_unit: StrokeWidthUnit,
    /// 可选的重复虚线样式（只作用于描边，不影响填充）
    pub stroke_dash: Option<StrokeDash>,
    /// 描边宽度（len == 1 栈上内联统一值，或逐锚点）
    pub stroke_widths: PointVec<Width>,
    /// 描边颜色（len == 1 栈上内联统一值，或逐锚点）
    pub stroke_rgbas: PointVec<Rgba>,
    /// 填充颜色（len == 1 栈上内联统一值，或逐锚点）
    pub fill_rgbas: PointVec<Rgba>,
}
```

- **几何、样式、变换三组件解耦**：逻辑层 `VPath`、`VStyle`、`WorldTransform` 分别通过独立的单组件 `ExtractPlugin` 提取到同一 ECS 实体的 `RenderVPath`、`Option<&RenderVStyle>` 与 `Option<&RenderTransform>` 上；裸原语（如 `Circle::new(1.0)`）不携带 `RenderVStyle`，在准备阶段直接回退到零分配的 `RenderVStyle::default()`；
- **与 `BillboardPlugin` 无缝协作**：当矢量图形（如三维场景中的 `TextItem` / `TypstItem` 标签）包裹在 `Billboard` 中时，`BillboardPlugin` 在 `ExtractPhase::PostExtract` 先把面向相机的最终矩阵原地写回 `RenderTransform`。到了 `prepare_vitems`，矢量管线照常读取 `Option<&RenderTransform>` 即可，完全无需感知 `RenderBillboard`；
- **按段展开属性**：`PointVec<T>` 在 `VItemsBuffer::update` 中展开为长度 `points.len().div_ceil(2)` 的连续属性缓冲，既支持零开销纯色，也支持单条路径内的逐段颜色和线宽渐变。

## 2. 在 `RenderSchedule` 上的挂载链路

#pele.diagram(r#"""
flowchart LR
    EX["Extract<br/>VPath / VStyle / WorldTransform 列<br/>（含 PostExtract 的 Billboard 矩阵覆写）"] --> PR["Prepare<br/>按 SceneOrder 排序打包进 VItemsBuffer<br/>展开 PointVec 并推导局部法向与零面积标记"]
    PR --> CP["ViewPhase::Compute<br/>cs_main（投影与紧包围盒）<br/>+ 按需 cs_arc_lengths（虚线累计弧长）"]
    CP --> DP["ViewPhase::Depth<br/>draw(0..4, 0..N)<br/>不透明区域写深度缓冲"]
    DP --> CL["ViewPhase::Color<br/>draw(0..4, 0..N)<br/>精确贝塞尔 SDF + 导数 AA + 虚线 + 写 OIT"]
"""#)

1. **`RenderSchedule::Extract`**：`VItemPlugin` 仅注册 `ExtractPlugin::<VPath>` 与 `ExtractPlugin::<VStyle>` 两个单组件提取器——任意几何原语、`VItem`、`VStyled<T>`、`SvgItem`、`TextItem`、`TypstItem` 及嵌套容器在纯 CPU `Lower` 阶段均统一降级到 `VPath` 与 `VStyle` 列。
2. **`RenderSchedule::Prepare`（`prepare_vitems`）**：查询 `(&SceneOrder, &RenderVPath, Option<&RenderVStyle>, Option<&RenderTransform>)`，按 `SceneOrder` 排序后合并写入 `VItemsBuffer`（包含 `item_infos` 偏移/标志位/虚线参数表、每实例的 `planes`、3D 点列、`transforms` 以及展开后的颜色/线宽缓冲），同时附带每个实例的 `scene_order` 供深度偏置使用。
3. **`ViewPhase::Compute`（`ranim_items::vitem::compute`）**：在同一次 Compute Pass 内包含两个计算入口：
   - **`cs_main`**（每控制点一个 invocation，workgroup 大小 256）：由法向经 `basis_from_normal()` 现场构建确定性局部平面单位垂直基，将局部控制点投影为平面 2D 点存入 `points2d`，并用 `atomicMin` / `atomicMax` 计算包含最大描边宽度的紧裁剪矩形（`clip_boxes`）；
   - **`cs_arc_lengths`**（每实例一个 invocation，workgroup 大小 64，仅当 `merged.has_any_dashed()` 为真时才触发）：沿每条子路径积分计算累计弧长（写入锚点 `points2d[i].w`）与子路径总弧长（写入控制柄 `points2d[i + 1].w`）。根据 `StrokeWidthUnit`，世界单位路径走精确二次贝塞尔弧长 `quad_bezier_arc_len_2d`，像素单位路径走投影后的屏幕像素弧长 `segment_arc_len_px`。
4. **`ViewPhase::Depth` & `ViewPhase::Color`（`ranim_items::vitem::render`）**：发起单次 `draw(0..4, 0..item_count)` 实例化绘制——顶点着色器按每实例的 `clip_boxes` 生成恰好包住该图形的四边形并应用 `cam_uniforms.proj_mat * cam_uniforms.view_mat * transforms[instance_index]` 与 `SceneOrder` 深度偏置；片元着色器求解三次方程得到精确二次贝塞尔距离，叠加填充、虚线描边与抗锯齿后，将不透明片元写入颜色/深度缓冲，半透明片元压入 `ResolutionInfo` 的共享 OIT k-buffer。

## 3. 屏幕导数抗锯齿、像素线宽与 GPU 虚线

`ranim_items::vitem::render` 的片元着色器直接在当前像素计算局部平面坐标的屏幕空间雅可比矩阵 `J = [dpdx(pos), dpdy(pos)]`（`invert_screen_jacobian` / `local_units_per_pixel`）：

- **无中心线伪影的抗锯齿（AA）**：传统做法用 `fwidth(d)` 对有向距离 `d` 做平滑，在曲线中心线 `d = 0` 处梯度翻转容易互相抵消导致抖动。这里直接沿最近点方向投影屏幕雅可比矩阵，把局部距离换算成精确的屏幕像素距离，围绕边缘施加 1px 宽的平滑过渡（`AA_HALF_PX = 0.5`），并对不足 1px 的极细发丝线做线性光学覆盖衰减（`compute_stroke_coverage_px`），在任意透视倾斜角与缩放倍率下边缘都清晰稳定；
- **屏幕像素单位（`StrokeWidthUnit::Pixels`）**：当线宽单位为 `Pixels` 时，描边半宽与虚线 `dash` / `gap` / `offset` 均按屏幕像素解释，无论镜头推近拉远或三维透视倾斜，线条都能保持恒定像素粗细；
- **GPU 虚线描边（`eval_dashed_segment`）**：读取 `cs_arc_lengths` 预计算的弧长，对当前像素最近点前后邻近周期的虚线段区间求解析距离，原生支持 `DashCap::{Butt, Round, Square}` 端帽以及闭合子路径接缝连续连接，并且只影响描边、不影响填充。

## 4. 平面投影假设、法向推导与零面积检测

单个 `RenderVPath` 渲染的是其控制点在目标平面上的投影（当控制点共面时，投影即其精确三维位置）：

- 若显式指定了 `normal: Some(n)`，局部法向经 `transform` 线性部分的逆转置变换到世界空间后作为投影平面法向；
- 若 `normal` 为 `None`（默认推荐），准备阶段调用 **`vitem_plane_from_points(points) -> (Vec3, bool)`** 同时推导局部法向与零面积标志：
  1. 先对偶数下标的锚点执行三维 Newell 面积法；
  2. 若面积退化（例如只有两个锚点的单段弧线），扫描全部控制点寻找首个非共线三元组；
  3. 若全部控制点共线则选取包含该直线的确定性平面，所有点重合时回退至 `+Z`，同时将零面积标志置为 `true`。

当检测到零面积（少于 3 个点、全部重合或全部共线，如宽度压成 0 的矩形或纯直线段）时，该标志位会写入实例 flags（`item_is_zero_area`），片元着色器据此直接跳过闭合填充计算，避免退化图形在画面上残留一条约 1px 宽的幽灵细线。
