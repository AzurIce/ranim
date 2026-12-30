#import "typst" as typst
#import "pele" as pele
#import "../_components/ranim/lib.not" as ranim;
# `Transformed<T, G>`：类型化变换系统

`ranim_core::transformed::Transformed<T, G>` 将**物件自身的局部数据 `T`** 与**作用在其外部的空间变换 `G`** 分开存储：

```rust
pub struct Transformed<T, G> {
    pub inner: T,
    pub transform: G,
}
```

这里的 `G` 不是固定的 `Mat4`，而是精确描述变换所属数学群的类型参数。这一设计同时解决了三个实际问题：

1. **插值质量**：刚体运动用 `Rigid`（四元数 `slerp` + 位移 `lerp`）插值时，大角度旋转全程保持刚性，不会出现 `Mat4` 逐分量线性混合导致的中间帧收缩畸变；
2. **编译期语义保护**：哪些变换能无损写回（`.bake()`）底层形状，由编译器通过 `T: ApplyTransform<G>` 静态判定；
3. **$O(1)$ 空间摆放与 GPU 实例化**：对包含数千顶点的 `MeshItem` 或上百条路径的 `SvgItem` 做位移与旋转，只更新外层 `transform`，局部几何零改写直达 GPU 顶点着色器。

## 1. 变换群阶梯与显式升级

Ranim 的模型变换止步于三维仿射群 `DAffine3`（透视投影仅属于相机 [`CameraFrame`](../items/camera.md)），五个变换群按子群包含关系构成偏序阶梯：

#pele.diagram(r#"""
flowchart LR
    T["Translation<br/>纯平移 T(3)<br/>DVec3"] --> R["Rigid<br/>刚体变换 SE(3)<br/>rotation + translation"]
    R --> S["Similarity<br/>保角相似 Sim(3)<br/>scale &gt; 0 + rotation + translation"]
    S --> A["DAffine3<br/>一般仿射 Aff(3)<br/>3×3 线性矩阵 + 平移"]
    D["Diag<br/>轴向非均匀缩放<br/>DVec3"] --> A
"""#)

- **`Translation(DVec3)`**：纯平移，组合为向量相加；
- **`Rigid { rotation: DQuat, translation: DVec3 }`**：刚体变换（旋转 + 平移），保持距离与角度不变；
- **`Similarity { scale: f64, rotation: DQuat, translation: DVec3 }`**：正均匀缩放（`scale > 0`）+ 旋转 + 平移，保持角度与长度比不变；
- **`Diag(DVec3)`**：沿坐标轴的非均匀缩放。注意旋转与非均匀缩放的复合 $R_1 D R_2$ 一般会产生剪切（shear），不再是纯轴向缩放，因此 `Diag` **不是** `Similarity` 的子群，只能嵌入 `DAffine3`；
- **`DAffine3`**：一般三维仿射变换（支持非均匀缩放、旋转、反射、剪切与平移的任意组合）。

所有群都实现 `TransformGroup`，遵循**列向量左乘约定**——`outer.compose(&inner)` 等价于矩阵乘法：

#typst.math<Block>(r#"""
op("compose")(g_"outer", g_"inner") = g_"outer" g_"inner"
"""#)

即先对点施加 $g_"inner"$，再施加 $g_"outer"$。例如在 `Similarity` 中，外层的缩放和旋转同样会作用于内层的平移分量（$s (R bold(t)_"inner") + bold(t)_"outer"$），而非简单把字段分别相加。

## 2. 构造、组合顺序与类型升级

### 构造包装器

通过 prelude 中的 `TransformedExt::transformed`（或 `Transformed::new`）附加变换，包装器的 `G` 直接由传入参数决定：

```rust
use ranim::{glam::{DAffine3, DVec3, dvec3}, prelude::*};

// 类型为 Transformed<Circle, Translation>
let placed = Circle::new(1.5).transformed(Translation(dvec3(2.0, 1.0, 0.0)));

// 需要后续同时做旋转和平移时，选用 Rigid（或 Similarity / DAffine3）作为存储群：
let mut rigid_sq = Square::new(2.0).transformed(Rigid::IDENTITY);
```

### 外乘（Outer）与内乘（Inner）

设包装器当前变换为 $F$，新变换为 $H$（要求 `G: From<H>`，即 $H$ 是当前存储群 $G$ 的子群）：

- **`item.compose_outer(h)`**：左乘更新 $F' = H F$（在**世界坐标系**下继续追加变换）；
- **`item.compose_inner(h)`**：右乘更新 $F' = F H$（在物件**局部坐标系**下先做变换，再经过已有的 $F$）。

`Transformed<T, G>` 的 `ApplyTransform<H>` 实现采用 **`compose_outer`**，因此所有的便捷操作方法（`.shift(...)`、`.rotate_on_axis(...)`、`.scale_uniform(...)`、`.scale(...)`）都在世界空间下按调用顺序向外叠加：

```rust
let mut sq = Square::new(2.0).transformed(Similarity::IDENTITY);
sq.shift(DVec3::X * 2.0)       // Translation 嵌入 Similarity，左乘平移
  .rotate_on_z(0.8)            // Rigid 嵌入 Similarity，绕世界原点旋转
  .scale_uniform(1.5);         // 仍在 Transformed<Square, Similarity> 内闭合
```

下图对比了已偏移的方块分别调用 `compose_inner`（左，绕局部中心自转）与 `compose_outer`（右，绕世界原点公转）的实时轨迹：

#ranim.example("doc_transformed", "outer_vs_inner")

### 不隐式加宽，按需显式升级

对 `Transformed<_, Similarity>` 调用非均匀 `.scale(dvec3(2.0, 1.0, 1.0))` 会在**编译期直接拒绝**——因为 `Diag` 不能嵌入 `Similarity`，框架绝不会在背后偷偷改变变量的类型。

当确实需要进入更宽的变换群时，使用已为阶梯中所有有向边实现的无损 `.into()`（或通用的 `.map_transform(...)`）：

```rust
let narrow: Transformed<Square, Translation> = Square::new(2.0).transformed(Translation(DVec3::X));

// 显式无损升级到 DAffine3 后即可叠加任意非均匀缩放：
let mut wide: Transformed<Square, DAffine3> = narrow.into();
wide.scale(dvec3(2.0, 0.5, 1.0));
```

反过来，若要将动态计算得到的 `DAffine3` 收窄回 `Similarity`（检查无剪切、无反射且三轴缩放相等），可使用受检转换 `Similarity::try_from(affine)`。

## 3. `ApplyTransform<G>` 与编译期 `.bake()`

`ApplyTransform<G>` 表示“类型 `T` 能把变换 `G` 直接吸收进自身字段”。各个操作 Trait 均由它自动派生：

| 操作 Trait 及核心方法 | 对应的变换群约束 |
|---|---|
| `ShiftTransform::shift(offset)`（及 `move_to` / `move_next_to` / `with_origin`） | `T: ApplyTransform<Translation>` |
| `RotateTransform::rotate_on_axis(axis, angle)`（及 `rotate_on_x/y/z`） | `T: ApplyTransform<Rigid>` |
| `UniformScaleTransform::scale_uniform(s)` | `T: ApplyTransform<Similarity>` |
| `ScaleTransform::scale(vec3)`（及 `scale_to` / `scale_with_stroke`） | `T: ApplyTransform<Diag>` |

`Transformed<T, G>::bake(self) -> T` 的签名直接要求 `T: ApplyTransform<G>`：

```rust
pub fn bake(self) -> T
where
    T: ApplyTransform<G>;
```

因此**能不能脱掉包装器把变换写进底层几何，完全是编译期静态检查**：

| 底层类型 `T` | 实现的 `ApplyTransform` 范围 | 可 `.bake()` 的包装群 `G` |
|---|---|---|
| `VItem`、`Polygon`、`Line`、`Parallelogram`<br/>`MeshItem`、`Surface`、`SvgItem`、`TypstItem`、`DVec3` | `G: Into<DAffine3>`（仿射闭包） | 全部五个群（含 `Diag` 与 `DAffine3`；`MeshItem` 会同步按逆转置矩阵更新顶点法线） |
| `ArcBetweenPoints` | `G: Into<Similarity>`（相似闭包） | `Translation`、`Rigid`、`Similarity`（非均匀缩放会把圆弧变成椭圆弧，故编译期禁止 bake `Diag` / `DAffine3`） |
| `Circle`、`Arc`、`Ellipse`、`EllipticArc`<br/>`Square`、`Rectangle`、`RegularPolygon`<br/>`Sphere`、`TextItem` | 不实现 `ApplyTransform`（不含位置字段） | 保持外挂 `Transformed<T, G>` 即可渲染；若需烘入点数据，先调用 `.map_inner(VItem::from).bake()` 或 `MeshItem::from` |

> [!NOTE]
> `Circle::scale(k)`、`Square::scale(k)` 与 `Rectangle::scale_axes(dvec2)` 是对原语自身固有尺寸字段（`radius`、`size`）的直接编辑，不涉及外部位姿矩阵。

## 4. 插值契约：位姿插值 vs 形态 Morph

当两端都是同类型的 `Transformed<T, G>` 时，`Interpolatable` 对内部物件与外部变换**分别独立插值**：

```rust
impl<T: Interpolatable, G: Interpolatable> Interpolatable for Transformed<T, G> {
    fn lerp(&self, target: &Self, t: f64) -> Self {
        Self {
            inner: self.inner.lerp(&target.inner, t),
            transform: self.transform.lerp(&target.transform, t),
        }
    }
}
```

由此形成两种清晰可选的动画过渡语义：

| 过渡方式 | 代码表示 | 视觉效果 |
|---|---|---|
| **位姿插值（刚体/参数运动）** | 对 `Transformed<T, G>` 做 `Morph`（推荐 `G = Rigid` 或 `Similarity`） | 局部几何保持不变（或仅插值半径/颜色等固有参数），运动沿着平移与四元数旋转球面路径平滑过渡 |
| **形态变形（世界空间逐点 Morph）** | 先 `.bake()`（或转为裸 `VItem` / `MeshItem`）再做 `Morph` | 两端所有控制点在世界空间沿直线逐点插值，适合正方形变成圆、平面翻折变形等经典 Manim 效果 |

下面的交互预览直观对比了大角度旋转下 **左侧 `Transformed<Square, Rigid>` 刚体位姿插值** 与 **右侧 `.bake()` 后 `VItem` 逐点线性 Morph** 的差异（可拖动进度条观察中间帧）：

#ranim.example("doc_transformed", "pose_vs_morph")

## 5. 能力转发、`Lower` 拍平与作用域变换

`Transformed<T, G>` 自动转发了日常动画与布局所需的绝大多数 Trait：

- **样式与创建动画**：转发 `Opacity`、`FillColor`、`StrokeColor`、`StrokeWidth`、`Alignable`、`Partial`（在 `inner` 局部空间截取片段并原样保留外层位姿）与 `Empty`（`T::empty()` 配 `G::identity()`），因此被包裹的 `VItem` 可以直接传入 `FadeIn`、`Create`、`Write`、`Morph` 和 `Rotate`；
- **包围盒与锚点**：`Aabb` 将 `inner.aabb()` 的八个角点变换到外部空间后重新取极值（空几何安全返回 `None`）；`Centroid`、`Origin` 与椭圆 `Focus` 先在 `inner` 局部空间定位，再乘外层变换得到世界坐标；
- **零配置 `Lower` 与渲染提取**：`Transformed<T, G>` 实现了 `Lower`——降级时把 `WorldTransform(self.transform.into())` 压入 `LowerContext` 的作用域栈（多层嵌套自动左乘合并，退出子树时完整恢复旧值，哪怕中间出现 `scale = 0` 的奇异矩阵也不需要求逆）。渲染底座默认已安装 `ExtractPlugin::<WorldTransform>`，自动同步到共享渲染实体的 `RenderTransform` 组件上（局部顶点零改写）。因此无论套在 `Circle`、`VItem`、`MeshItem`、`CameraFrame` 还是任意 `Vec` / `Node` 外面，都**无需注册任何 `ExtractPlugin`**，详见 [Lower 与 Extract](./lower-and-extract.md)。

### 与 `Billboard` 及时间线 `.with_scope(...)` 的配合

- **与 `Billboard` 的内外边界**：包在 `Billboard` 外面的 `Transformed` 决定广告牌在世界空间中的锚点位置与缩放（其旋转分量由相机朝向替代）；包在 `Billboard` 里面的 `Transformed` 则留在面向相机之后的局部平面内生效，详见 [Billboard 与动态清屏色](../items/modifiers.md)。
- **时间线级作用域变换**：不想把位姿包进每个物件类型里，或者想让一整条 `seq!` / `stack!` 轨道一起移动、缩放、公转时，直接在动画节点外层调用 `.with_scope(...)` 配合 `scope::transform(tf)`、`scope::shift(delta)`、`scope::scale(factor, pivot)` / `scope::scale_uniform(f, pivot)`、`scope::rotate(angle, axis, pivot)`、`scope::transform_lerp(from, to)` 或 `scope::transform_eval(e)` 即可，详见 [Anim：定义、编排与时空作用域](./anim.md)。
