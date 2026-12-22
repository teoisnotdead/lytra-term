//! GPU backend (wgpu): every draw command becomes one instanced quad, drawn
//! with a single draw call. Glyph bitmaps from the shared cache are uploaded
//! to a texture atlas on first use.

use std::collections::HashMap;
use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use lytra_term_core::{PixelSize, Rgb};
use wgpu::util::DeviceExt;

use crate::WindowTarget;
use crate::atlas::ShelfPacker;
use crate::font::Pixels;
use crate::glyph_cache::{GlyphCache, GlyphId};
use crate::painter::DrawCmd;

const ATLAS_SIZE: u32 = 1024;
const INITIAL_INSTANCES: usize = 4096;

const KIND_RECT: u32 = 0;
const KIND_GLYPH: u32 = 1;
const KIND_COLOR_GLYPH: u32 = 2;

#[derive(Debug, thiserror::Error)]
pub enum GpuError {
    #[error("could not create the drawing surface: {0}")]
    Surface(#[from] wgpu::CreateSurfaceError),
    #[error("no compatible graphics adapter: {0}")]
    Adapter(#[from] wgpu::RequestAdapterError),
    #[error("could not open the graphics device: {0}")]
    Device(#[from] wgpu::RequestDeviceError),
    #[error("the surface is not supported by the graphics adapter")]
    UnsupportedSurface,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct Instance {
    rect: [f32; 4],
    uv: [f32; 4],
    color: [f32; 4],
    kind: u32,
    radius: f32,
    _pad: [u32; 2],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct Globals {
    screen_size: [f32; 2],
    _pad: [f32; 2],
}

/// Returned while building a frame when the atlas has no room left.
struct AtlasFull;

#[derive(Debug)]
pub(crate) struct GpuBackend {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    pipeline: wgpu::RenderPipeline,
    bind_group: wgpu::BindGroup,
    globals: wgpu::Buffer,
    instance_buffer: wgpu::Buffer,
    instance_capacity: usize,
    atlas_texture: wgpu::Texture,
    packer: ShelfPacker,
    /// Atlas UVs of glyphs already uploaded, for `atlas_generation`.
    uploaded: HashMap<GlyphId, [f32; 4]>,
    atlas_generation: u64,
    /// Reused between frames to avoid per-frame allocation.
    instances: Vec<Instance>,
}

impl GpuBackend {
    pub(crate) fn new(window: Arc<dyn WindowTarget>, size: PixelSize) -> Result<Self, GpuError> {
        let (surface, adapter) = open_adapter(window)?;
        log::info!("graphics adapter: {:?}", adapter.get_info());

        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                label: Some("lytra-term"),
                required_limits:
                    wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits()),
                // A terminal allocates a handful of small buffers: small
                // memory blocks matter more than allocation speed.
                memory_hints: wgpu::MemoryHints::MemoryUsage,
                ..Default::default()
            }))?;

        let caps = surface.get_capabilities(&adapter);
        // Colors are specified in sRGB and blended like other terminals do,
        // so render to a non-sRGB format when one is available.
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| *f == f.remove_srgb_suffix())
            .or_else(|| caps.formats.first().copied())
            .ok_or(GpuError::UnsupportedSurface)?;
        let mut config = surface
            .get_default_config(&adapter, size.width.max(1), size.height.max(1))
            .ok_or(GpuError::UnsupportedSurface)?;
        config.format = format;
        config.present_mode = wgpu::PresentMode::AutoVsync;
        surface.configure(&device, &config);

        let shader = device.create_shader_module(wgpu::include_wgsl!("shader.wgsl"));

        let globals = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("globals"),
            contents: bytemuck::bytes_of(&Globals {
                screen_size: [config.width as f32, config.height as f32],
                _pad: [0.0; 2],
            }),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let atlas_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("glyph atlas"),
            size: wgpu::Extent3d {
                width: ATLAS_SIZE,
                height: ATLAS_SIZE,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let atlas_view = atlas_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("glyph sampler"),
            ..Default::default()
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("lytra-term bind group layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("lytra-term bind group"),
            layout: &bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: globals.as_entire_binding() },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&atlas_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });

        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("lytra-term pipeline layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });
        let attributes = wgpu::vertex_attr_array![
            0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Uint32, 4 => Float32
        ];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("lytra-term pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Instance>() as wgpu::BufferAddress,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &attributes,
                })],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });

        let instance_buffer = create_instance_buffer(&device, INITIAL_INSTANCES);

        Ok(Self {
            surface,
            device,
            queue,
            config,
            pipeline,
            bind_group,
            globals,
            instance_buffer,
            instance_capacity: INITIAL_INSTANCES,
            atlas_texture,
            packer: ShelfPacker::new(ATLAS_SIZE),
            uploaded: HashMap::new(),
            atlas_generation: 0,
            instances: Vec::with_capacity(INITIAL_INSTANCES),
        })
    }

    pub(crate) fn resize(&mut self, size: PixelSize) {
        if size.width == 0 || size.height == 0 {
            return; // Minimized.
        }
        self.config.width = size.width;
        self.config.height = size.height;
        self.surface.configure(&self.device, &self.config);
        self.queue.write_buffer(
            &self.globals,
            0,
            bytemuck::bytes_of(&Globals {
                screen_size: [size.width as f32, size.height as f32],
                _pad: [0.0; 2],
            }),
        );
    }

    pub(crate) fn draw(&mut self, clear: Rgb, cmds: &[DrawCmd], cache: &GlyphCache) {
        if self.atlas_generation != cache.generation() {
            self.clear_atlas(cache.generation());
        }
        // If the atlas fills up mid-frame, clear it and build again; a second
        // failure means one frame needs more glyphs than fit, so draw what fits.
        if self.build_instances(cmds, cache).is_err() {
            log::debug!("glyph atlas full, clearing");
            self.clear_atlas(cache.generation());
            let _ = self.build_instances(cmds, cache);
        }
        self.upload_instances();
        self.present(clear);
    }

    fn clear_atlas(&mut self, generation: u64) {
        self.uploaded.clear();
        self.packer.clear();
        self.atlas_generation = generation;
    }

    fn build_instances(&mut self, cmds: &[DrawCmd], cache: &GlyphCache) -> Result<(), AtlasFull> {
        self.instances.clear();
        for cmd in cmds {
            let instance = match *cmd {
                DrawCmd::Rect { x, y, w, h, color, alpha, radius, base: _ } => Instance {
                    rect: [x, y, w, h],
                    uv: [0.0; 4],
                    color: color.to_f32(alpha),
                    kind: KIND_RECT,
                    radius,
                    _pad: [0; 2],
                },
                DrawCmd::Glyph { x, y, id, color } => {
                    let uv = self.upload(id, cache)?;
                    let glyph = cache.glyph(id);
                    let kind = match glyph.pixels {
                        Pixels::Coverage(_) => KIND_GLYPH,
                        Pixels::Color(_) => KIND_COLOR_GLYPH,
                    };
                    Instance {
                        rect: [x, y, glyph.width as f32, glyph.height as f32],
                        uv,
                        color: color.to_f32(1.0),
                        kind,
                        radius: 0.0,
                        _pad: [0; 2],
                    }
                }
            };
            self.instances.push(instance);
        }
        Ok(())
    }

    /// Atlas UVs of a glyph, uploading its bitmap on first use. Of one with
    /// colors, those of its reds: the rest follow to the right.
    fn upload(&mut self, id: GlyphId, cache: &GlyphCache) -> Result<[f32; 4], AtlasFull> {
        if let Some(uv) = self.uploaded.get(&id) {
            return Ok(*uv);
        }
        let glyph = cache.glyph(id);
        let (stored_width, pixels) = match &glyph.pixels {
            Pixels::Coverage(pixels) => (glyph.width, pixels),
            Pixels::Color(pixels) => (4 * glyph.width, pixels),
        };
        let region = self.packer.allocate(stored_width, glyph.height).ok_or(AtlasFull)?;
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.atlas_texture,
                mip_level: 0,
                origin: wgpu::Origin3d { x: region.x, y: region.y, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(stored_width),
                rows_per_image: Some(glyph.height),
            },
            wgpu::Extent3d { width: stored_width, height: glyph.height, depth_or_array_layers: 1 },
        );
        let atlas = self.packer.size() as f32;
        let uv = [
            region.x as f32 / atlas,
            region.y as f32 / atlas,
            (region.x + glyph.width) as f32 / atlas,
            (region.y + region.height) as f32 / atlas,
        ];
        self.uploaded.insert(id, uv);
        Ok(uv)
    }

    fn upload_instances(&mut self) {
        if self.instances.len() > self.instance_capacity {
            self.instance_capacity = self.instances.len().next_power_of_two();
            self.instance_buffer = create_instance_buffer(&self.device, self.instance_capacity);
        }
        if !self.instances.is_empty() {
            self.queue.write_buffer(
                &self.instance_buffer,
                0,
                bytemuck::cast_slice(&self.instances),
            );
        }
    }

    fn present(&mut self, clear: Rgb) {
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame) => frame,
            wgpu::CurrentSurfaceTexture::Suboptimal(frame) => {
                self.surface.configure(&self.device, &self.config);
                frame
            }
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.surface.configure(&self.device, &self.config);
                return;
            }
            other => {
                log::debug!("skipping frame: {other:?}");
                return;
            }
        };
        let view = frame.texture.create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("frame") });
        {
            let [r, g, b, a] = clear.to_f32(1.0).map(f64::from);
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("frame"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            if !self.instances.is_empty() {
                pass.set_pipeline(&self.pipeline);
                pass.set_bind_group(0, &self.bind_group, &[]);
                pass.set_vertex_buffer(0, self.instance_buffer.slice(..));
                pass.draw(0..4, 0..self.instances.len() as u32);
            }
        }
        self.queue.submit([encoder.finish()]);
        self.queue.present(frame);
    }
}

/// Graphics backends to try, in order. `WGPU_BACKEND` overrides it.
fn backend_candidates() -> Vec<wgpu::Backends> {
    if let Some(forced) = wgpu::Backends::from_env() {
        return vec![forced];
    }
    let mut candidates = Vec::new();
    if cfg!(windows) {
        // Most robust on Windows; ~62 MB with `MemoryHints::MemoryUsage`.
        candidates.push(wgpu::Backends::DX12);
    }
    candidates.push(wgpu::Backends::all());
    candidates
}

/// Creates a surface for `window` and finds an adapter that can draw to it.
fn open_adapter(
    window: Arc<dyn WindowTarget>,
) -> Result<(wgpu::Surface<'static>, wgpu::Adapter), GpuError> {
    let mut last_error = None;
    for backends in backend_candidates() {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = backends;
        let instance = wgpu::Instance::new(desc);
        let surface = match instance.create_surface(Arc::clone(&window)) {
            Ok(surface) => surface,
            Err(err) => {
                log::debug!("{backends:?}: {err}");
                continue;
            }
        };
        // A terminal does not need the discrete GPU: prefer the integrated
        // one to save power.
        let options = wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            compatible_surface: Some(&surface),
            ..Default::default()
        };
        match pollster::block_on(instance.request_adapter(&options)) {
            Ok(adapter) => return Ok((surface, adapter)),
            Err(err) => {
                log::debug!("{backends:?}: {err}");
                last_error = Some(err);
            }
        }
    }
    Err(last_error.map_or(GpuError::UnsupportedSurface, GpuError::Adapter))
}

fn create_instance_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("instances"),
        size: (capacity * std::mem::size_of::<Instance>()) as wgpu::BufferAddress,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}
