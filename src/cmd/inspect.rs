use anyhow::Result;
use clap::{Subcommand, ValueEnum};
use ranim::{
    App, AppExt, SceneConstructor,
    core::{
        animation::def_node::{AnimDefNode, AnimDefNodeContent},
        frame::{EvaluatedFrame, FrameEntity, FrameItemId},
        lower::WorldTransform,
        utils::rate_functions,
    },
};
#[cfg(feature = "items")]
use ranim::{
    color::{AlphaColor, Srgb},
    core::{
        anchor::Aabb,
        components::{rgba::Rgba, vpoint::VPointVec},
        traits::ApplyTransform,
        utils::bezier::get_subpath_closed_flag,
    },
    glam::{DAffine3, DMat4, DVec3, Mat3, Mat4},
    items::{
        billboard::{self, BillboardMode, BillboardState},
        camera::CameraFrame,
        mesh::{
            self,
            render::{RenderMStyle, RenderMesh},
        },
        vitem::{
            self,
            render::{RenderVPath, RenderVStyle, vitem_normal_from_points},
        },
    },
};
use serde::Serialize;

use super::cli::select_scene;

/// Output format for `ranim inspect` subcommands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, ValueEnum)]
pub enum FormatArg {
    /// Human-readable text output.
    #[default]
    Text,
    /// JSON output.
    Json,
}

/// `inspect` subcommands: list scenes, print an animation tree, or dump an
/// evaluated frame.
#[derive(Debug, Subcommand)]
pub enum InspectCommand {
    /// List available scenes and their output summaries without constructing scenes.
    Scenes {
        /// Output format.
        #[arg(long, value_enum, default_value_t = FormatArg::Text)]
        format: FormatArg,
    },
    /// Build a scene and print its hierarchical animation tree.
    Tree {
        /// Scene name. Optional when the project contains exactly one scene.
        scene: Option<String>,
        /// Output format.
        #[arg(long, value_enum, default_value_t = FormatArg::Text)]
        format: FormatArg,
    },
    /// Sample a scene at a time and print the evaluated frame items.
    Frame {
        /// Scene name.
        scene: String,
        /// Sample time in seconds.
        #[arg(long)]
        at: f64,
        /// Output format.
        #[arg(long, value_enum, default_value_t = FormatArg::Text)]
        format: FormatArg,
        /// Include full geometry data (points, indices, colors, normals).
        #[arg(long)]
        verbose: bool,
    },
}

/// Run an `inspect` subcommand against the project.
pub fn inspect_command(app: &App, command: InspectCommand) -> Result<()> {
    match command {
        InspectCommand::Scenes { format } => scenes_command(app, format),
        InspectCommand::Tree { scene, format } => tree_command(app, scene.as_deref(), format),
        InspectCommand::Frame {
            scene,
            at,
            format,
            verbose,
        } => frame_command(app, &scene, at, format, verbose),
    }
}

// MARK: Scenes

#[derive(Debug, Serialize)]
struct ScenesOutput {
    schema_version: u32,
    scenes: Vec<SceneDto>,
}

#[derive(Debug, Serialize)]
struct SceneDto {
    name: String,
    clear_color: String,
    outputs: Vec<OutputDto>,
}

#[derive(Debug, Serialize)]
struct OutputDto {
    width: u32,
    height: u32,
    fps: u32,
    format: String,
    dir: String,
    name_template: String,
    save_frames: bool,
}

const DEFAULT_NAME_TEMPLATE: &str = "{name}_{width}x{height}_{fps}";

fn scenes_output(app: &App) -> ScenesOutput {
    let scenes = app
        .scenes()
        .iter()
        .map(|scene| SceneDto {
            name: scene.name.clone(),
            clear_color: scene.config.clear_color.clone(),
            outputs: scene
                .outputs
                .iter()
                .map(|output| OutputDto {
                    width: output.width,
                    height: output.height,
                    fps: output.fps,
                    format: output.format.to_string(),
                    dir: output.dir.clone(),
                    name_template: output
                        .name_template
                        .clone()
                        .unwrap_or_else(|| DEFAULT_NAME_TEMPLATE.to_string()),
                    save_frames: output.save_frames,
                })
                .collect(),
        })
        .collect();
    ScenesOutput {
        schema_version: 1,
        scenes,
    }
}

fn scenes_command(app: &App, format: FormatArg) -> Result<()> {
    let output = scenes_output(app);
    match format {
        FormatArg::Json => print_json(&output),
        FormatArg::Text => {
            for scene in &output.scenes {
                println!("scene {}", scene.name);
                println!("  clear_color: {}", scene.clear_color);
                println!("  outputs:");
                if scene.outputs.is_empty() {
                    println!("    (none)");
                }
                for output in &scene.outputs {
                    println!(
                        "    - {}x{} @{}fps {} -> {} save_frames={} name_template=\"{}\"",
                        output.width,
                        output.height,
                        output.fps,
                        output.format,
                        output.dir,
                        output.save_frames,
                        output.name_template
                    );
                }
            }
            Ok(())
        }
    }
}

// MARK: Tree

#[derive(Debug, Serialize)]
struct TreeOutput {
    schema_version: u32,
    scene: String,
    total_secs: f64,
    time_marks: Vec<TimeMarkDto>,
    tree: Vec<TreeNodeDto>,
}

#[derive(Debug, Serialize)]
struct TimeMarkDto {
    sec: f64,
    kind: String,
    label: String,
}

#[derive(Debug, Serialize)]
struct ScopeDto {
    name: String,
    is_static: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    range: Option<[f64; 2]>,
    rate_func: String,
    hold_after: bool,
}

#[derive(Debug, Serialize)]
struct TreeNodeDto {
    path: Vec<usize>,
    kind: String,
    anim_name: String,
    /// Animation body playback window (`play_start..play_end`).
    range: [f64; 2],
    /// Leading hold duration before `range[0]` (clamped at `alpha = 0`).
    hold_before: f64,
    /// Trailing hold duration after `range[1]` (clamped at `alpha = 1`).
    hold_after: f64,
    /// Total active window including holds (`[range[0] - hold_before, range[1] + hold_after]`).
    active_range: [f64; 2],
    content_duration_secs: f64,
    rate_func: String,
    enabled: bool,
    /// Scope modifier metadata for `"scoped"` nodes.
    #[serde(skip_serializing_if = "Option::is_none")]
    scope: Option<ScopeDto>,
    /// Content step of iterative segments (`1/N` progress per step); absent
    /// for other nodes.
    #[serde(skip_serializing_if = "Option::is_none")]
    sim_step: Option<f64>,
    children: Vec<TreeNodeDto>,
}

fn tree_output(
    scene_name: String,
    total_secs: f64,
    time_marks: Vec<TimeMarkDto>,
    definitions: &[AnimDefNode],
) -> TreeOutput {
    TreeOutput {
        schema_version: 2,
        scene: scene_name,
        total_secs,
        time_marks,
        tree: definitions
            .iter()
            .enumerate()
            .map(|(idx, definition)| definition_to_tree_node(definition, vec![idx]))
            .collect(),
    }
}

fn definition_to_tree_node(info: &AnimDefNode, path: Vec<usize>) -> TreeNodeDto {
    let content_duration_secs = info.content_duration_secs();
    let scope = info.scope_def().map(|scope| ScopeDto {
        name: scope.scope_name().to_owned(),
        is_static: scope.is_static(),
        range: scope
            .resolved_window(content_duration_secs)
            .map(|window| range_to_array(&window)),
        rate_func: rate_func_name(scope.rate_func()).to_string(),
        hold_after: scope.hold_after(),
    });
    TreeNodeDto {
        path: path.clone(),
        kind: animation_kind_str(info).to_string(),
        anim_name: info.anim_name().to_owned(),
        range: range_to_array(&info.time_range()),
        hold_before: info.hold_before(),
        hold_after: info.hold_after(),
        active_range: range_to_array(&info.active_range()),
        content_duration_secs,
        rate_func: rate_func_name(info.rate_func()).to_string(),
        enabled: info.enabled(),
        scope,
        sim_step: info.sim_step(),
        children: info
            .definitions()
            .iter()
            .enumerate()
            .map(|(idx, child)| {
                let mut child_path = path.clone();
                child_path.push(idx);
                definition_to_tree_node(child, child_path)
            })
            .collect(),
    }
}

fn range_to_array(range: &std::ops::Range<f64>) -> [f64; 2] {
    [range.start, range.end]
}

fn animation_kind_str(node: &AnimDefNode) -> &'static str {
    match &node.content {
        AnimDefNodeContent::Stack(_) => "stack",
        AnimDefNodeContent::Sequence(_) => "sequence",
        AnimDefNodeContent::Scoped { .. } => "scoped",
        AnimDefNodeContent::Tagged { .. } => "tagged",
        AnimDefNodeContent::Derived(_) => "derived",
        AnimDefNodeContent::DerivedScoped { .. } => "derived_scoped",
        AnimDefNodeContent::Leaf(_) => {
            if node.is_audio() {
                "audio"
            } else {
                "anim"
            }
        }
    }
}

fn rate_func_name(rate_func: fn(f64) -> f64) -> &'static str {
    // Function pointers are opaque in Rust and addresses are not guaranteed to
    // be comparable across codegen units, so identify the known rate functions
    // by their values on a small probe set instead.
    const PROBE_POINTS: [f64; 6] = [0.0, 0.1, 0.25, 0.5, 0.75, 1.0];
    type KnownRateFunc = (&'static str, fn(f64) -> f64);
    const KNOWN: &[KnownRateFunc] = &[
        ("linear", rate_functions::linear),
        ("smooth", rate_functions::smooth),
        ("ease_in_quad", rate_functions::ease_in_quad),
        ("ease_out_quad", rate_functions::ease_out_quad),
        ("ease_in_out_quad", rate_functions::ease_in_out_quad),
        ("ease_in_cubic", rate_functions::ease_in_cubic),
        ("ease_out_cubic", rate_functions::ease_out_cubic),
        ("ease_in_out_cubic", rate_functions::ease_in_out_cubic),
    ];

    KNOWN
        .iter()
        .find(|(_, known)| {
            PROBE_POINTS
                .iter()
                .all(|&point| (known(point) - rate_func(point)).abs() < 1e-12)
        })
        .map(|(name, _)| *name)
        .unwrap_or("custom")
}

fn short_anim_name(anim_name: &str) -> &str {
    let without_generics = anim_name.split('<').next().unwrap_or(anim_name);
    without_generics
        .rsplit("::")
        .next()
        .unwrap_or(without_generics)
}

fn tree_command(app: &App, scene_name: Option<&str>, format: FormatArg) -> Result<()> {
    let scene = select_scene(app, scene_name)?;
    let definition = scene.build_definition();
    let time_marks = definition
        .time_marks()
        .iter()
        .map(|(sec, mark)| TimeMarkDto {
            sec: *sec,
            kind: match mark {
                ranim::core::TimeMark::Capture(_) => "capture".to_string(),
            },
            label: match mark {
                ranim::core::TimeMark::Capture(label) => label.clone(),
            },
        })
        .collect();
    let output = tree_output(
        scene.name.clone(),
        definition.root.duration_secs(),
        time_marks,
        definition.root.definitions(),
    );
    match format {
        FormatArg::Json => print_json(&output),
        FormatArg::Text => {
            println!("scene {}", output.scene);
            println!("total_secs: {}", output.total_secs);
            println!("time_marks:");
            for mark in &output.time_marks {
                println!("  - {} {} {:?}", mark.sec, mark.kind, mark.label);
            }
            println!("tree:");
            for node in &output.tree {
                print_tree_node(node, 0);
            }
            Ok(())
        }
    }
}

fn format_tree_node_line(node: &TreeNodeDto, depth: usize) -> String {
    let path = node
        .path
        .iter()
        .map(|idx| idx.to_string())
        .collect::<Vec<_>>()
        .join(", ");
    let mut hold_info = String::new();
    if node.hold_before > 0.0 {
        hold_info.push_str(&format!(" hold_before={}", node.hold_before));
    }
    if node.hold_after > 0.0 {
        hold_info.push_str(&format!(" hold_after={}", node.hold_after));
    }
    if !hold_info.is_empty() {
        hold_info.push_str(&format!(
            " active=[{}..{}]",
            node.active_range[0], node.active_range[1]
        ));
    }
    let scope_info = node
        .scope
        .as_ref()
        .map(|scope| {
            if scope.is_static {
                format!(" scope={}(static)", short_anim_name(&scope.name))
            } else if let Some(range) = scope.range {
                format!(
                    " scope={}[{}..{}](rate_func={}, hold_after={})",
                    short_anim_name(&scope.name),
                    range[0],
                    range[1],
                    scope.rate_func,
                    scope.hold_after
                )
            } else {
                format!(" scope={}", short_anim_name(&scope.name))
            }
        })
        .unwrap_or_default();
    let sim_step = node
        .sim_step
        .map(|step| format!(" sim_step={step}"))
        .unwrap_or_default();
    format!(
        "{}[{}] {} {} [{}..{}]{}{} content={} rate_func={} enabled={}{}",
        "  ".repeat(depth),
        path,
        short_anim_name(&node.anim_name),
        node.kind,
        node.range[0],
        node.range[1],
        hold_info,
        scope_info,
        node.content_duration_secs,
        node.rate_func,
        node.enabled,
        sim_step
    )
}

fn print_tree_node(node: &TreeNodeDto, depth: usize) {
    println!("{}", format_tree_node_line(node, depth));
    for child in &node.children {
        print_tree_node(child, depth + 1);
    }
}

// MARK: Frame

#[derive(Debug, Serialize)]
struct FrameOutput {
    schema_version: u32,
    scene: String,
    at: f64,
    total_secs: f64,
    items: Vec<FrameItemDto>,
}

#[derive(Debug, Serialize)]
struct FrameItemDto {
    order: usize,
    input_type: String,
    id: [u64; 2],
    animation_id: usize,
    part: u64,
    kind: String,
    source: SourceDto,
    #[cfg(feature = "items")]
    #[serde(skip_serializing_if = "Option::is_none")]
    billboard: Option<BillboardDataDto>,
    data: FrameItemDataDto,
}

#[cfg(feature = "items")]
#[derive(Debug, Serialize)]
struct BillboardDataDto {
    mode: String,
    outer_transform: [f32; 16],
}

#[derive(Debug, Serialize)]
struct SourceDto {
    path: Vec<usize>,
    kind: String,
    anim_name: String,
    range: [f64; 2],
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
enum FrameItemDataDto {
    #[cfg(feature = "items")]
    VItem(VItemDataDto),
    #[cfg(feature = "items")]
    Mesh(MeshDataDto),
    #[cfg(feature = "items")]
    Camera(CameraDataDto),
    Opaque {},
}

#[cfg(feature = "items")]
#[derive(Debug, Serialize)]
struct BoundsDto {
    min: [f64; 3],
    max: [f64; 3],
}

#[cfg(feature = "items")]
#[derive(Debug, Serialize)]
struct VItemDataDto {
    point_count: usize,
    subpath_count: usize,
    closed: Vec<bool>,
    fill_colors: Vec<String>,
    stroke_colors: Vec<String>,
    stroke_widths: Vec<f32>,
    normal: [f32; 3],
    bounds: BoundsDto,
    #[serde(skip_serializing_if = "Option::is_none")]
    points: Option<Vec<[f32; 4]>>,
}

#[cfg(feature = "items")]
#[derive(Debug, Serialize)]
struct MeshDataDto {
    point_count: usize,
    triangle_count: usize,
    transform: [f32; 16],
    bounds: BoundsDto,
    #[serde(skip_serializing_if = "Option::is_none")]
    points: Option<Vec<[f32; 3]>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    triangle_indices: Option<Vec<u32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    vertex_colors: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    vertex_normals: Option<Vec<[f32; 3]>>,
}

#[cfg(feature = "items")]
#[derive(Debug, Serialize)]
struct CameraDataDto {
    pos: [f64; 3],
    facing: [f64; 3],
    up: [f64; 3],
    near: f64,
    far: f64,
    perspective_blend: f64,
    frame_height: f64,
    scale: f64,
    fovy: f64,
}

fn frame_command(
    app: &App,
    scene_name: &str,
    at: f64,
    format: FormatArg,
    verbose: bool,
) -> Result<()> {
    let scene = select_scene(app, Some(scene_name))?;
    let sealed = scene.build_scene();
    let total_secs = sealed.total_secs();
    let mut evaluator = sealed.into_evaluator(120.0);
    let mut frame = EvaluatedFrame::new();
    evaluator.sample_at(at, &mut frame);

    let items = inspect_frame(&frame, evaluator.definition().definitions(), verbose);

    let output = FrameOutput {
        schema_version: 2,
        scene: scene.name.clone(),
        at,
        total_secs,
        items,
    };

    match format {
        FormatArg::Json => print_json(&output),
        FormatArg::Text => {
            println!(
                "scene {} @{} total_secs={}",
                output.scene, output.at, output.total_secs
            );
            for item in &output.items {
                print_frame_item(item);
            }
            Ok(())
        }
    }
}

fn inspect_frame(
    frame: &EvaluatedFrame,
    infos: &[AnimDefNode],
    _verbose: bool,
) -> Vec<FrameItemDto> {
    use std::any::TypeId;
    use std::collections::HashMap;

    let mut primary_types: HashMap<FrameItemId, &'static str> = HashMap::new();
    let world_tf_id = TypeId::of::<WorldTransform>();
    #[cfg(feature = "items")]
    let vstyle_id = TypeId::of::<vitem::VStyle>();
    #[cfg(feature = "items")]
    let mstyle_id = TypeId::of::<mesh::MStyle>();
    #[cfg(feature = "items")]
    let billboard_id = TypeId::of::<billboard::BillboardState>();
    for meta in frame.column_metadata() {
        #[cfg(feature = "items")]
        let is_aux = meta.type_id == world_tf_id
            || meta.type_id == vstyle_id
            || meta.type_id == mstyle_id
            || meta.type_id == billboard_id;
        #[cfg(not(feature = "items"))]
        let is_aux = meta.type_id == world_tf_id;
        if !is_aux {
            primary_types.entry(meta.id).or_insert(meta.type_name);
        }
    }
    for meta in frame.column_metadata() {
        primary_types.entry(meta.id).or_insert(meta.type_name);
    }

    #[cfg(feature = "items")]
    let (transforms, cameras, vpaths, vstyles, meshes, mstyles, billboards) = {
        let transforms: HashMap<FrameItemId, DAffine3> = frame
            .column::<WorldTransform>()
            .iter()
            .map(|(id, tf)| (*id, tf.0))
            .collect();
        let cameras: HashMap<FrameItemId, &CameraFrame> = frame
            .column::<CameraFrame>()
            .iter()
            .map(|(id, cam)| (*id, cam))
            .collect();
        let vpaths: HashMap<FrameItemId, &vitem::VPath> = frame
            .column::<vitem::VPath>()
            .iter()
            .map(|(id, path)| (*id, path))
            .collect();
        let vstyles: HashMap<FrameItemId, &vitem::VStyle> = frame
            .column::<vitem::VStyle>()
            .iter()
            .map(|(id, style)| (*id, style))
            .collect();
        let meshes: HashMap<FrameItemId, &mesh::Mesh> = frame
            .column::<mesh::Mesh>()
            .iter()
            .map(|(id, item)| (*id, item))
            .collect();
        let mstyles: HashMap<FrameItemId, &mesh::MStyle> = frame
            .column::<mesh::MStyle>()
            .iter()
            .map(|(id, style)| (*id, style))
            .collect();
        let billboards: HashMap<FrameItemId, &BillboardState> = frame
            .column::<BillboardState>()
            .iter()
            .map(|(id, state)| (*id, state))
            .collect();
        (
            transforms, cameras, vpaths, vstyles, meshes, mstyles, billboards,
        )
    };

    frame
        .entities()
        .iter()
        .map(|&entity| {
            #[cfg(feature = "items")]
            let billboard = billboards
                .get(&entity.id)
                .map(|state| BillboardDataDto::from_state(state));
            #[cfg(feature = "items")]
            let (input_type, data) = {
                let placement = transforms
                    .get(&entity.id)
                    .copied()
                    .unwrap_or(DAffine3::IDENTITY);
                if let Some(&camera) = cameras.get(&entity.id) {
                    let mut effective = camera.clone();
                    if transforms.contains_key(&entity.id) {
                        effective.apply(placement);
                    }
                    (
                        std::any::type_name::<CameraFrame>(),
                        FrameItemDataDto::from_camera(&effective),
                    )
                } else if let Some(&path) = vpaths.get(&entity.id) {
                    let render_path = RenderVPath::from(path);
                    let render_style = vstyles
                        .get(&entity.id)
                        .map(|style| RenderVStyle::from(*style))
                        .unwrap_or_default();
                    (
                        std::any::type_name::<vitem::VPath>(),
                        inspect_vitem(&render_path, &render_style, placement, _verbose),
                    )
                } else if let Some(&item) = meshes.get(&entity.id) {
                    let render_mesh = RenderMesh::from(item);
                    let render_style = mstyles
                        .get(&entity.id)
                        .map(|style| RenderMStyle::from(*style))
                        .unwrap_or_default();
                    (
                        std::any::type_name::<mesh::Mesh>(),
                        inspect_mesh(&render_mesh, &render_style, placement, _verbose),
                    )
                } else {
                    (
                        primary_types.get(&entity.id).copied().unwrap_or("<empty>"),
                        FrameItemDataDto::Opaque {},
                    )
                }
            };
            #[cfg(not(feature = "items"))]
            let (input_type, data) = (
                primary_types.get(&entity.id).copied().unwrap_or("<empty>"),
                FrameItemDataDto::Opaque {},
            );

            FrameItemDto::from_entity(
                entity,
                input_type,
                #[cfg(feature = "items")]
                billboard,
                data,
                infos,
            )
        })
        .collect()
}

#[cfg(feature = "items")]
fn inspect_vitem(
    path: &RenderVPath,
    style: &RenderVStyle,
    placement: DAffine3,
    verbose: bool,
) -> FrameItemDataDto {
    let transform = DMat4::from(placement).as_mat4();
    FrameItemDataDto::from_vitem(path, style, transform, verbose)
}

#[cfg(feature = "items")]
fn inspect_mesh(
    mesh: &RenderMesh,
    style: &RenderMStyle,
    placement: DAffine3,
    verbose: bool,
) -> FrameItemDataDto {
    let transform = DMat4::from(placement).as_mat4();
    FrameItemDataDto::from_mesh(mesh, style, transform, verbose)
}

#[cfg(feature = "items")]
impl BillboardDataDto {
    fn from_state(state: &BillboardState) -> Self {
        let mode = match state.mode {
            BillboardMode::ViewPlane => "view_plane".to_string(),
            BillboardMode::Spherical => "spherical".to_string(),
            BillboardMode::Cylindrical(axis) => {
                format!("cylindrical({}, {}, {})", axis.x, axis.y, axis.z)
            }
        };
        Self {
            mode,
            outer_transform: DMat4::from(state.outer_transform).as_mat4().to_cols_array(),
        }
    }
}

impl FrameItemDto {
    fn from_entity(
        entity: FrameEntity,
        input_type: &'static str,
        #[cfg(feature = "items")] billboard: Option<BillboardDataDto>,
        data: FrameItemDataDto,
        infos: &[AnimDefNode],
    ) -> Self {
        let (animation_id, part) = entity.id;
        let kind = match &data {
            #[cfg(feature = "items")]
            FrameItemDataDto::VItem(_) => "vitem",
            #[cfg(feature = "items")]
            FrameItemDataDto::Mesh(_) => "mesh",
            #[cfg(feature = "items")]
            FrameItemDataDto::Camera(_) => "camera",
            FrameItemDataDto::Opaque {} => "opaque",
        };
        Self {
            order: entity.order,
            input_type: input_type.to_owned(),
            id: [animation_id as u64, part],
            animation_id,
            part,
            kind: kind.to_string(),
            source: source_from_definitions(infos, animation_id),
            #[cfg(feature = "items")]
            billboard,
            data,
        }
    }
}

#[cfg(feature = "items")]
impl FrameItemDataDto {
    fn from_vitem(
        path: &RenderVPath,
        style: &RenderVStyle,
        transform: Mat4,
        verbose: bool,
    ) -> Self {
        // RenderVPath data lives in the item's local space; the inspect dump
        // reports world-space values, so apply the entity transform here
        // (in the same f32 precision used by the renderer).
        let normal_matrix = Mat3::from_mat4(transform).inverse().transpose();
        let vpoints = VPointVec(
            path.points
                .iter()
                .map(|point| transform.transform_point3(point.truncate()).as_dvec3())
                .collect(),
        );
        let subpaths = if vpoints.is_empty() {
            Vec::new()
        } else {
            vpoints.get_subpaths()
        };
        let closed = subpaths
            .iter()
            .map(|subpath| {
                get_subpath_closed_flag(subpath)
                    .map(|(_, closed)| closed)
                    .unwrap_or(false)
            })
            .collect();
        let normal_local = style
            .normal
            .unwrap_or_else(|| vitem_normal_from_points(&path.points));
        let normal = (normal_matrix * normal_local).normalize_or_zero();
        let bounds = dvec3_bounds(vpoints.aabb().unwrap_or([DVec3::ZERO; 2]));
        let attr_count = path.points.len().div_ceil(2);

        Self::VItem(VItemDataDto {
            point_count: path.points.len(),
            subpath_count: subpaths.len(),
            closed,
            fill_colors: style
                .fill_rgbas
                .expand_to_len(attr_count)
                .iter()
                .map(rgba_to_hex)
                .collect(),
            stroke_colors: style
                .stroke_rgbas
                .expand_to_len(attr_count)
                .iter()
                .map(rgba_to_hex)
                .collect(),
            stroke_widths: style
                .stroke_widths
                .expand_to_len(attr_count)
                .iter()
                .map(|width| width.0)
                .collect(),
            normal: normal.to_array(),
            bounds,
            points: verbose.then(|| {
                path.points
                    .iter()
                    .map(|point| {
                        let world = transform.transform_point3(point.truncate());
                        [world.x, world.y, world.z, point.w]
                    })
                    .collect()
            }),
        })
    }

    fn from_mesh(item: &RenderMesh, style: &RenderMStyle, transform: Mat4, verbose: bool) -> Self {
        let transformed_points = item
            .points
            .iter()
            .map(|point| transform.transform_point3(*point))
            .collect::<Vec<_>>();
        let bounds = vec3_bounds(&transformed_points);

        Self::Mesh(MeshDataDto {
            point_count: item.points.len(),
            triangle_count: item.triangle_indices.len() / 3,
            transform: transform.to_cols_array(),
            bounds,
            points: verbose.then(|| {
                transformed_points
                    .iter()
                    .map(|point| point.to_array())
                    .collect()
            }),
            triangle_indices: verbose.then(|| item.triangle_indices.clone()),
            vertex_colors: verbose.then(|| {
                style
                    .colors
                    .expand_to_len(item.points.len())
                    .iter()
                    .map(rgba_to_hex)
                    .collect()
            }),
            vertex_normals: verbose.then(|| {
                item.vertex_normals
                    .iter()
                    .map(|normal| normal.to_array())
                    .collect()
            }),
        })
    }

    fn from_camera(item: &CameraFrame) -> Self {
        Self::Camera(CameraDataDto {
            pos: dvec3_to_array(item.pos),
            facing: dvec3_to_array(item.facing),
            up: dvec3_to_array(item.up),
            near: item.near,
            far: item.far,
            perspective_blend: item.perspective_blend,
            frame_height: item.frame_height,
            scale: item.scale,
            fovy: item.fovy,
        })
    }
}

fn source_from_definitions(infos: &[AnimDefNode], animation_id: usize) -> SourceDto {
    infos
        .get(animation_id)
        .map(|info| SourceDto {
            path: vec![animation_id],
            kind: animation_kind_str(info).to_string(),
            anim_name: info.anim_name().to_owned(),
            range: range_to_array(&info.active_range()),
        })
        .unwrap_or(SourceDto {
            path: vec![animation_id],
            kind: "unknown".to_string(),
            anim_name: "<unknown>".to_string(),
            range: [0.0, 0.0],
        })
}

#[cfg(feature = "items")]
fn dvec3_bounds(bounds: [DVec3; 2]) -> BoundsDto {
    BoundsDto {
        min: dvec3_to_array(bounds[0]),
        max: dvec3_to_array(bounds[1]),
    }
}

#[cfg(feature = "items")]
fn vec3_bounds(points: &[ranim::glam::Vec3]) -> BoundsDto {
    if points.is_empty() {
        return BoundsDto {
            min: [0.0; 3],
            max: [0.0; 3],
        };
    }
    let mut min = points[0];
    let mut max = points[0];
    for point in &points[1..] {
        min = min.min(*point);
        max = max.max(*point);
    }
    BoundsDto {
        min: [min.x as f64, min.y as f64, min.z as f64],
        max: [max.x as f64, max.y as f64, max.z as f64],
    }
}

#[cfg(feature = "items")]
fn dvec3_to_array(v: DVec3) -> [f64; 3] {
    [v.x, v.y, v.z]
}

#[cfg(feature = "items")]
fn rgba_to_hex(rgba: &Rgba) -> String {
    let srgb: AlphaColor<Srgb> = (*rgba).into();
    let [r, g, b, a] = srgb.to_rgba8().to_u8_array();
    format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
}

fn print_frame_item(item: &FrameItemDto) {
    println!(
        "[{}] id=[{}, {}] {} input_type={} source=[{}] {} {} range=[{}..{}]",
        item.order,
        item.id[0],
        item.id[1],
        item.kind,
        item.input_type,
        item.source
            .path
            .iter()
            .map(|idx| idx.to_string())
            .collect::<Vec<_>>()
            .join(", "),
        item.source.kind,
        short_anim_name(&item.source.anim_name),
        item.source.range[0],
        item.source.range[1],
    );
    #[cfg(feature = "items")]
    if let Some(bb) = &item.billboard {
        println!("  billboard mode={}", bb.mode);
    }
    print_frame_item_data(&item.data);
}

fn print_frame_item_data(data: &FrameItemDataDto) {
    match data {
        #[cfg(feature = "items")]
        FrameItemDataDto::VItem(data) => {
            println!(
                "  point_count={} subpath_count={} closed={:?}",
                data.point_count, data.subpath_count, data.closed
            );
            println!(
                "  fill={:?} stroke={:?} stroke_widths={:?}",
                data.fill_colors, data.stroke_colors, data.stroke_widths
            );
            println!(
                "  normal={:?} bounds=min:{:?} max:{:?}",
                data.normal, data.bounds.min, data.bounds.max
            );
            if let Some(points) = &data.points {
                println!("  points={points:?}");
            }
        }
        #[cfg(feature = "items")]
        FrameItemDataDto::Mesh(data) => {
            println!(
                "  point_count={} triangle_count={} bounds=min:{:?} max:{:?}",
                data.point_count, data.triangle_count, data.bounds.min, data.bounds.max
            );
            if let Some(points) = &data.points {
                println!("  points={points:?}");
            }
            if let Some(triangle_indices) = &data.triangle_indices {
                println!("  triangle_indices={triangle_indices:?}");
            }
            if let Some(vertex_colors) = &data.vertex_colors {
                println!("  vertex_colors={vertex_colors:?}");
            }
            if let Some(vertex_normals) = &data.vertex_normals {
                println!("  vertex_normals={vertex_normals:?}");
            }
        }
        #[cfg(feature = "items")]
        FrameItemDataDto::Camera(data) => {
            println!(
                "  pos={:?} facing={:?} up={:?} near={} far={} perspective_blend={} frame_height={} scale={} fovy={}",
                data.pos,
                data.facing,
                data.up,
                data.near,
                data.far,
                data.perspective_blend,
                data.frame_height,
                data.scale,
                data.fovy
            );
        }
        FrameItemDataDto::Opaque {} => println!("  no built-in inspector for this input type"),
    }
}

fn print_json<T: Serialize>(output: &T) -> Result<()> {
    println!("{}", serde_json::to_string_pretty(output)?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use ranim::core::{
        animation::{def_node::AnimDefRate, eval::Static},
        utils::rate_functions,
    };

    use super::*;
    #[cfg(feature = "items")]
    use ranim::glam::{DVec3, Vec4};

    fn sample_definition() -> AnimDefNode {
        let mut leaf: AnimDefNode = Static(0_u8).into();
        leaf.anim_name = Some("FadeIn<VItem>");
        leaf.time_range = Some(0.0..3.0);
        leaf.rate_func = Some(AnimDefRate::Function(rate_functions::smooth));
        let mut root = AnimDefNode::sequence(vec![leaf]);
        root.anim_name = Some("AnimSequence");
        root.time_range = Some(0.0..8.0);
        root.internal_time_secs = Some(8.0);
        root
    }

    #[test]
    fn maps_retained_definitions_to_tree_dto() {
        let node = definition_to_tree_node(&sample_definition(), vec![0]);
        assert_eq!(node.path, [0]);
        assert_eq!(node.kind, "sequence");
        assert_eq!(node.anim_name, "AnimSequence");
        assert_eq!(node.range, [0.0, 8.0]);
        assert_eq!(node.hold_before, 0.0);
        assert_eq!(node.hold_after, 0.0);
        assert_eq!(node.active_range, [0.0, 8.0]);
        assert_eq!(node.rate_func, "linear");
        assert!(node.enabled);
        assert_eq!(node.children.len(), 1);
        assert_eq!(node.children[0].path, [0, 0]);
        assert_eq!(node.children[0].kind, "anim");
        assert_eq!(node.children[0].rate_func, "smooth");

        fn custom(_t: f64) -> f64 {
            0.0
        }
        assert_eq!(rate_func_name(custom as fn(f64) -> f64), "custom");
    }

    #[test]
    fn custom_inputs_keep_metadata_without_builtin_inspectors() {
        struct CustomInput;
        let mut frame = EvaluatedFrame::new();
        frame.spawn((0, 3)).insert(CustomInput);
        let items = inspect_frame(&frame, &[sample_definition()], true);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, [0, 3]);
        assert_eq!(items[0].kind, "opaque");
        assert_eq!(items[0].input_type, std::any::type_name::<CustomInput>());
        assert_eq!(items[0].source.anim_name, "AnimSequence");
        assert_eq!(
            serde_json::to_value(&items[0].data).unwrap(),
            serde_json::json!({})
        );
    }

    #[cfg(feature = "items")]
    #[test]
    fn maps_vitem_to_frame_dto() {
        use ranim::core::{
            components::PointVec,
            lower::{Lower, LowerContext},
        };

        let vitem = vitem::VItem {
            inner: vitem::VPath::from_vpoints(vec![
                DVec3::new(-1.0, -1.0, 0.0),
                DVec3::new(1.0, 0.0, 0.0),
                DVec3::new(-1.0, -1.0, 0.0),
            ]),
            style: vitem::VStyle {
                fill_rgbas: PointVec::uniform(Vec4::new(1.0, 1.0, 1.0, 1.0).into()),
                stroke_rgbas: PointVec::uniform(Vec4::new(0.0, 0.0, 0.0, 1.0).into()),
                stroke_widths: PointVec::uniform(0.0.into()),
                stroke_width_unit: ranim_core::components::width::StrokeWidthUnit::World,
                stroke_dash: None,
                normal: None,
                fill_rule: vitem::FillRule::NonZero,
            },
        };

        let mut frame = EvaluatedFrame::new();
        vitem.lower(&mut LowerContext::new(&mut frame, 0, 0));
        let dto = inspect_frame(&frame, &[sample_definition()], false).remove(0);

        assert_eq!(dto.id, [0, 0]);
        assert_eq!(dto.kind, "vitem");
        assert_eq!(dto.source.path, [0]);
        assert_eq!(dto.source.anim_name, "AnimSequence");

        let FrameItemDataDto::VItem(data) = &dto.data else {
            panic!("expected vitem data");
        };
        assert_eq!(data.point_count, 3);
        assert_eq!(data.subpath_count, 1);
        assert_eq!(data.closed, [true]);
        assert_eq!(data.fill_colors, ["#ffffffff", "#ffffffff"]);
        assert_eq!(data.stroke_colors, ["#000000ff", "#000000ff"]);
        assert!(data.points.is_none());

        let bounds = dvec3_bounds([DVec3::new(-1.0, -2.0, -3.0), DVec3::new(1.0, 2.0, 3.0)]);
        assert_eq!(bounds.min, [-1.0, -2.0, -3.0]);
        assert_eq!(bounds.max, [1.0, 2.0, 3.0]);
    }

    #[cfg(feature = "items")]
    #[test]
    fn lowered_inputs_keep_order_and_unknown_payloads() {
        use ranim::core::lower::{Lower, LowerContext};

        struct CustomInput;

        let mut frame = EvaluatedFrame::new();
        frame.spawn((0, 0)).insert(CustomInput);
        vitem::geometry::Square::new(2.0).lower(&mut LowerContext::new(&mut frame, 0, 1));
        CameraFrame::default().lower(&mut LowerContext::new(&mut frame, 0, 2));

        let items = inspect_frame(&frame, &[sample_definition()], true);
        assert_eq!(
            items.iter().map(|item| item.order).collect::<Vec<_>>(),
            [0, 1, 2]
        );
        assert_eq!(
            items.iter().map(|item| item.id).collect::<Vec<_>>(),
            [[0, 0], [0, 1], [0, 2]]
        );
        assert_eq!(items[0].input_type, std::any::type_name::<CustomInput>());
        assert!(matches!(items[0].data, FrameItemDataDto::Opaque {}));
        assert_eq!(items[1].input_type, std::any::type_name::<vitem::VPath>());
        let FrameItemDataDto::VItem(data) = &items[1].data else {
            panic!("expected lowered square geometry");
        };
        assert_eq!(data.bounds.min, [-1.0, -1.0, 0.0]);
        assert_eq!(data.bounds.max, [1.0, 1.0, 0.0]);
        assert!(matches!(items[2].data, FrameItemDataDto::Camera(_)));
        assert!(
            serde_json::to_value(&items[1])
                .unwrap()
                .get("placement")
                .is_none()
        );
    }

    #[cfg(feature = "items")]
    #[test]
    fn lowered_transformed_vectors_inspect_with_world_bounds() {
        use ranim::core::{
            lower::{Lower, LowerContext},
            transformed::Transformed,
        };

        let mut frame = EvaluatedFrame::new();
        CameraFrame::default().lower(&mut LowerContext::new(&mut frame, 0, 0));
        Transformed::new(
            vec![vitem::geometry::Square::new(2.0); 2],
            DAffine3::from_translation(DVec3::new(3.0, 4.0, 0.0)),
        )
        .lower(&mut LowerContext::new(&mut frame, 4, 9));

        let items = inspect_frame(&frame, &[sample_definition()], true);
        assert_eq!(items.len(), 3);
        assert!(matches!(items[0].data, FrameItemDataDto::Camera(_)));
        for (idx, item) in items[1..].iter().enumerate() {
            assert_eq!(item.order, idx + 1);
            assert_eq!(item.animation_id, 4);
            assert_eq!(item.kind, "vitem");
            let FrameItemDataDto::VItem(data) = &item.data else {
                panic!("expected lowered transformed vitem");
            };
            assert_eq!(data.bounds.min, [2.0, 3.0, 0.0]);
            assert_eq!(data.bounds.max, [4.0, 5.0, 0.0]);
        }
    }

    #[test]
    fn inspect_tree_separates_body_from_holds_and_reports_stack_sequence_scoped() {
        use ranim::core::{
            animation::{build::PlaybackExt, compose::sequence::AnimSequence, scope},
            glam::DVec3,
            lagged, stack,
        };

        let mut seq = AnimSequence::new();
        seq.push(Static(1_u8).with_duration(1.0)).hold(2.0);
        let root: AnimDefNode = stack![
            seq,
            lagged![
                0.5;
                Static(2_u8).with_duration(1.0),
                Static(3_u8).with_duration(1.0),
            ],
        ]
        .with_scope(scope::shift(DVec3::X).at(0.5).with_duration(1.5));

        let dto = definition_to_tree_node(&root, vec![0]);
        assert_eq!(dto.kind, "scoped");
        let scope_dto = dto.scope.as_ref().expect("scoped node has scope metadata");
        assert!(!scope_dto.is_static);
        assert_eq!(scope_dto.range, Some([0.5, 2.0]));
        assert!(scope_dto.hold_after);
        let scoped_line = format_tree_node_line(&dto, 0);
        assert!(scoped_line.contains("scoped"));
        assert!(scoped_line.contains("scope=ShiftScope[0.5..2]"));

        // Child 0: Stack
        let stack_dto = &dto.children[0];
        assert_eq!(stack_dto.kind, "stack");

        // Stack child 0: Sequence -> child 0 has body [0..1], hold_after 2.0, active [0..3]
        let seq_dto = &stack_dto.children[0];
        assert_eq!(seq_dto.kind, "sequence");
        let held_leaf = &seq_dto.children[0];
        assert_eq!(held_leaf.kind, "anim");
        assert_eq!(held_leaf.range, [0.0, 1.0]);
        assert_eq!(held_leaf.hold_before, 0.0);
        assert_eq!(held_leaf.hold_after, 2.0);
        assert_eq!(held_leaf.active_range, [0.0, 3.0]);
        let held_line = format_tree_node_line(held_leaf, 2);
        assert!(held_line.contains("[0..1]"));
        assert!(held_line.contains("hold_after=2"));
        assert!(held_line.contains("active=[0..3]"));

        // Stack child 1: Lagged (Stack) -> child 1 has body [0.5..1.5], hold_before 0.5, active [0..1.5]
        let lagged_dto = &stack_dto.children[1];
        assert_eq!(lagged_dto.kind, "stack");
        let second = &lagged_dto.children[1];
        assert_eq!(second.range, [0.5, 1.5]);
        assert_eq!(second.hold_before, 0.5);
        assert_eq!(second.hold_after, 0.0);
        assert_eq!(second.active_range, [0.0, 1.5]);
        let json = serde_json::to_value(&dto).unwrap();
        assert_eq!(json["kind"], "scoped");
        assert_eq!(json["scope"]["hold_after"], true);
    }

    #[cfg(feature = "items")]
    #[test]
    fn inspect_frame_treats_billboard_state_as_aux_and_reports_metadata() {
        use ranim::{
            core::{
                animation::{build::PlaybackExt, scope},
                traits::Translation,
            },
            items::billboard::BillboardMode,
        };

        let mut scene = ranim::RanimScene::new();
        scene.play(
            Static(vitem::geometry::Square::new(2.0))
                .with_duration(1.0)
                .with_scope(BillboardMode::ViewPlane)
                .with_scope(scope::transform(Translation(DVec3::new(3.0, 4.0, 5.0)))),
        );
        let sealed = scene.seal();
        let mut frame = EvaluatedFrame::new();
        sealed.eval_at_sec(0.5, &mut frame);

        let items = inspect_frame(&frame, sealed.definition().definitions(), false);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].kind, "vitem");
        assert_eq!(items[0].input_type, std::any::type_name::<vitem::VPath>());
        let bb = items[0]
            .billboard
            .as_ref()
            .expect("billboard metadata present");
        assert_eq!(bb.mode, "view_plane");
        assert_eq!(bb.outer_transform[12..15], [3.0, 4.0, 5.0]);
    }
}
