//! Native Apple Silicon Metal (`wgpu`) Stage & UI Renderer, `fnt.pak` Bitmap Typography,
//! and Hardware VideoToolbox (`AVAssetReader`) MP4 Decoder for WHITE ALBUM 2.

mod font;
pub mod font_map;
mod gpu;
pub mod video;
pub mod weather;

pub use video::MacVideoPlayer;

use anyhow::{bail, Context, Result};
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use wa2_formats::{
    image::{decode_bmp_rgba, decode_tga_rgba, parse_amp_lut_rgba256, RgbaImage},
    w2p::W2pVfs,
};
use wa2_vm::{text::PositionedGlyph, ActiveChar, Wa2Vm};

use font::{RetinaFontAtlas, Wa2BitmapFont, Wa2FontFace};
use gpu::{
    create_lut_tex, create_pixel_gpu_tex, create_rgba_gpu_tex, make_sprite_bind_group,
    make_sprite_pipeline, make_stage_pipeline, tex_bgl_entry, GpuTex, SpriteInstance,
    StageUniforms, ViewportUniform,
};
use weather::{WeatherQuad, WeatherSimulator};

pub const VIRTUAL_W: f32 = 1280.0;
pub const VIRTUAL_H: f32 = 720.0;

pub const CHAR_POS_OFFSET_X: [f32; 11] = [
    -288.0, 0.0, 288.0, -384.0, 384.0, -480.0, 480.0, -480.0, -160.0, 160.0, 480.0,
];
pub const CHAR_DRAW_ORDER: [usize; 11] = [3, 5, 7, 2, 8, 0, 9, 1, 4, 6, 10];

const MAX_STAGE_DRAWS: usize = 64;
const STAGE_UNIFORM_STRIDE: u64 = 256;
const MAX_SPRITE_INSTANCES: usize = 16384;

#[derive(Debug, Clone)]
pub enum UiDrawCmd {
    SolidRect {
        dst: [f32; 4],
        color: [f32; 4],
    },
    Texture {
        tex_name: String,
        src_px: Option<[f32; 4]>,
        dst: [f32; 4],
        color: [f32; 4],
    },
    DynamicTexture {
        key: String,
        src_px: Option<[f32; 4]>,
        dst: [f32; 4],
        color: [f32; 4],
    },
    PositionedGlyphs {
        origin: [f32; 2],
        glyphs: Vec<PositionedGlyph>,
        color: [f32; 4],
        serif: bool,
    },
    PlainText {
        pos: [f32; 2],
        text: String,
        size: f32,
        color: [f32; 4],
        shadow: bool,
    },
}

#[derive(Clone, PartialEq, Eq)]
enum ScreenBatchKey {
    StageRt,
    White,
    Wa2Glyph(Wa2FontFace),
    Wa2Shadow(Wa2FontFace),
    FontAtlas,
    VfsTex(String),
    DynTex(String),
}

pub struct Wa2Renderer {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub surface: wgpu::Surface<'static>,
    pub config: wgpu::SurfaceConfiguration,

    stage_bgl: wgpu::BindGroupLayout,
    stage_alpha_pipe: wgpu::RenderPipeline,
    stage_add_pipe: wgpu::RenderPipeline,
    stage_uniform_buf: wgpu::Buffer,

    sprite_bgl: wgpu::BindGroupLayout,
    sprite_stage_pipe: wgpu::RenderPipeline,
    sprite_screen_pipe: wgpu::RenderPipeline,
    sprite_inst_buf: wgpu::Buffer,
    screen_view_buf: wgpu::Buffer,
    sampler_linear: wgpu::Sampler,
    sampler_trilinear: wgpu::Sampler,

    stage_target: GpuTex,
    thumb_tex: wgpu::Texture,
    thumb_view: wgpu::TextureView,
    thumb_readback_buf: wgpu::Buffer,

    white_tex: GpuTex,
    transparent_tex: GpuTex,
    #[expect(
        dead_code,
        reason = "Keeps underlying wgpu::Texture alive while identity_amp_view is bound"
    )]
    identity_amp_tex: wgpu::Texture,
    identity_amp_view: wgpu::TextureView,

    tex_cache: HashMap<String, GpuTex>,
    tex_lru: VecDeque<String>,
    dynamic_textures: HashMap<String, GpuTex>,
    amp_cache: HashMap<String, (wgpu::Texture, wgpu::TextureView)>,

    bitmap_fonts: [Option<Wa2BitmapFont>; 2],
    bitmap_font_probed: bool,
    font_atlas: RetinaFontAtlas,
    pub weather_sim: WeatherSimulator,
}

impl Wa2Renderer {
    pub fn new(window: Arc<winit::window::Window>) -> Result<Self> {
        let size = window.inner_size();
        let (width, height) = (size.width.max(640), size.height.max(360));

        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::METAL,
            ..Default::default()
        });
        let surface = instance
            .create_surface(window)
            .context("Failed to create Metal wgpu surface")?;
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
        }))
        .context("No Metal GPU adapter found")?;
        let (device, queue) = pollster::block_on(adapter.request_device(
            &wgpu::DeviceDescriptor {
                label: Some("wa2_metal_device"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::default(),
                memory_hints: Default::default(),
            },
            None,
        ))
        .context("Failed to request Metal device")?;

        let caps = surface.get_capabilities(&adapter);
        let surface_format = caps
            .formats
            .iter()
            .copied()
            .find(|f| !f.is_srgb())
            .unwrap_or(caps.formats[0]);
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: surface_format,
            width,
            height,
            present_mode: wgpu::PresentMode::Fifo,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
        };
        surface.configure(&device, &config);

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("wa2_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shader.wgsl").into()),
        });
        let sampler_linear = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("wa2_linear_sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        let sampler_trilinear = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("wa2_trilinear_sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let stage_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("wa2_stage_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: wgpu::BufferSize::new(
                            std::mem::size_of::<StageUniforms>() as u64,
                        ),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                tex_bgl_entry(2),
                tex_bgl_entry(3),
                tex_bgl_entry(4),
                tex_bgl_entry(5),
            ],
        });
        let stage_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("wa2_stage_pl"),
            bind_group_layouts: &[&stage_bgl],
            push_constant_ranges: &[],
        });
        let additive_blend = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::SrcAlpha,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Max,
            },
        };
        let stage_alpha_pipe = make_stage_pipeline(
            &device,
            &stage_pl,
            &shader,
            wgpu::TextureFormat::Rgba8Unorm,
            wgpu::BlendState::ALPHA_BLENDING,
        );
        let stage_add_pipe = make_stage_pipeline(
            &device,
            &stage_pl,
            &shader,
            wgpu::TextureFormat::Rgba8Unorm,
            additive_blend,
        );
        let stage_uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("wa2_stage_uniforms"),
            size: STAGE_UNIFORM_STRIDE * (MAX_STAGE_DRAWS as u64),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let sprite_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("wa2_sprite_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(16),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                tex_bgl_entry(2),
            ],
        });
        let sprite_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("wa2_sprite_pl"),
            bind_group_layouts: &[&sprite_bgl],
            push_constant_ranges: &[],
        });
        let sprite_stage_pipe = make_sprite_pipeline(
            &device,
            &sprite_pl,
            &shader,
            wgpu::TextureFormat::Rgba8Unorm,
        );
        let sprite_screen_pipe = make_sprite_pipeline(&device, &sprite_pl, &shader, surface_format);

        let sprite_inst_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("wa2_sprite_instances"),
            size: (MAX_SPRITE_INSTANCES * std::mem::size_of::<SpriteInstance>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let screen_view_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("wa2_screen_view_u"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let stage_vp = ViewportUniform {
            scale_offset: [2.0 / VIRTUAL_W, -2.0 / VIRTUAL_H, -1.0, 1.0],
        };
        queue.write_buffer(&screen_view_buf, 0, bytemuck::bytes_of(&stage_vp));

        let stage_tex_raw = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("wa2_stage_rt"),
            size: wgpu::Extent3d {
                width: 1280,
                height: 720,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let stage_view = stage_tex_raw.create_view(&wgpu::TextureViewDescriptor::default());
        let stage_bg = make_sprite_bind_group(
            &device,
            &sprite_bgl,
            &screen_view_buf,
            &sampler_linear,
            &stage_view,
            "wa2_stage_rt_bg",
        );
        let stage_target = GpuTex {
            tex: stage_tex_raw,
            view: stage_view,
            bind_group: stage_bg,
            width: 1280,
            height: 720,
        };

        let thumb_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("wa2_thumb_rt"),
            size: wgpu::Extent3d {
                width: 128,
                height: 128,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let thumb_view = thumb_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let thumb_readback_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("wa2_thumb_readback"),
            size: 128 * 128 * 4,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        let white_tex = create_rgba_gpu_tex(
            &device,
            &queue,
            &sprite_bgl,
            &screen_view_buf,
            &sampler_linear,
            1,
            1,
            &[255, 255, 255, 255],
            "wa2_white_1x1",
        );
        let transparent_tex = create_rgba_gpu_tex(
            &device,
            &queue,
            &sprite_bgl,
            &screen_view_buf,
            &sampler_linear,
            1,
            1,
            &[0, 0, 0, 0],
            "wa2_transparent_1x1",
        );

        let mut id_lut = [0u8; 256 * 4];
        for i in 0..256 {
            id_lut[i * 4..i * 4 + 4].copy_from_slice(&[i as u8, i as u8, i as u8, 255]);
        }
        let (identity_amp_tex, identity_amp_view) =
            create_lut_tex(&device, &queue, &id_lut, "wa2_identity_amp");
        let font_atlas =
            RetinaFontAtlas::new(&device, &sprite_bgl, &screen_view_buf, &sampler_linear);

        Ok(Self {
            device,
            queue,
            surface,
            config,
            stage_bgl,
            stage_alpha_pipe,
            stage_add_pipe,
            stage_uniform_buf,
            sprite_bgl,
            sprite_stage_pipe,
            sprite_screen_pipe,
            sprite_inst_buf,
            screen_view_buf,
            sampler_linear,
            sampler_trilinear,
            stage_target,
            thumb_tex,
            thumb_view,
            thumb_readback_buf,
            white_tex,
            transparent_tex,
            identity_amp_tex,
            identity_amp_view,
            tex_cache: HashMap::with_capacity(256),
            tex_lru: VecDeque::with_capacity(256),
            dynamic_textures: HashMap::new(),
            amp_cache: HashMap::new(),
            bitmap_fonts: [None, None],
            bitmap_font_probed: false,
            font_atlas,
            weather_sim: WeatherSimulator::new(),
        })
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if width > 0 && height > 0 {
            self.config.width = width;
            self.config.height = height;
            self.surface.configure(&self.device, &self.config);
        }
    }

    pub fn letterbox_viewport(&self) -> (f32, f32, f32, f32) {
        let (sw, sh) = (
            self.config.width.max(1) as f32,
            self.config.height.max(1) as f32,
        );
        let target_aspect = VIRTUAL_W / VIRTUAL_H;
        if sw / sh > target_aspect {
            let vw = sh * target_aspect;
            ((sw - vw) * 0.5, 0.0, vw, sh)
        } else {
            let vh = sw / target_aspect;
            (0.0, (sh - vh) * 0.5, sw, vh)
        }
    }

    pub fn window_to_virtual(&self, px: f64, py: f64) -> (f32, f32) {
        let (vx, vy, vw, vh) = self.letterbox_viewport();
        (
            ((px as f32 - vx) / vw) * VIRTUAL_W,
            ((py as f32 - vy) / vh) * VIRTUAL_H,
        )
    }

    pub fn upload_dynamic_rgba(&mut self, key: &str, width: u32, height: u32, rgba: &[u8]) {
        self.upload_dynamic_pixels(key, width, height, rgba, wgpu::TextureFormat::Rgba8Unorm);
    }

    pub fn upload_dynamic_bgra(&mut self, key: &str, width: u32, height: u32, bgra: &[u8]) {
        self.upload_dynamic_pixels(key, width, height, bgra, wgpu::TextureFormat::Bgra8Unorm);
    }

    fn upload_dynamic_pixels(
        &mut self,
        key: &str,
        width: u32,
        height: u32,
        pixels: &[u8],
        format: wgpu::TextureFormat,
    ) {
        if width == 0 || height == 0 || pixels.len() < (width as usize * height as usize * 4) {
            return;
        }
        let recreate = self
            .dynamic_textures
            .get(key)
            .map(|e| e.width != width || e.height != height || e.tex.format() != format)
            .unwrap_or(true);
        if recreate {
            let tex = create_pixel_gpu_tex(
                &self.device,
                &self.queue,
                &self.sprite_bgl,
                &self.screen_view_buf,
                &self.sampler_linear,
                width,
                height,
                pixels,
                format,
                key,
            );
            self.dynamic_textures.insert(key.to_string(), tex);
        } else if let Some(existing) = self.dynamic_textures.get(key) {
            self.queue.write_texture(
                wgpu::ImageCopyTexture {
                    texture: &existing.tex,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &pixels[..(width as usize * height as usize * 4)],
                wgpu::ImageDataLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * width),
                    rows_per_image: Some(height),
                },
                wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
            );
        }
    }

    pub fn remove_dynamic_texture(&mut self, key: &str) {
        self.dynamic_textures.remove(key);
    }

    pub fn texture_size(&mut self, vfs: &W2pVfs, name: &str) -> Option<(u32, u32)> {
        self.ensure_vfs_texture(vfs, name)?;
        self.tex_cache
            .get(&name.to_lowercase())
            .map(|t| (t.width, t.height))
    }

    fn ensure_vfs_texture(&mut self, vfs: &W2pVfs, name: &str) -> Option<()> {
        if name.is_empty() {
            return None;
        }
        let key = name.to_lowercase();
        if self.tex_cache.contains_key(&key) {
            return Some(());
        }
        let bytes = vfs.read(&key).ok().flatten()?;
        let decoded: RgbaImage = if key.ends_with(".bmp") {
            decode_bmp_rgba(&bytes).ok()?
        } else {
            decode_tga_rgba(&bytes)
                .or_else(|_| decode_bmp_rgba(&bytes))
                .ok()?
        };
        while self.tex_lru.len() >= 192 {
            if let Some(oldest) = self.tex_lru.pop_front() {
                self.tex_cache.remove(&oldest);
            }
        }
        let gpu = create_rgba_gpu_tex(
            &self.device,
            &self.queue,
            &self.sprite_bgl,
            &self.screen_view_buf,
            &self.sampler_linear,
            decoded.width,
            decoded.height,
            &decoded.data,
            &key,
        );
        self.tex_lru.push_back(key.clone());
        self.tex_cache.insert(key, gpu);
        Some(())
    }

    fn ensure_amp_lut(&mut self, vfs: &W2pVfs, amp_name: &str) -> bool {
        let key = amp_name.trim().to_lowercase();
        if key.is_empty() || key == "off" || key == "none" {
            return false;
        }
        let full_key = if key.ends_with(".amp") {
            key
        } else {
            format!("{key}.amp")
        };
        if self.amp_cache.contains_key(&full_key) {
            return true;
        }
        let Some(bytes) = vfs.read(&full_key).ok().flatten() else {
            return false;
        };
        let Some(lut) = parse_amp_lut_rgba256(&bytes) else {
            return false;
        };
        let flat: Vec<u8> = lut.iter().flatten().copied().collect();
        let pair = create_lut_tex(&self.device, &self.queue, &flat, &full_key);
        self.amp_cache.insert(full_key, pair);
        true
    }

    pub fn capture_128x128_thumbnail(&mut self) -> Vec<u8> {
        let full_vp = ViewportUniform {
            scale_offset: [2.0 / 128.0, -2.0 / 128.0, -1.0, 1.0],
        };
        self.queue
            .write_buffer(&self.screen_view_buf, 0, bytemuck::bytes_of(&full_vp));
        let inst = SpriteInstance {
            dst_rect: [0.0, 0.0, 128.0, 128.0],
            uv_rect: [0.0, 0.0, 1.0, 1.0],
            color: [1.0, 1.0, 1.0, 1.0],
        };
        self.queue
            .write_buffer(&self.sprite_inst_buf, 0, bytemuck::bytes_of(&inst));

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("wa2_thumb_encoder"),
            });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("wa2_thumb_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.thumb_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&self.sprite_stage_pipe);
            pass.set_vertex_buffer(0, self.sprite_inst_buf.slice(0..48));
            pass.set_bind_group(0, &self.stage_target.bind_group, &[]);
            pass.draw(0..6, 0..1);
        }
        encoder.copy_texture_to_buffer(
            wgpu::ImageCopyTexture {
                texture: &self.thumb_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::ImageCopyBuffer {
                buffer: &self.thumb_readback_buf,
                layout: wgpu::ImageDataLayout {
                    offset: 0,
                    bytes_per_row: Some(128 * 4),
                    rows_per_image: Some(128),
                },
            },
            wgpu::Extent3d {
                width: 128,
                height: 128,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit(Some(encoder.finish()));

        let slice = self.thumb_readback_buf.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        self.device.poll(wgpu::Maintain::Wait);

        let mut out = vec![0u8; 128 * 128 * 4];
        if rx.recv().ok().and_then(|r| r.ok()).is_some() {
            let mapped = slice.get_mapped_range();
            out.copy_from_slice(&mapped);
            drop(mapped);
            self.thumb_readback_buf.unmap();
        }
        let restore_vp = ViewportUniform {
            scale_offset: [2.0 / VIRTUAL_W, -2.0 / VIRTUAL_H, -1.0, 1.0],
        };
        self.queue
            .write_buffer(&self.screen_view_buf, 0, bytemuck::bytes_of(&restore_vp));
        out
    }

    pub fn render_frame(
        &mut self,
        vm: Option<&Wa2Vm>,
        vfs: &W2pVfs,
        ui_cmds: &[UiDrawCmd],
        dt: f32,
    ) -> Result<()> {
        if !self.bitmap_font_probed {
            self.bitmap_font_probed = true;
            // `本体80` (28px dialogue) and `14pt` (14px ruby) sheet pairs, blitted 1:1 at their
            // native size like `WA2.exe`, with trilinear mips for any other UI size.
            for face in Wa2FontFace::ALL {
                self.bitmap_fonts[face as usize] = Wa2BitmapFont::try_load(
                    vfs,
                    face,
                    &self.device,
                    &self.queue,
                    &self.sprite_bgl,
                    &self.screen_view_buf,
                    &self.sampler_trilinear,
                );
            }
        }

        let frame = match self.surface.get_current_texture() {
            Ok(f) => f,
            Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                self.surface.configure(&self.device, &self.config);
                return Ok(());
            }
            Err(wgpu::SurfaceError::OutOfMemory) => bail!("Metal GPU out of memory"),
            Err(wgpu::SurfaceError::Timeout) => return Ok(()),
        };
        let surface_view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());

        let mut weather_quads = Vec::new();
        if let Some(vm) = vm {
            if vm.bg_show && !vm.bg_path.is_empty() {
                self.ensure_vfs_texture(vfs, &vm.bg_path);
            }
            if let Some(tr) = &vm.bg_transition {
                if !tr.prev_bg_path.is_empty() {
                    self.ensure_vfs_texture(vfs, &tr.prev_bg_path);
                }
                if let Some(mask) = &tr.mask_bmp {
                    self.ensure_vfs_texture(vfs, mask);
                }
            }
            for ch in &vm.active_chars {
                self.ensure_vfs_texture(vfs, &ch.tex_path);
                if let Some(prev) = &ch.prev_tex_path {
                    self.ensure_vfs_texture(vfs, prev);
                }
            }
            for bmp in vm.bmps.values().filter(|b| b.visible && b.alpha > 0.001) {
                let tex_name = bmp
                    .ani
                    .as_ref()
                    .map(|a| a.atlas_file.as_str())
                    .unwrap_or(&bmp.path);
                self.ensure_vfs_texture(vfs, tex_name);
            }
            if !vm.effect_amp.is_empty() {
                self.ensure_amp_lut(vfs, &vm.effect_amp);
            }
            if let Some(w) = vm.weather {
                self.weather_sim.sync_and_step(
                    w.flag,
                    w.speed_x,
                    w.speed_y,
                    w.turbulence,
                    w.count,
                    dt,
                );
                self.weather_sim.emit_quads(&mut weather_quads);
                for q in &weather_quads {
                    self.ensure_vfs_texture(vfs, q.tex_name);
                }
            } else {
                self.weather_sim.clear();
            }
        }

        for cmd in ui_cmds {
            if let UiDrawCmd::Texture { tex_name, .. } = cmd {
                self.ensure_vfs_texture(vfs, tex_name);
            }
        }

        let stage_vp = [2.0 / VIRTUAL_W, -2.0 / VIRTUAL_H, -1.0, 1.0];
        let mut stage_draws: Vec<(bool, wgpu::BindGroup, u32)> = Vec::new();
        let mut stage_u_slot = 0usize;
        let mut all_instances: Vec<SpriteInstance> = Vec::with_capacity(2048);
        let mut stage_weather_back_runs = Vec::new();
        let mut stage_weather_front_runs = Vec::new();

        let mut bg_end_idx = 0usize;
        let mut char_end_idx = 0usize;

        if let Some(vm) = vm {
            let amp_key = {
                let k = vm.effect_amp.trim().to_lowercase();
                if k.is_empty() || k == "off" || k == "none" {
                    None
                } else if k.ends_with(".amp") {
                    Some(k)
                } else {
                    Some(format!("{k}.amp"))
                }
            };
            let (amp_view, has_amp) = amp_key
                .as_ref()
                .and_then(|k| self.amp_cache.get(k))
                .map(|(_, v)| (v, true))
                .unwrap_or((&self.identity_amp_view, false));
            let amp_bit = u32::from(has_amp);
            let fb = vm.fb_color;

            if let Some(tr) = &vm.bg_transition {
                let blend = if tr.duration > 0.0001 {
                    (tr.elapsed / tr.duration).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                let (view_a, aw, ah) = self.stage_tex_view(&tr.prev_bg_path);
                let (view_b, bw, bh) = if vm.bg_show {
                    self.stage_tex_view(&vm.bg_path)
                } else {
                    (&self.transparent_tex.view, 1.0, 1.0)
                };
                let (mask_view, fead_weight) = tr
                    .mask_bmp
                    .as_ref()
                    .and_then(|m| self.tex_cache.get(&m.to_lowercase()))
                    .map(|mt| (&mt.view, 1.0f32))
                    .unwrap_or((&self.white_tex.view, 0.5f32));

                if stage_u_slot < MAX_STAGE_DRAWS {
                    let mut u = StageUniforms::base(
                        stage_vp,
                        [0.0, 0.0, VIRTUAL_W, VIRTUAL_H],
                        [fb[0], fb[1], fb[2], 1.0],
                        [blend, fead_weight, 1.0, (amp_bit | 6) as f32],
                    );
                    u.stage_a_xform = [
                        tr.prev_scale.0,
                        tr.prev_scale.1,
                        tr.prev_offset.0,
                        tr.prev_offset.1,
                    ];
                    u.stage_b_xform =
                        [vm.bg_scale.0, vm.bg_scale.1, vm.bg_offset.0, vm.bg_offset.1];
                    u.tex_sizes = [aw, ah, bw, bh];
                    let bg = self.push_stage_draw(
                        &mut stage_u_slot,
                        &u,
                        view_a,
                        view_b,
                        mask_view,
                        amp_view,
                    );
                    stage_draws.push((false, bg, ((stage_u_slot - 1) as u32) * 256));
                }
            } else if vm.bg_show && !vm.bg_path.is_empty() && stage_u_slot < MAX_STAGE_DRAWS {
                let (view_a, aw, ah) = self.stage_tex_view(&vm.bg_path);
                let mut u = StageUniforms::base(
                    stage_vp,
                    [0.0, 0.0, VIRTUAL_W, VIRTUAL_H],
                    [fb[0], fb[1], fb[2], 1.0],
                    [1.0, 1.0, 0.0, (amp_bit | 6) as f32],
                );
                u.stage_a_xform = [vm.bg_scale.0, vm.bg_scale.1, vm.bg_offset.0, vm.bg_offset.1];
                u.tex_sizes = [aw, ah, 1.0, 1.0];
                let bg = self.push_stage_draw(
                    &mut stage_u_slot,
                    &u,
                    view_a,
                    &self.transparent_tex.view,
                    &self.white_tex.view,
                    amp_view,
                );
                stage_draws.push((false, bg, ((stage_u_slot - 1) as u32) * 256));
            } else if fb != [0.5, 0.5, 0.5] && stage_u_slot < MAX_STAGE_DRAWS {
                let fill_view = if fb[0] > 0.5 {
                    &self.white_tex.view
                } else {
                    &self.transparent_tex.view
                };
                let mut u = StageUniforms::base(
                    stage_vp,
                    [0.0, 0.0, VIRTUAL_W, VIRTUAL_H],
                    [fb[0], fb[1], fb[2], 1.0],
                    [1.0, 1.0, 0.0, 2.0],
                );
                u.tex_sizes = [1280.0, 720.0, 1.0, 1.0];
                let bg = self.push_stage_draw(
                    &mut stage_u_slot,
                    &u,
                    fill_view,
                    &self.transparent_tex.view,
                    &self.white_tex.view,
                    amp_view,
                );
                stage_draws.push((false, bg, ((stage_u_slot - 1) as u32) * 256));
            }

            bg_end_idx = stage_draws.len();
            self.push_weather_runs(
                &weather_quads,
                false,
                &mut all_instances,
                &mut stage_weather_back_runs,
            );

            let mut bmps: Vec<_> = vm
                .bmps
                .values()
                .filter(|b| b.visible && b.alpha > 0.001)
                .collect();
            bmps.sort_by_key(|b| (b.z_layer, b.id));

            for bmp in bmps.iter().copied().filter(|b| b.z_layer <= 0) {
                self.emit_bmp_draw(bmp, stage_vp, fb, &mut stage_u_slot, &mut stage_draws);
            }

            for &pos_slot in &CHAR_DRAW_ORDER {
                for ch in vm.active_chars.iter().filter(|c| c.pos == pos_slot) {
                    if stage_u_slot >= MAX_STAGE_DRAWS {
                        break;
                    }
                    if let Some((bg, dyn_off)) =
                        self.build_char_draw(ch, stage_vp, fb, amp_bit, amp_view, &mut stage_u_slot)
                    {
                        stage_draws.push((false, bg, dyn_off));
                    }
                }
            }

            char_end_idx = stage_draws.len();
            self.push_weather_runs(
                &weather_quads,
                true,
                &mut all_instances,
                &mut stage_weather_front_runs,
            );

            for bmp in bmps.into_iter().filter(|b| b.z_layer > 0) {
                self.emit_bmp_draw(bmp, stage_vp, fb, &mut stage_u_slot, &mut stage_draws);
            }
        }

        let (vp_x, vp_y, vp_w, vp_h) = self.letterbox_viewport();
        let hi_dpi = (vp_h / VIRTUAL_H).clamp(1.0, 3.0);
        let screen_vp = ViewportUniform {
            scale_offset: [2.0 / VIRTUAL_W, -2.0 / VIRTUAL_H, -1.0, 1.0],
        };
        self.queue
            .write_buffer(&self.screen_view_buf, 0, bytemuck::bytes_of(&screen_vp));

        let mut screen_runs: Vec<(ScreenBatchKey, std::ops::Range<u32>)> = Vec::with_capacity(64);
        let push_inst = |all: &mut Vec<SpriteInstance>,
                         runs: &mut Vec<(ScreenBatchKey, std::ops::Range<u32>)>,
                         key: ScreenBatchKey,
                         inst: SpriteInstance| {
            if all.len() >= MAX_SPRITE_INSTANCES {
                return;
            }
            let idx = all.len() as u32;
            all.push(inst);
            if let Some((last_k, range)) = runs.last_mut() {
                if *last_k == key && range.end == idx {
                    range.end = idx + 1;
                    return;
                }
            }
            runs.push((key, idx..(idx + 1)));
        };

        if vm.is_some() {
            let (sh_x, sh_y) = vm
                .and_then(|v| v.shake.as_ref())
                .map(|s| s.current_offset())
                .unwrap_or((0.0, 0.0));
            push_inst(
                &mut all_instances,
                &mut screen_runs,
                ScreenBatchKey::StageRt,
                SpriteInstance {
                    dst_rect: [sh_x, sh_y, VIRTUAL_W, VIRTUAL_H],
                    uv_rect: [0.0, 0.0, 1.0, 1.0],
                    color: [1.0, 1.0, 1.0, 1.0],
                },
            );
        }

        for cmd in ui_cmds {
            match cmd {
                UiDrawCmd::SolidRect { dst, color } => {
                    push_inst(
                        &mut all_instances,
                        &mut screen_runs,
                        ScreenBatchKey::White,
                        SpriteInstance {
                            dst_rect: *dst,
                            uv_rect: [0.0, 0.0, 1.0, 1.0],
                            color: *color,
                        },
                    );
                }
                UiDrawCmd::Texture {
                    tex_name,
                    src_px,
                    dst,
                    color,
                } => {
                    let key = tex_name.to_lowercase();
                    let Some(gt) = self.tex_cache.get(&key) else {
                        continue;
                    };
                    let uv = src_px
                        .map(|[sx, sy, sw, sh]| {
                            [
                                sx / gt.width as f32,
                                sy / gt.height as f32,
                                sw / gt.width as f32,
                                sh / gt.height as f32,
                            ]
                        })
                        .unwrap_or([0.0, 0.0, 1.0, 1.0]);
                    push_inst(
                        &mut all_instances,
                        &mut screen_runs,
                        ScreenBatchKey::VfsTex(key),
                        SpriteInstance {
                            dst_rect: *dst,
                            uv_rect: uv,
                            color: *color,
                        },
                    );
                }
                UiDrawCmd::DynamicTexture {
                    key,
                    src_px,
                    dst,
                    color,
                } => {
                    let Some(gt) = self.dynamic_textures.get(key) else {
                        continue;
                    };
                    let uv = src_px
                        .map(|[sx, sy, sw, sh]| {
                            [
                                sx / gt.width as f32,
                                sy / gt.height as f32,
                                sw / gt.width as f32,
                                sh / gt.height as f32,
                            ]
                        })
                        .unwrap_or([0.0, 0.0, 1.0, 1.0]);
                    push_inst(
                        &mut all_instances,
                        &mut screen_runs,
                        ScreenBatchKey::DynTex(key.clone()),
                        SpriteInstance {
                            dst_rect: *dst,
                            uv_rect: uv,
                            color: *color,
                        },
                    );
                }
                UiDrawCmd::PositionedGlyphs {
                    origin,
                    glyphs,
                    color,
                    serif,
                } => {
                    let mut shadow_batch = Vec::with_capacity(glyphs.len());
                    let mut glyph_batch = Vec::with_capacity(glyphs.len());
                    for g in glyphs.iter().filter(|g| g.alpha > 0.002) {
                        let (gx, gy) = (origin[0] + g.x, origin[1] + g.y);
                        let gc = [color[0], color[1], color[2], color[3] * g.alpha];
                        self.emit_text_char(
                            g.ch,
                            gx,
                            gy,
                            g.size,
                            gc,
                            *serif,
                            *serif,
                            true,
                            hi_dpi,
                            &mut shadow_batch,
                            &mut glyph_batch,
                            &mut all_instances,
                            &mut screen_runs,
                            &push_inst,
                        );
                    }
                    // Same-colour quads composite order-independently, so group by sheet
                    // to keep one draw call per face.
                    shadow_batch.sort_by_key(|(face, _)| *face as u8);
                    glyph_batch.sort_by_key(|(face, _)| *face as u8);
                    for (face, sh) in shadow_batch {
                        push_inst(
                            &mut all_instances,
                            &mut screen_runs,
                            ScreenBatchKey::Wa2Shadow(face),
                            sh,
                        );
                    }
                    for (face, gl) in glyph_batch {
                        push_inst(
                            &mut all_instances,
                            &mut screen_runs,
                            ScreenBatchKey::Wa2Glyph(face),
                            gl,
                        );
                    }
                }
                UiDrawCmd::PlainText {
                    pos,
                    text,
                    size,
                    color,
                    shadow,
                } => {
                    let (mut cx, mut cy) = (pos[0], pos[1]);
                    let mut shadow_batch = Vec::new();
                    let mut glyph_batch = Vec::new();
                    for ch in text.chars() {
                        if ch == '\n' {
                            cx = pos[0];
                            cy += *size * 1.38;
                            continue;
                        }
                        let adv = if ch.is_ascii() { *size * 0.56 } else { *size };
                        self.emit_text_char(
                            ch,
                            cx,
                            cy,
                            *size,
                            *color,
                            true,
                            false,
                            *shadow,
                            hi_dpi,
                            &mut shadow_batch,
                            &mut glyph_batch,
                            &mut all_instances,
                            &mut screen_runs,
                            &push_inst,
                        );
                        cx += adv;
                    }
                    // Same-colour quads composite order-independently, so group by sheet
                    // to keep one draw call per face.
                    shadow_batch.sort_by_key(|(face, _)| *face as u8);
                    glyph_batch.sort_by_key(|(face, _)| *face as u8);
                    for (face, sh) in shadow_batch {
                        push_inst(
                            &mut all_instances,
                            &mut screen_runs,
                            ScreenBatchKey::Wa2Shadow(face),
                            sh,
                        );
                    }
                    for (face, gl) in glyph_batch {
                        push_inst(
                            &mut all_instances,
                            &mut screen_runs,
                            ScreenBatchKey::Wa2Glyph(face),
                            gl,
                        );
                    }
                }
            }
        }

        if !all_instances.is_empty() {
            self.queue.write_buffer(
                &self.sprite_inst_buf,
                0,
                bytemuck::cast_slice(&all_instances),
            );
        }

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("wa2_frame_encoder"),
            });

        if vm.is_some() {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("wa2_stage_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.stage_target.view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });

            for (is_add, bg, dyn_off) in &stage_draws[0..bg_end_idx] {
                pass.set_pipeline(if *is_add {
                    &self.stage_add_pipe
                } else {
                    &self.stage_alpha_pipe
                });
                pass.set_bind_group(0, bg, &[*dyn_off]);
                pass.draw(0..6, 0..1);
            }
            if !stage_weather_back_runs.is_empty() {
                pass.set_pipeline(&self.sprite_stage_pipe);
                pass.set_vertex_buffer(0, self.sprite_inst_buf.slice(..));
                for (tex_k, range) in &stage_weather_back_runs {
                    if let Some(gt) = self.tex_cache.get(tex_k) {
                        pass.set_bind_group(0, &gt.bind_group, &[]);
                        pass.draw(0..6, range.clone());
                    }
                }
            }
            for (is_add, bg, dyn_off) in &stage_draws[bg_end_idx..char_end_idx] {
                pass.set_pipeline(if *is_add {
                    &self.stage_add_pipe
                } else {
                    &self.stage_alpha_pipe
                });
                pass.set_bind_group(0, bg, &[*dyn_off]);
                pass.draw(0..6, 0..1);
            }
            if !stage_weather_front_runs.is_empty() {
                pass.set_pipeline(&self.sprite_stage_pipe);
                pass.set_vertex_buffer(0, self.sprite_inst_buf.slice(..));
                for (tex_k, range) in &stage_weather_front_runs {
                    if let Some(gt) = self.tex_cache.get(tex_k) {
                        pass.set_bind_group(0, &gt.bind_group, &[]);
                        pass.draw(0..6, range.clone());
                    }
                }
            }
            for (is_add, bg, dyn_off) in &stage_draws[char_end_idx..] {
                pass.set_pipeline(if *is_add {
                    &self.stage_add_pipe
                } else {
                    &self.stage_alpha_pipe
                });
                pass.set_bind_group(0, bg, &[*dyn_off]);
                pass.draw(0..6, 0..1);
            }
        }

        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("wa2_screen_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &surface_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_viewport(vp_x, vp_y, vp_w, vp_h, 0.0, 1.0);
            pass.set_scissor_rect(
                vp_x.max(0.0) as u32,
                vp_y.max(0.0) as u32,
                vp_w.max(1.0) as u32,
                vp_h.max(1.0) as u32,
            );
            pass.set_pipeline(&self.sprite_screen_pipe);
            pass.set_vertex_buffer(0, self.sprite_inst_buf.slice(..));

            for (key, range) in &screen_runs {
                let bg_opt = match key {
                    ScreenBatchKey::StageRt => Some(&self.stage_target.bind_group),
                    ScreenBatchKey::White => Some(&self.white_tex.bind_group),
                    ScreenBatchKey::Wa2Glyph(face) => self.bitmap_fonts[*face as usize]
                        .as_ref()
                        .map(|bf| &bf.glyph_tex.bind_group),
                    ScreenBatchKey::Wa2Shadow(face) => self.bitmap_fonts[*face as usize]
                        .as_ref()
                        .map(|bf| &bf.shadow_tex.bind_group),
                    ScreenBatchKey::FontAtlas => Some(&self.font_atlas.gpu_tex.bind_group),
                    ScreenBatchKey::VfsTex(k) => self.tex_cache.get(k).map(|t| &t.bind_group),
                    ScreenBatchKey::DynTex(k) => {
                        self.dynamic_textures.get(k).map(|t| &t.bind_group)
                    }
                };
                if let Some(bg) = bg_opt {
                    pass.set_bind_group(0, bg, &[]);
                    pass.draw(0..6, range.clone());
                }
            }
        }

        self.queue.submit(Some(encoder.finish()));
        frame.present();
        Ok(())
    }

    fn stage_tex_view(&self, name: &str) -> (&wgpu::TextureView, f32, f32) {
        let key = name.to_lowercase();
        if let Some(gt) = self.tex_cache.get(&key) {
            (&gt.view, gt.width as f32, gt.height as f32)
        } else {
            (&self.transparent_tex.view, 1.0, 1.0)
        }
    }

    fn push_stage_draw(
        &self,
        slot: &mut usize,
        u: &StageUniforms,
        view_a: &wgpu::TextureView,
        view_b: &wgpu::TextureView,
        view_mask: &wgpu::TextureView,
        view_amp: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        let byte_off = (*slot as u64) * STAGE_UNIFORM_STRIDE;
        self.queue
            .write_buffer(&self.stage_uniform_buf, byte_off, bytemuck::bytes_of(u));
        *slot += 1;
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("wa2_stage_draw_bg"),
            layout: &self.stage_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &self.stage_uniform_buf,
                        offset: 0,
                        size: wgpu::BufferSize::new(std::mem::size_of::<StageUniforms>() as u64),
                    }),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler_linear),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(view_a),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(view_b),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(view_mask),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(view_amp),
                },
            ],
        })
    }

    fn build_char_draw(
        &self,
        ch: &ActiveChar,
        stage_vp: [f32; 4],
        fb: [f32; 3],
        amp_bit: u32,
        amp_view: &wgpu::TextureView,
        slot: &mut usize,
    ) -> Option<(wgpu::BindGroup, u32)> {
        let offset_x = CHAR_POS_OFFSET_X.get(ch.pos).copied().unwrap_or(0.0);
        let t = if ch.fade_duration > 0.0001 {
            (ch.fade_elapsed / ch.fade_duration).clamp(0.0, 1.0)
        } else {
            1.0
        };

        if ch.exiting {
            let alpha = 1.0 - t;
            if alpha <= 0.002 {
                return None;
            }
            let (view_a, aw, ah) = self.stage_tex_view(&ch.tex_path);
            if aw <= 1.5 {
                return None;
            }
            let mut u = StageUniforms::base(
                stage_vp,
                [(VIRTUAL_W - aw) * 0.5 + offset_x, VIRTUAL_H - ah, aw, ah],
                [fb[0], fb[1], fb[2], alpha],
                [1.0, 1.0, 0.0, (amp_bit | 2) as f32],
            );
            u.tex_sizes = [aw, ah, 1.0, 1.0];
            let bg = self.push_stage_draw(
                slot,
                &u,
                view_a,
                &self.transparent_tex.view,
                &self.white_tex.view,
                amp_view,
            );
            return Some((bg, ((*slot - 1) as u32) * 256));
        }

        if t < 0.999 {
            if let Some(prev_path) = &ch.prev_tex_path {
                let (view_a, aw, ah) = self.stage_tex_view(prev_path);
                let (view_b, bw, bh) = self.stage_tex_view(&ch.tex_path);
                let mut u = StageUniforms::base(
                    stage_vp,
                    [0.0, 0.0, VIRTUAL_W, VIRTUAL_H],
                    [fb[0], fb[1], fb[2], 1.0],
                    [t, 0.5, 1.0, (amp_bit | 14) as f32],
                );
                // The stage-xform offset is a pan (it moves the sampling window, so the texture
                // moves the opposite way); negate it to place the sprite at `+offset_x` like the
                // non-fading path below.
                u.stage_a_xform = [1.0, 1.0, -offset_x, 0.0];
                u.stage_b_xform = [1.0, 1.0, -offset_x, 0.0];
                u.tex_sizes = [aw, ah, bw, bh];
                let bg =
                    self.push_stage_draw(slot, &u, view_a, view_b, &self.white_tex.view, amp_view);
                return Some((bg, ((*slot - 1) as u32) * 256));
            }
        }

        let (view_a, aw, ah) = self.stage_tex_view(&ch.tex_path);
        if aw <= 1.5 {
            return None;
        }
        let mut u = StageUniforms::base(
            stage_vp,
            [(VIRTUAL_W - aw) * 0.5 + offset_x, VIRTUAL_H - ah, aw, ah],
            [fb[0], fb[1], fb[2], t],
            [1.0, 1.0, 0.0, (amp_bit | 2) as f32],
        );
        u.tex_sizes = [aw, ah, 1.0, 1.0];
        let bg = self.push_stage_draw(
            slot,
            &u,
            view_a,
            &self.transparent_tex.view,
            &self.white_tex.view,
            amp_view,
        );
        Some((bg, ((*slot - 1) as u32) * 256))
    }

    fn emit_bmp_draw(
        &self,
        bmp: &wa2_vm::BmpOverlay,
        stage_vp: [f32; 4],
        fb: [f32; 3],
        slot: &mut usize,
        stage_draws: &mut Vec<(bool, wgpu::BindGroup, u32)>,
    ) {
        if *slot >= MAX_STAGE_DRAWS {
            return;
        }
        let (tex_key, uv_rect, dst_w, dst_h) = if let Some(ani) = &bmp.ani {
            let k = ani.atlas_file.to_lowercase();
            let Some(gt) = self.tex_cache.get(&k) else {
                return;
            };
            let reg_idx = ani.frames.get(bmp.ani_frame_idx).map(|f| f.1).unwrap_or(0);
            if let Some(&[rx, ry, rw, rh]) = ani.regions.get(reg_idx) {
                (
                    k,
                    [
                        rx as f32 / gt.width as f32,
                        ry as f32 / gt.height as f32,
                        rw as f32 / gt.width as f32,
                        rh as f32 / gt.height as f32,
                    ],
                    rw as f32 * bmp.scale_x,
                    rh as f32 * bmp.scale_y,
                )
            } else {
                (
                    k,
                    [0.0, 0.0, 1.0, 1.0],
                    gt.width as f32 * bmp.scale_x,
                    gt.height as f32 * bmp.scale_y,
                )
            }
        } else {
            let k = bmp.path.to_lowercase();
            let Some(gt) = self.tex_cache.get(&k) else {
                return;
            };
            (
                k,
                [0.0, 0.0, 1.0, 1.0],
                gt.width as f32 * bmp.scale_x,
                gt.height as f32 * bmp.scale_y,
            )
        };
        let (view_a, aw, ah) = self.stage_tex_view(&tex_key);
        let shader_mode = match bmp.blend_mode {
            3 => 3.0,
            4 => 4.0,
            6 => 6.0,
            _ => 0.0,
        };
        let mut u = StageUniforms::base(
            stage_vp,
            [bmp.x, bmp.y, dst_w, dst_h],
            [fb[0], fb[1], fb[2], bmp.alpha.clamp(0.0, 1.0)],
            [1.0, 1.0, shader_mode, 2.0],
        );
        u.tex_a_uv = uv_rect;
        u.tex_sizes = [aw, ah, 1.0, 1.0];
        let bg = self.push_stage_draw(
            slot,
            &u,
            view_a,
            &self.transparent_tex.view,
            &self.white_tex.view,
            &self.identity_amp_view,
        );
        stage_draws.push((bmp.blend_mode == 3, bg, ((*slot - 1) as u32) * 256));
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Shared glyph batch helper avoids duplicating bitmap/atlas fallback logic"
    )]
    fn emit_text_char(
        &mut self,
        ch: char,
        x: f32,
        y: f32,
        size: f32,
        color: [f32; 4],
        use_bitmap: bool,
        atlas_serif: bool,
        shadow: bool,
        hi_dpi: f32,
        shadow_batch: &mut Vec<(Wa2FontFace, SpriteInstance)>,
        glyph_batch: &mut Vec<(Wa2FontFace, SpriteInstance)>,
        all_instances: &mut Vec<SpriteInstance>,
        screen_runs: &mut Vec<(ScreenBatchKey, std::ops::Range<u32>)>,
        push_inst: &impl Fn(
            &mut Vec<SpriteInstance>,
            &mut Vec<(ScreenBatchKey, std::ops::Range<u32>)>,
            ScreenBatchKey,
            SpriteInstance,
        ),
    ) {
        if use_bitmap {
            let preferred = Wa2FontFace::for_size(size);
            let faces = [preferred, Wa2FontFace::ALL[1 - preferred as usize]];
            for face in faces {
                let Some(bf) = self.bitmap_fonts[face as usize].as_ref() else {
                    continue;
                };
                if let Some((sh, gl)) = bf.glyph_instances(ch, x, y, size, color) {
                    if shadow {
                        shadow_batch.push((face, sh));
                    }
                    glyph_batch.push((face, gl));
                    return;
                }
            }
        }
        let inv = 1.0 / hi_dpi;
        if let Some(cg) =
            self.font_atlas
                .get_or_rasterize(&self.queue, ch, size * hi_dpi, atlas_serif)
        {
            push_inst(
                all_instances,
                screen_runs,
                ScreenBatchKey::FontAtlas,
                SpriteInstance {
                    dst_rect: [
                        x + cg.offset_px[0] * inv,
                        y + cg.offset_px[1] * inv,
                        cg.size_px[0] * inv,
                        cg.size_px[1] * inv,
                    ],
                    uv_rect: cg.uv_rect,
                    color,
                },
            );
        }
    }

    fn push_weather_runs(
        &self,
        quads: &[WeatherQuad],
        front: bool,
        all_instances: &mut Vec<SpriteInstance>,
        runs: &mut Vec<(String, std::ops::Range<u32>)>,
    ) {
        for q in quads.iter().filter(|q| q.front_layer == front) {
            if all_instances.len() >= MAX_SPRITE_INSTANCES {
                break;
            }
            let key = q.tex_name.to_lowercase();
            let Some(gt) = self.tex_cache.get(&key) else {
                continue;
            };
            let uv = q
                .src_px
                .map(|[sx, sy, sw, sh]| {
                    [
                        sx / gt.width as f32,
                        sy / gt.height as f32,
                        sw / gt.width as f32,
                        sh / gt.height as f32,
                    ]
                })
                .unwrap_or([0.0, 0.0, 1.0, 1.0]);
            let idx = all_instances.len() as u32;
            all_instances.push(SpriteInstance {
                dst_rect: q.dst_rect,
                uv_rect: uv,
                color: [1.0, 1.0, 1.0, q.alpha],
            });
            if let Some((last_k, range)) = runs.last_mut() {
                if *last_k == key && range.end == idx {
                    range.end = idx + 1;
                    continue;
                }
            }
            runs.push((key, idx..(idx + 1)));
        }
    }
}
