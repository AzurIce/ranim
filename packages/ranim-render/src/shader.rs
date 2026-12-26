//! Runtime WESL shader module registry and linker.
//!
//! [`ShaderRegistry`] stores in-memory WESL/WGSL modules keyed by WESL
//! [`ModulePath`] (for example `ranim_render::view` or
//! `ranim_items::mesh::shading`), together with global conditional-compilation
//! feature flags (`@if(feature)`).
//!
//! Render plugins register their modules during [`bevy_app::Plugin::build`]:
//! - Use [`ShaderRegistry::register_default`] for overridable default slots so
//!   plugin registration order does not matter.
//! - Use [`ShaderRegistry::register`] for plugin-owned modules or explicit
//!   overrides of a default slot.
//!
//! Pipelines then link an entry module into standard WGSL via
//! [`ShaderRegistry::compile`] or [`ShaderRegistry::create_shader_module`].

use std::{borrow::Cow, collections::HashMap, fmt, str::FromStr};

use bevy_ecs::prelude::Resource;
use wesl::{
    CompileOptions, Feature, Features, Resolver,
    error::ResolveError,
    syntax::{ModulePath, PathOrigin},
};

use crate::utils::WgpuContext;

/// Errors returned while parsing module paths or linking WESL shaders.
#[derive(Debug)]
pub enum ShaderError {
    /// The supplied module path could not be parsed or was relative (`self::` / `super::`).
    InvalidModulePath { path: String, reason: String },
    /// WESL parsing, import resolution, or linking failed.
    Compile(Box<wesl::Error>),
}

impl fmt::Display for ShaderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidModulePath { path, reason } => {
                write!(f, "invalid shader module path `{path}`: {reason}")
            }
            Self::Compile(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for ShaderError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::InvalidModulePath { .. } => None,
            Self::Compile(err) => Some(err.as_ref()),
        }
    }
}

/// In-memory registry of WESL/WGSL shader modules and `@if(...)` feature flags.
///
/// Installed automatically by [`crate::build_render_app`] with the shared
/// `ranim_render::*` base modules (`ranim_render::frame`, `ranim_render::view`,
/// `ranim_render::fullscreen`, `ranim_render::oit_resolve`, `ranim_render::debug`).
#[derive(Resource, Default, Clone, Debug)]
pub struct ShaderRegistry {
    modules: HashMap<ModulePath, Cow<'static, str>>,
    features: HashMap<String, bool>,
}

impl ShaderRegistry {
    /// Create an empty shader registry with no modules registered.
    pub fn new() -> Self {
        Self::default()
    }

    /// Create a shader registry pre-populated with `ranim-render`'s shared
    /// base modules and built-in pass shaders.
    pub fn with_builtins() -> Self {
        let mut registry = Self::new();
        registry
            .register("ranim_render::frame", include_str!("../shaders/frame.wesl"))
            .register("ranim_render::view", include_str!("../shaders/view.wesl"))
            .register(
                "ranim_render::fullscreen",
                include_str!("../shaders/fullscreen.wesl"),
            )
            .register(
                "ranim_render::oit_resolve",
                include_str!("../shaders/oit_resolve.wesl"),
            )
            .register("ranim_render::debug", include_str!("../shaders/debug.wesl"));
        registry
    }

    /// Register or replace a shader module at `path`.
    ///
    /// # Panics
    ///
    /// Panics if `path` is not a valid non-relative WESL module path.
    pub fn register(&mut self, path: &str, source: impl Into<Cow<'static, str>>) -> &mut Self {
        let module_path = parse_absolute_module_path(path).unwrap_or_else(|err| panic!("{err}"));
        self.modules.insert(module_path, source.into());
        self
    }

    /// Register a default shader module at `path` only if no module has been
    /// registered there yet.
    ///
    /// Use this for pluggable shader slots (for example
    /// `ranim_items::mesh::shading`) so an override plugin can be added either
    /// before or after the plugin supplying the default implementation.
    ///
    /// # Panics
    ///
    /// Panics if `path` is not a valid non-relative WESL module path.
    pub fn register_default(
        &mut self,
        path: &str,
        source: impl Into<Cow<'static, str>>,
    ) -> &mut Self {
        let module_path = parse_absolute_module_path(path).unwrap_or_else(|err| panic!("{err}"));
        self.modules
            .entry(module_path)
            .or_insert_with(|| source.into());
        self
    }

    /// Set a global WESL conditional-translation feature flag (`@if(name)`).
    pub fn set_feature(&mut self, name: impl Into<String>, enabled: bool) -> &mut Self {
        self.features.insert(name.into(), enabled);
        self
    }

    /// Return `true` if a module is registered at `path`.
    pub fn contains(&self, path: &str) -> bool {
        parse_absolute_module_path(path)
            .map(|module_path| self.modules.contains_key(&module_path))
            .unwrap_or(false)
    }

    /// Compile and link `entry` into standard WGSL using the registry's global
    /// feature flags.
    pub fn compile(&self, entry: &str) -> Result<String, ShaderError> {
        self.compile_with(entry, &[])
    }

    /// Compile and link `entry` into standard WGSL with additional per-compile
    /// feature overrides (`local_features` take precedence over global flags).
    pub fn compile_with(
        &self,
        entry: &str,
        local_features: &[(&str, bool)],
    ) -> Result<String, ShaderError> {
        let entry_path = parse_absolute_module_path(entry)?;
        let mut features = Features::default();
        for (name, &enabled) in &self.features {
            features.set(name, Feature::from(enabled));
        }
        for &(name, enabled) in local_features {
            features.set(name, Feature::from(enabled));
        }
        let options = CompileOptions {
            // Allow standard WGSL declarations in registered modules to be
            // imported across package namespaces without requiring `public`.
            visibility: false,
            features,
            ..CompileOptions::default()
        };
        let compiled = wesl::compile(&entry_path, &options, self)
            .map_err(|err| ShaderError::Compile(Box::new(err)))?;
        Ok(compiled.to_string())
    }

    /// Compile `entry` and create a [`wgpu::ShaderModule`].
    ///
    /// # Panics
    ///
    /// Panics if `entry` fails to compile.
    pub fn create_shader_module(
        &self,
        ctx: &WgpuContext,
        label: Option<&str>,
        entry: &str,
    ) -> wgpu::ShaderModule {
        self.create_shader_module_with(ctx, label, entry, &[])
    }

    /// Compile `entry` with `local_features` and create a [`wgpu::ShaderModule`].
    ///
    /// # Panics
    ///
    /// Panics if `entry` fails to compile.
    pub fn create_shader_module_with(
        &self,
        ctx: &WgpuContext,
        label: Option<&str>,
        entry: &str,
        local_features: &[(&str, bool)],
    ) -> wgpu::ShaderModule {
        let wgsl = self
            .compile_with(entry, local_features)
            .unwrap_or_else(|err| panic!("failed to compile WESL shader `{entry}`:\n{err}"));
        ctx.device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: label.or(Some(entry)),
                source: wgpu::ShaderSource::Wgsl(Cow::Owned(wgsl)),
            })
    }
}

impl Resolver for ShaderRegistry {
    fn resolve_source<'a>(&'a self, path: &ModulePath) -> Result<Cow<'a, str>, ResolveError> {
        let canonical = canonicalize_module_path(path);
        self.modules
            .get(&canonical)
            .map(|src| Cow::Borrowed(src.as_ref()))
            .ok_or_else(|| {
                ResolveError::ModuleNotFound(
                    canonical,
                    "module not registered in ShaderRegistry".to_string(),
                )
            })
    }

    fn display_name(&self, path: &ModulePath) -> Option<String> {
        Some(canonicalize_module_path(path).to_string())
    }

    fn canonical_path(&self, path: &ModulePath) -> ModulePath {
        canonicalize_module_path(path)
    }
}

/// Collapse WESL's scoped dependency package paths (`a/b/pkg`) to the flat
/// package name (`pkg`) used by [`ShaderRegistry`], unifying diamond imports
/// across crates into a single linked module.
fn canonicalize_module_path(path: &ModulePath) -> ModulePath {
    match &path.origin {
        PathOrigin::Package(pkg) => match pkg.rsplit_once('/') {
            Some((_, leaf)) => ModulePath::new(
                PathOrigin::Package(leaf.to_string()),
                path.components.clone(),
            ),
            None => path.clone(),
        },
        _ => path.clone(),
    }
}

fn parse_absolute_module_path(path: &str) -> Result<ModulePath, ShaderError> {
    let parsed = ModulePath::from_str(path).map_err(|err| ShaderError::InvalidModulePath {
        path: path.to_string(),
        reason: err.to_string(),
    })?;
    if matches!(parsed.origin, PathOrigin::Relative(_)) {
        return Err(ShaderError::InvalidModulePath {
            path: path.to_string(),
            reason: "registered module paths must not be relative".to_string(),
        });
    }
    Ok(parsed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(target_family = "wasm"))]
    fn validate_wgsl(entry: &str, wgsl: &str) {
        use wgpu::naga::{
            front::wgsl,
            valid::{Capabilities, ValidationFlags, Validator},
        };
        let module = wgsl::parse_str(wgsl).unwrap_or_else(|err| {
            panic!(
                "naga failed to parse `{entry}`:\n{}",
                err.emit_to_string(wgsl)
            )
        });
        Validator::new(ValidationFlags::all(), Capabilities::empty())
            .validate(&module)
            .unwrap_or_else(|err| {
                panic!(
                    "naga failed to validate `{entry}`:\n{}",
                    err.emit_to_string(wgsl)
                )
            });
    }

    #[test]
    fn builtins_compile_to_wgsl() {
        let mut registry = ShaderRegistry::with_builtins();
        registry.register(
            "test::oit_frame_check",
            r#"
            import ranim_render::frame::{FragmentOutput, output_color_or_oit, pack_color, unpack_color};
            import ranim_render::fullscreen::{FullscreenVertexOutput, fullscreen_vertex};

            @vertex
            fn vs_main(@builtin(vertex_index) idx: u32) -> FullscreenVertexOutput {
                return fullscreen_vertex(idx);
            }

            @fragment
            fn fs_main(@builtin(position) frag_pos: vec4<f32>) -> FragmentOutput {
                let roundtrip = unpack_color(pack_color(vec4<f32>(0.0116, 0.0130, 0.0160, 0.5)));
                return output_color_or_oit(frag_pos, roundtrip, 0.5);
            }
            "#,
        );

        for entry in [
            "ranim_render::oit_resolve",
            "ranim_render::debug",
            "test::oit_frame_check",
        ] {
            let wgsl = registry
                .compile(entry)
                .unwrap_or_else(|err| panic!("failed to compile `{entry}`:\n{err}"));
            assert!(wgsl.contains("fn vs_main"), "{entry} missing vs_main");
            assert!(wgsl.contains("fn fs_main"), "{entry} missing fs_main");
            #[cfg(not(target_family = "wasm"))]
            validate_wgsl(entry, &wgsl);
        }
    }

    #[test]
    fn register_default_respects_overrides_in_either_order() {
        let entry_src = r#"
            import demo::slot::factor;
            @fragment
            fn fs_main() -> @location(0) vec4<f32> {
                return vec4<f32>(factor(), 0.0, 0.0, 1.0);
            }
        "#;
        let default_slot = "fn factor() -> f32 { return 0.25; }";
        let custom_slot = "fn factor() -> f32 { return 0.75; }";

        // Default first, then override.
        let mut r1 = ShaderRegistry::new();
        r1.register("demo::entry", entry_src)
            .register_default("demo::slot", default_slot)
            .register("demo::slot", custom_slot);
        let wgsl1 = r1.compile("demo::entry").unwrap();
        assert!(wgsl1.contains("0.75"));
        assert!(!wgsl1.contains("0.25"));

        // Override first, then default.
        let mut r2 = ShaderRegistry::new();
        r2.register("demo::entry", entry_src)
            .register("demo::slot", custom_slot)
            .register_default("demo::slot", default_slot);
        let wgsl2 = r2.compile("demo::entry").unwrap();
        assert!(wgsl2.contains("0.75"));
        assert!(!wgsl2.contains("0.25"));
    }

    #[test]
    fn conditional_features_respect_local_override() {
        let mut registry = ShaderRegistry::new();
        registry.set_feature("boost", false).register(
            "demo::cond",
            r#"
            @if(boost)
            fn gain() -> f32 { return 2.0; }
            @if(!boost)
            fn gain() -> f32 { return 1.0; }

            @fragment
            fn fs_main() -> @location(0) vec4<f32> {
                return vec4<f32>(gain());
            }
            "#,
        );

        let default_wgsl = registry.compile("demo::cond").unwrap();
        assert!(default_wgsl.contains("1.0"));
        assert!(!default_wgsl.contains("2.0"));

        let boosted_wgsl = registry
            .compile_with("demo::cond", &[("boost", true)])
            .unwrap();
        assert!(boosted_wgsl.contains("2.0"));
        assert!(!boosted_wgsl.contains("1.0"));
    }

    #[test]
    fn diamond_package_imports_are_unified() {
        let mut registry = ShaderRegistry::new();
        registry
            .register(
                "base::math",
                "const SCALE: f32 = 2.0; fn twice(x: f32) -> f32 { return x * SCALE; }",
            )
            .register(
                "mid::helper",
                "import base::math::twice; fn quad(x: f32) -> f32 { return twice(twice(x)); }",
            )
            .register(
                "app::entry",
                r#"
                import base::math::twice;
                import mid::helper::quad;

                @fragment
                fn fs_main() -> @location(0) vec4<f32> {
                    return vec4<f32>(twice(1.0) + quad(1.0));
                }
                "#,
            );

        let wgsl = registry.compile("app::entry").unwrap();
        // `base::math::SCALE` must be emitted once, not duplicated per importer.
        assert_eq!(wgsl.matches("SCALE").count(), 2); // 1 decl + 1 use inside `twice`
    }

    #[test]
    fn relative_module_path_is_rejected() {
        let registry = ShaderRegistry::new();
        assert!(matches!(
            registry.compile("super::foo"),
            Err(ShaderError::InvalidModulePath { .. })
        ));
    }
}
