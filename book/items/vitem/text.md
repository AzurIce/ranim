# 文字与公式物件

启用 `typst` feature 后，`ranim_items::vitem` 提供两类定位清晰的文字排版物件：纯文本单字体原语 **`TextItem`**，以及面向数学公式、多行富排版与代码块变形的 **`TypstItem`**。

```toml
[dependencies]
ranim = { version = "0.3", features = ["typst"] }
```

底层由纯内存级 **`ranim-typst`** 引擎驱动：

- **零外部进程依赖**：不调用外部 `typst` 命令行工具，也不经 SVG 字符串中转，直接在内存中把 Typst 排版结果收集为二次贝塞尔矢量路径，同时保留物理 `pt` 坐标、真实基线与 `<label>` 分组；
- **内置多层缓存**：跨次编译共享 `Library` 与字体表，按 `(FontInstance, GlyphId)` 缓存归一化（`1em`）字形轮廓，并用 LRU 缓存编译结果，逐帧更新计数器或公式片段时开销极低；
- **WASM 与自定义字体注入**：默认内置嵌入式字体；在没有系统字体的环境（如浏览器 WASM）或需要加载项目自定义字体时，可调用 `ranim::typst::register_font_bytes(bytes)`（即 `ranim_typst::register_font_bytes`）将 `.ttf` / `.otf` 字节注册进全局字体表。

## 1. `TextItem`：纯文本单字体原语

定义于 `ranim_items::vitem::text`，以基线起点为局部原点 `(0, 0, 0)`、按给定的 `em_size` 惰性生成字形矢量轮廓。输入内容始终作为字面纯文本渲染，`_`、`$`、`#`、`%`、`<`、`>`、`*` 等符号不会触发任何标记语法：

```rust
use ranim::{
    anims::{creation::Write, fading::FadeIn, morph::Morph},
    color::palettes::manim,
    glam::dvec3,
    items::vitem::text::{FontStyle, FontWeight, TextFont, TextItem},
    prelude::*,
};

let font = TextFont::new(["Inter", "Noto Sans CJK SC"])
    .with_weight(FontWeight::BOLD)
    .with_style(FontStyle::Normal);

let mut title = TextItem::new("score_1 < 50% ($100)", 0.6)
    .with_font(font)
    .with(|t| {
        t.set_fill_color(manim::BLUE_C);
    })
    .transformed(Translation(dvec3(-2.5, 1.0, 0.0)));

// TextItem 直接实现 Write / Unwrite / Create / FadeIn / FadeOut / Morph：
let intro = seq![
    title.anim_mut(Write),
    title.anim_mut(Morph::to(
        TextItem::new("score_2 = 100%", 0.6).transformed(Translation(dvec3(-2.5, 1.0, 0.0)))
    )),
    title.anim_mut(FadeIn),
];
```

- **字体与修改**：`TextFont::default()` 按序回退嵌入式字体 `["New Computer Modern", "Libertinus Serif"]`，亦可通过 `with_features([("liga", 1)])` 开启 OpenType 特性。运行中可通过 `set_font`、`set_text`、`set_em_size` 更新文本内容或字号。
- **度量与逐字编排**：
  - `inline_length_em()` 返回水平方向占用的 `em` 倍数；
  - `text_box()` 返回贴合文本基线与高度的局部 `Parallelogram` 框；
  - `vitems()` / `vitems_mut()` 借用字形切片，需要逐字交错书写时可直接 `text.vitems_mut().iter_mut().map(|g| g.anim_mut(Write)).into_lagged(0.08)`。

## 2. `TypstItem`：数学公式、富排版与标签变形

定义于 `ranim_items::vitem::typst`，直接将 Typst 源码在内存中编译为矢量路径，保留原生多色填充、描边、绕数规则与 `<label>` 分组：

```rust
use ranim::{
    anims::{creation::Write, morph::Morph},
    color::palettes::manim,
    items::vitem::typst::TypstItem,
    prelude::*,
};

// 1. 通用富排版、行内公式、展示公式与代码块
let rich = TypstItem::new("#text(fill: red)[Red] and *bold*");
let eq_inline = TypstItem::math("x^2 + y^2 = 1");
let eq_display = TypstItem::math_display("integral_0^1 x^2 dif x = 1 / 3");
let inline_code = TypstItem::inline_code("app.build()");
let snippet = TypstItem::code(
    "fn main() {\n    println!(\"Ranim\");\n}",
    Some("rust"),
);
```

### 物理 `pt` 尺度与真实基线

`TypstItem` 采用固定的物理点换算比例（默认 `11pt` 对应 `0.5` 世界单位，可用 `with_pt_scale` 或 `with_em_size` 绕基线原点线性缩放），并将首行真实基线左端对齐到局部原点 `Origin`：
- 两个同字号对象（如 `#text(50pt)[ranim v0.1.0]` 与 `#text(50pt)[alpha]`）的视觉大小一致且基线自然齐平；
- `#text(24pt)[大]` 严格是 `#text(12pt)[小]` 的两倍高；
- `page_size()`、`pt_scale()` 与 `text_runs()` 提供页面尺寸与逐行排版度量。

### `<label>` 局部切片与标签优先 `Morph`

在 Typst 源码中给任意子表达式加上 `<label>` 后，既可按标签局部改色或取出切片，也能在 `Morph` 时让同名标签优先配对（即使项的位置左右互换），其余字形再按字形簇 LCS 自动对齐：

```rust
let mut lhs_eq = TypstItem::new("$ a <x> + b <y> = c $");
lhs_eq.with_label_mut("x", |v| {
    v.set_fill_color(manim::YELLOW_C);
});

let rhs_eq = TypstItem::new("$ b <y> + a <x> = c $");

let derivation = seq![
    lhs_eq.anim_mut(Write),
    lhs_eq.anim_mut(Morph::to(rhs_eq)),
];
```

### 在三维场景中制作朝向相机标签

三维镜头环绕运动时，如果想让 `TextItem` 或 `TypstItem` 标签始终正对屏幕保持可读，只需外包一层 `.billboard()` 或在时间线轨道上挂 `.with_scope(BillboardMode::ViewPlane)`（详用法见 [Billboard 与动态清屏色](../modifiers.md)）。`TypstItem` 与 `TextItem`（含任意外层修改器）均通过默认 `RanimItemsPlugin` 开箱即用渲染。
