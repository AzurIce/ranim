#import "pele" as pele
#import "item_tree": item_tree, object, modifier, container

# Lower 与 Extract：拍平求值帧与同步渲染世界

写动画时，一个值往往套了很多层：`Transformed` 包着 `Vec`，里面又包着 `MStyled` 和 `Sphere`，或者 `Billboard` 套着 `VStyled` 和 `Circle`。渲染器不想每次都去拆这些五花八门的嵌套类型——它只想看到一个个平铺的实体和挂在上面的平行组件。

Ranim 用两步把两边接起来：**`Lower`** 在纯 CPU 侧把嵌套树拍平写进 **`EvaluatedFrame`**，**`Extract`** 再通过三阶段流程把这一帧的数据同步到渲染世界的 Bevy ECS 里。

## 嵌套类型是一棵树

在 Ranim 中，你会经常见到下面这样的嵌套类型：

```rust
Sphere
MStyled<Sphere>
Transformed<MStyled<Sphere>, Translation>
Vec<Transformed<MStyled<Sphere>, Translation>>
Transformed<Vec<Transformed<MStyled<Sphere>, Translation>>, DAffine3>
```

这样层层包裹的类型其实表达的是一棵树：

#item_tree("Item 类型树")[
- #modifier[`Transformed<Vec<Transformed<MStyled<Sphere>, Translation>>, DAffine3>`]
  - #modifier[`transform: DAffine3`] 外层修改器（作用于整棵子树）
  - #container[`inner: Vec<...>`] 组织层（展开并派生子 ID）
    - #modifier[`[0]: Transformed<MStyled<Sphere>, Translation>`]
      - #modifier[`transform: Translation`] 内层修改器（与外层 `DAffine3` 叠加）
      - #modifier[`inner: MStyled<Sphere>`]
        - #object[`inner: Sphere`] 物体本体（叶子，降级为 `Mesh`）
        - #modifier[`style: MStyle`] 内层样式修改器（颜色与 `flat_shading`）
    - #modifier[`[1]: Transformed<MStyled<Sphere>, Translation>`]
      - #modifier[`transform: Translation`] 与 `[0]` 隔离（仅叠加到 `[1]`）
      - #modifier[`inner: MStyled<Sphere>`]
        - #object[`inner: Sphere`] 物体本体（叶子，降级为 `Mesh`）
        - #modifier[`style: MStyle`] 内层样式修改器（颜色与 `flat_shading`）
]

从底往上看这棵树，最底下的叶子是具体的 #object[物体本体]（比如 `VPath`、`Mesh`、`Circle`、`Sphere`、`CameraFrame`）。包在它外面的节点只有两种：

- #modifier[修改器]（比如 `Transformed`、`VStyled`、`MStyled`、`Billboard`）：给里面整棵子树加一层外部调整，可以逐层叠加，也可以由内层覆盖外层；
- #container[组织层]（比如 `Vec`、`Node`、元组、复合结构体）：不改单个物体的属性，只把多个物体装成列表或层级树，降级时逐个展开。

所以这棵树里有一条很清楚的**本体边界**：**边界里面是物体的 #object[本体]**，只存形状自己的纯几何或场景元素数据；**边界外面是 #modifier[修改器] 和 #container[组织层]**，可以像 SVG 里的 `<g>` 和 `transform`/`fill` 一样自由嵌套。

| 角色 | 常见类型 | 做什么 |
|---|---|---|
| #object[物体本体]（Object） | `VPath`、`Mesh`、`Circle`、`Square`、`Sphere`、`Surface`、`CameraFrame`、`ClearColor` | 存纯几何或场景元素自己的数据，最后对应渲染实体本身 |
| #modifier[修改器]（Modifier） | `Transformed<T, G>`、`VStyled<T>`（`VStyle`）、`MStyled<T>`（`MStyle`）、`Billboard<T>`（`BillboardMode`） | 套在外面、能往子树传下去叠加或覆盖的调整；到了渲染侧就是挂在同一 Entity 上的平行 ECS Component |
| #container[组织层]（Container） | `Vec<T>`、`Option<T>`、`[T; N]`、元组、`Box<T>`、`Node<I, G>`、复合结构体 | 把多个子元素装成列表或层级树；递归时展开并给每个子元素算一个跨帧稳定的子 ID，不改修改器的行为 |

不管写成 `Transformed<Node<VItem>, Rigid>`、`VStyled<Vec<Circle>>`，还是 `Transformed<Billboard<VStyled<TextItem>>, Translation>`，遍历规则完全一样：遇到 #container[组织层] 就展开并派生子 ID，遇到 #modifier[修改器] 就把调整压进当前作用域，走到 #object[物体本体] 叶子时一起结算。

### 什么留在本体，什么放到修改器？

只描述形状自身几何的数据留在 #object[本体] 里——比如 `VPath` 的二次贝塞尔控制点、`Mesh` 的顶点/索引/法线/UV、`Circle` 的半径、`Sphere` 的半径与细分分辨率。

而视觉外观和空间摆放这类能套在任意形状或整棵子树外面的属性，则抽成 #modifier[修改器]：

- **`Transformed<T, G>`**：携带 `WorldTransform`，嵌套时按矩阵乘法左乘叠加；
- **`VStyled<T>`**：携带 `VStyle`（填充/描边颜色、线宽与单位、`FillRule`、`StrokeDash`、投影法线），嵌套时内层覆盖外层；`VItem` 本身就是类型别名 `VStyled<VPath>`；
- **`MStyled<T>`**：携带 `MStyle`（统一色或逐顶点色、`flat_shading` 开关），嵌套时内层覆盖外层；`MeshItem` 本身就是类型别名 `MStyled<Mesh>`；
- **`Billboard<T>`**：携带 `BillboardMode`（`ViewPlane` / `Spherical` / `Cylindrical`），把外层世界定位与内层局部变换在广告牌边界处干净地切分。

因为几何和样式拆开了，你可以直接给一整组裸几何统一样式（比如 `vec![Circle::new(1.0), Square::new(1.5)].vstyled().with_color(BLUE)`），也可以在时间线上用 `.with_scope(...)` 批量修改整条轨道的样式或位姿。

## `Lower`：把树拍平成叶子

动画求值算出某一时刻的结果后，Ranim 在纯 CPU 侧（`ranim-core`，不碰 GPU 也不依赖 `bevy_ecs`）跑一遍 `Lower`，把嵌套的类型树拍平成叶子和对应的组件，填进 `EvaluatedFrame`。

### `Lower`、`LowerScope` 与 `ApplyScope`

`LowerContext` 自己不知道什么叫变换、矢量样式、网格材质或朝向相机。修改器通过两个小巧的 Trait 与它协作：

- **`LowerScope`** 处理单槽位作用域：告诉上下文自己占哪个槽位（`slot_id`）、遇到同槽位外层值怎么合并（`compose`）、走到叶子时往实体上挂什么组件（`emit_to`）。
- **`ApplyScope`** 是更高一层的作用域应用协议：每个 `LowerScope` 自动获得 `ApplyScope` 实现；而像 `BillboardMode` 这样需要同时协调多个槽位的修改器，则直接实现 `ApplyScope`。

```rust
/// 挂在递归路径上的单槽位作用域状态（由各修改器自行实现）
pub trait LowerScope: Send + Sync + 'static {
    /// 槽位标识，默认按类型自身区分。
    /// 互斥的跨类型修改器可以返回同一个标记类型 TypeId，
    /// 让内层修改器覆盖外层，离开时再完整恢复外层。
    fn slot_id() -> TypeId
    where
        Self: Sized,
    {
        TypeId::of::<Self>()
    }

    /// 同一槽位已有同类型外层值时的合并方式（默认内层覆盖外层）。
    /// 例如 WorldTransform 重写为 `WorldTransform(parent.0 * child.0)`。
    fn compose(parent: &Self, child: Self) -> Self
    where
        Self: Sized,
    {
        let _ = parent;
        child
    }

    /// 走到叶子时，决定往该叶子对应的逻辑 Entity 上挂哪些组件（0 个、1 个或多个均可）。
    fn emit_to(&self, leaf: &mut LeafEmitter<'_>);
}

/// 通用作用域应用协议：同时服务于物件包装器与时间线 Scoped 节点
pub trait ApplyScope: Sized {
    fn apply_scope(
        self,
        ctx: &mut LowerContext<'_>,
        body: &mut dyn FnMut(&mut LowerContext<'_>),
    );
}

impl<S: LowerScope> ApplyScope for S {
    fn apply_scope(
        self,
        ctx: &mut LowerContext<'_>,
        body: &mut dyn FnMut(&mut LowerContext<'_>),
    ) {
        ctx.with_scope(self, |ctx| body(ctx));
    }
}

/// 把任意求值结果按值消费并拍平写进 EvaluatedFrame
pub trait Lower: Sized {
    fn lower(self, ctx: &mut LowerContext<'_>);
}
```

### 多槽位修改器范例：`BillboardMode`

为什么需要 `ApplyScope`？以 `Billboard` 为例：广告牌的外层变换决定“它在世界空间的锚点位置和缩放”，而内层变换决定“在面向相机之后的局部偏移和旋转”。如果只把 `BillboardState` 压入一个槽位，外层的 `WorldTransform` 还会继续透传到内层叶子上，导致内外变换混在一起。

通过直接实现 `ApplyScope`，`BillboardMode` 在进入子树前一口气协调两个槽位：

```rust
impl ApplyScope for BillboardMode {
    fn apply_scope(
        self,
        ctx: &mut LowerContext<'_>,
        body: &mut dyn FnMut(&mut LowerContext<'_>),
    ) {
        // 1. 读取外层累积的 WorldTransform 作为广告牌的世界锚点与缩放
        let outer_transform = ctx
            .get::<WorldTransform>()
            .map_or(DAffine3::IDENTITY, |wt| wt.0);
        let state = BillboardState {
            mode: self,
            outer_transform,
        };
        // 2. 用占住 WorldTransform 槽位的私有 ResetWorldTransform 将内层变换清零为单位阵，
        //    同时压入 BillboardState；退出子树时两处槽位都会自动还原给兄弟分支
        ctx.with_scope(ResetWorldTransform, |ctx| {
            ctx.with_scope(state, |ctx| body(ctx));
        });
    }
}
```

更重要的是，这套 `ApplyScope` 协议**在空间包装和时间线修饰上完全通用**：既可以写在物件上（`label.billboard_with(BillboardMode::Spherical)`），也可以直接挂在时间线节点上（`anim.with_scope(BillboardMode::Spherical)`），两者调用的是同一份 `apply_scope`。

### `LowerContext` 怎么管理 ID 与作用域栈

递归遍历时 `LowerContext` 只管两件事：

1. **给每个叶子算稳定 ID（`with_id`）**：按容器路径用 64-bit FNV-1a（固定小端字节序 + 域分隔符 `0xff` / `0xfe`，结果最高位置 `NESTED_ID_MASK = 1 << 63`）算出子 ID，确保同一物体跨帧、跨平台（含 `wasm32`）ID 完全一致，且不会和顶层根序号撞车。
2. **维护去重的作用域栈（`scopes`）**：每个 `slot_id` 在栈里最多占 1 个槽位；整个 `SceneEvaluator` 跨帧复用内部缓冲，避免逐帧反复分配。

```rust
trait ScopeEntry: Send + Sync {
    fn as_any(&self) -> &dyn Any;
    fn emit_to(&self, leaf: &mut LeafEmitter<'_>);
}

impl<S: LowerScope> ScopeEntry for S {
    fn as_any(&self) -> &dyn Any { self }
    fn emit_to(&self, leaf: &mut LeafEmitter<'_>) {
        LowerScope::emit_to(self, leaf);
    }
}

pub struct LowerContext<'a> {
    frame: &'a mut EvaluatedFrame,
    source_id: usize,
    root_part: u64,
    nested_hash: Option<u64>,
    scopes: Vec<(TypeId, Box<dyn ScopeEntry>)>,
}

impl<'a> LowerContext<'a> {
    pub fn with_scope<S: LowerScope, R>(
        &mut self,
        child: S,
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let slot = S::slot_id();
        if let Some(pos) = self.scopes.iter().position(|(id, _)| *id == slot) {
            // 同槽位已有值：同类型走 compose 合并，不同类型直接覆盖
            let next: Box<dyn ScopeEntry> =
                if let Some(parent) = self.scopes[pos].1.as_any().downcast_ref::<S>() {
                    Box::new(S::compose(parent, child))
                } else {
                    Box::new(child)
                };
            // 原地替换，旧值留在当前栈帧的 prev 里，离开时直接放回
            let prev = std::mem::replace(&mut self.scopes[pos].1, next);
            let result = f(self);
            self.scopes[pos].1 = prev;
            result
        } else {
            self.scopes.push((slot, Box::new(child)));
            let result = f(self);
            self.scopes.pop();
            result
        }
    }

    pub fn emit_leaf<T: Send + Sync + 'static>(&mut self, leaf_item: T) {
        let mut leaf = self.frame.spawn(self.current_id());
        leaf.insert(leaf_item);
        for (_, scope) in &self.scopes {
            scope.emit_to(&mut leaf);
        }
    }

    /// 仅发射值本身，不触发当前作用域的 emit_to（用于纯数学点等值）
    pub fn emit_raw<T: Send + Sync + 'static>(&mut self, value: T) {
        let mut leaf = self.frame.spawn(self.current_id());
        leaf.insert(value);
    }
}
```

这套设计带来三个很省心的特性：

- **进子树当场合并，出子树直接换回旧值**：哪怕中间乘了 `scale = 0` 的不可逆奇异矩阵，或者内层用 `ResetWorldTransform` 替换了 `WorldTransform`，退回兄弟分支时也能 100% 还原旧值，完全不需要求逆。
- **每个槽位只发射一次**：走到叶子时，栈里每个槽位已经是合并后的最终值，不会套了几层就发几份重复组件。
- **场景叶子走统一通道，不做额外过滤**：`VPath`、`Mesh`、`CameraFrame`、`ClearColor` 都只调 `ctx.emit_leaf(self)`。外层修改器照常发到子树里的每个叶子上，渲染侧只查自己关心的组件，多余的自动忽略。只有纯数学点 `DVec3` / `DVec2` / `Vec3` / `Vec2` 会在 CPU 上直接用 `ctx.get::<WorldTransform>()` 算好世界坐标，再调 `ctx.emit_raw(point)`。

### `LowerContext` 直接贯穿时间线

`LowerContext` 不只服务于单个物件的嵌套，它直接贯穿整棵动画运行树的求值入口 `AnimNode::eval_at(sec, &mut ctx)`：

- 遇到并行容器 **`Stack`**，为每个子轨道调用 `ctx.with_id(idx, ...)` 隔离身份，兄弟轨道的进出场不会互相干扰；
- 遇到顺序容器 **`Sequence`**，直接透传父 ID，让同一轨道上前后衔接的动画和 `hold` 区间保持同一个逻辑实体；
- 遇到时间线修饰节点 **`Scoped`**（由 `.with_scope(...)` 构造），按自身时间窗口算出当前修改器并调用 `apply_scope`，把变换、样式或广告牌模式直接作用在整棵动画子树上；
- 遇到视觉叶子 **`Leaf`**，求值出 `Eval::Output` 并立即 `.lower(ctx)`。

空间嵌套与时间编排由此共用同一套实体身份和作用域机制，详见 [Anim：定义、编排与时空作用域](./anim.md)。

### 三类角色怎么实现 `Lower`

```rust
// 1. 修改器：Transformed<T, G> 与 VStyled<T>
impl LowerScope for WorldTransform {
    fn compose(parent: &Self, child: Self) -> Self {
        Self(parent.0 * child.0)
    }
    fn emit_to(&self, leaf: &mut LeafEmitter<'_>) {
        leaf.insert(*self);
    }
}

impl<T: Lower, G: Into<DAffine3>> Lower for Transformed<T, G> {
    fn lower(self, ctx: &mut LowerContext<'_>) {
        ctx.with_scope(WorldTransform(self.transform.into()), |ctx| {
            self.inner.lower(ctx)
        });
    }
}

impl LowerScope for VStyle {
    fn emit_to(&self, leaf: &mut LeafEmitter<'_>) {
        leaf.insert(self.clone());
    }
}

impl<T: Lower> Lower for VStyled<T> {
    fn lower(self, ctx: &mut LowerContext<'_>) {
        ctx.with_scope(self.style, |ctx| self.inner.lower(ctx));
    }
}

// 2. 组织层：Vec<T>
impl<T: Lower> Lower for Vec<T> {
    fn lower(self, ctx: &mut LowerContext<'_>) {
        for (idx, item) in self.into_iter().enumerate() {
            ctx.with_id(idx, |ctx| item.lower(ctx));
        }
    }
}

// 3. 物体本体叶子：VPath / Mesh（不关心外面套了什么修改器）
impl Lower for VPath {
    fn lower(self, ctx: &mut LowerContext<'_>) {
        ctx.emit_leaf(self);
    }
}

// 4. 参数原语：Circle 只降级为纯几何 VPath，绝不注入默认 VStyle
impl Lower for Circle {
    fn lower(self, ctx: &mut LowerContext<'_>) {
        VPath::from(self).lower(ctx);
    }
}
```

注意第 4 段：`Circle::lower` 委托给 `VPath::from(self).lower(ctx)`，而 `Sphere::lower` 委托给 `Mesh::from(self).lower(ctx)`。它们都不会塞入默认的 `VStyle` / `MStyle`——这样你在外面套一层 `VStyled<Vec<Circle>>` 或时间线 `.with_scope(style)` 时，外层样式才不会被裸原语自己覆盖掉；如果确实没有任何外层样式，渲染管线会在绘制时自动回退到 `RenderVStyle::default()` / `RenderMStyle::default()`。

## `EvaluatedFrame`：一帧里存了什么

`EvaluatedFrame` 是 CPU 求值与渲染世界之间的交界。它采用按组件分列存储的 **SoA（Structure of Arrays）** 布局：**一张逻辑实体列表，加上按组件 `TypeId` 分列的连续数组**。这样同一个逻辑实体可以挂多个平行组件，不需要逐个对象装箱，下一帧也能直接复用堆内存。

```rust
/// 跨平台稳定实体标识：(source_id, part_or_nested_hash)
pub type FrameItemId = (usize, u64);

pub struct FrameEntity {
    pub id: FrameItemId,
    pub order: usize,
}

#[derive(Resource, Default)]
pub struct EvaluatedFrame {
    /// 这一帧所有存活的逻辑 Entity 及绘制顺序（只由 spawn 追加）
    entities: Vec<FrameEntity>,
    /// 按 Component TypeId 分列存的连续数组：TypedColumn<C> 内部为 Vec<(FrameItemId, C)>
    columns: HashMap<TypeId, Box<dyn ErasedColumn>>,
}

/// 绑定了单个叶子 FrameItemId 的写入手柄
pub struct LeafEmitter<'a> {
    frame: &'a mut EvaluatedFrame,
    id: FrameItemId,
}

impl LeafEmitter<'_> {
    pub fn insert<C: Send + Sync + 'static>(&mut self, component: C) {
        self.frame.insert_component(self.id, component);
    }
}
```

`EvaluatedFrame` 有三条核心约定：

1. **`order` 按实体递增**：每次 `frame.spawn(id)` 分配一个从 0 递增的绘制顺序 `order`；往同一个 `LeafEmitter` 塞再多组件，共享的都是这一个 `id` 和 `order`。
2. **同一实体与同一列中不能有重复 `FrameItemId`**：内层覆盖外层已经在 `with_scope` 的槽位替换里结算完毕；如果同一列或实体表里依然出现重复 `FrameItemId`，提取阶段会直接断言报错。
3. **跨帧复用容量**：每帧采样前调用 `EvaluatedFrame::clear()` 清空 `entities` 和各个 `TypedColumn<C>`，但保留所有底层 `Vec` 的容量给下一帧复用。

## `Extract`：三阶段同步到渲染世界

进入 `RenderSchedule::Extract` 后，渲染侧按严格顺序执行三个 `ExtractPhase` 阶段，把 `EvaluatedFrame` 同步到 Bevy 的 Render World 里：

#pele.diagram(r#"""
flowchart LR
    F["EvaluatedFrame<br/>entities + typed columns"] --> S1["1. SyncEntities<br/>sync_frame_entities<br/>管理 Entity 生灭与 SceneOrder"]
    S1 --> S2["2. ExtractComponents<br/>ExtractPlugin&lt;C&gt;<br/>按列同步各渲染组件并清理陈旧组件"]
    S2 --> S3["3. PostExtract<br/>跨组件后处理<br/>例如 BillboardPlugin 覆写 RenderTransform"]
    S3 --> P["RenderSchedule::Prepare<br/>合并上传 GPU 缓冲"]
"""#)

### 阶段 1：`ExtractPhase::SyncEntities`（`sync_frame_entities`）

由 `FrameEntitiesPlugin` 自动安装在最前面，全局维护一张共享映射表 `FrameEntities`（`HashMap<FrameItemId, Entity>`）：

- 遍历 `frame.entities()`：新出现的 `id` 就 `world.spawn(SceneOrder(entity.order))` 并记进 `FrameEntities`；已存在且 `SceneOrder` 变化时才原地更新；
- 校验 `frame.entities()` 中不存在重复 `FrameItemId`；
- 这一帧不再出现的旧 `id`，从表中删掉并 `world.despawn(entity)`。

### 阶段 2：`ExtractPhase::ExtractComponents`（`ExtractComponent` 与 `ExtractPlugin<C>`）

每个需要进入渲染世界的 CPU 组件列，都通过实现 **`ExtractComponent`** 与 `ExtractPlugin<C>` 接入：

```rust
pub trait ExtractComponent: Send + Sync + 'static {
    /// 挂到共享渲染 Entity 上的 Bevy Component（需支持相等比较以保留 Changed 追踪）
    type Target: Component + PartialEq;

    /// 将 CPU 侧求值组件转换为渲染世界组件
    fn extract(&self) -> Self::Target;
}
```

本身已经是 Bevy `Component` 的类型（如 `CameraFrame`、`ClearColor`）直接令 `type Target = Self`；需要做格式转换的类型则映射到专属渲染组件（如 `WorldTransform -> RenderTransform`、`VPath -> RenderVPath`、`VStyle -> RenderVStyle`、`Mesh -> RenderMesh`、`MStyle -> RenderMStyle`、`BillboardState -> RenderBillboard`）。

每种本体或修改器组件各自注册一次 `ExtractPlugin::<C>::default()`（`build_render_app` 默认已安装 `WorldTransform` 与 `ClearColor`，`RanimItemsPlugin` 默认安装相机、广告牌、矢量与网格四套插件）：

1. **增量写入**：遍历 `frame.column::<C>()` 中的 `(id, component)`，从共享的 `FrameEntities` 找到同一个 `Entity`，计算 `target = component.extract()`。仅当 `entity.get::<C::Target>() != Some(&target)` 时才执行 `insert`，保留 Bevy 的 `Changed<C::Target>` 增量检查。
2. **清理陈旧组件**：插件记录上一帧给哪些 `Entity` 挂过 `C::Target`。如果某个 `Entity` 这一帧仍活着，但已离开 `frame.column::<C>()`（例如去掉了 `VStyled` 包装或关闭了 `Billboard`），只调用 `entity.remove::<C::Target>()`，不销毁该 `Entity`。

### 阶段 3：`ExtractPhase::PostExtract`

`PostExtract` 在全部 `ExtractComponents` 系统跑完之后、进入 `RenderSchedule::Prepare` 之前运行，用于依赖多个已提取组件的统一后处理。

**典型范例：`BillboardPlugin`**

`BillboardPlugin` 先在 `ExtractComponents` 阶段通过 `ExtractPlugin::<BillboardState>` 提取 `RenderBillboard`，随后在 `ExtractPhase::PostExtract` 运行 `resolve_billboards`：

1. 读取本帧唯一活跃的 `(&CameraFrame, Option<&RenderTransform>)`，算出当前相机的单位垂直坐标系（右、上、后三个方向）；
2. 遍历所有带 `(&RenderBillboard, &mut RenderTransform)`（排除相机本身）的实体，用 `RenderBillboard` 里记录的 `outer_transform`（保留世界锚点与缩放，将旋转替换为面向相机的朝向）与实体上已提取的内层局部 `RenderTransform` 相乘，直接原地覆写 `RenderTransform`。

因为这一步在 `Prepare` 之前就把最终矩阵写进了通用的 `RenderTransform`，无论是矢量管线、三维网格管线还是你自己的自定义渲染插件，只要读取 `Option<&RenderTransform>`，就自动支持 `Billboard`，完全无需感知 `RenderBillboard` 的存在。

### 渲染管线怎么取数据

本体和修改器都作为平行组件挂在同一个 `Entity` 上，各条渲染管线只需在 `Prepare` 阶段的 Bevy `Query` 里声明自己关心的组件：

```rust
// 矢量管线（VItemPlugin）
Query<(&SceneOrder, &RenderVPath, Option<&RenderVStyle>, Option<&RenderTransform>)>

// 网格管线（MeshItemPlugin）
Query<(&SceneOrder, &RenderMesh, Option<&RenderMStyle>, Option<&RenderTransform>)>

// 相机管线（CameraFramePlugin）
Query<(&SceneOrder, &CameraFrame, Option<&RenderTransform>)>
```

就算你把一个 `CameraFrame` 混进 `VStyled<Node<...>>` 里，相机准备系统只查 `(&SceneOrder, &CameraFrame, Option<&RenderTransform>)`，多余的 `RenderVStyle` 不会被读到；裸的 `Circle` 没有 `RenderVStyle` 组件时，`VItemPlugin` 也会平滑回退到 `RenderVStyle::default()`。每种本体和修改器都只需注册一次，外面怎么嵌套或组合都能自动拼到同一个渲染实体上。

## 自定义类型与修改器

### 复合结构体与自定义叶子

常见基础类型（数值标量、`String`、`Vec`、`Option`、`[T; N]`、`Box`、1–15 元组、`()`、`glam` 向量/矩阵、`AlphaColor<Srgb>`、`ClearColor`）已在 `ranim-core` 中内置 `impl Lower`。

写自己的复合结构体或枚举时，直接派生 `ranim_macros::Lower`（已由 `ranim::prelude::*` 重导出）：默认按字段（及枚举变体）索引调用 `ctx.with_id(...)` 递归拍平，**不需要注册任何 `ExtractPlugin`**。只有定义全新的自定义 GPU 叶子时，才加上 `#[lower(leaf)]` 直接发射自身：

```rust
use ranim::{items::vitem::VItem, prelude::*};

// 复合 Item：自动按字段顺序算稳定子 ID 并递归拍平，零渲染配置即可绘制
#[derive(Clone, Lower)]
pub struct LabeledPin {
    pub head: VItem,
    pub stem: VItem,
}

// 自定义 GPU 叶子：直接把自己发进 EvaluatedFrame 的 PointCloud 列
#[derive(Clone, Lower)]
#[lower(leaf)]
pub struct PointCloud {
    pub positions: Vec<DVec3>,
}
```

### 物理模拟等自定义状态

弹簧、布料、N 体模拟这类自定义状态不需要碰渲染依赖，直接手写纯 CPU 的 `impl Lower`，按值把当前状态拆成内置几何发出去即可：

```rust
use ranim::{items::mesh::Sphere, prelude::*};

impl Lower for SpringState {
    fn lower(self, ctx: &mut LowerContext<'_>) {
        for (i, pos) in self.particles.into_iter().enumerate() {
            ctx.with_id(i, |ctx| {
                Sphere::new(0.08)
                    .transformed(Translation(pos))
                    .lower(ctx);
            });
        }
    }
}
```

### 编写自定义修改器

想加一种能同时套在任意物件和任意时间线 `.with_scope(...)` 上的自定义修改器，只需 CPU 侧实现 `LowerScope`（自动获得 `ApplyScope`），再在渲染侧实现 `ExtractComponent` 并注册一次 `ExtractPlugin<C>`：

```rust
use ranim::bevy_ecs::prelude::Component;
use ranim::prelude::*;
use ranim::render::extract::{ExtractComponent, ExtractPlugin};

#[derive(Clone, Copy, PartialEq)]
pub struct Tint {
    pub factor: f32,
}

impl LowerScope for Tint {
    fn compose(parent: &Self, child: Self) -> Self {
        Self { factor: parent.factor * child.factor }
    }

    fn emit_to(&self, leaf: &mut LeafEmitter<'_>) {
        leaf.insert(*self);
    }
}

pub struct Tinted<T> {
    pub inner: T,
    pub tint: Tint,
}

impl<T: Lower> Lower for Tinted<T> {
    fn lower(self, ctx: &mut LowerContext<'_>) {
        ctx.with_scope(self.tint, |ctx| self.inner.lower(ctx));
    }
}

#[derive(Component, Clone, Copy, PartialEq)]
pub struct RenderTint(pub f32);

impl ExtractComponent for Tint {
    type Target = RenderTint;

    fn extract(&self) -> Self::Target {
        RenderTint(self.factor)
    }
}
```

把 `ExtractPlugin::<Tint>::default()` 注册进 `RenderSetup` 后，自定义渲染系统就可以直接在 Bevy `Query` 里读取 `Option<&RenderTint>`，而且 `Tint` 同时可以直接传给时间线的 `.with_scope(Tint { factor: 0.5 })`，和任意内置本体及其他修改器自由组合。
