#import "../../_components/pele/lib.not" as pele;
# 内置管线剖析：`RenderVItem`

`ranim_items::vitem::VItemPlugin` 是基于 [Schedule 渲染管线](./schedule.md) 实现的矢量 SDF 合批渲染插件。它将所有二阶贝塞尔路径打包进一组连续 Storage Buffer，每帧只需 **1 次 Compute Dispatch + 1 次 Depth Instanced Draw + 1 次 Color Instanced Draw** 即可完成任意数量矢量图元的渲染。

## 1. 渲染组件：`RenderVItem`

定义于 `ranim_items::vitem::render`（需开启 items 的 `render` feature）：

```rust
pub struct RenderVItem {
    /// 局部空间的投影平面法向；None 时由渲染器按点列推导
    pub normal: Option<Vec3>,
    /// 局部空间控制点列：(x, y, z, is_closed)
    pub points: Vec<Vec4>,
    /// 局部到世界的仿射变换矩阵
    pub transform: Mat4,
    pub fill_rgbas: Vec<Rgba>,
    pub stroke_rgbas: Vec<Rgba>,
    pub stroke_widths: Vec<Width>,
}
```

- **局部几何与矩阵分离**：逻辑层 [`VItem`](../../items/vitem/vitem.md) 提取时，二次贝塞尔控制点（anchor 与 handle 交替排列，`w` 分量标记子路径闭合）保持在局部坐标系，外层 `Transformed` 累积的位姿写入 `transform: Mat4`；
- **按段对齐属性**：`fill_rgbas`、`stroke_rgbas` 与 `stroke_widths` 的长度对应路径段数（点数除以 2 向上取整），支持单条路径内的逐段颜色和线宽渐变。

## 2. 在 `RenderSchedule` 上的挂载链路

#pele.diagram(r#"""
flowchart LR
    EX["Extract<br/>VItem / 几何原语 / SvgItem / 文字<br/>──► RenderVItem 组件"] --> PR["Prepare<br/>按 SceneOrder 排序打包进 VItemsBuffer<br/>推导局部法向并逆转置变换到世界空间"]
    PR --> CP["ViewPhase::Compute<br/>ranim_items::vitem::compute<br/>投影控制点 + atomicMin/Max 求紧包围盒"]
    CP --> DP["ViewPhase::Depth<br/>draw(0..4, 0..N)<br/>不透明区域写深度缓冲"]
    DP --> CL["ViewPhase::Color<br/>draw(0..4, 0..N)<br/>解析三次方程精确贝塞尔 SDF + 写 OIT"]
"""#)

1. **`RenderSchedule::Extract`**：`VItemPlugin` 为裸 `VItem`、`Vec<VItem>`、12 种几何原语、`SvgItem` 及 `TextItem`/`TypstText` 注册 `ExtractPlugin`，统一生成 `RenderVItem` 实体。
2. **`RenderSchedule::Prepare`（`prepare_vitems`）**：按 `SceneOrder` 排序全部 `RenderVItem`，合并写入 `VItemsBuffer`（包含 `item_infos` 偏移表、每实例 2 个 `vec4` 的 `planes`、3D 点列、`transforms` 以及颜色/线宽缓冲），同时附带每个实例的 `scene_order` 供深度偏置使用。
3. **`ViewPhase::Compute`**：每控制点一个 GPU invocation，由法向经 `basis_from_normal()` 现场构建确定性平面正交基，将局部控制点乘 `transform` 后投影为平面 2D 点，并用 `atomicMin` / `atomicMax` 计算包含描边宽度的紧裁剪矩形（clip box）。
4. **`ViewPhase::Depth` & `ViewPhase::Color`**：发起单次 `draw(0..4, 0..item_count)` 实例化绘制——顶点着色器按每实例的 clip box 生成恰好包住该图形的四边形并应用 `transform` 与 `SceneOrder` 深度偏置；片元着色器求解三次方程计算精确的二次贝塞尔有向距离（SDF）、绕数填充与抗锯齿，将不透明片元写入颜色/深度缓冲，半透明片元压入 `ResolutionInfo` 的共享 OIT k-buffer。

## 3. 平面投影假设与法向推导

单个 `RenderVItem` 渲染的是其控制点在目标平面上的投影（当控制点共面时，投影即其精确三维位置）：

- 若显式指定了 `normal: Some(n)`，局部法向经 `transform` 线性部分的逆转置变换到世界空间后作为投影平面法向；
- 若 `normal` 为 `None`（默认推荐），`vitem_normal_from_points` 在准备阶段自动从局部点列推导：先对偶数下标的 anchor 点执行三维 Newell 面积法；若面积退化（如单段弧线），扫描寻找首个非共线三元组；若完全共线则选取包含该直线的确定性平面；所有点重合时回退至 `+Z`。
