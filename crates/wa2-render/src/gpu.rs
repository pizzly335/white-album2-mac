//! Metal (`wgpu`) uniform types, render pipelines, and texture constructors.

use bytemuck::{Pod, Zeroable};

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
pub(crate) struct StageUniforms {
    pub viewport: [f32; 4],
    pub dst_rect: [f32; 4],
    pub tex_a_uv: [f32; 4],
    pub tex_b_uv: [f32; 4],
    pub stage_a_xform: [f32; 4],
    pub stage_b_xform: [f32; 4],
    pub tex_sizes: [f32; 4],
    pub fb_alpha: [f32; 4],
    pub params: [f32; 4],
}

impl StageUniforms {
    #[inline]
    pub(crate) fn base(
        viewport: [f32; 4],
        dst_rect: [f32; 4],
        fb_alpha: [f32; 4],
        params: [f32; 4],
    ) -> Self {
        Self {
            viewport,
            dst_rect,
            tex_a_uv: [0.0, 0.0, 1.0, 1.0],
            tex_b_uv: [0.0, 0.0, 1.0, 1.0],
            stage_a_xform: [1.0, 1.0, 0.0, 0.0],
            stage_b_xform: [1.0, 1.0, 0.0, 0.0],
            tex_sizes: [1.0, 1.0, 1.0, 1.0],
            fb_alpha,
            params,
        }
    }
}

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
pub(crate) struct ViewportUniform {
    pub scale_offset: [f32; 4],
}

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
pub(crate) struct SpriteInstance {
    pub dst_rect: [f32; 4],
    pub uv_rect: [f32; 4],
    pub color: [f32; 4],
}

pub(crate) struct GpuTex {
    pub tex: wgpu::Texture,
    pub view: wgpu::TextureView,
    pub bind_group: wgpu::BindGroup,
    pub width: u32,
    pub height: u32,
}

pub(crate) fn tex_bgl_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

pub(crate) fn make_stage_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    format: wgpu::TextureFormat,
    blend: wgpu::BlendState,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("wa2_stage_pipe"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: "vs_stage",
            compilation_options: Default::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: "fs_stage",
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(blend),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview: None,
        cache: None,
    })
}

pub(crate) fn make_sprite_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    format: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    let attrs = [
        wgpu::VertexAttribute {
            offset: 0,
            shader_location: 0,
            format: wgpu::VertexFormat::Float32x4,
        },
        wgpu::VertexAttribute {
            offset: 16,
            shader_location: 1,
            format: wgpu::VertexFormat::Float32x4,
        },
        wgpu::VertexAttribute {
            offset: 32,
            shader_location: 2,
            format: wgpu::VertexFormat::Float32x4,
        },
    ];
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("wa2_sprite_pipe"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: "vs_sprite",
            compilation_options: Default::default(),
            buffers: &[wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<SpriteInstance>() as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &attrs,
            }],
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: "fs_sprite",
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview: None,
        cache: None,
    })
}

pub(crate) fn make_sprite_bind_group(
    device: &wgpu::Device,
    sprite_bgl: &wgpu::BindGroupLayout,
    view_buf: &wgpu::Buffer,
    sampler: &wgpu::Sampler,
    view: &wgpu::TextureView,
    label: &str,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(label),
        layout: sprite_bgl,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: view_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(view),
            },
        ],
    })
}

#[expect(
    clippy::too_many_arguments,
    reason = "GPU texture constructor binds device, queue, layout, and pixel dimensions"
)]
pub(crate) fn create_pixel_gpu_tex(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    sprite_bgl: &wgpu::BindGroupLayout,
    view_buf: &wgpu::Buffer,
    sampler: &wgpu::Sampler,
    width: u32,
    height: u32,
    pixels: &[u8],
    format: wgpu::TextureFormat,
    label: &str,
) -> GpuTex {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        wgpu::ImageCopyTexture {
            texture: &tex,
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
    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
    let bind_group = make_sprite_bind_group(device, sprite_bgl, view_buf, sampler, &view, label);
    GpuTex {
        tex,
        view,
        bind_group,
        width,
        height,
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "RGBA GPU texture constructor forwards device, queue, layout, and dimensions"
)]
pub(crate) fn create_rgba_gpu_tex(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    sprite_bgl: &wgpu::BindGroupLayout,
    view_buf: &wgpu::Buffer,
    sampler: &wgpu::Sampler,
    width: u32,
    height: u32,
    rgba: &[u8],
    label: &str,
) -> GpuTex {
    create_pixel_gpu_tex(
        device,
        queue,
        sprite_bgl,
        view_buf,
        sampler,
        width,
        height,
        rgba,
        wgpu::TextureFormat::Rgba8Unorm,
        label,
    )
}

/// Upload a bitmap-font RGBA sheet (`本体80.tga` / `袋影80.tga`) with:
/// 1. White-RGB alpha-edge normalization (`a == 0` -> `[255, 255, 255, 0]`) so straight-alpha
///    hardware linear filtering never bleeds dark `[0, 0, 0, 0]` fringes around white strokes.
/// 2. 3 alpha-weighted `2x2` box-filtered mip levels (`1x`, `1/2x`, `1/4x`) for razor-smooth
///    downscaling at `16px–26px` UI sizes across all window resolutions.
#[expect(
    clippy::too_many_arguments,
    reason = "Mipmapped font texture uploader forwards wgpu handles and dimensions"
)]
pub(crate) fn create_rgba_mip_gpu_tex(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    sprite_bgl: &wgpu::BindGroupLayout,
    view_buf: &wgpu::Buffer,
    sampler: &wgpu::Sampler,
    width: u32,
    height: u32,
    rgba: &[u8],
    label: &str,
) -> GpuTex {
    let mip_levels =
        if width >= 4 && height >= 4 && width.is_multiple_of(4) && height.is_multiple_of(4) {
            3u32
        } else {
            1u32
        };
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: mip_levels,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });

    let mut cur_w = width as usize;
    let mut cur_h = height as usize;
    let mut cur_buf = rgba[..(cur_w * cur_h * 4)].to_vec();
    for px in cur_buf.as_chunks_mut::<4>().0 {
        if px[3] == 0 {
            px[0] = 255;
            px[1] = 255;
            px[2] = 255;
        }
    }

    for level in 0..mip_levels {
        queue.write_texture(
            wgpu::ImageCopyTexture {
                texture: &tex,
                mip_level: level,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &cur_buf,
            wgpu::ImageDataLayout {
                offset: 0,
                bytes_per_row: Some(4 * cur_w as u32),
                rows_per_image: Some(cur_h as u32),
            },
            wgpu::Extent3d {
                width: cur_w as u32,
                height: cur_h as u32,
                depth_or_array_layers: 1,
            },
        );
        if level + 1 < mip_levels {
            let next_w = cur_w / 2;
            let next_h = cur_h / 2;
            let mut next_buf = vec![0u8; next_w * next_h * 4];
            for y in 0..next_h {
                for x in 0..next_w {
                    let i00 = ((y * 2) * cur_w + (x * 2)) * 4;
                    let i10 = i00 + 4;
                    let i01 = i00 + cur_w * 4;
                    let i11 = i01 + 4;
                    let mut sum_a = 0u32;
                    let mut sum_rgb = [0u32; 3];
                    for idx in [i00, i10, i01, i11] {
                        let a = cur_buf[idx + 3] as u32;
                        sum_a += a;
                        sum_rgb[0] += cur_buf[idx] as u32 * a;
                        sum_rgb[1] += cur_buf[idx + 1] as u32 * a;
                        sum_rgb[2] += cur_buf[idx + 2] as u32 * a;
                    }
                    let dst = (y * next_w + x) * 4;
                    if sum_a > 0 {
                        let half = sum_a / 2;
                        next_buf[dst] = ((sum_rgb[0] + half) / sum_a).min(255) as u8;
                        next_buf[dst + 1] = ((sum_rgb[1] + half) / sum_a).min(255) as u8;
                        next_buf[dst + 2] = ((sum_rgb[2] + half) / sum_a).min(255) as u8;
                        next_buf[dst + 3] = ((sum_a + 2) / 4).min(255) as u8;
                    } else {
                        next_buf[dst] = 255;
                        next_buf[dst + 1] = 255;
                        next_buf[dst + 2] = 255;
                        next_buf[dst + 3] = 0;
                    }
                }
            }
            cur_w = next_w;
            cur_h = next_h;
            cur_buf = next_buf;
        }
    }

    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
    let bind_group = make_sprite_bind_group(device, sprite_bgl, view_buf, sampler, &view, label);
    GpuTex {
        tex,
        view,
        bind_group,
        width,
        height,
    }
}

pub(crate) fn create_lut_tex(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    rgba_256: &[u8],
    label: &str,
) -> (wgpu::Texture, wgpu::TextureView) {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: 256,
            height: 1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        wgpu::ImageCopyTexture {
            texture: &tex,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        &rgba_256[..256 * 4],
        wgpu::ImageDataLayout {
            offset: 0,
            bytes_per_row: Some(256 * 4),
            rows_per_image: Some(1),
        },
        wgpu::Extent3d {
            width: 256,
            height: 1,
            depth_or_array_layers: 1,
        },
    );
    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
    (tex, view)
}
