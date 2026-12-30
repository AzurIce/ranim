# Private composite output example

This project demonstrates host-agnostic animation output types. `src/lib.rs`
defines `PrivateDrawing`, a complete animation output containing both vector
and mesh data. The type is private: nothing outside the library can name it,
yet the scene can still play it. By deriving `ranim::prelude::Lower`,
`PrivateDrawing` lowers directly into built-in `VPath` / `VStyle` and `Mesh` / `MStyle` columns
in `EvaluatedFrame` without any custom `RenderSetup`.

`src/main.rs` is the project binary: it assembles the App with
`ProjectPlugin`, finalizes plugin construction with `app.build()`
(`ranim::AppExt`), and hands the resulting `ranim::RanimApp` to the
free function `ranim::cmd::run_cli`, which serves the `preview`, `output`,
`render`, `app`, and `inspect` subcommands and returns command errors to the
caller. The entry point handles the result with `.unwrap()`.

## Run

From the repository root:

```sh
cargo run -p ranim-render-plugin-example -- preview
cargo run -p ranim-render-plugin-example -- render render_plugin
```

The one-second `render_plugin` scene shows the private output's red vector
square and blue mesh triangle side by side. Rendering requires a native wgpu
adapter and `ffmpeg` on `PATH`.
