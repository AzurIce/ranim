# glTF 场景导入

启用 `gltf` feature 后，`ranim_items::mesh::gltf` 支持将 glTF 2.0（`.glb` 二进制单文件或带外部 `.bin` 的 `.gltf`）三维模型导入为保留完整节点层级与局部变换的 [`Node<MeshItem>`](../vitem/svg.md) 场景树。

```toml
[dependencies]
ranim = { version = "0.3", features = ["gltf"] }
```

## 1. 加载与双寻址（`GltfTree`）

模块提供两个入口：从磁盘路径读取的 `node_tree_from_path`，以及无磁盘 I/O（适合 `include_bytes!` 或 WASM 内存加载）的 `node_tree_from_gltf`：

```rust
use ranim::{
    color::palettes::manim,
    glam::DAffine3,
    items::{
        RanimItemsPlugin,
        hierarchy::Node,
        mesh::{MeshItem, gltf::{gltf, node_tree_from_gltf, node_tree_from_path}},
    },
    prelude::*,
    render::{RenderSetup, extract::ExtractPlugin},
};

// 方式 A：从文件路径加载 .glb / .gltf
let mut imported = node_tree_from_path("assets/models/generator.glb")?;

// 方式 B：从内嵌字节加载（WASM 与原生通用）
let raw = include_bytes!("../../../assets/models/generator.glb");
let parsed = gltf::Gltf::from_slice(raw)?;
let blob = parsed.blob.clone();
let mut imported = node_tree_from_gltf(&parsed.document, |buf| match buf.source() {
    gltf::buffer::Source::Bin => blob.as_deref(),
    gltf::buffer::Source::Uri(_) => None,
});
```

返回的 `GltfTree`（`Deref` 到 `Node<MeshItem>`）同时支持**按名称寻址**与**按 glTF 文档节点索引寻址**：

- **按节点名称（`Node::by_id` / `by_id_mut`）**：查找建模软件中命名的部件，例如旋转某个齿轮子节点的局部变换或修改颜色：
  ```rust
  if let Some(rotor) = imported.tree.by_id_mut("rotor") {
      rotor.rotate_on_z(1.2);
      rotor.set_fill_color(manim::YELLOW_C);
  }
  ```
- **按文档节点索引（`GltfTree::node(idx)` / `node_mut(idx)`）**：glTF 规范中的动画通道与骨骼关节通过节点数组下标引用目标，`imported.node_mut(3)` 可精确取得第 3 号节点对应的 `&mut Transformed<Node<MeshItem>, DAffine3>`。

## 2. 坐标系转换与渲染注册

- **自动 Y-up 转 Z-up**：glTF 2.0 规范强制使用右手 Y-up 坐标系，而 Ranim 3D 场景采用右手 Z-up。导入器会自动把绕 X 轴旋转 $+pi / 2$ 组合进场景根节点的外层变换中，使导入的模型默认正立且无需改写任何顶点坐标。
- **注册渲染插件**：因为导入结果是 `Node<MeshItem>`（通常还会外包一层 `Transformed<Node<MeshItem>, DAffine3>` 做整体摆放），需在项目的 `RenderSetup` 中显式注册该完整类型的 `ExtractPlugin`（完整示例见 `examples/gltf_showcase`）：

```rust
app.insert_resource(RenderSetup::new(|render_app| {
    render_app.add_plugins((
        RanimItemsPlugin,
        ExtractPlugin::<Node<MeshItem>>::default(),
        ExtractPlugin::<Transformed<Node<MeshItem>, DAffine3>>::default(),
    ));
}));
```

## 3. 属性映射与当前边界

| glTF 2.0 概念 | Ranim 映射结果 |
|---|---|
| Node `matrix` 或 `translation / rotation / scale` | 子节点边上的 `Transformed<Node<MeshItem>, DAffine3>` |
| Node `name`（空时回退到 Mesh `name`） | `Node::id` |
| 单 Primitive 的 Mesh | 节点自身的 `item: Some(MeshItem)`（读取 `POSITION`、索引、`NORMAL`、`COLOR_0`） |
| 多 Primitive 的 Mesh | 拆分为当前节点下的一组单位矩阵兄弟叶子节点 |

当前导入器仅解析默认场景的静态几何层级与顶点色（`COLOR_0`，未提供时可通过 `set_fill_color` 赋予颜色）；相机、灯光、PBR 材质贴图、蒙皮（skins）、变形目标（morph targets）、`data:` URI 与 Draco 压缩扩展暂不解析。
