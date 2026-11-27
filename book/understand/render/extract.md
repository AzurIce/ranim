#import "../../_components/pele/lib.not" as pele;
# `EvaluatedFrame` 与值级 `Extract`

求值与渲染通过两个清晰解耦的机制衔接：**`ranim_core::frame::EvaluatedFrame`** 在 CPU 侧原样保留动画输出的完整类型，**`ranim_render::extract::Extract`** 在渲染侧借用这些值并将其解释为渲染实体、组件或资源。

## 1. `EvaluatedFrame`：按精确 `TypeId` 分批存储

每次调用 `SceneEvaluator::sample_at(sec, &mut frame)`，系统先调用 `frame.clear()`（清空数据但保留各类型批次的堆容量），再遍历活跃的动画叶子，把每个 `eval_alpha` 返回的完整 `Output` 推入对应具体类型的连续批次中：

```rust
use ranim_core::frame::EvaluatedFrame;
use ranim_items::{camera::CameraFrame, vitem::geometry::Circle};

let mut frame = EvaluatedFrame::new();
frame.push((0, 0), CameraFrame::default());
frame.push((1, 0), vec![Circle::new(1.0), Circle::new(2.0)]);

assert_eq!(frame.items::<CameraFrame>()[0].order, 0);
assert_eq!(frame.items::<Vec<Circle>>()[0].order, 1);
// 批次按精确 TypeId 索引：查询裸 Circle 不会穿过外层 Vec！
assert!(frame.items::<Circle>().is_empty());
assert_eq!(frame.len(), 2);
```

每条记录 `FrameItem<T>` 包含三个字段：

- **`id: FrameItemId`**（即 `(animation_id, part)`）：标识产生该输出的根动画序号，以及该根动画在当前帧产出的第几个完整输出；
- **`order: usize`**：跨所有类型共享的全局插入序号，记录场景代码的声明先后；
- **`value: T`**：未经拆解的完整求值结果（包括 `Vec<T>`、元组、`Node` 或 `Transformed<T, G>`）。

注意 `frame.len()` 仅代表**完整求值输出的条数**：一条 `SvgItem` 或 `Vec<Circle>` 在帧中只占 1 项，提取后可能展开为上百个渲染实体；而 `CameraFrame` 提取后最终只更新全局相机 Uniform。

## 2. 值级 `Extract`：递归委托与上下文累积

渲染提取协议定义在 `ranim_render::extract`：

```rust
pub trait Extract {
    fn extract(&self, ctx: &mut ExtractContext<'_>);
}
```

它没有关联目标类型，也不要求构造中间 `Vec`：实现者直接借用 `&self`，通过 `ExtractContext` 向渲染世界写入数据，或**直接委托给现有类型的 `.extract(ctx)`**。

`ranim-render` 已内置以下通用容器与包装器的递归 `Extract` 实现（`Node` 由 `ranim-items` 实现）：
- 集合与可选值：`Vec<T>`、`[T; N]`、`Option<T>`、单元类型 `()`；
- 异构元组：`1..=15` 元组 `(T1, T2, ...)`（成员无需具有相同的底层渲染图元，例如 `(Circle, MeshItem)` 完全合法）；
- 外部变换：`Transformed<T, G>`（要求 `T: Extract` 且 `G: Clone + Into<DAffine3>`）。

### `ExtractContext` 的四个核心入口

在编写自定义 `Extract` 实现时，`ctx` 提供四项能力：

1. **领取持久渲染实体：`ctx.entity::<Bundle>() -> EntityWorldMut<'_>`**
   按 `(帧输入类型 TypeId, FrameItemId, 本次递归展开序号 part)` 唯一定位渲染世界中的实体：
   - 若上一帧同一位置已是相同 `Bundle` 类型，直接**复用该实体**；在写入前先比对新旧值（`entity.get::<C>() != Some(&new_val)`），值未变化时跳过 `insert`，从而完整保留 Bevy 的 `Changed<C>` 增量检测语义；
   - 若同一位置的 `Bundle` 类型发生变化，自动重建实体以清除旧组件残留；
   - 若某条帧输入在本帧消失，或容器变短导致展开数量减少，本帧未被再次领取的旧实体会在提取阶段末尾**自动销毁（despawn）**。
2. **读取当前累计变换：`ctx.transform() -> DAffine3`**
   获取从外层 `Transformed` 或 `Node` 一路左乘累积下来的局部到世界仿射变换。例如 `VItem` 与 `MeshItem` 在提取时把 `ctx.transform()` 左乘到渲染组件的 `transform: Mat4` 字段上，局部顶点保持只读。
3. **压入局部子变换：`ctx.with_transform(local, |ctx| ...)`**
   在 `current * local` 变换下递归提取内部成员，闭包返回后自动恢复父级变换矩阵。
4. **直接访问渲染世界：`ctx.world_mut() -> &mut World`**
   用于直接更新全局渲染 `Resource`。注意绕过 `ctx.entity::<Bundle>()` 手动 `spawn` 的实体不受自动生命周期回收管理。

### 展开顺序与消除共面闪烁（`SourceOrder` → `SceneOrder`）

每次调用 `ctx.entity::<Bundle>()` 都会自动为实体附上 `SourceOrder { order: frame_item.order, part: output_part }`。

当所有类型的 `RenderSchedule::Extract` 系统执行完毕后，渲染器立即运行 `resolve_scene_order`，按 `(order, part)` 字典序将所有渲染实体重排为连续递增的 **`SceneOrder(0..K)`**：

#pele.diagram(r#"""
flowchart LR
    I0["帧输入 order=0<br/>Vec&lt;Circle&gt;（含 2 个圆）"] --> S0["SourceOrder (0, 0)<br/>SourceOrder (0, 1)"]
    I1["帧输入 order=1<br/>Square"] --> S1["SourceOrder (1, 0)"]
    S0 --> R["resolve_scene_order<br/>SceneOrder(0), SceneOrder(1), SceneOrder(2)"]
    S1 --> R
"""#)

容器或 `SvgItem` 展开出的多个图元严格排在相邻帧输入之间；后续 GPU 管线依据连续的 `SceneOrder` 施加微小深度偏置，使共面图形始终按场景声明顺序稳定遮挡。

## 3. `ExtractPlugin<T>`：注册精确的帧输入类型

实现 `Extract` 定义了“如何解释一个 `T`”；而 **`ExtractPlugin<T>`** 负责向 `RenderSchedule::Extract` 注册一个系统去读取 `frame.items::<T>()` 批次。

**核心规则：插件注册必须精确匹配帧中保存的顶层类型 `T`，而内部递归委托不需要额外注册子类型插件。**

```rust
use ranim::{
    App, Plugin,
    items::{RanimItemsPlugin, vitem::geometry::{Circle, Line}},
    render::{RenderSetup, extract::{Extract, ExtractContext, ExtractPlugin}},
    transformed::Transformed,
    traits::Translation,
};

#[derive(Clone)]
struct Crosshair {
    ring: Circle,
    arms: [Line; 2],
}

impl Extract for Crosshair {
    fn extract(&self, ctx: &mut ExtractContext<'_>) {
        // 内部递归调用已有类型的 extract，无需为 [Line; 2] 单独安装插件
        self.ring.extract(ctx);
        self.arms.extract(ctx);
    }
}

pub struct ProjectPlugin;

impl Plugin for ProjectPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(RenderSetup::new(|render_app| {
            render_app.add_plugins((
                RanimItemsPlugin,
                // 场景动画直接产出了 Crosshair 与 Transformed<Circle, Translation>，
                // 因此注册这两个精确的帧批次类型：
                ExtractPlugin::<Crosshair>::default(),
                ExtractPlugin::<Transformed<Circle, Translation>>::default(),
            ));
        }));
    }
}
```

- 只安装 `RanimItemsPlugin`（内含 `ExtractPlugin<Circle>`）**不会**自动读取 `frame.items::<Vec<Circle>>()` 或 `frame.items::<Transformed<Circle, Translation>>()`，因为它们的 `TypeId` 与裸 `Circle` 不同；
- 反之，一旦注册了 `ExtractPlugin::<Crosshair>::default()`，其内部调用的 `self.ring.extract(ctx)` 和 `self.arms.extract(ctx)` 直接走 Rust 静态分发，不再查询帧批次。
