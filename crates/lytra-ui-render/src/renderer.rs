use std::sync::Arc;

use lytra_ui_core::{CellSize, PixelSize, Rgb};

use crate::WindowTarget;
use crate::cpu::{CpuBackend, CpuError};
use crate::font::{FontError, FontOptions, FontSystem};
use crate::glyph_cache::GlyphCache;
use crate::gpu::GpuBackend;
use crate::painter::{DrawCmd, Painter};

/// How frames are rasterized.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BackendKind {
    /// On the CPU, presented through the OS. Lowest memory (default).
    #[default]
    Cpu,
    /// On the GPU with wgpu. Smoothest for very large / high-refresh windows.
    Gpu,
}

#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    #[error(transparent)]
    Font(#[from] FontError),
    #[error(transparent)]
    Cpu(#[from] CpuError),
}

#[derive(Debug)]
enum Backend {
    Cpu(CpuBackend),
    Gpu(Box<GpuBackend>),
}

#[derive(Debug)]
pub struct Renderer {
    backend: Backend,
    fonts: FontSystem,
    font_options: FontOptions,
    cache: GlyphCache,
    /// Reused between frames to avoid per-frame allocation.
    cmds: Vec<DrawCmd>,
    size: PixelSize,
}

impl Renderer {
    /// Creates a renderer for `window`. If the GPU backend is requested but
    /// cannot start, it falls back to the CPU backend.
    pub fn new(
        window: Arc<dyn WindowTarget>,
        size: PixelSize,
        font: FontOptions,
        kind: BackendKind,
    ) -> Result<Self, RenderError> {
        let fonts = FontSystem::load(&font)?;
        let backend = match kind {
            BackendKind::Gpu => match GpuBackend::new(Arc::clone(&window), size) {
                Ok(gpu) => Backend::Gpu(Box::new(gpu)),
                Err(err) => {
                    log::warn!("{err}; falling back to software rendering");
                    Backend::Cpu(CpuBackend::new(window, size)?)
                }
            },
            BackendKind::Cpu => Backend::Cpu(CpuBackend::new(window, size)?),
        };
        log::info!("renderer: {:?}", Self::kind_of(&backend));
        Ok(Self {
            backend,
            fonts,
            font_options: font,
            cache: GlyphCache::default(),
            cmds: Vec::with_capacity(4096),
            size,
        })
    }

    fn kind_of(backend: &Backend) -> BackendKind {
        match backend {
            Backend::Cpu(_) => BackendKind::Cpu,
            Backend::Gpu(_) => BackendKind::Gpu,
        }
    }

    pub fn backend_kind(&self) -> BackendKind {
        Self::kind_of(&self.backend)
    }

    /// Size of one terminal cell in pixels for the current font.
    pub fn cell_size(&self) -> CellSize {
        let m = self.fonts.metrics();
        CellSize { width: m.width, height: m.height }
    }

    /// Whether the family asked for reading is installed; if not, that text
    /// is in the interface font.
    pub fn has_reading_font(&self) -> bool {
        self.fonts.has_reading()
    }

    pub fn size(&self) -> PixelSize {
        self.size
    }

    pub fn resize(&mut self, size: PixelSize) {
        if size == self.size || size.width == 0 || size.height == 0 {
            return;
        }
        self.size = size;
        match &mut self.backend {
            Backend::Cpu(cpu) => {
                if let Err(err) = cpu.resize(size) {
                    log::warn!("{err}");
                }
            }
            Backend::Gpu(gpu) => gpu.resize(size),
        }
    }

    /// Changes font family, size or display scale. Clears the glyph cache.
    pub fn set_font(&mut self, font: FontOptions) -> Result<(), FontError> {
        if font == self.font_options {
            return Ok(());
        }
        self.fonts = FontSystem::load(&font)?;
        self.font_options = font;
        self.cache.clear();
        Ok(())
    }

    /// Draws one frame: `paint` describes it, the backend rasterizes it. The
    /// background is `clear` at `opacity`, from 0 to 1, for windows created
    /// transparent. Only the CPU backend does it: on the GPU it is solid.
    pub fn render(&mut self, clear: Rgb, opacity: f32, paint: impl FnOnce(&mut Painter<'_>)) {
        self.cache.trim();
        self.cmds.clear();
        paint(&mut Painter {
            fonts: &mut self.fonts,
            cache: &mut self.cache,
            cmds: &mut self.cmds,
            background: clear,
        });
        self.fonts.end_frame();
        match &mut self.backend {
            Backend::Cpu(cpu) => cpu.draw(clear, opacity, &self.cmds, &self.cache),
            Backend::Gpu(gpu) => gpu.draw(clear, &self.cmds, &self.cache),
        }
    }
}
