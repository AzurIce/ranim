# Frosted Wire Glass（夹丝压花磨砂玻璃）

一个综合验证 Ranim **ECS 渲染插件扩展架构**与 **WESL 运行时着色器注册表**的 3D 样例：在无需修改引擎源码的前提下，通过 3 个解耦的渲染插件同时实现**自定义光照系统**、**深度感知夹丝压花磨砂玻璃**（含雨滴消雾）与**全屏后处理**。

灵感与参考：
- X 作者 neilson（[`@neilsonks`](https://x.com/neilsonks)）的夹丝压花玻璃交互展示
- B 站视频：[热门 Shader 解析 01｜夹丝磨砂玻璃（Hankz__）](https://www.bilibili.com/video/BV1Z918z2EwR/)
- 雨滴高度场与有限差分法线借鉴自 Martijn Steinrucken（BigWings）的 [Heartfelt](https://www.shadertoy.com/view/ltffzl)

## 模块结构

```text
examples/frosted_wire_glass/
├── main.rs        # Native CLI 与 WASM 入口
├── scenes.rs      # 纯 CPU 场景编排（相机、晨光、4 层枝叶摆动、玻璃倾转与雨滴过渡）与 ScenesPlugin
├── foliage.rs     # 程序化晨光背景与 3D 弯曲叶片/枝条网格（无外部资产依赖）
├── render.rs      # CPU 数据项 + 三轴渲染插件总装（FrostedWireGlassRenderPlugin）
│   ├── mod lighting  # 轴 1：自定义光照（@group(1) LightingBindings + mesh shading 覆写）
│   ├── mod glass     # 轴 2：自定义透射材质（压花法线烘焙 + 4 级模糊金字塔 + ViewPhase::Transmissive）
│   └── mod vignette  # 轴 3：全屏后处理（ViewPhase::PostProcess ping-pong）
├── wesl.toml      # 供 wgsl-analyzer 解析跨包 WESL import 的配置
└── shaders/
    ├── lighting.wesl      # @group(1) @binding(1) 植物晨光 Uniform 定义
    ├── mesh_shading.wesl  # 覆写 ranim_items::mesh::shading（双面叶片 + 逆光次表面透光）
    ├── pebble_bake.wesl   # 一次性烘焙 512x512 无缝 Smooth Voronoi 橘皮压花法线图
    ├── blur.wesl          # 分离式 9-tap 高斯模糊（用于构建 4 级模糊金字塔）
    ├── pane.wesl          # 深度感知模糊 + 压花折射色散 + 夹层丝网 + 双波瓣 GGX + 雨滴
    └── vignette.wesl      # 柔和暗角与对比度润色
```

## 基于 ECS Plugin 的渲染扩展机制

Ranim 将**场景求值世界**与 **GPU 渲染世界**（Render SubApp）解耦。`scenes.rs` 只需在 `ScenesPlugin` 中通过 `RenderSetup` 向渲染端安装插件，无需触碰任何引擎内部代码：

```rust
app.insert_resource(RenderSetup::new(|render_app| {
    render_app.add_plugins((RanimItemsPlugin, render::FrostedWireGlassRenderPlugin));
}));
```

每帧渲染沿 `RenderSchedule` 的三个阶段推进：

1. **`RenderSchedule::Extract`**：任意实现 `Extract` 的 CPU 数据类型（如 `BotanicalLights`、`FrostedWireGlass`、`Transformed<MeshItem, DAffine3>`）注册 `ExtractPlugin<T>` 后，引擎会自动将其同步为 Render World 中的持久化 Entity/Component，并在离开时间线时自动清理。
2. **`RenderSchedule::Prepare`**：自定义 System 将提取到的 Component 数据写入 `WgpuBuffer` 等 GPU 资源。
3. **`RenderSchedule::View`**：按固定有序的 `ViewPhase` 依次执行渲染 Pass：

```text
Clear -> Compute -> Depth -> Color -> Resolve -> Transmissive -> PostProcess -> Overlay -> (ViewFinalize)
                                                      ^              ^
                                             FrostedWireGlass    Vignette
```

着色器层面则通过 `ShaderRegistry` Resource 统一管理 WESL 模块：引擎内置着色器以 `register_default` 注册，下游插件既可 `import ranim_render::view::*` 复用相机与深度重建函数，也可用 `register` 按模块路径覆写默认着色插槽（与插件注册顺序无关）。

### 三条正交扩展轴

#### 1. 自定义光照系统（`render::lighting::BotanicalLightingPlugin`）

- **接管 `@group(1)`**：通过插入 `LightingBindings` Resource，在 `@binding(0)` 保留 Ranim 相机 Uniform（`ViewportGpuPacket::uniform_buffer()`），在 `@binding(1)` 绑定自定义 `BotanicalLights` Uniform，为材质系统留出完整的 `@group(3)`（兼容 WebGPU 4 个 BindGroup 上限）。
- **零侵入覆写网格着色**：向 `ShaderRegistry` 注册 `"ranim_items::mesh::shading"`（`shaders/mesh_shading.wesl`），替换内置 `shade(surface: MeshSurface) -> vec4<f32>`，为所有 3D 叶片注入双面法线、林冠斑驳光影调制与暖黄绿逆光次表面透光，而无需改动 `MeshItem` 管线与几何提取。
- **动画驱动**：`ExtractPlugin<BotanicalLights>` 配合 `RenderSchedule::Prepare` 中的 `upload_botanical_lights` 实时更新晨光方向与时间。

#### 2. 自定义透射材质（`render::glass::FrostedWireGlassPlugin`）

- **接入阶段**：挂入 `ViewPhase::Transmissive`，此时不透明几何（`Color`）与 OIT 半透明（`Resolve`）均已合成完毕，玻璃可以同时折射 3D `MeshItem` 与 2D `VItem`。
- **抓取背景与共享深度**：
  - 调用 `FrameTarget::snapshot_color(&ctx, encoder)` 拷贝当前帧颜色用于后续模糊与折射采样。
  - 在绘制玻璃的 Render Pass 中使用**只读深度附件**（`depth_ops: None` + `depth_write_enabled: Some(false)`），同时将 `FrameTarget::depth_texture_view()` 绑定为 `texture_depth_2d`——在单次 Pass 内兼顾**前景硬件深度遮挡**与**片元深度采样**。
- **管线与资源复用**：所有 `wgpu::RenderPipeline` 通过 `PipelinesPool::get_or_init_with` 按 `target.color_format()` 惰性创建并跨帧缓存；4 级模糊金字塔随 `RenderDimensions` 自动按需重建。

#### 3. 可组合全屏后处理（`render::vignette::VignettePlugin`）

- 挂入 `ViewPhase::PostProcess`，调用 `FrameTarget::post_process_write(&ctx)` 取得乒乓缓冲的 `(source, destination)` 视图并执行全屏三角绘制。
- 多个后处理插件之间无需互相感知或管理中间纹理；当乒乓切换次数为奇数时，引擎内部末尾的 `ViewFinalize` 会自动把结果拷回最终输出纹理。

## 夹丝压花磨砂玻璃的渲染实现

`render::glass` 与 `shaders/` 将真实压花夹丝玻璃拆解为 6 个连续的光学步骤：

1. **一次性压花法线烘焙（`pebble_bake.wesl`）**
   首次渲染时在 GPU 上烘焙 512×512 无缝平铺 `Rgba8Unorm` 压花法线图。采用顺序无关的指数平滑最小融合（Smooth Voronoi）消除硬棱角，叠加周期 Value Noise 域扭曲与细涟漪，再经有限差分生成滚压橘皮微表面法线。片元中以双尺度旋转（37°）叠加，避免平铺重复感并让每个丝网方格内呈现 4–5 颗细腻凸包。
2. **4 级深度感知模糊金字塔（`blur.wesl` + `pane.wesl`）**
   基于 `snapshot_color` 逐级降采样并执行分离式 9-tap 高斯模糊，得到 `lvl0`（原图）到 `lvl4`（1/16 分辨率多轮宽核模糊）。片元采样 `depth_tex` 并调用 `ranim_render::view::world_pos_from_depth` 计算背面物体到玻璃表面的真实 3D 光学距离 `d`（配合 5-tap 邻域平滑消除轮廓阶跃），按 `pow(d, 0.72)` 连续插值金字塔层级，实现“**近清远雾**”。
3. **压花折射与 RGB 色散（`pane.wesl`）**
   用压花法线偏移屏幕 UV，并对 R / G / B 通道分别施加 `1.07 / 1.00 / 0.93` 倍偏移，在近景叶片边缘呈现微弱色散与晶莹颗粒折射。
4. **夹层细密方格金属丝网（`pane.wesl`）**
   横向约 54 格的细密方格丝网 UV 受前表面压花法线微折射（`glass_uv * density + refract_n * wire_refract`），使每根细丝随压花凹凸微微弯折、真正藏在玻璃夹层内；着色上先对透射光做适度遮光衰减，再按局部亮度叠加柔和银灰金属反射，避免暗部出现不真实的“发白网格”。
5. **双波瓣 GGX 微表面高光 + Schlick 菲涅尔（`pane.wesl`）**
   叠加宽柔光波瓣（左上角晨光柔和光晕）与锐利压花微闪波瓣（随玻璃倾转流动的“颗粒流光”），辅以柔和天光次级微闪与 ACES 风格高光滚降。
6. **雨滴凸透镜折射与湿痕消雾（`pane.wesl`）**
   后半段动画（2.4s–6.0s）渐入借鉴 BigWings `Heartfelt` 的双层滑落水珠与细密静态凝露高度场，通过有限差分求取水珠凸透镜法线并叠加点状高光；湿痕填平压花凹坑并消去约 82% 雾度，透出清晰的叶片与夹层丝网。

## 运行方式

```bash
# 按场景声明的 #[output(dir = "./output/frosted_wire_glass")] 渲染完整 6 秒视频与 preview.png
cargo run --example frosted_wire_glass -- output

# 交互式预览窗口
cargo run --example frosted_wire_glass -- preview

# 快速单次渲染视频（默认输出到 ./output/frosted_wire_glass_1920x1080_60.mp4）
cargo run --example frosted_wire_glass -- render frosted_wire_glass

# 渲染单帧预览（1.4s 干态 / 4.6s 雨滴态）
cargo run --example frosted_wire_glass -- render frosted_wire_glass --at 1.4 -o ./output/frosted_wire_glass/dry.png
cargo run --example frosted_wire_glass -- render frosted_wire_glass --at 4.6 -o ./output/frosted_wire_glass/rain.png
```
