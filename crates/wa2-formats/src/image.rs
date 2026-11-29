//! Decoders for Leaf `.tga` (32-bit BGRA, 24-bit BGR, 8-bit paletted, RLE), `.bmp`,
//! `.amp` color-grading LUTs (256 / 768 / 1280 bytes), `.ani` BMP sprite animations,
//! and `.w` PCM sound effect headers.

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

use crate::kcap::decode_cp932_cstr;

#[derive(Debug, Clone)]
pub struct RgbaImage {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

/// Decode a Leaf `.tga` buffer into top-down `RGBA8`.
/// Handles Leaf's two header quirks:
/// - 8-bit uncompressed color-mapped TGA (`data[1] == 1 && data[2] == 1 && data[16] == 8`)
/// - 32-bit TGA with `bpp == 0` (`data[16] == 0 -> 32`, `data[17] == 0 -> 8`)
pub fn decode_tga_rgba(raw: &[u8]) -> Result<RgbaImage> {
    if raw.len() < 18 {
        bail!("TGA buffer too short: {}", raw.len());
    }
    let id_len = raw[0] as usize;
    let color_map_type = raw[1];
    let image_type = raw[2];
    let cm_first = u16::from_le_bytes([raw[3], raw[4]]) as usize;
    let cm_count = u16::from_le_bytes([raw[5], raw[6]]) as usize;
    let cm_depth = (raw[7] / 8) as usize;
    let width = u16::from_le_bytes([raw[12], raw[13]]) as usize;
    let height = u16::from_le_bytes([raw[14], raw[15]]) as usize;
    let bpp = if raw[16] == 0 { 32 } else { raw[16] as usize };
    let desc = if raw[16] == 0 && raw[17] == 0 {
        8
    } else {
        raw[17]
    };

    if width == 0 || height == 0 || width > 16384 || height > 16384 {
        bail!("Invalid TGA dimensions: {width}x{height}");
    }

    // 1) Indexed uncompressed TGA (used by Leaf font/UI atlases)
    if color_map_type == 1 && image_type == 1 && bpp == 8 {
        if cm_depth != 3 && cm_depth != 4 {
            bail!("Unsupported TGA palette depth: {}", raw[7]);
        }
        let pal_start = 18 + id_len;
        let pix_start = pal_start + cm_count * cm_depth;
        let pixels = width * height;
        if pix_start + pixels > raw.len() {
            bail!("Truncated indexed TGA");
        }
        let top_down = (desc & 0x20) != 0;
        let right_to_left = (desc & 0x10) != 0;
        let mut rgba = vec![0u8; pixels * 4];
        for y in 0..height {
            let dy = if top_down { y } else { height - 1 - y };
            for x in 0..width {
                let idx = (raw[pix_start + y * width + x] as usize).saturating_sub(cm_first);
                if idx >= cm_count {
                    bail!("TGA palette index out of bounds");
                }
                let src = pal_start + idx * cm_depth;
                let dx = if right_to_left { width - 1 - x } else { x };
                let dst = (dy * width + dx) * 4;
                rgba[dst] = raw[src + 2];
                rgba[dst + 1] = raw[src + 1];
                rgba[dst + 2] = raw[src];
                rgba[dst + 3] = if cm_depth == 4 { raw[src + 3] } else { 255 };
            }
        }
        return Ok(RgbaImage {
            width: width as u32,
            height: height as u32,
            data: rgba,
        });
    }

    // 2) Patch Leaf's zeroed bpp/alpha descriptor if needed and decode truecolor/RLE TGA
    let mut patched;
    let slice = if raw[16] == 0 || (raw[16] == 32 && raw[17] == 0) {
        patched = raw.to_vec();
        if patched[16] == 0 {
            patched[16] = 32;
        }
        if patched[16] == 32 && patched[17] == 0 {
            patched[17] = 8;
        }
        &patched[..]
    } else {
        raw
    };

    // Fast path for uncompressed 24/32-bit TGA (avoids overhead on 14k+ sprites)
    if color_map_type == 0 && image_type == 2 && (bpp == 32 || bpp == 24) {
        let bytes_pp = bpp / 8;
        let pix_start = 18 + id_len;
        let needed = width * height * bytes_pp;
        if pix_start + needed <= slice.len() {
            let top_down = (desc & 0x20) != 0;
            let right_to_left = (desc & 0x10) != 0;
            let mut rgba = vec![0u8; width * height * 4];
            for y in 0..height {
                let dy = if top_down { y } else { height - 1 - y };
                let src_row = pix_start + y * width * bytes_pp;
                let dst_row = dy * width * 4;
                if !right_to_left {
                    for x in 0..width {
                        let s = src_row + x * bytes_pp;
                        let d = dst_row + x * 4;
                        rgba[d] = slice[s + 2];
                        rgba[d + 1] = slice[s + 1];
                        rgba[d + 2] = slice[s];
                        rgba[d + 3] = if bytes_pp == 4 { slice[s + 3] } else { 255 };
                    }
                } else {
                    for x in 0..width {
                        let s = src_row + x * bytes_pp;
                        let d = dst_row + (width - 1 - x) * 4;
                        rgba[d] = slice[s + 2];
                        rgba[d + 1] = slice[s + 1];
                        rgba[d + 2] = slice[s];
                        rgba[d + 3] = if bytes_pp == 4 { slice[s + 3] } else { 255 };
                    }
                }
            }
            return Ok(RgbaImage {
                width: width as u32,
                height: height as u32,
                data: rgba,
            });
        }
    }

    let dyn_img = image::load_from_memory_with_format(slice, image::ImageFormat::Tga)
        .context("Fallback TGA decode failed")?;
    let rgba8 = dyn_img.to_rgba8();
    Ok(RgbaImage {
        width: rgba8.width(),
        height: rgba8.height(),
        data: rgba8.into_raw(),
    })
}

pub fn decode_bmp_rgba(raw: &[u8]) -> Result<RgbaImage> {
    let dyn_img = image::load_from_memory_with_format(raw, image::ImageFormat::Bmp)
        .context("BMP decode failed")?;
    let rgba8 = dyn_img.to_rgba8();
    Ok(RgbaImage {
        width: rgba8.width(),
        height: rgba8.height(),
        data: rgba8.into_raw(),
    })
}

/// Apply a Leaf `.AMP` color-grading lookup table in-place to an `RGBA8` buffer
/// (or prepare a `256 x 4` RGBA texture for the Metal LUT shader).
pub fn parse_amp_lut_rgba256(amp_bytes: &[u8]) -> Option<[[u8; 4]; 256]> {
    let mut lut = [[0u8; 4]; 256];
    match amp_bytes.len() {
        1280 => {
            for i in 0..256 {
                lut[i] = [
                    amp_bytes[256 + i],
                    amp_bytes[512 + i],
                    amp_bytes[768 + i],
                    255,
                ];
            }
            Some(lut)
        }
        768 => {
            for i in 0..256 {
                lut[i] = [amp_bytes[i], amp_bytes[256 + i], amp_bytes[512 + i], 255];
            }
            Some(lut)
        }
        256 => {
            for i in 0..256 {
                let v = amp_bytes[i];
                lut[i] = [v, v, v, 255];
            }
            Some(lut)
        }
        _ => None,
    }
}

/// Leaf `.ani` sprite sheet animation descriptor (UTF-8 converted).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AniSpec {
    pub atlas_file: String,
    pub regions: Vec<[i16; 4]>,
    /// `(duration_frames, region_idx)`
    pub frames: Vec<(i32, usize)>,
}

pub fn parse_ani(bytes: &[u8]) -> Result<AniSpec> {
    if bytes.len() < 56 {
        bail!("ANI file too short: {}", bytes.len());
    }
    let tex_count =
        i32::from_le_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]).max(0) as usize;
    let frame_count =
        i32::from_le_bytes([bytes[24], bytes[25], bytes[26], bytes[27]]).max(0) as usize;
    let str_start = 56 + tex_count * 64 + frame_count * 8;
    if str_start > bytes.len() {
        bail!("ANI header counts overrun buffer");
    }
    let atlas_file = decode_cp932_cstr(&bytes[str_start..]).to_lowercase();
    let mut regions = Vec::with_capacity(tex_count);
    for i in 0..tex_count {
        let base = 36 + i * 64 + 48;
        let x = i16::from_le_bytes([bytes[base], bytes[base + 1]]);
        let y = i16::from_le_bytes([bytes[base + 2], bytes[base + 3]]);
        let w = i16::from_le_bytes([bytes[base + 4], bytes[base + 5]]);
        let h = i16::from_le_bytes([bytes[base + 6], bytes[base + 7]]);
        regions.push([x, y, w, h]);
    }
    let mut frames = Vec::with_capacity(frame_count);
    for i in 0..frame_count {
        let base = 36 + tex_count * 64 + 12 + i * 8;
        let dur = i32::from_le_bytes([
            bytes[base],
            bytes[base + 1],
            bytes[base + 2],
            bytes[base + 3],
        ]);
        let idx = i16::from_le_bytes([bytes[base + 6], bytes[base + 7]]).max(0) as usize;
        frames.push((dur.max(1), idx));
    }
    Ok(AniSpec {
        atlas_file,
        regions,
        frames,
    })
}

/// Convert a Leaf `.w` 18-byte PCM sound effect into a standard RIFF `.wav` + optional loop byte offset.
pub fn convert_leaf_w_to_wav(src: &[u8]) -> Result<(Vec<u8>, Option<u32>)> {
    if src.starts_with(b"RIFF") {
        return Ok((src.to_vec(), None));
    }
    if src.len() < 0x12 {
        bail!("Leaf .w buffer too short: {}", src.len());
    }
    let channels = u16::from(src[0]);
    let block_align = u16::from(src[1]);
    let sample_rate = u32::from(u16::from_le_bytes([src[2], src[3]]));
    let bits_per_sample = u16::from_le_bytes([src[4], src[5]]);
    let byte_rate = u32::from_le_bytes([src[6], src[7], src[8], src[9]]);
    let pcm_size = u32::from_le_bytes([src[10], src[11], src[12], src[13]]) as usize;
    let loop_pos = u32::from_le_bytes([src[14], src[15], src[16], src[17]]);
    if 0x12 + pcm_size > src.len() {
        bail!("Leaf .w PCM size {pcm_size} overruns buffer {}", src.len());
    }
    let pcm = &src[0x12..0x12 + pcm_size];

    let mut wav = Vec::with_capacity(44 + pcm.len());
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&((36 + pcm.len()) as u32).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&channels.to_le_bytes());
    wav.extend_from_slice(&sample_rate.to_le_bytes());
    wav.extend_from_slice(&byte_rate.to_le_bytes());
    wav.extend_from_slice(&block_align.to_le_bytes());
    wav.extend_from_slice(&bits_per_sample.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
    wav.extend_from_slice(pcm);

    let loop_opt = if loop_pos > 0 { Some(loop_pos) } else { None };
    Ok((wav, loop_opt))
}
