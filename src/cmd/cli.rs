//! The command line interface served by [`run_cli`].

use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use clap::{Args, Parser, Subcommand};
use tracing::{error, info};

use crate::{App, AppExt, Output, RanimApp, Scene, app::render_setup_of};

use super::inspect::{self, InspectCommand};
use super::render::{StillFrame, StillRequest, render_stills};

/// Initialize tracing logging for a project binary.
///
/// Called by [`run_cli`]. `RUST_LOG` overrides the default
/// `ranim=info` directive.
pub fn init_tracing() {
    use tracing::level_filters::LevelFilter;
    use tracing_subscriber::{EnvFilter, fmt, layer::SubscriberExt, util::SubscriberInitExt};

    fn build_filter() -> EnvFilter {
        const DEFAULT_DIRECTIVES: &[(&str, LevelFilter)] = &[("ranim", LevelFilter::INFO)];
        let mut filter = EnvFilter::from_default_env();
        let env = std::env::var("RUST_LOG").unwrap_or_default();
        for (name, level) in DEFAULT_DIRECTIVES
            .iter()
            .filter(|(name, _)| !env.contains(name))
        {
            filter = filter.add_directive(format!("{name}={level}").parse().unwrap());
        }
        filter
    }

    let indicatif_layer = tracing_indicatif::IndicatifLayer::new();

    tracing_subscriber::registry()
        .with(fmt::layer().with_writer(indicatif_layer.get_stderr_writer()))
        .with(indicatif_layer)
        .with(build_filter())
        .init();
}

/// Select one scene of the project.
///
/// If `name` is omitted and the project contains exactly one scene, that scene
/// is returned. If the project contains multiple scenes, the caller must
/// choose one and a list of available scenes is included in the error.
pub fn select_scene(app: &App, name: Option<&str>) -> Result<Scene> {
    let scenes = app.scenes();
    if scenes.is_empty() {
        bail!("no scenes found in the project");
    }

    let available = scenes
        .iter()
        .map(|scene| scene.name.as_str())
        .collect::<Vec<_>>()
        .join(", ");

    match name {
        Some(name) => app.scene(name).with_context(|| {
            format!("failed to find scene `{name}`. Available scenes: {available}")
        }),
        None if scenes.len() == 1 => Ok(app.first_scene().unwrap()),
        None => {
            bail!("multiple scenes found, choose one explicitly. Available scenes: {available}")
        }
    }
}

/// Render every [`Scene`] output declared with `#[output(...)]`.
pub fn output_command(app: &App, scenes: &[String], buffer_count: usize) -> Result<()> {
    use super::render::render_scene;

    let setup = render_setup_of(app);
    let all_scenes = app.scenes();
    let scenes_to_render: Vec<Scene> = all_scenes
        .iter()
        .filter(|scene| scenes.is_empty() || scenes.iter().any(|name| name == &scene.name))
        .cloned()
        .collect();

    if scenes_to_render.is_empty() {
        if scenes.is_empty() {
            info!("No scenes found to render");
        } else {
            error!("No matching scenes found for: {scenes:?}");
            error!(
                "Available scenes: {:?}",
                all_scenes.iter().map(|s| &s.name).collect::<Vec<_>>()
            );
        }
        bail!("No scenes to render");
    }

    for scene in scenes_to_render {
        info!("Rendering scene: {}", scene.name);
        render_scene(&scene, &setup, buffer_count);
    }
    Ok(())
}

/// Render a single scene once with default output settings
/// (`1920x1080`, 60 fps, mp4). Unlike [`output_command`], this command does
/// not read any `#[output(...)]` declaration and does not process
/// `TimeMark::Capture`.
pub fn render_command(app: &App, scene_name: &str, buffer_count: usize) -> Result<()> {
    use super::render::render_scene_once;

    let scene = select_scene(app, Some(scene_name))?;

    let output = Output::default();
    info!(
        "Rendering scene {:?} once with default output: {}x{} {}fps {}",
        scene.name, output.width, output.height, output.fps, output.format
    );
    render_scene_once(&scene, &render_setup_of(app), &output, buffer_count);
    Ok(())
}

/// Preview a scene in the interactive preview app.
#[cfg(feature = "cmd-preview")]
pub fn preview_command(app: RanimApp, scene_name: Option<&str>) -> Result<()> {
    let scene = match scene_name {
        Some(scene) => app.scene(scene),
        None => app.first_scene(),
    }
    .with_context(|| {
        format!(
            "failed to find preview scene. Available scenes: {}",
            app.scenes()
                .iter()
                .map(|scene| scene.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )
    })?;
    super::preview::preview_scene(app, scene);
    Ok(())
}

#[derive(Args, Debug)]
#[group(id = "still", multiple = true)]
struct FrameSelector {
    /// Render PNG(s) at exact scene time(s) in seconds (repeatable or comma-separated)
    #[arg(long, value_name = "SECONDS", value_delimiter = ',')]
    at: Vec<f64>,

    /// Render PNG(s) of zero-based frame(s) of the default 60 fps export (repeatable or comma-separated)
    #[arg(long, value_name = "INDEX", value_delimiter = ',')]
    frame: Vec<u64>,

    /// Render PNG(s) for every `TimeMark::Capture` registered on the scene timeline
    #[arg(long)]
    marks: bool,
}

impl FrameSelector {
    fn is_still(&self) -> bool {
        !self.at.is_empty() || !self.frame.is_empty() || self.marks
    }

    fn into_request(self) -> StillRequest {
        let mut frames = Vec::with_capacity(self.at.len() + self.frame.len());
        frames.extend(self.at.into_iter().map(StillFrame::Time));
        frames.extend(self.frame.into_iter().map(StillFrame::Index));
        StillRequest {
            frames,
            marks: self.marks,
        }
    }
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Browse registered scenes and inspect their animation trees
    #[cfg(feature = "cmd-app")]
    App,
    /// Launch the interactive preview app (defaults to the first scene)
    #[cfg(feature = "cmd-preview")]
    Preview { scene: Option<String> },
    /// Render every `#[output(...)]` declared by the selected scenes
    Output {
        /// Optional scene names to render (if not provided, render all scenes)
        #[arg(num_args = 0..)]
        scenes: Vec<String>,

        /// Number of GPU readback buffers (higher = more parallelism, more VRAM)
        #[arg(long, default_value_t = 2)]
        buffer_count: usize,
    },
    /// Render a scene at 1920x1080 as a 60 fps video, or export PNG still(s)
    ///
    /// Combine `--at`, `--frame`, and `--marks` to batch-render multiple PNGs
    /// in a single GPU pass.
    Render {
        /// Scene name to render
        scene: String,

        #[command(flatten)]
        selector: FrameSelector,

        /// Output PNG path (single `--at`/`--frame`) or output directory (multiple stills or `--marks`; defaults to ./output)
        #[arg(short, long, value_name = "PATH", requires = "still")]
        output: Option<PathBuf>,

        /// Number of GPU readback buffers (higher = more parallelism, more VRAM)
        #[arg(long, default_value_t = 2, conflicts_with = "still")]
        buffer_count: usize,
    },
    /// Inspect scenes, animation trees, or evaluated frames without rendering
    Inspect {
        #[command(subcommand)]
        command: InspectCommand,
    },
}

#[derive(Parser, Debug)]
#[command(about = "A Ranim animation project")]
struct ProjectCli {
    #[command(subcommand)]
    command: Commands,
}

impl ProjectCli {
    fn run(self, app: RanimApp) -> Result<()> {
        match self.command {
            #[cfg(feature = "cmd-app")]
            Commands::App => super::app::run_app(app),
            #[cfg(feature = "cmd-preview")]
            Commands::Preview { scene } => preview_command(app, scene.as_deref()),
            Commands::Output {
                scenes,
                buffer_count,
            } => output_command(&app, &scenes, buffer_count),
            Commands::Render {
                scene,
                selector,
                output,
                buffer_count,
            } => {
                if selector.is_still() {
                    let scene = select_scene(&app, Some(&scene))?;
                    let settings = Output::default();
                    let request = selector.into_request();
                    render_stills(
                        &scene,
                        &render_setup_of(&app),
                        &settings,
                        &request,
                        output.as_deref(),
                    )?;
                    Ok(())
                } else {
                    render_command(&app, &scene, buffer_count)
                }
            }
            Commands::Inspect { command } => inspect::inspect_command(&app, command),
        }
    }
}

/// Parse the process arguments and serve the `preview`, `output`, `render`,
/// `app`, and `inspect` subcommands of this project binary:
///
/// ```ignore
/// use ranim::prelude::*;
///
/// fn main() {
///     let mut app = App::new();
///     app.add_plugins(scenes::ScenesPlugin);
///     ranim::cmd::run_cli(app.build()).unwrap();
/// }
/// ```
///
/// Returns command failures to the caller for error reporting and exit handling.
pub fn run_cli(app: RanimApp) -> Result<()> {
    init_tracing();
    ProjectCli::parse().run(app)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SceneConstructor;

    fn scene(name: &str) -> Scene {
        Scene::new(name, |_: &mut crate::RanimScene| {})
    }

    #[test]
    fn select_scene_resolves_omitted_and_named_scenes() {
        let mut app = App::new();
        app.add_scene(scene("only"));
        assert_eq!(select_scene(&app, None).unwrap().name, "only");

        let mut app = App::new();
        app.add_scenes([scene("a"), scene("b")]);
        let err = match select_scene(&app, None) {
            Ok(_) => panic!("expected an error for multiple scenes"),
            Err(err) => err,
        };
        assert!(err.to_string().contains("Available scenes: a, b"));

        let selected = select_scene(&app, Some("b")).unwrap();
        assert_eq!(selected.name, "b");
        assert_eq!(selected.build_scene().total_secs(), 0.0);
    }

    #[test]
    fn select_scene_reports_empty_and_missing_scenes() {
        let app = App::new();
        let Err(err) = select_scene(&app, None) else {
            panic!("expected an error for an empty project");
        };
        assert!(err.to_string().contains("no scenes found"));

        let mut app = App::new();
        app.add_scene(scene("available"));
        let Err(err) = select_scene(&app, Some("missing")) else {
            panic!("expected an error for an unknown scene");
        };
        assert!(err.to_string().contains("failed to find scene `missing`"));
        assert!(err.to_string().contains("Available scenes: available"));
    }

    #[test]
    fn cli_parses_all_subcommands() {
        let parse = |args: &[&str]| ProjectCli::try_parse_from(args);

        #[cfg(feature = "cmd-app")]
        assert!(matches!(
            parse(&["demo", "app"]).unwrap().command,
            Commands::App
        ));
        #[cfg(not(feature = "cmd-app"))]
        assert!(parse(&["demo", "app"]).is_err());

        let cli = parse(&["demo", "output"]).unwrap();
        assert!(matches!(
            cli.command,
            Commands::Output {
                scenes,
                buffer_count: 2
            } if scenes.is_empty()
        ));

        let cli = parse(&["demo", "render", "intro", "--buffer-count", "4"]).unwrap();
        assert!(matches!(
            cli.command,
            Commands::Render {
                scene,
                buffer_count: 4,
                ..
            } if scene == "intro"
        ));

        assert!(parse(&["demo", "render", "intro", "--frame", "0", "-o", "frame.png"]).is_ok());
        assert!(parse(&["demo", "render", "intro", "--at", "1.25"]).is_ok());
        assert!(parse(&["demo", "render", "intro", "-o", "frame.png"]).is_err());

        #[cfg(feature = "cmd-preview")]
        {
            let cli = parse(&["demo", "preview"]).unwrap();
            assert!(matches!(cli.command, Commands::Preview { scene: None }));
        }
        #[cfg(not(feature = "cmd-preview"))]
        assert!(parse(&["demo", "preview"]).is_err());

        let cli = parse(&["demo", "inspect", "scenes", "--format", "json"]).unwrap();
        assert!(matches!(
            cli.command,
            Commands::Inspect {
                command: InspectCommand::Scenes {
                    format: inspect::FormatArg::Json
                }
            }
        ));
    }

    #[test]
    fn cli_parses_render_still_selectors() {
        let parse_render = |args: &[&str]| match ProjectCli::try_parse_from(args) {
            Ok(ProjectCli {
                command:
                    Commands::Render {
                        selector, output, ..
                    },
            }) => Ok((selector.into_request(), output)),
            Ok(other) => panic!("expected render command, got {other:?}"),
            Err(err) => Err(err),
        };

        // Single --at
        let (req, out) = parse_render(&["demo", "render", "intro", "--at", "1.25"]).unwrap();
        assert_eq!(req.frames, vec![StillFrame::Time(1.25)]);
        assert!(!req.marks);
        assert_eq!(out, None);

        // Multi --at: comma-separated, repeated, and mixed
        let (req, out) = parse_render(&[
            "demo", "render", "intro", "--at", "0.5,1.25", "--at", "2.0", "-o", "shots/",
        ])
        .unwrap();
        assert_eq!(
            req.frames,
            vec![
                StillFrame::Time(0.5),
                StillFrame::Time(1.25),
                StillFrame::Time(2.0),
            ]
        );
        assert!(!req.marks);
        assert_eq!(out, Some(PathBuf::from("shots/")));

        // Multi --frame: comma-separated and repeated
        let (req, _) = parse_render(&[
            "demo", "render", "intro", "--frame", "0,30", "--frame", "60",
        ])
        .unwrap();
        assert_eq!(
            req.frames,
            vec![
                StillFrame::Index(0),
                StillFrame::Index(30),
                StillFrame::Index(60),
            ]
        );
        assert!(!req.marks);

        // --marks alone and combined with --at / --frame
        let (req, out) =
            parse_render(&["demo", "render", "intro", "--marks", "-o", "captures"]).unwrap();
        assert!(req.frames.is_empty());
        assert!(req.marks);
        assert_eq!(out, Some(PathBuf::from("captures")));

        let (req, _) = parse_render(&[
            "demo", "render", "intro", "--at", "1.0", "--frame", "30", "--marks",
        ])
        .unwrap();
        assert_eq!(
            req.frames,
            vec![StillFrame::Time(1.0), StillFrame::Index(30)]
        );
        assert!(req.marks);

        // --buffer-count conflicts with any still selector
        assert!(
            parse_render(&[
                "demo",
                "render",
                "intro",
                "--at",
                "1.0",
                "--buffer-count",
                "4"
            ])
            .is_err()
        );
        assert!(
            parse_render(&[
                "demo",
                "render",
                "intro",
                "--frame",
                "0",
                "--buffer-count",
                "4"
            ])
            .is_err()
        );
        assert!(
            parse_render(&["demo", "render", "intro", "--marks", "--buffer-count", "4"]).is_err()
        );
    }
}
