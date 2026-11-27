#import "../_components/pele/lib.not" as pele;
# 架构总览：从数据到画面

Ranim 将“写一个几何或模拟状态”“在进度上求值”“在时间轴上编排动画”与“在 GPU 上绘制”拆分为五层单向衔接的边界：

#pele.diagram(r#"""
flowchart TB
    I["1. Item（纯数据 + 按需能力 Trait）<br/>Circle / VItem / MeshItem / Transformed&lt;T, G&gt; / 自定义状态"]
    E["2. Eval（归一化进度求值）<br/>Eval::eval_alpha(&amp;self, alpha ∈ [0, 1]) -&gt; Output<br/>Static / Pure / Iterative / 自定义求值器"]
    A["3. Anim（保留式定义与时间编排）<br/>AnimDef&lt;T, R&gt; + seq! / stack! / lagged!<br/>AnimDefNode（开放定义树） ──build(&amp;self)──► AnimNode（封闭运行树）"]
    F["4. EvaluatedFrame（CPU 帧交界）<br/>SceneEvaluator::sample_at(sec, &amp;mut frame)<br/>按具体 TypeId 分批保留完整 Output"]
    R["5. Render SubApp（Bevy Schedule 渲染管线）<br/>Extract ──► SceneOrder ──► Prepare ──► View (Clear → Compute → Depth → Color → Resolve)"]

    I --> E --> A --> F --> R
"""#)

## 五层职责与隔离边界

| 层级 | 所在 Crate | 核心职责 | 刻意隔离的关注点（不知道什么） |
|---|---|---|---|
| **[Item](./item.md)** | `ranim-core`（Trait 与 `Transformed`）<br/>`ranim-items`（内置物件） | 表达局部几何或业务状态，按需实现插值、对齐、颜色、切片或变换能力 | 不绑定 ECS Entity，不感知时间轴，纯 CPU 求值时不依赖 wgpu |
| **[Eval](./eval.md)** | `ranim-core::animation::eval` | 定义内容在自身归一化进度 `alpha ∈ [0, 1]` 处的纯查询（闭式或步进积分） | 看不到全局秒数、帧率、起点或缓动函数；不负责改写外部变量 |
| **[Anim](./anim.md)** | `ranim-core::animation`<br/>`ranim-anims`（内置配方） | 保存初始快照与动画配方（`AnimDef`），管理输入写回、播放参数、时间排布与声画运行树 | 不拆解求值输出的具体几何结构，不关心 GPU 管线如何绘制该输出 |
| **[EvaluatedFrame](./render/extract.md)** | `ranim-core::frame` | 承载某一时刻所有活跃叶子的完整 `Eval::Output`（按精确 `TypeId` 分批复用内存） | 没有封闭的 `CoreItem` 枚举；容器、元组、`Transformed` 原样保留 |
| **[Render](./render/README.md)** | `ranim-render`<br/>`ranim-items`（`render` feature） | 在独立的 Bevy `SubApp` 中经值级 `Extract` 生成渲染实体，按 `RenderSchedule` 与 `ViewPhase` 编码提交 GPU 命令 | 不反向侵入用户场景逻辑或求值树；物件管线完全通过插件挂载 |

## 阅读路径

- 想了解**什么类型可以做动画、如何定义自己的物件或理解空间变换**：阅读 [Item：数据、动画能力与局部原语](./item.md) 与 [`Transformed<T, G>`](./transformed.md)。
- 想编写**自定义函数动画、物理模拟或理解进度求值契约**：阅读 [Eval：归一化进度与求值器](./eval.md)。
- 想深入理解 **`anim` / `anim_ref` / `anim_mut`、自定义动画配方、时间容器代数以及定义树与运行树的边界**：阅读 [Anim：保留式定义、绑定与编排](./anim.md)。
- 想渲染**复合/自定义类型，或向渲染管线插入自定义 Compute / Render Pass**：阅读 [Render：求值帧、提取与 Schedule 管线](./render/README.md) 及其子章节。
