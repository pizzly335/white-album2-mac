//! Authentic `fnt.pak` bitmap font (`本体80.tga` + `袋影80.tga`, `80` cols × `40×40` cells)
//! with macOS Hiragino `fontdue` fallback for crisp small numeric timestamps and rare glyphs.

use std::collections::HashMap;
use wa2_formats::{image::decode_tga_rgba, w2p::W2pVfs};

use crate::{
    font_map::lookup_wa2_glyph,
    gpu::{create_rgba_mip_gpu_tex, make_sprite_bind_group, GpuTex, SpriteInstance},
};

/// Outline colour `WA2.exe` passes for ADV/novel text (`0x4be494` = `D3DCOLOR 0xff212e38`).
const WA2_OUTLINE_RGB: [f32; 3] = [33.0 / 255.0, 46.0 / 255.0, 56.0 / 255.0];

/// Which `fnt.pak` sheet pair a glyph is drawn from.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub(crate) enum Wa2FontFace {
    /// `本体80.tga` + `袋影80.tga`: `40×40` cells, designed for `28px` dialogue text.
    Large = 0,
    /// `14pt本体.tga` + `14pt袋.tga`: `24×24` cells, designed for `14px` ruby (furigana).
    Small = 1,
}

impl Wa2FontFace {
    pub const ALL: [Self; 2] = [Self::Large, Self::Small];

    /// `(glyph sheet, outline sheet, cell px, native text px)`.
    ///
    /// `WA2.exe` blits these sheets 1:1 into its fixed `1280×720` render target
    /// (`D3D.ini`: `mip_map=0`, `RenderTarget=1`, `StrechRect=1`): the ADV text call passes
    /// size `28` with a `40px` cell, and ruby uses size `14` with the `24px` `14pt` cells.
    /// Both sheets keep a `4px` margin before the glyph's em box.
    pub fn sheet(self) -> (&'static str, &'static str, f32, f32) {
        match self {
            Self::Large => ("本体80.tga", "袋影80.tga", 40.0, 28.0),
            Self::Small => ("14pt本体.tga", "14pt袋.tga", 24.0, 14.0),
        }
    }

    /// Every `WA2.exe` text call (ADV, novel, backlog, save/load previews) uses the `本体80`
    /// slot at size `28`; only ruby (size `14`) uses the `14pt` sheet. Smaller labels are the
    /// `28px` glyphs scaled down (bilinear to 2x, then the -1-biased trilinear mip chain).
    pub fn for_size(size: f32) -> Self {
        if size <= 14.5 {
            Self::Small
        } else {
            Self::Large
        }
    }
}

/// Original `WA2.exe` `fnt.pak` bitmap font pair (`本体80.tga`+`袋影80.tga` OR `14pt本体.tga`+`14pt袋.tga`).
pub(crate) struct Wa2BitmapFont {
    pub glyph_tex: GpuTex,
    pub shadow_tex: GpuTex,
    cell_px: f32,
    native_px: f32,
}

/// Margin between a `fnt.pak` cell's top-left corner and the glyph's em box.
const CELL_ORIGIN_PAD: f32 = 4.0;

impl Wa2BitmapFont {
    pub fn try_load(
        vfs: &W2pVfs,
        face: Wa2FontFace,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        sprite_bgl: &wgpu::BindGroupLayout,
        view_buf: &wgpu::Buffer,
        sampler: &wgpu::Sampler,
    ) -> Option<Self> {
        let (glyph_file, shadow_file, cell_px, native_px) = face.sheet();
        let g_raw = vfs.read(glyph_file).ok().flatten()?;
        let s_raw = vfs.read(shadow_file).ok().flatten()?;
        let g_img = decode_tga_rgba(&g_raw).ok()?;
        let s_img = decode_tga_rgba(&s_raw).ok()?;
        let glyph_tex = create_rgba_mip_gpu_tex(
            device,
            queue,
            sprite_bgl,
            view_buf,
            sampler,
            g_img.width,
            g_img.height,
            &g_img.data,
            glyph_file,
        );
        let shadow_tex = create_rgba_mip_gpu_tex(
            device,
            queue,
            sprite_bgl,
            view_buf,
            sampler,
            s_img.width,
            s_img.height,
            &s_img.data,
            shadow_file,
        );
        Some(Self {
            glyph_tex,
            shadow_tex,
            cell_px,
            native_px,
        })
    }

    /// Compute `(shadow_inst, glyph_inst)` from the `80`-column `fnt.pak` cell sheets.
    ///
    /// Both sheets share one cell grid, so the outline and the body are drawn with the
    /// same quad. At the sheet's native size the quad maps one texel to one virtual
    /// pixel and is snapped to the `1280×720` grid, exactly like `WA2.exe`'s blits.
    #[inline]
    pub fn glyph_instances(
        &self,
        ch: char,
        x: f32,
        y: f32,
        size: f32,
        color: [f32; 4],
    ) -> Option<(SpriteInstance, SpriteInstance)> {
        if ch == ' ' || ch == '\u{3000}' || ch.is_control() {
            return None;
        }
        let pos = lookup_wa2_glyph(ch)? as u32;
        let col = (pos % 80) as f32;
        let row = (pos / 80) as f32;

        let scale = size / self.native_px;
        let mut ox = x - CELL_ORIGIN_PAD * scale;
        let mut oy = y - CELL_ORIGIN_PAD * scale;
        if (scale - 1.0).abs() < 1e-3 {
            ox = ox.round();
            oy = oy.round();
        }
        let dim = self.cell_px * scale;
        let uv = |tex: &GpuTex| {
            let (w, h) = (tex.width as f32, tex.height as f32);
            [
                col * self.cell_px / w,
                row * self.cell_px / h,
                self.cell_px / w,
                self.cell_px / h,
            ]
        };
        let shadow = SpriteInstance {
            dst_rect: [ox, oy, dim, dim],
            uv_rect: uv(&self.shadow_tex),
            color: [
                WA2_OUTLINE_RGB[0],
                WA2_OUTLINE_RGB[1],
                WA2_OUTLINE_RGB[2],
                color[3],
            ],
        };
        let glyph = SpriteInstance {
            dst_rect: [ox, oy, dim, dim],
            uv_rect: uv(&self.glyph_tex),
            color,
        };
        Some((shadow, glyph))
    }
}

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
struct GlyphKey {
    ch: char,
    px_tenths: u16,
    serif: bool,
}

#[derive(Clone, Copy)]
pub(crate) struct CachedGlyph {
    pub uv_rect: [f32; 4],
    pub offset_px: [f32; 2],
    pub size_px: [f32; 2],
}

pub(crate) struct RetinaFontAtlas {
    serif_font: Option<fontdue::Font>,
    sans_font: Option<fontdue::Font>,
    atlas_w: u32,
    atlas_h: u32,
    cursor_x: u32,
    cursor_y: u32,
    row_h: u32,
    glyphs: HashMap<GlyphKey, CachedGlyph>,
    pub gpu_tex: GpuTex,
}

impl RetinaFontAtlas {
    pub fn new(
        device: &wgpu::Device,
        sprite_bgl: &wgpu::BindGroupLayout,
        view_buf: &wgpu::Buffer,
        sampler: &wgpu::Sampler,
    ) -> Self {
        let (serif_font, sans_font) = load_macos_japanese_fonts();
        let (atlas_w, atlas_h) = (2048u32, 2048u32);
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("wa2_font_atlas"),
            size: wgpu::Extent3d {
                width: atlas_w,
                height: atlas_h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
        let bind_group = make_sprite_bind_group(
            device,
            sprite_bgl,
            view_buf,
            sampler,
            &view,
            "wa2_font_atlas_bg",
        );
        Self {
            serif_font,
            sans_font,
            atlas_w,
            atlas_h,
            cursor_x: 2,
            cursor_y: 2,
            row_h: 0,
            glyphs: HashMap::with_capacity(1024),
            gpu_tex: GpuTex {
                tex,
                view,
                bind_group,
                width: atlas_w,
                height: atlas_h,
            },
        }
    }

    pub fn get_or_rasterize(
        &mut self,
        queue: &wgpu::Queue,
        ch: char,
        px_size: f32,
        serif: bool,
    ) -> Option<CachedGlyph> {
        if ch.is_control() || ch == ' ' || ch == '\u{3000}' {
            return None;
        }
        let key = GlyphKey {
            ch,
            px_tenths: (px_size.clamp(10.0, 128.0) * 4.0).round() as u16,
            serif,
        };
        if let Some(&g) = self.glyphs.get(&key) {
            return Some(g);
        }

        let font = if serif {
            self.serif_font.as_ref().or(self.sans_font.as_ref())?
        } else {
            self.sans_font.as_ref().or(self.serif_font.as_ref())?
        };
        let raster_px = (key.px_tenths as f32) * 0.25;
        let (metrics, cov) = font.rasterize(ch, raster_px);
        if metrics.width == 0 || metrics.height == 0 {
            return None;
        }

        let pad = 2usize;
        let (gw, gh) = (metrics.width + pad * 2, metrics.height + pad * 2);
        if gw as u32 + 4 >= self.atlas_w || gh as u32 + 4 >= self.atlas_h {
            return None;
        }
        if self.cursor_x + gw as u32 + 2 >= self.atlas_w {
            self.cursor_x = 2;
            self.cursor_y += self.row_h + 2;
            self.row_h = 0;
        }
        if self.cursor_y + gh as u32 + 2 >= self.atlas_h {
            self.cursor_x = 2;
            self.cursor_y = 2;
            self.row_h = 0;
            self.glyphs.clear();
        }

        let mut rgba = vec![0u8; gw * gh * 4];
        for sy in 0..metrics.height {
            for sx in 0..metrics.width {
                let c = cov[sy * metrics.width + sx];
                if c == 0 {
                    continue;
                }
                for oy in -1i32..=1 {
                    for ox in -1i32..=1 {
                        let (dx, dy) = ((sx + pad) as i32 + ox, (sy + pad) as i32 + oy);
                        if dx >= 0 && dy >= 0 && (dx as usize) < gw && (dy as usize) < gh {
                            let idx = (dy as usize * gw + dx as usize) * 4;
                            let oa = ((c as u32 * 180) / 255) as u8;
                            if oa > rgba[idx + 3] {
                                rgba[idx] = 8;
                                rgba[idx + 1] = 10;
                                rgba[idx + 2] = 16;
                                rgba[idx + 3] = oa;
                            }
                        }
                    }
                }
            }
        }
        for sy in 0..metrics.height {
            for sx in 0..metrics.width {
                let c = cov[sy * metrics.width + sx];
                if c == 0 {
                    continue;
                }
                let idx = ((sy + pad) * gw + (sx + pad)) * 4;
                let (fg_a, bg_a) = (c as f32 / 255.0, rgba[idx + 3] as f32 / 255.0);
                let out_a = fg_a + bg_a * (1.0 - fg_a);
                if out_a > 0.001 {
                    for ch_i in 0..3 {
                        let v = (255.0 * fg_a + (rgba[idx + ch_i] as f32) * bg_a * (1.0 - fg_a))
                            / out_a;
                        rgba[idx + ch_i] = v.round().clamp(0.0, 255.0) as u8;
                    }
                    rgba[idx + 3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
                }
            }
        }

        queue.write_texture(
            wgpu::ImageCopyTexture {
                texture: &self.gpu_tex.tex,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: self.cursor_x,
                    y: self.cursor_y,
                    z: 0,
                },
                aspect: wgpu::TextureAspect::All,
            },
            &rgba,
            wgpu::ImageDataLayout {
                offset: 0,
                bytes_per_row: Some(4 * gw as u32),
                rows_per_image: Some(gh as u32),
            },
            wgpu::Extent3d {
                width: gw as u32,
                height: gh as u32,
                depth_or_array_layers: 1,
            },
        );

        let entry = CachedGlyph {
            uv_rect: [
                self.cursor_x as f32 / self.atlas_w as f32,
                self.cursor_y as f32 / self.atlas_h as f32,
                gw as f32 / self.atlas_w as f32,
                gh as f32 / self.atlas_h as f32,
            ],
            offset_px: [
                (metrics.xmin - pad as i32) as f32,
                raster_px * 0.86 - (metrics.height as i32 + metrics.ymin + pad as i32) as f32,
            ],
            size_px: [gw as f32, gh as f32],
        };
        self.cursor_x += gw as u32 + 2;
        self.row_h = self.row_h.max(gh as u32);
        self.glyphs.insert(key, entry);
        Some(entry)
    }
}

fn load_macos_japanese_fonts() -> (Option<fontdue::Font>, Option<fontdue::Font>) {
    let (mut serif_bytes, mut sans_bytes) = (None, None);
    for dir in [
        "/System/Library/Fonts",
        "/System/Library/Fonts/Supplemental",
    ] {
        let Ok(rd) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let fname = entry.file_name().to_string_lossy().to_string();
            if serif_bytes.is_none() && fname.contains("明朝") && fname.ends_with(".ttc") {
                serif_bytes = std::fs::read(entry.path()).ok();
            }
            if sans_bytes.is_none()
                && (fname.contains("W4.ttc") || fname.contains("W3.ttc"))
                && (fname.contains("角") || fname.contains("丸"))
            {
                sans_bytes = std::fs::read(entry.path()).ok();
            }
        }
    }
    let parse = |opt: Option<Vec<u8>>| {
        fontdue::Font::from_bytes(
            opt?,
            fontdue::FontSettings {
                collection_index: 0,
                scale: 40.0,
                ..Default::default()
            },
        )
        .ok()
    };
    (parse(serif_bytes), parse(sans_bytes))
}
