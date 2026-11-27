#import "./lib.not" as typst;
# Typst

modules/typst/ 提供浏览器端的 Typst 数学与通用 SVG 呈现。lib.not 声明：

```markdown
fn math<C: Type = InlineContent>(text: String) -> C;
fn svg(source: String) -> BlockContent;
```

组件接收不带外围 `$` 的 Typst 数学源码，经 WASM 编译为 SVG。C 是编译期 Type 参数，默认 InlineContent；`<BlockContent>` 显式选择块级结果。它与 notist.math、katex.math 具有相同的调用契约，可直接调用或通过 replace 扩展 替换内置节点。

## 数学

Fraction: #typst.math("frac(a, b)"). Root: #typst.math("sqrt(x^2 + y^2)").

Sum: #typst.math("sum_(i=1)^n i = frac(n(n+1), 2)"). Matrix: #typst.math("mat(1, 2; 3, 4)").

块级公式显式选择输出类别：

#typst.math<Block>("sum_(i=1)^n i = frac(n(n+1), 2)")

另一个块级实例：

#typst.math<Block>("frac(a, b)")

## 完整 Typst 源码

typst.svg(source) 接收完整 Typst markup 源码，支持文字、公式、表格、绘图和包导入，返回块级 SVG。默认页面按内容确定尺寸、无页边距、背景透明；默认字号 12pt，正文字体为 Libertinus Serif 与 Noto Serif CJK SC，数学字体为 New Computer Modern Math。源码中的 set 规则可以覆盖这些默认值。多页内容按页纵向呈现；超宽内容随容器等比缩小。

#typst.svg(r#"""
#set text(size: 16pt)
#rect(inset: 12pt, radius: 5pt, stroke: rgb("#829184"))[
  通用 Typst SVG：$sum_(i=1)^n i = frac(n(n+1), 2)$
]
"""#)

### Fletcher 绘图

[Fletcher](https://typst.app/universe/package/fletcher/) 是基于 CeTZ 的 Typst 绘图包。源码直接写固定版本 import；节点按行列坐标放置，可以同时固定每列的竖向轴线与同一行的高度：

#typst.svg(r#"""
#import "@preview/fletcher:0.5.8": diagram, node, edge
#diagram(
  spacing: (28mm, 10mm),
  node-stroke: 0.6pt,
  node((0, 0), [Markup 前端], name: <markup>, corner-radius: 3pt),
  node((1, 0), [Code 前端], name: <code>, corner-radius: 3pt),
  node((0, 1), [Markup IR₁], name: <ir>, corner-radius: 3pt),
  node((1, 1), [Code Expr 树], name: <expr>, corner-radius: 3pt),
  edge(<code>, <markup>, "->", [Parse / Lower]),
  edge(<markup>, <ir>, "->"),
  edge(<ir>, <expr>, "->", [IR₁]),
  edge(<code>, <expr>, "->"),
)
"""#)

包在浏览器首次编译到 import 时由 typst.ts 的 FetchPackageRegistry 从 packages.typst.org 下载，并在编译器内存中缓存。Fletcher 的 CeTZ 等传递依赖也按各自的固定版本下载；多个 SVG 共用一个编译器和包缓存。刷新页面后内存缓存重建，网络请求仍可利用浏览器 HTTP 缓存。Fletcher 无须集成进 WebComponent 的 JavaScript，也无须在 Notist 构建时下载。

静态 HTML 导出只发布组件和 Typst 源码，实际编译发生在浏览器。当前入口支持 @preview 包；相对 import、read 和 image 仅能访问编译器已有的虚拟文件，不会自动读取 Notist 项目目录或网页旁的文件。离线部署需另外准备编译器、字体和包资源，并配置本地包加载；当前默认加载方式需要网络。

## 模块使用与输出选择

本页通过 `#import` 显式导入同目录 lib.not，使用 typst.math 直接调用。其他项目的 Code 入口显式导入：

```markdown
import "../modules/typst/lib.not" as typst;
```

Markup 可以直接写 `#typst.math("x")`。要让内置 math 及 `$...$` 使用此实现，在根 Notist.toml 显式选择同签名映射：

```toml
[[extensions]]
kind = "replace"
imports = { typst = "./lib.not" }
from = "notist.math"
to = "typst.math"
```

import 不自动启用映射。替换保留原语义身份、公式原文与源码范围，不转换数学方言；Typst 使用 Typst 数学语法，KaTeX 使用 LaTeX。模块规则见 [本地模块](https://github.com/AzurIce/notist/blob/main/docs/modules.md)，映射规则见 [函数映射](https://github.com/AzurIce/notist/blob/main/docs/designs/extensions.md)。

## 组件实现

math/index.js 默认导出 HTMLElement 类；math/compiler.js 负责延迟加载、共享数学编译器和串行编译。公式与 block 参数通过 sys.inputs 传入固定 Typst 模板，公式按 math 模式解析，不拼接到模板源码里；block 为 true 时使用 Typst 的显示公式排版。

svg/index.js 是通用源码入口的 HTMLElement 类，svg/runtime.js 为页面内多个 SVG 共用一个 module Worker；svg/compiler.js 在 Worker 内串行编译和导出 SVG。包加载使用同步文件接口，WASM 编译和包下载均在 Worker 中执行。通用 SVG 的编译器与数学入口的编译器分别管理源码、字体与缓存。

组件使用 [typst.ts](https://github.com/Myriad-Dreamin/typst.ts) 的 0.7.0 浏览器模块、编译器 WASM 与 SVG renderer WASM，及 typst-assets / typst-dev-assets v0.13.1 的字体。固定版本资源从 CDN 加载，首次呈现需要网络；编译器 WASM 约 28 MB。

SVG 随继承的字号缩放，行内公式通过 Typst 元数据取得基线，并包含超出段落边界的公式笔画。块级公式居中显示。公式源码用作 SVG 的无障碍标签。`notist-text`、`notist-content` 属性更新与重连重新呈现；过期任务不覆盖新内容。公式错误或依赖加载失败时保留原文并显示错误，后续有效公式仍可呈现。

通用 SVG 保留 Typst 指定的排版尺寸，随容器宽度缩小，且渲染高度不超过视口的 85%（保持宽高比，居中显示）；notist-source 属性更新与重连重新编译。源码作为无障碍标签，错误时保留源码并显示诊断；一个编译失败不阻塞其他 SVG。renderedSvg 在当前输入成功绘制且组件连接时返回 SVG，更新中、失败或空输入时返回 null。

## 构建与验证

这个模块无需单独的构建步骤。CLI 发布实际使用的 math/ 和 svg/ 组件目录及各自资源：

```sh
cargo run -p notist-cli -- check modules/typst/README.md
cargo run -p notist-cli -- html modules/typst/README.md --out-dir target/typst-demo
python3 -m http.server
```

通过 HTTP 打开 /target/typst-demo/。Web 预览资源根填写 ../modules/typst/，输出配置留空，文档路径填写 README.md。

浏览器验证使用 modules/typst/tests/browser.cjs 和 modules/typst/tests/svg-browser.cjs，运行前导出上述页面、构建 web/pkg 并通过 HTTP 服务仓库。Playwright 须在 NODE_PATH 上可用；NOTIST_TEST_URL 指定服务地址，NOTIST_CHROMIUM 指定 Chromium 路径。
