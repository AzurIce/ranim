//! Typst [`World`] implementation, reusable standard library, and thread-safe font registry.

use std::{
    collections::HashMap,
    sync::{
        Arc, OnceLock, RwLock,
        atomic::{AtomicU64, Ordering},
    },
};

use chrono::{DateTime, Datelike, Local};
use typst::{
    Library, LibraryExt, World,
    diag::{FileError, FileResult},
    foundations::{Bytes, Datetime, Duration},
    syntax::{FileId, RootedPath, Source, VirtualPath, VirtualRoot},
    text::{Font, FontBook},
    utils::LazyHash,
};
use typst_kit::fonts::FontStore;

/// Returns a process-wide shared Typst standard [`Library`].
///
/// Reusing `LazyHash<Library>` avoids rebuilding the standard library on every
/// cache miss, which otherwise dominates cold compilation latency.
pub(crate) fn shared_library() -> Arc<LazyHash<Library>> {
    static LIBRARY: OnceLock<Arc<LazyHash<Library>>> = OnceLock::new();
    Arc::clone(LIBRARY.get_or_init(|| Arc::new(LazyHash::new(Library::default()))))
}

/// Returns the process-wide default [`FontRegistry`] (embedded + system fonts).
pub(crate) fn default_fonts() -> FontRegistry {
    static FONTS: OnceLock<FontRegistry> = OnceLock::new();
    FONTS.get_or_init(FontRegistry::default_system).clone()
}

struct FontRegistryInner {
    store: FontStore,
    book: Arc<LazyHash<FontBook>>,
}

/// Thread-safe, cheaply cloneable font registry backed by [`FontStore`].
///
/// Supports loading embedded fonts, discovering system fonts (empty on WASM),
/// and dynamically registering custom font bytes at runtime.
#[derive(Clone)]
pub struct FontRegistry {
    inner: Arc<RwLock<FontRegistryInner>>,
    generation: Arc<AtomicU64>,
}

impl FontRegistry {
    /// Creates an empty font registry with no fonts loaded.
    pub fn empty() -> Self {
        let store = FontStore::new();
        let book = Arc::new(store.book().clone());
        Self {
            inner: Arc::new(RwLock::new(FontRegistryInner { store, book })),
            generation: Arc::new(AtomicU64::new(0)),
        }
    }

    /// Creates a font registry containing only Typst's embedded fonts.
    #[cfg(feature = "embedded-fonts")]
    #[cfg_attr(docsrs, doc(cfg(feature = "embedded-fonts")))]
    pub fn embedded_only() -> Self {
        let mut store = FontStore::new();
        store.extend(typst_kit::fonts::embedded());
        let book = Arc::new(store.book().clone());
        Self {
            inner: Arc::new(RwLock::new(FontRegistryInner { store, book })),
            generation: Arc::new(AtomicU64::new(0)),
        }
    }

    /// Creates a font registry containing discovered system fonts (plus Typst's
    /// embedded fonts when the `embedded-fonts` feature is enabled).
    ///
    /// On `wasm32-unknown-unknown`, system font discovery is a no-op; enable the
    /// `embedded-fonts` feature (on by default) or use
    /// [`Self::register_font_bytes`] to inject fonts (such as CJK faces).
    pub fn default_system() -> Self {
        let mut store = FontStore::new();
        #[cfg(feature = "embedded-fonts")]
        store.extend(typst_kit::fonts::embedded());
        store.extend(typst_kit::fonts::system());
        let book = Arc::new(store.book().clone());
        Self {
            inner: Arc::new(RwLock::new(FontRegistryInner { store, book })),
            generation: Arc::new(AtomicU64::new(0)),
        }
    }

    /// Parses and registers all font faces contained in `bytes` (TTF/OTF/TTC/OTC).
    ///
    /// Returns the number of font faces successfully registered.
    pub fn register_font_bytes(&self, bytes: impl Into<Vec<u8>>) -> usize {
        let data = Bytes::new(bytes.into());
        let fonts: Vec<_> = Font::iter(data)
            .map(|font| {
                let info = font.info().clone();
                (font, info)
            })
            .collect();
        let count = fonts.len();
        if count == 0 {
            return 0;
        }
        let mut guard = self.inner.write().expect("font registry lock poisoned");
        guard.store.extend(fonts);
        guard.book = Arc::new(guard.store.book().clone());
        self.generation.fetch_add(1, Ordering::AcqRel);
        count
    }

    /// Returns a snapshot handle to the current [`FontBook`].
    pub(crate) fn book(&self) -> Arc<LazyHash<FontBook>> {
        let guard = self.inner.read().expect("font registry lock poisoned");
        Arc::clone(&guard.book)
    }

    /// Retrieves the font at `index`, loading it lazily if needed.
    pub(crate) fn font(&self, index: usize) -> Option<Font> {
        let guard = self.inner.read().expect("font registry lock poisoned");
        guard.store.font(index)
    }

    /// Monotonically increasing counter incremented whenever new fonts are registered.
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    /// Returns the total number of registered font faces.
    pub fn len(&self) -> usize {
        let guard = self.inner.read().expect("font registry lock poisoned");
        guard.book.families().count()
    }

    /// Returns `true` if no font families are registered.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl Default for FontRegistry {
    fn default() -> Self {
        Self::default_system()
    }
}

/// Virtual file entry stored in memory for future multi-file / working-directory extensions.
#[derive(Clone)]
pub(crate) struct VirtualFile {
    bytes: Bytes,
    source: OnceLock<Result<Source, FileError>>,
}

impl VirtualFile {
    pub(crate) fn new(bytes: Bytes) -> Self {
        Self {
            bytes,
            source: OnceLock::new(),
        }
    }

    fn source(&self, id: FileId) -> FileResult<Source> {
        self.source
            .get_or_init(|| {
                let text = std::str::from_utf8(&self.bytes).map_err(|_| FileError::InvalidUtf8)?;
                let text = text.trim_start_matches('\u{feff}');
                Ok(Source::new(id, text.into()))
            })
            .clone()
    }
}

/// A lightweight Typst [`World`] over a single in-memory source string and optional virtual files.
///
/// Shares [`Library`] and [`FontBook`] via [`Arc`] so creating a world for a
/// compilation performs zero heavy allocations.
pub struct SingleSourceWorld {
    library: Arc<LazyHash<Library>>,
    book: Arc<LazyHash<FontBook>>,
    fonts: FontRegistry,
    source: Source,
    files: Arc<RwLock<HashMap<FileId, VirtualFile>>>,
    now: OnceLock<DateTime<Local>>,
}

impl SingleSourceWorld {
    /// Creates a new world bound to `source`, reusing the shared library, font registry,
    /// and optional virtual file map.
    pub(crate) fn new(
        library: Arc<LazyHash<Library>>,
        fonts: FontRegistry,
        files: Arc<RwLock<HashMap<FileId, VirtualFile>>>,
        source: &str,
    ) -> Self {
        let book = fonts.book();
        let has_files = !files
            .read()
            .expect("virtual files lock poisoned")
            .is_empty();
        let source = if has_files {
            static MAIN_ID: OnceLock<FileId> = OnceLock::new();
            let id = *MAIN_ID.get_or_init(|| {
                FileId::new(RootedPath::new(
                    VirtualRoot::Project,
                    VirtualPath::new("main.typ").expect("valid main path"),
                ))
            });
            Source::new(id, source.into())
        } else {
            Source::detached(source)
        };
        Self {
            library,
            book,
            fonts,
            source,
            files,
            now: OnceLock::new(),
        }
    }
}

impl World for SingleSourceWorld {
    fn library(&self) -> &LazyHash<Library> {
        &self.library
    }

    fn book(&self) -> &LazyHash<FontBook> {
        &self.book
    }

    fn main(&self) -> FileId {
        self.source.id()
    }

    fn source(&self, id: FileId) -> FileResult<Source> {
        if id == self.source.id() {
            Ok(self.source.clone())
        } else {
            let files = self.files.read().expect("virtual files lock poisoned");
            if let Some(entry) = files.get(&id) {
                entry.source(id)
            } else {
                Err(FileError::NotFound(id.vpath().get_without_slash().into()))
            }
        }
    }

    fn file(&self, id: FileId) -> FileResult<Bytes> {
        let files = self.files.read().expect("virtual files lock poisoned");
        if let Some(entry) = files.get(&id) {
            Ok(entry.bytes.clone())
        } else {
            Err(FileError::NotFound(id.vpath().get_without_slash().into()))
        }
    }

    fn font(&self, index: usize) -> Option<Font> {
        self.fonts.font(index)
    }

    fn today(&self, offset: Option<Duration>) -> Option<Datetime> {
        let now = self.now.get_or_init(Local::now);
        let date = match offset {
            None => now.naive_local(),
            Some(offset) => now.naive_utc() + chrono::Duration::seconds(offset.seconds() as i64),
        };

        Datetime::from_ymd(
            date.year(),
            date.month().try_into().ok()?,
            date.day().try_into().ok()?,
        )
    }
}
