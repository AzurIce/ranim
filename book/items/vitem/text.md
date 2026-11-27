# 文字与公式物件

启用 `typst` feature 后，`ranim_items::vitem` 提供两类互补的文字排版物件：面向单行标签与字体精细控制的 **`TextItem`**，以及面向数学公式、多行富文本与代码块变形动画的 **`TypstText`**。

```toml
[dependencies]
ranim = { version = "0.3", features = ["typst"] }
```

## 1. `TextItem`：单行规范局部文本

定义于 `ranim_items::vitem::text`，以基线起点为局部原点 `(0, 0, 0)`、按给定的 `em_size` 懒生成字形矢量轮廓：

```rust
use ranim::{
    color::palettes::manim,
    glam::dvec3,
    items::vitem::text::{FontStyle, FontWeight, TextFont, TextItem},
    prelude::*,
};

let font = TextFont::new(["Inter", "Noto Sans CJK SC"])
    .with_weight(FontWeight::BOLD)
    .with_style(FontStyle::Normal);

let title = TextItem::new("Hello, Ranim!", 0.6)
    .with_font(font)
    .with(|t| {
        t.set_fill_color(manim::BLUE_C);
    });

// TextItem 是规范局部原语，通过 Transformed 摆放位置：
let placed = title.transformed(Translation(dvec3(-2.5, 1.0, 0.0)));
```

- **默认字体**：`TextFont::default()` 按序回退嵌入式字体 `["New Computer Modern", "Libertinus Serif"]`，无需依赖宿主系统字库即可跨平台一致排版；亦可通过 `with_features([("liga", 1)])` 开启 OpenType 特性。
- **度量与转换**：
  - `inline_length_em()` 返回文本在水平方向占用的 `em` 倍数；
  - `text_box()` 返回贴合文本基线与高度的局部 `Parallelogram` 框；
  - `vitems()` 借用内部缓存的 `&[VItem]` 字形切片，`Vec::<VItem>::from(text_item)` 转移所有权（例如要对标题做逐字交错 `Write` 时，可转为 `Vec<VItem>` 后用 `.into_iter().map(|g| g.anim(Write)).into_lagged(0.08)`）。

## 2. `TypstText`：数学公式、代码块与字符级 Diff 变形

定义于 `ranim_items::vitem::typst`，直接调用内置的 Typst 编译器（带 SHA-1 LRU 缓存）将 Typst 标记源码编译为字形 `VItem` 序列：

```rust
use ranim::{
    anims::{creation::Write, morph::Morph},
    items::vitem::typst::TypstText,
    prelude::*,
};

// 1. 任意 Typst 标记与数学公式（注意 Typst 公式语法以空格分隔符号）
let mut eq1 = TypstText::new("$ (a + b)^2 $");
let eq2 = TypstText::new("$ a^2 + 2 a b + b^2 $");

// 2. 行内或带语法高亮的多行代码块便捷构造
let inline = TypstText::new_inline_code("app.build()");
let snippet = TypstText::new_multiline_code(
    "fn main() {\n    println!(\"Ranim\");\n}",
    Some("rust"),
);
```

### 字符级 Diff 对齐（`Alignable`）

`TypstText` 最大的特性在于其 `Alignable` 实现使用了 `diff-match-patch` 算法比对两端源码的可见字符序列（自动剔除空白符与背景框）：
- **相同的公共子串字形**直接一一配对平移过渡；
- **新增或删除的差异片段**在各自位置平滑对齐展开或收缩。

因此，两个长度不同的公式可以直接传入 `Morph` 实现自然流畅的公式推导动画，且 `TypstText` 直接实现了 `ApplyTransform<G>`（支持 `.shift(...)`、`.scale_to(...)`、`.move_to(...)`）：

```rust
let mut formula = TypstText::new("$ integral_0^1 x^2 dif x $");
formula.scale_uniform(1.5);

let derivation = seq![
    formula.vitems().to_vec().into_iter().map(|g| g.anim(Write)).into_lagged(0.05),
    formula.anim_mut(Morph::to(
        TypstText::new("$ [ frac(x^3, 3) ]_0^1 = frac(1, 3) $")
            .with(|f| { f.scale_uniform(1.5); })
    )),
];
```

裸 `TextItem` 与 `TypstText` 均已由默认渲染配置的 `VItemPlugin` 自动注册提取；若包裹了 `Transformed` 作为顶层帧输出，则在 `RenderSetup` 中补充对应完整类型的 `ExtractPlugin`。
