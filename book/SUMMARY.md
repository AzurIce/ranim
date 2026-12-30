# Summary

[首页](README.md)

- [快速上手](./getting_started.md)
- [项目入口：场景库与跨平台宿主](./project-entry.md)
- [包结构与 Feature 边界](./packages.md)
- [命令行与自检工作流](./cli.md)

# 核心架构

- [架构总览：从数据到画面](./understand/README.md)
- [Item：数据、能力与三层组织](./understand/item.md)
    - [Transformed&lt;T, G&gt;：类型化变换系统](./understand/transformed.md)
- [Eval：归一化进度与求值器](./understand/eval.md)
- [Anim：定义、编排与时空作用域](./understand/anim.md)
- [Lower 与 Extract：拍平求值帧与同步渲染世界](./understand/lower-and-extract.md)
- [Render：渲染世界与 Schedule 管线](./understand/render/README.md)
    - [Schedule 渲染管线与自定义扩展](./understand/render/schedule.md)
    - [内置管线剖析：RenderVPath / RenderVStyle](./understand/render/vitem.md)
    - [内置管线剖析：RenderMesh / RenderMStyle](./understand/render/mesh_item.md)

# 内置库参考

- [内置物件（ranim-items）](./items/README.md)
    - [CameraFrame](./items/camera.md)
    - [Billboard 与动态清屏色](./items/modifiers.md)
    - [VItem 矢量族](./items/vitem/README.md)
        - [VItem](./items/vitem/vitem.md)
        - [几何原语与锚点](./items/vitem/geometry.md)
        - [SvgItem 与场景树 Node](./items/vitem/svg.md)
        - [文字与公式物件](./items/vitem/text.md)
    - [MeshItem 网格族](./items/mesh/README.md)
        - [MeshItem](./items/mesh/mesh_item.md)
        - [Surface 参数曲面](./items/mesh/surface.md)
        - [Sphere 球体](./items/mesh/sphere.md)
        - [glTF 场景导入](./items/mesh/gltf.md)
- [内置动画配方（ranim-anims）](./anims.md)

# News

- [v0.1](./news/v0.1/README.md)
- [v0.2](./news/v0.2/README.md)
- [v0.3](./news/v0.3/README.md)
