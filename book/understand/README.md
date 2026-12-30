#import "pele" as pele
# 架构总览：从数据到画面

Ranim 把“描述图形与状态”“在进度上求值”“在时间轴上编排”“拍平成帧数据”与“在 GPU 上绘制”拆成五层单向衔接的清晰边界：

#pele.diagram(r#"""
flowchart TB
    I["1. Item（本体 / 修改器 / 组织层）<br/>VPath / Mesh / Circle / Sphere / CameraFrame<br/>Transformed / VStyled / MStyled / Billboard + Vec / Node / #[derive(Lower)]"]
    E["2. Eval（归一化进度求值）<br/>Eval::eval_alpha(&amp;self, alpha ∈ [0, 1]) -&gt; Output<br/>Static / Pure / Iterative / 自定义求值器"]
    A["3. Anim（保留式定义与时空编排）<br/>AnimDef / EvalRecipe + seq! / stack! / lagged! / .with_scope(...) + 声明式 hold<br/>AnimDefNode ──build(&amp;self)──► AnimNode (Stack | Sequence | Scoped | Leaf)"]
    L["4. Lower 与 EvaluatedFrame（CPU 拍平与 SoA 帧交界）<br/>LowerContext 贯穿 AnimNode::eval_at，沿途合成 LowerScope / ApplyScope 与稳定 FrameItemId<br/>产出 SoA EvaluatedFrame（entities + 按 TypeId 分列的组件数组）"]
    R["5. Render SubApp（三阶段 Extract 与 Schedule 管线）<br/>Extract (SyncEntities → ExtractComponents → PostExtract) ──► Prepare<br/>──► View (Clear → Compute → Depth → Color → Resolve → Transmissive → PostProcess → Overlay)"]

    I --> E --> A --> L --> R
"""#)

## 五层职责与隔离边界

| 层级 | 所在 Crate | 核心职责 | 刻意隔离的关注点（不知道什么） |
|---|---|---|---|
| **[Item](./item.md)** | `ranim-core`（Trait 与 `Transformed`）<br/>`ranim-items`（内置几何、样式与修改器） | 用“本体 / 修改器 / 组织层”表达几何、外观、位姿或模拟状态，按需实现插值、对齐、包围盒与 `Lower` | 不绑定 ECS Entity，不感知时间轴，纯 CPU 侧不依赖 wgpu |
| **[Eval](./eval.md)** | `ranim-core::animation::eval` | 定义内容在自身归一化进度 `alpha ∈ [0, 1]` 处的纯查询（闭式函数或步进积分） | 看不到全局秒数、帧率、起点或缓动函数；不负责改写外部变量 |
| **[Anim](./anim.md)** | `ranim-core::animation`<br/>`ranim-anims`（内置配方） | 保留输入快照与配方（`AnimDef` / `EvalRecipe`），用 `Stack` / `Sequence` / `Scoped` / `Leaf` 与声明式 `hold_before` / `hold_after` 组织声画时间树 | 不硬编码具体图形几何，不关心 GPU 着色器如何绘制 |
| **[Lower 与 EvaluatedFrame](./lower-and-extract.md)** | `ranim-core::lower`<br/>`ranim-core::frame` | 让 `LowerContext` 贯穿时间树与物件树，结算 `LowerScope` / `ApplyScope` 与跨帧稳定 `FrameItemId`，拍平写入 SoA `EvaluatedFrame` | 没有封闭的内置图元枚举；不依赖 `bevy_ecs` 或 GPU 设备 |
| **[Render](./render/README.md)** | `ranim-render`<br/>`ranim-items`（`render` feature） | 在独立的 Bevy `SubApp` 中经三阶段 `ExtractPhase` 同步实体与平行组件，按 `RenderSchedule` 与 8 阶段 `ViewPhase` 编码提交 GPU 命令 | 不反向侵入场景逻辑与求值树；所有图元与扩展都通过插件挂载 |

## 主轴是如何贯通的

整条链路的核心在于**空间与时间共用同一套拍平协议**：

1. **同一套作用域**：`WorldTransform`、`VStyle`、`MStyle`、`BillboardMode` 既可以作为物件修改器（`Transformed`、`VStyled`、`MStyled`、`Billboard`）套在数据上，也可以作为时间线修饰节点（`.with_scope(...)`）挂在整条轨道上——两者都走 `ApplyScope` 写入 `LowerContext` 的作用域栈。
2. **同一套实体身份**：容器（`Vec`、元组、`Node`、`#[derive(Lower)]`）与并行时间轨道（`Stack`）通过 `LowerContext::with_id` 派生跨帧稳定的 `FrameItemId`；顺序时间轨道（`Sequence`）与声明式 `hold` 直接透传父 ID，让同一物件在多段动画之间持续复用同一个渲染实体。
3. **同一份平行组件表**：拍平后的 `EvaluatedFrame` 只保留实体列表和按组件类型分列的数组。提取阶段先同步实体生灭（`SyncEntities`），再按列增量同步组件并清理陈旧组件（`ExtractComponents`），最后运行跨组件后处理（`PostExtract`，例如 `BillboardPlugin` 覆写 `RenderTransform`）。每种本体和修改器都只注册一次，任意嵌套组合开箱即用。

## 阅读路径

- 想了解**物件的三层组织、`#[derive(Lower)]`、包围盒安全契约或空间变换**：阅读 [Item：数据、能力与三层组织](./item.md) 与 [`Transformed<T, G>`](./transformed.md)。
- 想编写**自定义函数动画、物理模拟或理解进度求值契约**：阅读 [Eval：归一化进度与求值器](./eval.md)。
- 想深入理解 **`EvalRecipe` / `AnimWriteBack`、`Stack` / `Sequence` / `Scoped`、`.with_scope(...)` 与声明式 `hold`**：阅读 [Anim：定义、编排与时空作用域](./anim.md)。
- 想掌握**嵌套类型如何拍平进 SoA `EvaluatedFrame`、三阶段 `ExtractPhase` 以及如何编写自定义叶子或修改器**：阅读 [Lower 与 Extract](./lower-and-extract.md)。
- 想深入了解**渲染插件装配、8 阶段 `ViewPhase` 与自定义着色器/渲染扩展**：阅读 [Render：渲染世界与 Schedule 管线](./render/README.md) 及其子章节。
