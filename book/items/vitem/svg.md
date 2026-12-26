#import "pele" as pele
# `SvgItem` 与场景树 `Node`

复杂的矢量插画（SVG）或三维装配体（glTF）天然具有分组层级。`ranim_items::hierarchy::Node` 提供通用的树状组合结构，而 `SvgItem` 则是建立在其之上的 SVG 矢量物件。

## 1. 通用场景树：`hierarchy::Node<I, G>`

`Node` 将“定位只存在于 `Transformed`”的原则从单个物件推广到树上：

```rust
pub struct Node<I, G = DAffine3> {
    pub id: Option<String>,
    pub item: Option<I>,
    pub children: Vec<Transformed<Node<I, G>, G>>,
}
```

#pele.diagram(r#"""
flowchart TB
    R["外层定位：Transformed&lt;Node, G&gt;"] --> N0["根 Node（id: root, item: None）"]
    N0 -->|"Transformed 边（组位姿）"| G1["子组 Node（id: arm）"]
    N0 -->|"Transformed 边"| L1["叶子 Node（item: Some(body)）"]
    G1 -->|"Transformed 边"| L2["叶子 Node（id: hand, item: Some(hand)）"]
"""#)

- **位姿全部住在边上**：`Node` 本身只表达拓扑结构与局部载荷 `item`；每个子节点的局部到父空间变换存储在 `children` 列表元素的 `Transformed` 包装器中。对整棵树做移动或旋转只需在根外包一层 `Transformed<Node<I, G>, G>`，复杂度为 $O(1)$，不改写任何叶子的点数据。
- **构造与寻址 API**：
  - 构造器：`Node::leaf(item)`（纯叶子）、`Node::group(children)`（纯分组帧）、`Node::branch(item, children)`，配合 `.with_id("name")` 标记名称；
  - 索引路径寻址：`node.get(&[0, 2])` / `get_mut(&[0, 2])` 返回对应子节点的 `&Transformed<Node<I, G>, G>`（同时拿到该子树的位姿与内部结构）；
  - 名称寻址：`node.by_id("hand")` / `by_id_mut("hand")`（深度优先前序首个匹配）、`by_ids("part")`（全部匹配迭代器）、`by_id_path(&["arm", "hand"])`（按层级名称路径精确定位）；
  - 扁平遍历：`placed_tree.leaves()`（`PlacedLeaves` trait）深度优先产出所有 `(DAffine3 世界矩阵, &I)` 对。
- **跨结构动画插值**：`Node` 实现了 `Alignable`、`Interpolatable`、`Opacity`、`Partial`、`Empty` 与样式转发。两棵结构不同的树在 `Morph` 对齐时，缺席的 payload 或多出的子分支会自动用对侧的全透明克隆补齐，实现平滑的子部件淡入淡出，且各子节点的局部关节位姿独立插值。

## 2. `SvgItem`：保留层级的 SVG 物件

```rust
pub struct SvgItem(Transformed<Node<VItem>, DAffine3>);
```

`SvgItem` 解析 SVG 文本（基于 `usvg`），将 `<g>` 映射为分组 `Node`、`<path>` 映射为 `VItem` 叶子，并将每个分组相对于父级的变换存放在边上：

```rust
use ranim::{color::palette::css, items::vitem::svg::SvgItem, prelude::*};

let mut svg = SvgItem::new(include_str!("logo.svg"));

// 按 SVG 元素 id 直接定位并修改局部颜色：
if let Some(wing) = svg.by_id_mut("left-wing") {
    wing.set_fill_color(css::ORANGE);
}

// 整树平移与缩放只组合根矩阵，不重写上百条贝塞尔路径点：
svg.shift(ranim::glam::DVec3::X * 2.0).scale_uniform(0.8);
```

- **`SvgItem::new(svg_str)`、`SvgItem::from_svg_scaled(svg_str, units_per_px)` 与 `SvgItem::from_tree(&usvg_tree)`**：
  - `SvgItem::new` 自动计算内容包围盒中心，并在根 `Transformed` 上组合居中平移与绕 X 轴翻转 $\pi$（将 SVG 的 Y 轴向下坐标系转为 Ranim 的 Y 轴向上坐标系）；
  - `SvgItem::from_svg_scaled` 按 `viewBox` 中心居中、翻转 Y 轴并按 `units_per_px` 缩放几何与世界单位线宽，适合保留物理尺寸或对齐共享同一 `viewBox` 的多图层 SVG；
  - `from_tree` 保持原始 SVG 坐标不做归一化；
  - `size()` 返回 SVG 的 `viewBox` 尺寸。
- **直接参与动画与底层树访问**：
  - `SvgItem` 直接转发内部树的 `Interpolatable`、`Alignable`、`Partial` 与 `Empty`，可直接绑定 `FadeIn`、`FadeOut`、`Create`、`Write` 与 `Morph`；
  - `svg.tree()` / `svg.tree_mut()` / `svg.into_tree()` 直接返回 `&Transformed<Node<VItem>, DAffine3>`，可用于精细驱动某个 `<g>` 子组的关节旋转动画；
  - `Vec::<VItem>::from(svg)` 按深度优先画家算法顺序把累积仿射矩阵烘进每条路径，适合需要把整个 SVG 打散做逐路径交错 `Write`（配合 `.into_lagged(...)`）的场景。
- **渲染配置**：`SvgItem` 及 `Node<VItem>` 均通过默认的 `VItemPlugin` 统一降级渲染。
