#import "notist/ssg": Page
@!Page { title: "Getting Started", template: "home" }
@!{ example: "hello_ranim" }

Ranim 是一个使用 **Rust** 编写的程序化动画引擎，受 [manim](https://github.com/3b1b/manim) 和 [JAnim](https://github.com/jkjkil4/JAnim) 启发。

- 矢量图形基于二阶贝塞尔曲线表示，使用 SDF 渲染
- 使用 wgpu，兼容多种后端图形 API
- 可编译到 WASM，支持 Web 平台
