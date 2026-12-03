use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use toml::Table;
use walkdir::WalkDir;

mod render_state;
mod shadow;
pub mod site;

/// File extensions synced from render outputs into the website.
const WEBSITE_OUTPUT_EXTENSIONS: &[&str] = &["png", "jpg", "mp4", "webm", /*"mov",*/ "gif"];
/// File extensions that count as preview images in generated template data.
const PREVIEW_EXTENSIONS: &[&str] = &["png", "jpg"];

fn copy_file(source: &Path, target_dir: &Path) -> Result<()> {
    let file_name = source
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or(anyhow::anyhow!("无法获取文件名"))?
        .to_string();

    let target_path = target_dir.join(&file_name);
    std::fs::copy(source, &target_path)?;

    Ok(())
}

/// Module basename shared by the individual WASM packages.
const EXAMPLES_WASM_MODULE: &str = "ranim_example";
/// Preview components and supporting modules shared by the website and rustdoc.
const PREVIEW_COMPONENTS: &[&str] = &[
    "ranim-theme.js",
    "ranim-audio.js",
    "ranim-viewport.js",
    "ranim-controls.js",
    "ranim-timeline.js",
];

/// Build each selected example's WASM binary and JavaScript bindings.
///
/// With no selection, builds website showcase examples when targeting
/// `website/static` (skipping `examples/doc/*`), or all bundled examples when
/// targeting an explicit `--out-dir` such as rustdoc. Packages are written to
/// `<output_dir>/examples/<name>/pkg`, where `output_dir` defaults to
/// `website/static`.
pub fn build_examples_wasm(
    root_dir: impl AsRef<Path>,
    selected: &[String],
    output_dir: Option<&Path>,
) -> Result<()> {
    let root_dir = root_dir.as_ref();
    let examples = get_examples(root_dir)?;
    for name in selected {
        if !examples.iter().any(|example| example.name == *name) {
            bail!("unknown example `{name}`");
        }
    }
    let default_website_target = output_dir.is_none();
    let output_dir = root_dir.join(output_dir.unwrap_or(Path::new("website/static")));
    let examples: Vec<_> = examples
        .iter()
        .filter(|example| {
            if !selected.is_empty() {
                selected.contains(&example.name)
            } else if default_website_target {
                !example.is_doc()
            } else {
                true
            }
        })
        .collect();
    // Cargo unifies features within one invocation. Keep Typst and other
    // optional dependencies out of examples that do not request them.
    let mut groups: BTreeMap<Vec<String>, Vec<&Example>> = BTreeMap::new();
    for example in &examples {
        let mut features = example.required_features.clone();
        features.sort();
        features.dedup();
        groups.entry(features).or_default().push(*example);
    }
    for (features, examples) in groups {
        build_wasm_group(root_dir, &features, &examples, &output_dir)?;
    }
    // The site extension contributes these modules directly from web/. Other
    // hosts, including rustdoc and the Book, need physical copies beside their WASM packages.
    fs::create_dir_all(&output_dir)?;
    let website_static = root_dir.join("website/static").canonicalize().ok();
    if Some(output_dir.canonicalize()?) != website_static {
        copy_preview_components(root_dir, &output_dir)?;
    }
    Ok(())
}

/// Build WASM packages referenced by the Ranim Book into `book/static` (or `output_dir`).
///
/// When `selected` is empty, scans `book/` for `#<alias>.example("<name>", ...)`
/// invocations outside code blocks and builds only the referenced examples.
pub fn build_book_examples_wasm(
    root_dir: impl AsRef<Path>,
    selected: &[String],
    output_dir: Option<&Path>,
) -> Result<()> {
    let root_dir = root_dir.as_ref();
    let target_dir = output_dir.unwrap_or(Path::new("book/static"));
    let names = if selected.is_empty() {
        let scanned = scan_book_examples(root_dir)?;
        if scanned.is_empty() {
            println!("No Book example invocations found; copying shared preview components only.");
            let full_out = root_dir.join(target_dir);
            fs::create_dir_all(&full_out)?;
            copy_preview_components(root_dir, &full_out)?;
            return Ok(());
        }
        println!(
            "Discovered {} Book WASM example(s): {}",
            scanned.len(),
            scanned.join(", ")
        );
        scanned
    } else {
        selected.to_vec()
    };
    build_examples_wasm(root_dir, &names, Some(target_dir))
}

/// Scan `book/` Markdown and `.not` sources for referenced Ranim example names.
pub fn scan_book_examples(root_dir: impl AsRef<Path>) -> Result<Vec<String>> {
    let book_dir = root_dir.as_ref().join("book");
    if !book_dir.is_dir() {
        return Ok(vec![]);
    }
    let mut names = BTreeMap::<String, ()>::new();
    for entry in WalkDir::new(&book_dir).into_iter().filter_entry(|entry| {
        if entry.depth() == 0 {
            return true;
        }
        let name = entry.file_name().to_string_lossy();
        !name.starts_with('.')
            && name != "_components"
            && name != "static"
            && name != "notist-output"
            && name != "AGENTS.md"
    }) {
        let entry = entry?;
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let Some(ext) = path.extension().and_then(|ext| ext.to_str()) else {
            continue;
        };
        if !matches!(ext, "md" | "markdown" | "not") {
            continue;
        }
        let source = fs::read_to_string(path)
            .with_context(|| format!("failed to read {}", path.display()))?;
        for name in extract_ranim_example_calls(&source) {
            names.insert(name, ());
        }
    }
    Ok(names.into_keys().collect())
}

fn extract_ranim_example_calls(source: &str) -> Vec<String> {
    let stripped = strip_fences_and_inline_code(source);
    let mut aliases = Vec::<String>::new();
    let mut direct_fn = false;

    for line in stripped.lines() {
        let trimmed = line.trim_start();
        let rest = trimmed
            .strip_prefix("#import")
            .or_else(|| trimmed.strip_prefix("import"));
        let Some(rest) = rest else { continue };
        let rest = rest.trim_start();
        let Some(after_quote) = rest.strip_prefix('"') else {
            continue;
        };
        let Some(end_quote) = after_quote.find('"') else {
            continue;
        };
        let module_path = &after_quote[..end_quote];
        if !module_path.ends_with("ranim/lib.not") {
            continue;
        }
        let tail = after_quote[end_quote + 1..]
            .trim()
            .trim_end_matches(';')
            .trim();
        if let Some(alias) = tail.strip_prefix("as ") {
            let alias = alias.trim();
            if !alias.is_empty() {
                aliases.push(alias.to_string());
            }
        } else if let Some(items) = tail.strip_prefix(':') {
            let items = items.trim();
            if items == "*" || items.split(',').any(|i| i.trim() == "example") {
                direct_fn = true;
            }
        } else if tail.is_empty() {
            aliases.push("lib".to_string());
        }
    }

    if aliases.is_empty() && !direct_fn {
        return vec![];
    }

    let mut patterns: Vec<String> = aliases
        .into_iter()
        .map(|alias| format!("{alias}.example("))
        .collect();
    if direct_fn {
        patterns.push("example(".to_string());
    }

    let mut found = Vec::new();
    for pattern in &patterns {
        let mut rest = stripped.as_str();
        while let Some(pos) = rest.find(pattern.as_str()) {
            let before_ok = pos == 0
                || !rest.as_bytes()[pos - 1].is_ascii_alphanumeric()
                    && rest.as_bytes()[pos - 1] != b'_';
            let after = &rest[pos + pattern.len()..];
            if before_ok
                && let Some(arg) = after.trim_start().strip_prefix('"')
                && let Some(end) = arg.find('"')
            {
                let name = arg[..end].trim();
                if !name.is_empty() {
                    found.push(name.to_string());
                }
            }
            rest = after;
        }
    }
    found
}

fn strip_fences_and_inline_code(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    let mut fence: Option<(u8, usize)> = None;
    for line in source.lines() {
        let trimmed = line.trim_start();
        if let Some((fch, flen)) = fence {
            let count = trimmed.bytes().take_while(|&b| b == fch).count();
            if count >= flen && trimmed[count..].trim().is_empty() {
                fence = None;
            }
            out.push('\n');
            continue;
        }
        if let Some(&first) = trimmed.as_bytes().first()
            && matches!(first, b'`' | b'~')
        {
            let count = trimmed.bytes().take_while(|&b| b == first).count();
            if count >= 3 {
                fence = Some((first, count));
                out.push('\n');
                continue;
            }
        }
        let bytes = line.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'`' {
                let ticks = bytes[i..].iter().take_while(|&&b| b == b'`').count();
                i += ticks;
                while i < bytes.len() {
                    if bytes[i] == b'`' {
                        let close = bytes[i..].iter().take_while(|&&b| b == b'`').count();
                        i += close;
                        if close == ticks {
                            break;
                        }
                    } else {
                        i += 1;
                    }
                }
                out.push(' ');
            } else {
                let ch = line[i..].chars().next().unwrap();
                out.push(ch);
                i += ch.len_utf8();
            }
        }
        out.push('\n');
    }
    out
}

/// Copy the shared Web Components for hosts such as rustdoc.
fn copy_preview_components(root_dir: &Path, output_dir: &Path) -> Result<()> {
    fs::create_dir_all(output_dir)?;
    for name in PREVIEW_COMPONENTS {
        let source = root_dir
            .join("web")
            .join(name)
            .canonicalize()
            .with_context(|| format!("failed to find preview component {name}"))?;
        let target = output_dir.join(name);
        // Resolve aliases too: copying onto a source would truncate it.
        if target.canonicalize().ok().as_ref() != Some(&source) {
            fs::copy(&source, &target)
                .with_context(|| format!("failed to copy preview component {name}"))?;
        }
    }
    Ok(())
}

fn build_wasm_group(
    root_dir: &Path,
    features: &[String],
    examples: &[&Example],
    output_dir: &Path,
) -> Result<()> {
    let mut build = Command::new("cargo");
    build.env(
        "CARGO_BUILD_JOBS",
        std::env::var("CARGO_BUILD_JOBS").unwrap_or_else(|_| "8".to_string()),
    );
    build.current_dir(root_dir).args([
        "build",
        "-p",
        "ranim",
        "--target",
        "wasm32-unknown-unknown",
        "--release",
        "--no-default-features",
        "--message-format=json-render-diagnostics",
    ]);
    for example in examples {
        build.args(["--example", &example.name]);
    }
    build.args(["--features", &features.join(",")]);
    println!(
        "[1/3] compiling {} WASM examples ({})",
        examples.len(),
        features.join(",")
    );
    let mut child = build
        .stdout(Stdio::piped())
        .spawn()
        .context("failed to run cargo build for WASM examples")?;
    let stdout = child
        .stdout
        .take()
        .context("Cargo stdout was not captured")?;
    // Use Cargo's reported paths, including custom CARGO_TARGET_DIR settings.
    let mut artifacts = HashMap::new();
    for line in BufReader::new(stdout).lines() {
        let line = line.context("failed to read Cargo output")?;
        let Ok(message) = serde_json::from_str::<serde_json::Value>(&line) else {
            continue;
        };
        if message["reason"] != "compiler-artifact" {
            continue;
        }
        if let (Some(name), Some(files)) = (
            message["target"]["name"].as_str(),
            message["filenames"].as_array(),
        ) && let Some(path) = files
            .iter()
            .filter_map(|file| file.as_str())
            .find(|file| file.ends_with(".wasm"))
        {
            artifacts.insert(name.to_string(), PathBuf::from(path));
        }
    }
    if !child.wait().context("failed to wait for Cargo")?.success() {
        bail!("failed to build WASM examples");
    }
    let concurrency = std::env::var("CARGO_BUILD_JOBS")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|&n| n > 0)
        .unwrap_or_else(|| {
            std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(4)
        })
        .min(examples.len().max(1));

    let next_idx = std::sync::atomic::AtomicUsize::new(0);
    let first_err: std::sync::Mutex<Option<anyhow::Error>> = std::sync::Mutex::new(None);

    std::thread::scope(|scope| {
        for _ in 0..concurrency {
            scope.spawn(|| {
                loop {
                    if first_err.lock().unwrap().is_some() {
                        break;
                    }
                    let idx = next_idx.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(example) = examples.get(idx) else {
                        break;
                    };
                    let res = (|| -> Result<()> {
                        let target = &example.name;
                        let wasm_path = artifacts.get(target).with_context(|| {
                            format!("Cargo did not report a WASM artifact for {target}")
                        })?;
                        let pkg_dir = output_dir.join("examples").join(&example.name).join("pkg");
                        fs::create_dir_all(&pkg_dir)?;
                        println!("[2/3] running wasm-bindgen for {}", example.name);
                        let status = Command::new("wasm-bindgen")
                            .current_dir(root_dir)
                            .args([
                                "--target",
                                "web",
                                "--out-name",
                                EXAMPLES_WASM_MODULE,
                                "--out-dir",
                            ])
                            .arg(&pkg_dir)
                            .arg(wasm_path)
                            .status()
                            .context("failed to run wasm-bindgen; is it installed?")?;
                        if !status.success() {
                            bail!("wasm-bindgen failed for {}", example.name);
                        }
                        println!("[3/3] optimizing {} with wasm-opt", example.name);
                        optimize_wasm(&pkg_dir.join(format!("{EXAMPLES_WASM_MODULE}_bg.wasm")))?;
                        Ok(())
                    })();
                    if let Err(err) = res {
                        let mut slot = first_err.lock().unwrap();
                        if slot.is_none() {
                            *slot = Some(err);
                        }
                        break;
                    }
                }
            });
        }
    });

    if let Some(err) = first_err.into_inner().unwrap() {
        return Err(err);
    }
    Ok(())
}

/// Optimize a wasm-bindgen output module for website delivery.
///
/// `wasm-bindgen` may rewrite the module it receives, so this must run after
/// bindgen has produced the final `*_bg.wasm` file in the package directory.
fn optimize_wasm(wasm_path: &Path) -> Result<()> {
    let optimized_path = wasm_path.with_extension("wasm-opt.wasm");
    if optimized_path.exists() {
        std::fs::remove_file(&optimized_path)
            .with_context(|| format!("failed to remove {}", optimized_path.display()))?;
    }

    let status = Command::new("wasm-opt")
        .args(["-Oz", "--output"])
        .arg(&optimized_path)
        .arg(wasm_path)
        .stdout(std::process::Stdio::null())
        .status()
        .context(
            "failed to run wasm-opt; install Binaryen and ensure `wasm-opt` is available on PATH",
        )?;
    if !status.success() {
        bail!("wasm-opt failed for {}", wasm_path.display());
    }

    std::fs::copy(&optimized_path, wasm_path).with_context(|| {
        format!(
            "failed to replace {} with wasm-opt output",
            wasm_path.display()
        )
    })?;
    std::fs::remove_file(&optimized_path)
        .with_context(|| format!("failed to remove {}", optimized_path.display()))?;
    Ok(())
}

/// What happened when [`Example::run`] was invoked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunStatus {
    /// The example was rendered and its website outputs were refreshed.
    Rendered,
    /// `--lazy-run` was enabled and the existing outputs were already current.
    UpToDate,
}

/// Removed stale website artifacts, split by artifact kind.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CleanStats {
    /// Removed last-render hashes for examples that no longer exist.
    pub renders: usize,
    /// Removed generated `website/static/examples/*` directories.
    pub outputs: usize,
}

impl CleanStats {
    pub fn is_empty(&self) -> bool {
        self.renders == 0 && self.outputs == 0
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Example {
    pub path: PathBuf,
    /// The name of the example, corresponding to the string passed to `--example`
    pub name: String,
    /// Directory that owns this example, relative to
    /// the generated `examples/` site directory. Empty means the examples root.
    pub group: PathBuf,
    pub code: String,
    pub hash: String,
    pub required_features: Vec<String>,

    pub meta: ExampleMeta,
}

impl Example {
    /// Whether this example lives under `examples/doc/` (or sets `doc = true` in Cargo
    /// metadata) to serve the Book and rustdoc rather than the website gallery.
    pub fn is_doc(&self) -> bool {
        self.meta.doc || self.group.starts_with("doc")
    }

    /// Human-readable display title for website cards and navigation.
    pub fn display_title(&self) -> String {
        if let Some(title) = &self.meta.title {
            return title.clone();
        }
        self.name
            .split('_')
            .filter(|part| !part.is_empty())
            .map(|part| {
                let mut chars = part.chars();
                match chars.next() {
                    Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                    None => String::new(),
                }
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    pub fn clean_output(&self, root_dir: impl AsRef<Path>) -> Result<()> {
        let root_dir = root_dir.as_ref();

        let output_dir = root_dir
            .join("website")
            .join("static")
            .join("examples")
            .join(&self.name);
        if output_dir.exists() {
            for entry in fs::read_dir(&output_dir)? {
                let entry = entry?;
                // Rendering refreshes media while the independently built
                // WASM package remains available to the website.
                if entry.file_name() == "pkg" && entry.file_type()?.is_dir() {
                    continue;
                }
                let path = entry.path();
                if entry.file_type()?.is_dir() {
                    fs::remove_dir_all(&path)?;
                } else {
                    fs::remove_file(&path)?;
                }
            }
        }
        std::fs::create_dir_all(&output_dir)?;
        Ok(())
    }

    /// Render the scene locally and record the successful source hash.
    /// Uploading is a separate operation via [`publish_website_outputs`].
    /// Pages and template data are generated separately by the SSG extension.
    pub fn run(&self, root_dir: impl AsRef<Path>, lazy: bool) -> Result<RunStatus> {
        let root_dir = root_dir.as_ref();
        let website_root = root_dir.join("website");
        let output_dir = website_root
            .join("static")
            .join("examples")
            .join(&self.name);
        std::fs::create_dir_all(&output_dir)?;
        let state = render_state::RenderState::load(root_dir)?;
        if lazy && state.is_current(self) {
            return Ok(RunStatus::UpToDate);
        }

        // `<example> output` renders every `#[output(...)]` declared by the
        // example (and processes `TimeMark::Capture`), which is exactly what
        // the website artifacts need. `render <scene>` only exists for quick
        // single-scene smoke renders and requires an explicit scene name.
        let mut command = Command::new("cargo");
        command.args([
            "run",
            "--release",
            "--no-default-features",
            "--example",
            &self.name,
        ]);
        let features = self
            .required_features
            .iter()
            .map(String::as_str)
            .chain(["cmd-render"])
            .collect::<Vec<_>>()
            .join(",");
        command.args(["--features", &features]);
        command.arg("--").arg("output");

        // Output dirs in `#[output(...)]` are relative to the working
        // directory of the example process, so run it from the workspace
        // root. stdio is inherited so the render progress bars stay live.
        let status = command
            .current_dir(root_dir)
            .status()
            .with_context(|| format!("failed to render example <{}>", self.name))?;
        if !status.success() {
            bail!("failed to render example <{}> ({status})", self.name);
        }

        self.clean_output(root_dir)?;

        for render_dir in self.render_output_dirs(root_dir)? {
            if !fs::exists(&render_dir)? {
                continue;
            }
            for entry in WalkDir::new(&render_dir) {
                let entry = entry.with_context(|| {
                    format!("failed to walk render output {}", render_dir.display())
                })?;
                let path = entry.into_path();
                if !path.is_file() {
                    continue;
                }
                let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
                    continue;
                };
                if WEBSITE_OUTPUT_EXTENSIONS.contains(&ext) {
                    copy_file(&path, &output_dir)?;
                }
            }
        }

        // Stage README resources beside the local media for manual publishing.
        self.sync_readme_assets(root_dir)?;

        render_state::RenderState::record(root_dir, self)?;
        Ok(RunStatus::Rendered)
    }

    /// Copy README-referenced local resources into the static example directory
    /// for local use and optional manual publishing alongside rendered media.
    fn sync_readme_assets(&self, root_dir: &Path) -> Result<()> {
        let example_dir = self.path.parent().with_context(|| {
            format!(
                "example path {} has no parent directory",
                self.path.display()
            )
        })?;
        let readme_path = example_dir.join("README.md");
        if !readme_path.exists() {
            return Ok(());
        }
        let static_example_dir = root_dir
            .join("website")
            .join("static")
            .join("examples")
            .join(&self.name);
        let readme = fs::read_to_string(&readme_path)?;
        copy_readme_assets(&readme, example_dir, &static_example_dir)
    }

    /// Directories that `ranim output` writes for this example.
    ///
    /// The directories are parsed from the example's `#[output(dir = "...")]`
    /// attributes, so multi-dir examples such as `perlin_terrain` work without
    /// duplicating their directory layout in the xtask.
    fn render_output_dirs(&self, root_dir: &Path) -> Result<Vec<PathBuf>> {
        let source = fs::read_to_string(&self.path)
            .with_context(|| format!("failed to read example source {}", self.path.display()))?;
        let mut dirs = parse_output_dirs(&source)
            .into_iter()
            .map(|dir| {
                let dir = dir.strip_prefix("./").unwrap_or(&dir);
                root_dir.join(dir)
            })
            .collect::<Vec<_>>();

        if dirs.is_empty() {
            dirs.push(root_dir.join("output").join(&self.name));
        }

        let mut seen = HashSet::new();
        dirs.retain(|dir| seen.insert(dir.clone()));
        Ok(dirs)
    }
}

fn parse_output_dirs(source: &str) -> Vec<String> {
    let mut dirs = vec![];
    let mut rest = source;
    while let Some(attr_start) = rest.find("#[output(") {
        let attr_start = attr_start + "#[output(".len();
        let Some(attr_end) = rest[attr_start..].find(")]") else {
            break;
        };
        let attr_end = attr_start + attr_end;
        let attr = &rest[attr_start..attr_end];

        let mut cursor = 0;
        while let Some(dir_start) = attr[cursor..].find("dir") {
            let dir_start = cursor + dir_start;
            let after_dir = &attr[dir_start + "dir".len()..];
            let Some(eq) = after_dir.find('=') else {
                break;
            };
            let value = after_dir[eq + 1..].trim_start();
            let Some(value) = value.strip_prefix('"') else {
                cursor = dir_start + "dir".len();
                continue;
            };
            let Some(end) = value.find('"') else {
                break;
            };
            dirs.push(value[..end].to_string());
            cursor = dir_start + "dir".len() + eq + 1 + end + 1;
        }

        rest = &rest[attr_end + 2..];
    }
    dirs
}

/// Rewrite local Markdown resource references from an example README so Notist
/// serves them from `website/static/examples/<name>/`.
///
/// Source READMEs use `![...](preview.png)`, which Notist would resolve relative
/// to the generated content page (`/examples/agents/<name>/preview.png`) and
/// break. This rewrites those links through `resolve_url` — normally the
/// shadow content-addressed URL, falling back to
/// `/examples/<name>/<file>`. Resolving a published resource does not require
/// downloading its source file. Unresolved links are preserved.
fn rewrite_readme_links(
    readme: &str,
    example_dir: &Path,
    resolve_url: &dyn Fn(&Path) -> Option<String>,
) -> String {
    let mut result = String::with_capacity(readme.len());
    let mut cursor = 0usize;

    while let Some((path_start, path_end)) = next_markdown_link(readme, cursor) {
        let path = readme[path_start..path_end].trim();
        result.push_str(&readme[cursor..path_start]);

        let local_path = path.strip_prefix("./").unwrap_or(path);
        let source_path = example_dir.join(local_path);
        let rewritten = if Path::new(local_path).is_absolute() || local_path.contains("://") {
            path.to_string()
        } else {
            resolve_url(&source_path).unwrap_or_else(|| path.to_string())
        };

        result.push_str(&rewritten);
        cursor = path_end;
    }

    result.push_str(&readme[cursor..]);
    result
}

fn next_markdown_link(source: &str, start: usize) -> Option<(usize, usize)> {
    let link_start = source[start..].find("](")? + start;
    let path_start = link_start + 2;
    let path_end = source[path_start..].find(')')? + path_start;
    Some((path_start, path_end))
}

/// Copy README-referenced local resources into the static example directory so
/// they get published with the rest of the example outputs.
fn copy_readme_assets(readme: &str, example_dir: &Path, static_example_dir: &Path) -> Result<()> {
    let mut cursor = 0usize;
    while let Some((path_start, path_end)) = next_markdown_link(readme, cursor) {
        let path = readme[path_start..path_end].trim();
        cursor = path_end;

        let local_path = path.strip_prefix("./").unwrap_or(path);
        if Path::new(local_path).is_absolute() || local_path.contains("://") {
            continue;
        }
        let source_path = example_dir.join(local_path);
        if !source_path.is_file() {
            continue;
        }
        let Some(file_name) = source_path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if fs::read(static_example_dir.join(file_name)).ok().as_deref()
            != Some(fs::read(&source_path)?.as_slice())
        {
            fs::create_dir_all(static_example_dir)
                .with_context(|| format!("failed to create {}", static_example_dir.display()))?;
            fs::copy(&source_path, static_example_dir.join(file_name)).with_context(|| {
                format!(
                    "failed to copy {} to {}",
                    source_path.display(),
                    static_example_dir.display()
                )
            })?;
        }
    }
    Ok(())
}

/// One entry of output_files in generated site template data.
///
/// Content-addressed URLs carry no file extension, so the MIME type derived
/// from the rendered file's extension is stored alongside and the website
/// branches on it instead of the URL shape.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct OutputFile {
    pub url: String,
    pub kind: String,
}

fn mime_for_extension(ext: &str) -> &'static str {
    match ext {
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "gif" => "image/gif",
        "jpg" => "image/jpeg",
        _ => "image/png",
    }
}

/// Split synced output files into `preview_imgs` and `output_files` entries.
fn split_output_files(files: &[String]) -> (Vec<String>, Vec<OutputFile>) {
    let mut preview_imgs = vec![];
    let mut output_files = vec![];
    for file in files {
        let ext = Path::new(file)
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or_default();
        if PREVIEW_EXTENSIONS.contains(&ext) {
            preview_imgs.push(file.clone());
        }
        if WEBSITE_OUTPUT_EXTENSIONS.contains(&ext) {
            output_files.push(OutputFile {
                url: file.clone(),
                kind: mime_for_extension(ext).to_string(),
            });
        }
    }
    (preview_imgs, output_files)
}

/// Publish existing media and README resources without changing render hashes.
/// The SSG extension derives page data from the resulting shadow refs.
pub fn publish_website_outputs(root_dir: impl AsRef<Path>, examples: &[Example]) -> Result<()> {
    let root_dir = root_dir.as_ref();
    for example in examples {
        if !example.is_doc() {
            example.sync_readme_assets(root_dir)?;
        }
    }
    shadow::Shadow::load(root_dir)?.publish()
}

/// Remove local outputs and render records for deleted examples.
pub fn clean_website_examples(
    root_dir: impl AsRef<Path>,
    examples: &[Example],
) -> Result<CleanStats> {
    let root_dir = root_dir.as_ref();
    let website_root = root_dir.join("website");
    let current: HashSet<&str> = examples
        .iter()
        .filter(|example| !example.is_doc())
        .map(|example| example.name.as_str())
        .collect();
    let mut state = render_state::RenderState::load(root_dir)?;
    let before = state.hashes.len();
    state
        .hashes
        .retain(|name, _| current.contains(name.as_str()));
    let mut stats = CleanStats {
        renders: before - state.hashes.len(),
        ..Default::default()
    };
    if stats.renders > 0 {
        state.save(root_dir)?;
    }

    let static_examples = website_root.join("static").join("examples");
    if fs::exists(&static_examples)? {
        for entry in fs::read_dir(&static_examples)
            .with_context(|| format!("failed to read {}", static_examples.display()))?
        {
            let entry = entry?;
            if !entry.file_type()?.is_dir() {
                continue;
            }
            let Some(name) = entry.file_name().into_string().ok() else {
                continue;
            };
            if current.contains(name.as_str()) {
                continue;
            }
            fs::remove_dir_all(entry.path())
                .with_context(|| format!("failed to remove {}", entry.path().display()))?;
            stats.outputs += 1;
        }
    }

    Ok(stats)
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct ExampleMeta {
    #[serde(default)]
    pub hide: bool,
    #[serde(default)]
    pub doc: bool,
    #[serde(default)]
    pub standalone: bool,
    /// Optional website category slug (overrides the directory-derived group).
    #[serde(default)]
    pub category: Option<String>,
    /// Optional human-readable display title for the website.
    #[serde(default)]
    pub title: Option<String>,
    /// Optional concise one-line description shown on gallery cards and headers.
    #[serde(default)]
    pub description: Option<String>,
}

pub fn get_examples(root_dir: impl AsRef<Path>) -> Result<Vec<Example>> {
    let root_dir = root_dir.as_ref();
    let examples_root = root_dir.join("examples");

    let manifest_path = root_dir.join("Cargo.toml");
    let manifest_file = std::fs::read_to_string(&manifest_path)
        .with_context(|| format!("failed to read {}", manifest_path.display()))?;

    let manifest = manifest_file
        .parse::<Table>()
        .context("failed to parse workspace Cargo.toml")?;

    let metadatas = manifest
        .get("package")
        .and_then(|package| package.get("metadata"))
        .and_then(|metadata| metadata.get("example"))
        .cloned()
        .unwrap_or_else(|| toml::Value::Table(Table::new()))
        .try_into::<HashMap<String, ExampleMeta>>()
        .context("failed to parse [package.metadata.example]")?;

    let targets = manifest["example"]
        .as_array()
        .context("no [[example]] targets in workspace Cargo.toml")?;

    targets
        .iter()
        .map(|v| v.as_table().unwrap())
        .filter(|item| {
            let name = item["name"].as_str().unwrap();
            !metadatas.get(name).is_some_and(|meta| meta.standalone)
        })
        .map(|item| {
            let name = item["name"].as_str().unwrap().to_string();
            let required_features = item
                .get("required-features")
                .and_then(toml::Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(toml::Value::as_str)
                .map(str::to_owned)
                .collect();

            let entry_path = root_dir.join(item["path"].as_str().unwrap());
            let path = entry_path.with_file_name("scenes.rs");
            let meta = metadatas.get(&name).cloned().unwrap_or_default();
            let mut hasher = Sha1::new();
            let mut code = String::new();
            for (file, label) in [("scenes.rs", "共享场景与项目装配"), ("main.rs", "平台入口")]
            {
                let source_path = entry_path.with_file_name(file);
                let source = fs::read_to_string(&source_path)
                    .with_context(|| format!("failed to read {}", source_path.display()))?;
                hasher.update(source.as_bytes());
                if !code.is_empty() {
                    code.push_str("\n\n");
                }
                code.push_str(&format!("`{file}`（{label}）\n\n```rust\n{source}```"));
            }
            let hash = base16ct::lower::encode_string(&hasher.finalize());
            let dir_group = path
                .parent()
                .and_then(|dir| dir.strip_prefix(&examples_root).ok())
                .and_then(|relative| relative.parent())
                .map(Path::to_path_buf)
                .unwrap_or_default();
            let group = meta
                .category
                .as_deref()
                .filter(|c| !c.is_empty())
                .map(PathBuf::from)
                .unwrap_or(dir_group);
            Ok(Example {
                meta,
                name,
                group,
                path,
                code,
                hash,
                required_features,
            })
        })
        .collect()
}

#[cfg(test)]
mod test {
    use super::*;

    fn temp_root(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "ranim-xtask-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    #[test]
    fn test_preview_components_copy_without_overwriting_their_sources() {
        let root = temp_root("player-component");
        let web = root.join("web");
        fs::create_dir_all(&web).unwrap();
        for name in PREVIEW_COMPONENTS {
            fs::write(web.join(name), format!("// {name}\n")).unwrap();
        }

        copy_preview_components(&root, &web).unwrap();
        copy_preview_components(&root, &web.join("../web")).unwrap();

        let docs = root.join("docs/ranim_examples");
        copy_preview_components(&root, &docs).unwrap();
        for name in PREVIEW_COMPONENTS {
            let contents = format!("// {name}\n");
            assert_eq!(fs::read_to_string(web.join(name)).unwrap(), contents);
            assert_eq!(fs::read_to_string(docs.join(name)).unwrap(), contents);
            fs::write(web.join(name), format!("// updated {name}\n")).unwrap();
        }
        copy_preview_components(&root, &docs).unwrap();
        for name in PREVIEW_COMPONENTS {
            let updated = format!("// updated {name}\n");
            assert_eq!(fs::read_to_string(web.join(name)).unwrap(), updated);
            assert_eq!(fs::read_to_string(docs.join(name)).unwrap(), updated);
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn test_get_examples() {
        let xtask_root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let root_dir = xtask_root.join("../../");
        let examples = get_examples(&root_dir).unwrap();
        assert!(
            !examples
                .iter()
                .any(|example| matches!(example.name.as_str(), "getting_started" | "test"))
        );
        for dir in [root_dir.join("examples"), root_dir.join("examples/doc")] {
            if !dir.is_dir() {
                continue;
            }
            for entry in fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.join("main.rs").exists() && path.file_name().unwrap() != "test" {
                    assert!(
                        examples
                            .iter()
                            .any(|example| example.path == path.join("scenes.rs")),
                        "unregistered example entry: {}",
                        path.display()
                    );
                }
            }
        }
        assert_eq!(
            examples
                .iter()
                .find(|example| example.name == "basic")
                .unwrap()
                .required_features,
            ["anims", "render", "typst"]
        );
        let arc = examples
            .iter()
            .find(|example| example.name == "arc")
            .unwrap();
        assert_eq!(arc.group, PathBuf::from("2d"));
        assert_eq!(arc.path.file_name().unwrap(), "scenes.rs");
        assert!(arc.code.contains("fn arc(r: &mut RanimScene)"));
        assert!(arc.code.starts_with("`scenes.rs`"));
        assert!(arc.code.contains("`main.rs`（平台入口）"));
        assert!(arc.code.contains("pub fn app() -> ranim::wasm::WasmApp"));
        assert_eq!(arc.required_features, ["anims", "render"]);
        assert!(
            examples
                .iter()
                .all(|example| !example.name.ends_with("-wasm"))
        );
        assert_eq!(
            examples
                .iter()
                .find(|example| example.name == "gltf_showcase")
                .unwrap()
                .required_features,
            ["anims", "render", "gltf"]
        );
        assert!(arc.code.contains(
            "app.add_plugins(scenes::ScenesPlugin);\n        cmd::run_cli(app.build()).unwrap();"
        ));
    }

    #[test]
    fn test_examples_share_one_bin_target_across_platforms() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let manifest = fs::read_to_string(root.join("Cargo.toml"))
            .unwrap()
            .parse::<Table>()
            .unwrap();
        let targets = manifest["example"].as_array().unwrap();
        let examples = get_examples(&root).unwrap();
        let mut bundled_count = 0;
        for target in targets {
            let name = target["name"].as_str().unwrap();
            if manifest["package"]["metadata"]["example"]
                .get(name)
                .and_then(|meta| meta.get("standalone"))
                .and_then(toml::Value::as_bool)
                .unwrap_or(false)
            {
                continue;
            }
            bundled_count += 1;
            assert!(!name.ends_with("-wasm"));
            assert!(target.get("crate-type").is_none());
            let features = target["required-features"].as_array().unwrap();
            assert!(
                features
                    .iter()
                    .any(|value| value.as_str() == Some("render")),
                "{name}"
            );
            assert!(
                !features
                    .iter()
                    .any(|value| value.as_str() == Some("cmd-render")),
                "{name}"
            );
        }
        assert_eq!(bundled_count, examples.len());
    }

    #[test]
    fn test_platform_entry_changes_invalidate_source_hash() {
        let root = temp_root("wasm-hash");
        let source_dir = root.join("examples/foo");
        fs::create_dir_all(&source_dir).unwrap();
        fs::write(
            root.join("Cargo.toml"),
            r#"
[package]
name = "ranim"
[[example]]
name = "foo"
path = "examples/foo/main.rs"
"#,
        )
        .unwrap();
        fs::write(source_dir.join("scenes.rs"), "// shared assembly\n").unwrap();
        fs::write(source_dir.join("main.rs"), "fn main() {}\n// first entry\n").unwrap();
        let before = get_examples(&root).unwrap();
        fs::write(
            source_dir.join("main.rs"),
            "fn main() {}\n// changed entry\n",
        )
        .unwrap();
        let after = get_examples(&root).unwrap();
        assert_eq!(before.len(), 1);
        assert_ne!(before[0].hash, after[0].hash);
        assert!(after[0].code.contains("// changed entry"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn test_render_output_dirs_follow_example_layout() {
        let xtask_root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let root_dir = xtask_root.join("../../");
        let examples = get_examples(&root_dir).unwrap();

        let perlin_terrain = examples
            .iter()
            .find(|example| example.name == "perlin_terrain")
            .unwrap();
        let dirs = perlin_terrain.render_output_dirs(&root_dir).unwrap();
        assert!(dirs.contains(&root_dir.join("output/perlin_terrain/erosion")));
        assert!(dirs.contains(&root_dir.join("output/perlin_terrain/fractal")));
        assert!(dirs.contains(&root_dir.join("output/perlin_terrain/perlin")));
    }

    #[test]
    fn test_split_output_files_assigns_kinds() {
        let files = ["preview.png", "scene.mp4", "clip.webm", "anim.gif"].map(str::to_owned);
        let (previews, outputs) = split_output_files(&files);
        assert_eq!(previews, ["preview.png"]);
        let kinds: Vec<_> = outputs
            .iter()
            .map(|file| (file.url.as_str(), file.kind.as_str()))
            .collect();
        assert_eq!(
            kinds,
            [
                ("preview.png", "image/png"),
                ("scene.mp4", "video/mp4"),
                ("clip.webm", "video/webm"),
                ("anim.gif", "image/gif")
            ]
        );
    }

    #[test]
    fn test_render_cleanup_preserves_wasm_package() {
        let root = temp_root("render-clean");
        let output = root.join("website/static/examples/foo");
        fs::create_dir_all(output.join("pkg")).unwrap();
        fs::create_dir_all(output.join("stale")).unwrap();
        fs::write(output.join("preview.png"), "old render").unwrap();
        fs::write(output.join("pkg/ranim_example.js"), "WASM bindings").unwrap();
        let example = Example {
            name: "foo".into(),
            path: root.join("examples/foo/scenes.rs"),
            group: PathBuf::new(),
            code: String::new(),
            hash: String::new(),
            required_features: vec![],
            meta: ExampleMeta::default(),
        };
        example.clean_output(&root).unwrap();
        assert!(output.join("pkg/ranim_example.js").is_file());
        assert!(!output.join("preview.png").exists());
        assert!(!output.join("stale").exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn run_records_local_render_without_publishing() {
        use std::os::unix::fs::PermissionsExt;

        const ROOT_ENV: &str = "RANIM_XTASK_TEST_LOCAL_RENDER_ROOT";
        // Isolate PATH in a child test process rather than mutating the test
        // runner's environment or invoking a real renderer or uploader.
        if let Some(root) = std::env::var_os(ROOT_ENV) {
            let root = PathBuf::from(root);
            let example = Example {
                name: "foo".into(),
                path: root.join("examples/foo/scenes.rs"),
                group: PathBuf::new(),
                code: String::new(),
                hash: "local-render-hash".into(),
                required_features: vec![],
                meta: ExampleMeta::default(),
            };
            assert!(matches!(
                example.run(&root, false).unwrap(),
                RunStatus::Rendered
            ));
            assert!(matches!(
                example.run(&root, true).unwrap(),
                RunStatus::UpToDate
            ));
            return;
        }

        let root = temp_root("local-render");
        let bin = root.join("bin");
        fs::create_dir_all(&bin).unwrap();
        fs::create_dir_all(root.join("examples/foo")).unwrap();
        fs::create_dir_all(root.join("output/foo")).unwrap();
        fs::write(root.join("examples/foo/scenes.rs"), "// fixture\n").unwrap();
        for (name, source) in [
            (
                "cargo",
                "#!/bin/sh\nprintf '%s\\n' \"$@\" >> cargo-args\nprintf 'rendered media' > output/foo/clip.mp4\n",
            ),
            (
                "shadow",
                "#!/bin/sh\nprintf invoked > shadow-invoked\nexit 1\n",
            ),
        ] {
            let path = bin.join(name);
            fs::write(&path, source).unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let output = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "test::run_records_local_render_without_publishing",
            ])
            .env(ROOT_ENV, &root)
            .env("PATH", &bin)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(
            fs::read_to_string(root.join("website/static/examples/foo/clip.mp4")).unwrap(),
            "rendered media"
        );
        assert_eq!(
            render_state::RenderState::load(&root).unwrap().hashes["foo"],
            "local-render-hash"
        );
        let args = fs::read_to_string(root.join("cargo-args")).unwrap();
        assert_eq!(args.lines().filter(|line| *line == "run").count(), 1);
        assert!(!root.join("shadow-invoked").exists());
        assert!(!root.join(".shadow").exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn readme_assets_outside_the_example_directory_are_published() {
        let root = temp_root("readme-assets");
        let example_dir = root.join("examples/foo");
        let static_dir = root.join("website/static/examples/foo");
        fs::create_dir_all(&example_dir).unwrap();
        fs::create_dir_all(root.join("assets")).unwrap();
        fs::write(root.join("assets/image.png"), "image bytes").unwrap();
        fs::write(root.join("assets/clip.mp4"), "video bytes").unwrap();
        let readme = "![Image](../../assets/image.png)\n[Video](../../assets/clip.mp4)\n[Remote](https://example.com/a.png)";
        copy_readme_assets(readme, &example_dir, &static_dir).unwrap();
        let rewritten = rewrite_readme_links(readme, &example_dir, &|source| {
            source.is_file().then(|| {
                format!(
                    "/examples/foo/{}",
                    source.file_name().unwrap().to_string_lossy()
                )
            })
        });
        assert!(rewritten.contains("](/examples/foo/image.png)"));
        assert!(rewritten.contains("](/examples/foo/clip.mp4)"));
        assert!(rewritten.contains("](https://example.com/a.png)"));
        assert_eq!(
            fs::read_to_string(static_dir.join("image.png")).unwrap(),
            "image bytes"
        );
        assert_eq!(
            fs::read_to_string(static_dir.join("clip.mp4")).unwrap(),
            "video bytes"
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn test_book_example_scan_skips_code_and_resolves_imports() {
        let md = r#"
#import "../_components/ranim/lib.not" as ranim;

Inlineprose `#ranim.example("ignored_inline")` should not match.

```markdown
#ranim.example("ignored_fence")
```

#ranim.example("doc_transformed", "pose_vs_morph")
#ranim.example("doc_anim", "containers", true)
"#;
        assert_eq!(
            extract_ranim_example_calls(md),
            vec!["doc_transformed", "doc_anim"]
        );

        let direct = r#"
#import "../../_components/ranim/lib.not": example
#example("arc")
"#;
        assert_eq!(extract_ranim_example_calls(direct), vec!["arc"]);
    }
}
