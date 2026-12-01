# Ranim Example Component

在 Ranim Book 章节中直接嵌入 `<ranim-viewport>` + `<ranim-controls>` 实时 WebGPU 预览。

## 签名

```not
fn example(
    name: String,
    scene: String = "",
    timeline: Bool = false,
) -> Block;
```

- `name`：根 `Cargo.toml` 中注册的 `[[example]]` 名称（例如 `"doc_transformed"` 或 `"arc"`）。
- `scene`：要加载的 `#[scene]` 名称；留空时默认加载该示例注册的第一个场景。
- `timeline`：是否默认展开控制栏下方的动画时间轴面板。

## 用法

```markdown
#import "../_components/ranim/lib.not" as ranim;

#ranim.example("doc_transformed", "pose_vs_morph")

#ranim.example("doc_anim", "containers", true)
```

## 构建与预览

- 纯文档构建（无需编译 WASM，秒级完成）：`just book`
- 编译全书引用到的 WASM 预览包并启动热预览服务器：`just book-preview`
- 仅重新编译指定示例的 WASM 包：`cargo examples build --book doc_transformed`
