//! `wa2-packer`: Clean-room BYOA ("Bring Your Own Assets") builder for macOS.
//!
//! Supports two workflows:
//! 1. **Single-CD/DVD-drive workflow (`--disc <MOUNT_DIR>`)**: Run once per physical disc
//!    (Disc 1, Disc 2, and optional Disc 3 Special Contents) in any order. Each run stages
//!    `disc*Data*.LAC` archives into `<out>/.disc_staging/` and automatically builds the final
//!    UTF-8 `.w2p` packs, H.264/AAC `.mp4` movies, `engine_tables*.json`, icons,
//!    `WHITE ALBUM 2.app`, and (when Disc 3 is staged) `WHITE ALBUM 2 Special Contents.app`.
//! 2. **Installed Windows directory workflow (`--win-dir <DIR>`)**: Packs an existing Windows
//!    installation (`--win-dir` + optional `--sp-dir` / `--disc3` / `--saves` / `--saves-sc`).

use anyhow::{bail, Context, Result};
use image::{imageops::FilterType, ImageFormat};
use rayon::prelude::*;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use wa2_formats::{
    image::{convert_leaf_w_to_wav, parse_ani},
    kcap::{read_kcap_entry_decoded, read_kcap_entry_raw, read_kcap_index},
    lac::{extract_lac_installer, read_lac_audio_index},
    script::{decode_script_txt_to_utf8, parse_bnr_entry_points, parse_global_vrb},
    tables::extract_pe_engine_tables,
    w2p::{W2pCompression, W2pWriter},
};

const REQUIRED_BASE_PAKS: &[&str] = &[
    "wa2.exe",
    "script.pak",
    "bak.pak",
    "char.pak",
    "grp.pak",
    "fnt.pak",
    "bgm.pak",
    "se.pak",
    "voice.pak",
];

fn is_dev_junk(name: &str) -> bool {
    name.ends_with(".scc")
        || name.ends_with(".db")
        || name.ends_with(".psh")
        || name.ends_with(".old")
        || name.ends_with("old.tga")
        || name.ends_with(".map")
}

#[inline]
fn le_u16(b: &[u8], off: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(off..off + 2)?.try_into().ok()?))
}

#[inline]
fn le_u32(b: &[u8], off: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(off..off + 4)?.try_into().ok()?))
}

fn pack_script_paks(pak_paths: &[PathBuf], dst_w2p: &Path) -> Result<usize> {
    let mut writer = W2pWriter::create(dst_w2p)?;
    let mut script_count = 0usize;

    for pak_path in pak_paths.iter().filter(|p| p.exists()) {
        println!("  [script] indexing {pak_path:?}");
        let entries = read_kcap_index(pak_path)?;
        let mut f = File::open(pak_path)?;

        for entry in &entries {
            if entry.is_folder() || entry.length == 0 || is_dev_junk(&entry.name) {
                continue;
            }
            if entry.name.ends_with(".bnr") {
                let decoded = read_kcap_entry_decoded(&mut f, entry)
                    .with_context(|| format!("Failed decoding {} in {pak_path:?}", entry.name))?;
                let _ = parse_bnr_entry_points(&decoded)
                    .with_context(|| format!("Bad .bnr header in {}", entry.name))?;
                writer.add_entry(
                    entry.name.clone(),
                    &decoded,
                    decoded.len() as u64,
                    W2pCompression::Raw,
                    None,
                )?;
                script_count += 1;
            } else if entry.name.ends_with(".txt") {
                let decoded = read_kcap_entry_decoded(&mut f, entry)?;
                let utf8_strings = decode_script_txt_to_utf8(&decoded);
                let json_bytes = serde_json::to_vec(&utf8_strings)?;
                writer.add_entry(
                    format!("{}.json", entry.name),
                    &json_bytes,
                    json_bytes.len() as u64,
                    W2pCompression::Raw,
                    None,
                )?;
            } else if entry.name == "global.vrb" {
                let decoded = read_kcap_entry_decoded(&mut f, entry)?;
                let defs = parse_global_vrb(&decoded);
                let json_bytes = serde_json::to_vec_pretty(&defs)?;
                writer.add_entry(
                    "global.vrb.json".to_string(),
                    &json_bytes,
                    json_bytes.len() as u64,
                    W2pCompression::Raw,
                    None,
                )?;
            }
        }
    }

    let total = writer.finish()?;
    println!("  -> wrote {dst_w2p:?} ({total} entries, {script_count} .bnr scripts)");
    Ok(total)
}

fn pack_gfx_paks(pak_paths: &[PathBuf], dst_w2p: &Path) -> Result<usize> {
    let mut writer = W2pWriter::create(dst_w2p)?;
    for pak_path in pak_paths.iter().filter(|p| p.exists()) {
        println!("  [gfx] packing {pak_path:?}");
        let entries = read_kcap_index(pak_path)?;
        let mut f = File::open(pak_path)?;

        for entry in &entries {
            if entry.is_folder() || entry.length == 0 || is_dev_junk(&entry.name) {
                continue;
            }
            if entry.name.ends_with(".ani") {
                let decoded = read_kcap_entry_decoded(&mut f, entry)?;
                if let Ok(ani_spec) = parse_ani(&decoded) {
                    let json = serde_json::to_vec(&ani_spec)?;
                    writer.add_entry(
                        format!("{}.json", entry.name),
                        &json,
                        json.len() as u64,
                        W2pCompression::Raw,
                        None,
                    )?;
                }
            } else {
                let raw = read_kcap_entry_raw(&mut f, entry)?;
                if let Some(orig_len) = entry.is_compressed().then(|| le_u32(&raw, 4)).flatten() {
                    writer.add_entry(
                        entry.name.clone(),
                        &raw,
                        orig_len as u64,
                        W2pCompression::LeafLzss,
                        None,
                    )?;
                } else {
                    writer.add_entry(
                        entry.name.clone(),
                        &raw,
                        raw.len() as u64,
                        W2pCompression::Raw,
                        None,
                    )?;
                }
            }
        }
    }
    let total = writer.finish()?;
    println!("  -> wrote {dst_w2p:?} ({total} entries)");
    Ok(total)
}

fn add_audio_payload(writer: &mut W2pWriter, name: &str, bytes: &[u8]) -> Result<()> {
    if is_dev_junk(name) {
        return Ok(());
    }
    if let Some(stem) = name.strip_suffix(".w") {
        let (wav, loop_pos) = convert_leaf_w_to_wav(bytes)?;
        writer.add_entry(
            format!("{stem}.wav"),
            &wav,
            wav.len() as u64,
            W2pCompression::Raw,
            loop_pos,
        )
    } else {
        writer.add_entry(
            name.to_string(),
            bytes,
            bytes.len() as u64,
            W2pCompression::Raw,
            None,
        )
    }
}

fn pack_audio_paks(pak_paths: &[PathBuf], dst_w2p: &Path) -> Result<usize> {
    let mut writer = W2pWriter::create(dst_w2p)?;
    let mut scratch = Vec::new();

    for pak_path in pak_paths.iter().filter(|p| p.exists()) {
        let mut f = File::open(pak_path)?;
        let mut magic = [0u8; 4];
        f.read_exact(&mut magic)?;

        if &magic == b"LAC\0" {
            println!("  [audio/LAC] packing {pak_path:?}");
            for entry in &read_lac_audio_index(pak_path)? {
                scratch.resize(entry.size as usize, 0);
                f.seek(SeekFrom::Start(entry.offset))?;
                f.read_exact(&mut scratch)?;
                add_audio_payload(&mut writer, &entry.name, &scratch)?;
            }
        } else if &magic == b"KCAP" {
            println!("  [audio/KCAP] packing {pak_path:?}");
            for entry in &read_kcap_index(pak_path)? {
                if !entry.is_folder() && entry.length > 0 {
                    let decoded = read_kcap_entry_decoded(&mut f, entry)?;
                    add_audio_payload(&mut writer, &entry.name, &decoded)?;
                }
            }
        }
    }

    let total = writer.finish()?;
    println!("  -> wrote {dst_w2p:?} ({total} entries)");
    Ok(total)
}

fn transcode_movie(pak_path: &Path, dst_mp4: &Path) -> Result<()> {
    if dst_mp4.exists() && dst_mp4.metadata()?.len() > 1024 {
        return Ok(());
    }
    let mut f = File::open(pak_path)?;
    let scan_len = (f.metadata()?.len() as usize).min(1024 * 1024);
    let mut head = vec![0u8; scan_len];
    f.read_exact(&mut head)?;
    let asf_guid = [0x30u8, 0x26, 0xB2, 0x75, 0x8E, 0x66, 0xCF, 0x11];
    let asf_off = head.windows(8).position(|w| w == asf_guid).unwrap_or(0);

    let tmp_asf = if asf_off > 0 {
        let p = dst_mp4.with_extension("tmp.asf");
        f.seek(SeekFrom::Start(asf_off as u64))?;
        let mut out = File::create(&p)?;
        std::io::copy(&mut f, &mut out)?;
        Some(p)
    } else {
        None
    };
    let input = tmp_asf.as_deref().unwrap_or(pak_path);
    let ffmpeg = if Path::new("/opt/homebrew/bin/ffmpeg").exists() {
        "/opt/homebrew/bin/ffmpeg"
    } else {
        "ffmpeg"
    };

    let run_ffmpeg = |vcodec_args: &[&str]| -> bool {
        let mut cmd = Command::new(ffmpeg);
        cmd.args(["-y", "-v", "error", "-i"]).arg(input);
        cmd.args(vcodec_args);
        cmd.args([
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-b:a",
            "192k",
            "-movflags",
            "+faststart",
        ])
        .arg(dst_mp4);
        cmd.status().map(|s| s.success()).unwrap_or(false)
    };

    let ok = run_ffmpeg(&["-c:v", "h264_videotoolbox", "-q:v", "72"])
        || run_ffmpeg(&["-c:v", "libx264", "-preset", "veryfast", "-crf", "19"]);
    if let Some(tmp) = tmp_asf {
        let _ = fs::remove_file(tmp);
    }
    if !ok {
        bail!("ffmpeg transcode failed for {pak_path:?}");
    }
    Ok(())
}

fn extract_largest_ico_rgba(ico: &[u8]) -> Result<image::RgbaImage> {
    if ico.len() >= 6 && le_u16(ico, 0) == Some(0) && le_u16(ico, 2) == Some(1) {
        let count = usize::from(le_u16(ico, 4).unwrap_or(0));
        let mut best: Option<image::RgbaImage> = None;
        for idx in 0..count {
            let entry_off = 6 + idx * 16;
            let (Some(sz), Some(off)) = (le_u32(ico, entry_off + 8), le_u32(ico, entry_off + 12))
            else {
                continue;
            };
            let (sz, off) = (sz as usize, off as usize);
            let Some(blob) = ico.get(off..off.saturating_add(sz)) else {
                continue;
            };
            let decoded = if blob.starts_with(b"\x89PNG") {
                image::load_from_memory_with_format(blob, ImageFormat::Png)
                    .ok()
                    .map(|d| d.to_rgba8())
            } else {
                None
            };
            if let Some(img) = decoded {
                let area = img.width() * img.height();
                if best.as_ref().is_none_or(|b| area > b.width() * b.height()) {
                    best = Some(img);
                }
            }
        }
        if let Some(img) = best {
            return Ok(img);
        }
    }
    Ok(image::load_from_memory_with_format(ico, ImageFormat::Ico)
        .context("Failed decoding .ico file")?
        .to_rgba8())
}

/// Extract the highest-resolution icon from a Windows PE executable (`.rsrc` `RT_ICON`) or `.ico`
/// file and compile a native macOS `.icns`.
fn extract_pe_icon_to_icns(exe_path: &Path, dst_icns: &Path) -> Result<()> {
    let pe = fs::read(exe_path)?;
    if exe_path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("ico"))
    {
        let src_img = extract_largest_ico_rgba(&pe)?;
        return build_icns_from_rgba(&src_img, dst_icns);
    }
    if pe.len() < 0x100 || pe.get(0..2) != Some(b"MZ") {
        bail!("Not a valid PE executable: {exe_path:?}");
    }
    let pe_off = le_u32(&pe, 0x3C).context("Missing PE offset")? as usize;
    let num_sec = le_u16(&pe, pe_off + 6).context("Missing PE section count")? as usize;
    let opt_sz = le_u16(&pe, pe_off + 20).context("Missing PE optional header size")? as usize;
    let mut rsrc_sec = None;
    for i in 0..num_sec {
        let s = pe_off + 24 + opt_sz + i * 40;
        if pe.get(s..s + 5) == Some(b".rsrc") {
            let rva = le_u32(&pe, s + 12).context("Missing .rsrc RVA")? as usize;
            let rsz = le_u32(&pe, s + 16).context("Missing .rsrc size")? as usize;
            let roff = le_u32(&pe, s + 20).context("Missing .rsrc offset")? as usize;
            rsrc_sec = Some((rva, roff, rsz));
            break;
        }
    }
    let (rsrc_rva, rsrc_off, rsrc_sz) = rsrc_sec.context("No .rsrc section in WA2.exe")?;
    let rsrc = &pe[rsrc_off..(rsrc_off + rsrc_sz).min(pe.len())];

    let read_entries = |dir_off: usize| -> Vec<(u32, u32)> {
        let (Some(named), Some(ids)) = (le_u16(rsrc, dir_off + 12), le_u16(rsrc, dir_off + 14))
        else {
            return Vec::new();
        };
        (0..usize::from(named) + usize::from(ids))
            .filter_map(|i| {
                let e = dir_off + 16 + i * 8;
                Some((le_u32(rsrc, e)?, le_u32(rsrc, e + 4)?))
            })
            .collect()
    };

    let mut best_rgba: Option<image::RgbaImage> = None;
    for (type_id, l1_off) in read_entries(0) {
        if type_id != 3 || (l1_off & 0x8000_0000) == 0 {
            continue;
        }
        for (_, l2_off) in read_entries((l1_off & 0x7FFF_FFFF) as usize) {
            if (l2_off & 0x8000_0000) == 0 {
                continue;
            }
            for (_, data_entry_off) in read_entries((l2_off & 0x7FFF_FFFF) as usize) {
                let de = data_entry_off as usize;
                let (Some(data_rva), Some(data_sz)) = (le_u32(rsrc, de), le_u32(rsrc, de + 4))
                else {
                    continue;
                };
                let (data_rva, data_sz) = (data_rva as usize, data_sz as usize);
                let Some(rel) = data_rva.checked_sub(rsrc_rva) else {
                    continue;
                };
                if rel + data_sz > rsrc.len() || data_sz < 40 {
                    continue;
                }
                let blob = &rsrc[rel..rel + data_sz];
                let candidate = if blob.starts_with(b"\x89PNG") {
                    image::load_from_memory_with_format(blob, ImageFormat::Png)
                        .ok()
                        .map(|d| d.to_rgba8())
                } else if let (Some(w), Some(h2)) = (le_u32(blob, 4), le_u32(blob, 8)) {
                    let h = h2 / 2;
                    let mut ico = Vec::with_capacity(22 + blob.len());
                    ico.extend_from_slice(&[0, 0, 1, 0, 1, 0]);
                    ico.push(if w >= 256 { 0 } else { w as u8 });
                    ico.push(if h >= 256 { 0 } else { h as u8 });
                    ico.extend_from_slice(&[0, 0, 1, 0, 32, 0]);
                    ico.extend_from_slice(&(blob.len() as u32).to_le_bytes());
                    ico.extend_from_slice(&22u32.to_le_bytes());
                    ico.extend_from_slice(blob);
                    image::load_from_memory_with_format(&ico, ImageFormat::Ico)
                        .ok()
                        .map(|d| d.to_rgba8())
                } else {
                    None
                };
                if let Some(img) = candidate {
                    let area = img.width() * img.height();
                    if best_rgba
                        .as_ref()
                        .is_none_or(|b| area > b.width() * b.height())
                    {
                        best_rgba = Some(img);
                    }
                }
            }
        }
    }

    let src_img = best_rgba.context("No decodable RT_ICON found in PE executable")?;
    build_icns_from_rgba(&src_img, dst_icns)
}

fn encode_icns_argb_rle(img: &image::RgbaImage) -> Vec<u8> {
    let px_count = (img.width() * img.height()) as usize;
    let raw = img.as_raw();
    let mut out = Vec::with_capacity(4 + px_count * 4);
    out.extend_from_slice(b"ARGB");
    // Planar order required by `ic04` (`16x16`) and `ic05` (`32x32`): A, R, G, B.
    for chan in [3usize, 0, 1, 2] {
        let plane: Vec<u8> = (0..px_count).map(|i| raw[i * 4 + chan]).collect();
        let mut i = 0;
        while i < plane.len() {
            let b = plane[i];
            let mut run = 1usize;
            while i + run < plane.len() && plane[i + run] == b && run < 130 {
                run += 1;
            }
            if run >= 3 {
                out.push((0x80 + run - 3) as u8);
                out.push(b);
                i += run;
            } else {
                let start = i;
                while i < plane.len() && (i - start) < 128 {
                    if i + 2 < plane.len() && plane[i] == plane[i + 1] && plane[i] == plane[i + 2] {
                        break;
                    }
                    i += 1;
                }
                let lit_len = i - start;
                out.push((lit_len - 1) as u8);
                out.extend_from_slice(&plane[start..i]);
            }
        }
    }
    out
}

fn build_icns_from_rgba(src_img: &image::RgbaImage, dst_icns: &Path) -> Result<()> {
    let mut chunks: Vec<([u8; 4], Vec<u8>)> = Vec::with_capacity(10);
    // 1x 16x16 (`ic04`) and 1x 32x32 (`ic05`) use Apple's planar `ARGB` RLE format
    // (putting PNG data into `icp4`/`icp5` corrupts Finder list/column view icons!).
    for (ostype, px) in [(*b"ic04", 16u32), (*b"ic05", 32)] {
        let resized = image::imageops::resize(src_img, px, px, FilterType::Lanczos3);
        chunks.push((ostype, encode_icns_argb_rle(&resized)));
    }
    // Modern PNG-backed representations matching `/usr/bin/iconutil` output:
    for (ostype, px) in [
        (*b"ic11", 32u32), // 16x16@2x
        (*b"ic12", 64),    // 32x32@2x
        (*b"ic07", 128),   // 128x128
        (*b"ic13", 256),   // 128x128@2x
        (*b"ic08", 256),   // 256x256
        (*b"ic14", 512),   // 256x256@2x
        (*b"ic09", 512),   // 512x512
        (*b"ic10", 1024),  // 512x512@2x
    ] {
        let resized = image::imageops::resize(src_img, px, px, FilterType::Lanczos3);
        let mut png_buf = std::io::Cursor::new(Vec::new());
        resized.write_to(&mut png_buf, ImageFormat::Png)?;
        chunks.push((ostype, png_buf.into_inner()));
    }
    let total_len: u32 = 8 + chunks.iter().map(|(_, b)| 8 + b.len() as u32).sum::<u32>();
    if let Some(parent) = dst_icns.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut out = Vec::with_capacity(total_len as usize);
    out.extend_from_slice(b"icns");
    out.extend_from_slice(&total_len.to_be_bytes());
    for (ostype, payload) in &chunks {
        out.extend_from_slice(ostype);
        out.extend_from_slice(&(8 + payload.len() as u32).to_be_bytes());
        out.extend_from_slice(payload);
    }
    fs::write(dst_icns, out)?;
    Ok(())
}

fn write_engine_tables(exe_path: &Path, out_path: &Path) -> Result<()> {
    let pe = fs::read(exe_path).with_context(|| format!("Failed reading {exe_path:?}"))?;
    let tables = extract_pe_engine_tables(&pe)?;
    let dst = if out_path.extension().is_some_and(|e| e == "json") {
        out_path.to_path_buf()
    } else {
        let is_sc = exe_path
            .file_name()
            .is_some_and(|n| n.to_string_lossy().to_ascii_lowercase().contains("special"));
        out_path.join(if is_sc {
            "engine_tables_sc.json"
        } else {
            "engine_tables.json"
        })
    };
    tables.save(&dst)?;
    println!(
        "  [tables] wrote {dst:?} ({} scripts, {} CG cells, {} BGM slots, {} scenes)",
        tables.script_list.len(),
        tables.cg_slots.len(),
        tables.bgm_slot_ids.len(),
        tables.scene_replay_slots.len()
    );
    Ok(())
}

fn find_special_exe(sc_dir: &Path) -> Option<PathBuf> {
    for candidate in ["wa2_special.exe", "wa2.exe"] {
        if let Some(p) = find_case_insensitive(sc_dir, candidate) {
            return Some(p);
        }
    }
    None
}

fn find_special_icon_source(sc_dir: &Path) -> Option<PathBuf> {
    for candidate in ["game.ico", "game_sc.ico", "wa2_special.exe", "wa2.exe"] {
        if let Some(p) = find_case_insensitive(sc_dir, candidate) {
            return Some(p);
        }
    }
    None
}

fn assemble_macos_app_bundle(
    bundle_root: &Path,
    bundle_dir_name: &str,
    display_name: &str,
    bundle_id: &str,
    icon_stem: &str,
    icon_src: Option<&Path>,
) -> Result<()> {
    let app_dir = bundle_root.join(bundle_dir_name);
    let contents = app_dir.join("Contents");
    let macos_dir = contents.join("MacOS");
    let res_dir = contents.join("Resources");
    fs::create_dir_all(&macos_dir)?;
    fs::create_dir_all(&res_dir)?;

    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>ja</string>
    <key>CFBundleDisplayName</key>
    <string>{display_name}</string>
    <key>CFBundleExecutable</key>
    <string>white-album-2</string>
    <key>CFBundleIconFile</key>
    <string>{icon_stem}</string>
    <key>CFBundleIdentifier</key>
    <string>{bundle_id}</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleName</key>
    <string>{display_name}</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>1.0.2</string>
    <key>CFBundleVersion</key>
    <string>3</string>
    <key>LSMinimumSystemVersion</key>
    <string>13.0</string>
    <key>NSHighResolutionCapable</key>
    <true/>
</dict>
</plist>
"#
    );
    let mut pf = File::create(contents.join("Info.plist"))?;
    pf.write_all(plist.as_bytes())?;

    let icns_path = res_dir.join(format!("{icon_stem}.icns"));
    if !icns_path.exists() {
        if let Some(src) = icon_src {
            if let Err(e) = extract_pe_icon_to_icns(src, &icns_path) {
                eprintln!("  [icon] note: could not build {icon_stem}.icns ({e})");
            } else {
                println!("  [icon] extracted {icon_stem}.icns from {src:?}");
            }
        }
    }

    let sibling_bin = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("white-album-2")))
        .filter(|p| p.exists());
    let release_bin = sibling_bin.unwrap_or_else(|| PathBuf::from("target/release/white-album-2"));
    if release_bin.exists() {
        let dst_bin = macos_dir.join("white-album-2");
        fs::copy(&release_bin, &dst_bin)?;
        let _ = Command::new("/usr/bin/strip")
            .arg("-x")
            .arg(&dst_bin)
            .status();
        let _ = Command::new("dot_clean").arg("-m").arg(&app_dir).status();
        let _ = Command::new("codesign")
            .args(["--force", "-s", "-"])
            .arg(&app_dir)
            .status();
        println!("  [bundle] installed & ad-hoc signed {app_dir:?}");
    }
    Ok(())
}

fn find_case_insensitive(dir: &Path, target_lower: &str) -> Option<PathBuf> {
    fs::read_dir(dir).ok()?.flatten().find_map(|e| {
        (e.file_name().to_string_lossy().to_lowercase() == target_lower).then(|| e.path())
    })
}

fn find_install_root(staging_dir: &Path) -> Option<PathBuf> {
    if find_case_insensitive(staging_dir, "script.pak").is_some() {
        return Some(staging_dir.to_path_buf());
    }
    fs::read_dir(staging_dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|p| p.is_dir() && find_case_insensitive(p, "script.pak").is_some())
}

fn missing_base_paks(main_dir: &Path) -> Vec<&'static str> {
    let mut missing: Vec<&'static str> = REQUIRED_BASE_PAKS
        .iter()
        .copied()
        .filter(|name| find_case_insensitive(main_dir, name).is_none())
        .collect();
    let ic_ok = find_case_insensitive(main_dir, "ic")
        .is_some_and(|ic| find_case_insensitive(&ic, "script.pak").is_some());
    if !ic_ok {
        missing.push("IC/script.pak");
    }
    missing
}

fn extract_disc_lacs(disc_dir: &Path, dst_dir: &Path) -> Result<usize> {
    fs::create_dir_all(dst_dir)?;
    let mut lacs: Vec<PathBuf> = fs::read_dir(disc_dir)
        .with_context(|| format!("Failed reading disc directory {disc_dir:?}"))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let fname = p
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_lowercase();
            fname.starts_with("disc")
                && fname.ends_with(".lac")
                && p.metadata().is_ok_and(|m| m.len() > 16)
        })
        .collect();
    lacs.sort();
    if lacs.is_empty() {
        bail!("No disc*Data*.LAC installer archives found on {disc_dir:?}");
    }
    let mut total_files = 0usize;
    for lac in &lacs {
        println!("  [disc] extracting {lac:?} -> {dst_dir:?}");
        let files = extract_lac_installer(lac, dst_dir)?;
        println!("    -> extracted {} files", files.len());
        total_files += files.len();
    }
    Ok(total_files)
}

fn is_special_contents_disc(disc_dir: &Path) -> bool {
    if let Some(inf) = find_case_insensitive(disc_dir, "install.inf") {
        if let Ok(bytes) = fs::read(inf) {
            let head = String::from_utf8_lossy(&bytes[..bytes.len().min(96)]).to_lowercase();
            if head.contains("special") {
                return true;
            }
        }
    }
    false
}

fn collect_paks(dir: &Path, names: &[&str]) -> Vec<PathBuf> {
    names
        .iter()
        .filter_map(|n| find_case_insensitive(dir, n))
        .collect()
}

fn copy_windows_saves(src_dir: &Path, dst_dir: &Path) -> Result<()> {
    fs::create_dir_all(dst_dir)?;
    if let Ok(rd) = fs::read_dir(src_dir) {
        for e in rd.flatten() {
            let fname = e.file_name();
            let s = fname.to_string_lossy();
            if s.ends_with(".sav") || s.eq_ignore_ascii_case("SYSTEM.ini") {
                let _ = fs::copy(e.path(), dst_dir.join(&fname));
            }
        }
    }
    Ok(())
}

fn print_usage() {
    eprintln!(
        "Usage:\n\
         \n  1) Directly from physical DVDs / mounted ISOs (single optical drive — run once per disc):\n\
              wa2-packer --disc <DISC_MOUNT_DIR> [--out <OUT_BUNDLE_DIR>] [--saves <SAVES_DIR>] [--saves-sc <SC_SAVES_DIR>]\n\
         \n  2) From an already-installed Windows folder:\n\
              wa2-packer --win-dir <WINDOWS_WA2_DIR> [--sp-dir <SPECIAL_DIR> | --disc3 <DISC3_DIR>] [--saves <SAVES_DIR>] [--saves-sc <SC_SAVES_DIR>] [--out <OUT_BUNDLE_DIR>]\n\
         \n  3) Standalone PE table / icon helpers:\n\
              wa2-packer --extract-tables <EXE_PATH> <OUT_DATA_DIR_OR_JSON>\n\
              wa2-packer --extract-icon <EXE_OR_ICO_PATH> <DST_ICNS>"
    );
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args.iter().any(|a| a == "-h" || a == "--help") {
        print_usage();
        if args.is_empty() {
            bail!("No input arguments supplied");
        }
        return Ok(());
    }

    if args.len() == 3 && args[0] == "--extract-tables" {
        return write_engine_tables(Path::new(&args[1]), Path::new(&args[2]));
    }
    if args.len() == 3 && args[0] == "--extract-icon" {
        return extract_pe_icon_to_icns(Path::new(&args[1]), Path::new(&args[2]));
    }

    let mut win_dir_arg: Option<PathBuf> = None;
    let mut sp_dir_arg: Option<PathBuf> = None;
    let mut disc_arg: Option<PathBuf> = None;
    let mut disc3_arg: Option<PathBuf> = None;
    let mut saves_src_dir: Option<PathBuf> = None;
    let mut saves_sc_src_dir: Option<PathBuf> = None;
    let mut bundle_root = PathBuf::from("dist/WHITE ALBUM 2");
    let mut keep_staging = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--win-dir" if i + 1 < args.len() => {
                win_dir_arg = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--sp-dir" if i + 1 < args.len() => {
                sp_dir_arg = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--disc" if i + 1 < args.len() => {
                disc_arg = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--disc3" if i + 1 < args.len() => {
                disc3_arg = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--saves" if i + 1 < args.len() => {
                saves_src_dir = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--saves-sc" if i + 1 < args.len() => {
                saves_sc_src_dir = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--out" if i + 1 < args.len() => {
                bundle_root = PathBuf::from(&args[i + 1]);
                i += 2;
            }
            "--keep-staging" => {
                keep_staging = true;
                i += 1;
            }
            other => bail!("Unknown or incomplete argument: {other}"),
        }
    }

    let t0 = Instant::now();
    let bundle_parent = bundle_root;
    let main_data_dir = bundle_parent
        .join("WHITE ALBUM 2.app")
        .join("Contents/Resources/Data");
    let sc_data_dir = bundle_parent
        .join("WHITE ALBUM 2 Special Contents.app")
        .join("Contents/Resources/Data");
    let movies_dir = main_data_dir.join("movies");
    fs::create_dir_all(&movies_dir)?;

    let app_support_saves = |sub: &str, portable: &str| -> PathBuf {
        std::env::var("HOME")
            .map(|h| PathBuf::from(h).join(sub))
            .ok()
            .filter(|p| fs::create_dir_all(p).is_ok())
            .unwrap_or_else(|| bundle_parent.join(portable))
    };

    let staging_root = bundle_parent.join(".disc_staging");
    let staging_main = staging_root.join("main");
    let staging_sc = staging_root.join("sc");

    // Handle incremental single-drive `--disc <MOUNT_DIR>` staging
    if let Some(disc_dir) = &disc_arg {
        if !disc_dir.exists() {
            bail!("Disc path does not exist: {disc_dir:?}");
        }
        if is_special_contents_disc(disc_dir) {
            println!("=== Staging Special Contents Disc from {disc_dir:?} ===");
            extract_disc_lacs(disc_dir, &staging_sc)?;
        } else {
            println!("=== Staging Base Game Disc from {disc_dir:?} ===");
            extract_disc_lacs(disc_dir, &staging_main)?;
        }
    }

    // Resolve `main_dir` either from `--win-dir` or from `.disc_staging/main`
    let resolved_main = if let Some(wd) = win_dir_arg {
        if !wd.exists() {
            bail!("Windows WA2 directory does not exist: {wd:?}");
        }
        Some(wd)
    } else {
        find_install_root(&staging_main)
    };

    // Resolve Special Contents directory (`--sp-dir`, `--disc3`, or `.disc_staging/sc`)
    let sc_tmp = bundle_parent.join(".sc_tmp");
    let resolved_sc = if let Some(sp) = sp_dir_arg {
        Some(sp)
    } else if let Some(d3) = &disc3_arg {
        if find_case_insensitive(d3, "disc1data.lac").is_some() {
            println!("=== Extracting Disc 3 Special Contents from {d3:?} ===");
            extract_disc_lacs(d3, &sc_tmp)?;
            find_install_root(&sc_tmp)
        } else {
            find_install_root(d3)
        }
    } else {
        find_install_root(&staging_sc)
    };

    // Check if base-game staging is still waiting for the second base disc
    let Some(main_dir) = resolved_main else {
        println!(
            "=== Disc staged! Base game archives are not staged yet. Insert Disc 1 (or Disc 2) and re-run `--disc`. ==="
        );
        return Ok(());
    };
    let missing = missing_base_paks(&main_dir);
    if !missing.is_empty() {
        if disc_arg.is_some() {
            println!(
                "=== Disc staged! Waiting for remaining base-game disc (still missing: {}). ===\n\
                 Eject the current disc, insert the next disc, and run the same `--disc` command again.",
                missing.join(", ")
            );
            return Ok(());
        }
        bail!(
            "Incomplete Windows WA2 directory {main_dir:?} (missing: {})",
            missing.join(", ")
        );
    }

    // Pack Scripts directly into each `.app/Contents/Resources/Data/`
    println!("=== Compiling Scripts to UTF-8 WA2P Packs ===");
    let ic_dir = find_case_insensitive(&main_dir, "ic").unwrap_or_else(|| main_dir.join("IC"));
    if !main_data_dir.join("main_scripts.w2p").exists() {
        let mut paks = collect_paks(&ic_dir, &["script.pak"]);
        paks.extend(collect_paks(&main_dir, &["script.pak"]));
        pack_script_paks(&paks, &main_data_dir.join("main_scripts.w2p"))?;
    }
    if let Some(sc_dir) = &resolved_sc {
        fs::create_dir_all(&sc_data_dir)?;
        if !sc_data_dir.join("sc_scripts.w2p").exists() {
            let paks = collect_paks(sc_dir, &["script.pak"]);
            if !paks.is_empty() {
                pack_script_paks(&paks, &sc_data_dir.join("sc_scripts.w2p"))?;
            }
        }
    }

    // Pack Graphics & Audio across IC, Main, and Special Contents
    println!("=== Packing Graphics & Audio Archives (UTF-8 Indexed WA2P) ===");
    let mut tiers: Vec<(&Path, &str, &Path)> = vec![
        (&ic_dir, "ic", &main_data_dir),
        (&main_dir, "main", &main_data_dir),
    ];
    if let Some(sc_dir) = &resolved_sc {
        tiers.push((sc_dir.as_path(), "sc", &sc_data_dir));
    }
    for &(dir, prefix, dst_dir) in &tiers {
        let gfx_dst = dst_dir.join(format!("{prefix}_gfx.w2p"));
        if !gfx_dst.exists() {
            let paks = collect_paks(dir, &["bak.pak", "char.pak", "grp.pak", "fnt.pak"]);
            if !paks.is_empty() {
                pack_gfx_paks(&paks, &gfx_dst)?;
            }
        }
        let aud_dst = dst_dir.join(format!("{prefix}_audio.w2p"));
        if !aud_dst.exists() {
            let paks = collect_paks(dir, &["bgm.pak", "se.pak", "voice.pak"]);
            if !paks.is_empty() {
                pack_audio_paks(&paks, &aud_dst)?;
            }
        }
    }

    // Extract runtime `engine_tables.json` (`WA2.exe`) and `engine_tables_sc.json` (`WA2_Special.exe`)
    if let Some(exe) = find_case_insensitive(&main_dir, "wa2.exe") {
        write_engine_tables(&exe, &main_data_dir.join("engine_tables.json"))?;
    }
    if let Some(sc_dir) = &resolved_sc {
        if let Some(sc_exe) = find_special_exe(sc_dir) {
            write_engine_tables(&sc_exe, &sc_data_dir.join("engine_tables_sc.json"))?;
        }
    }

    // Transcode high-res `mvXX0.pak` movies to H.264/AAC MP4 inside `WHITE ALBUM 2.app/Contents/Resources/Data/movies/`
    println!("=== Hardware-Transcoding Movies to H.264/AAC MP4 ===");
    let mut movie_jobs: Vec<(PathBuf, PathBuf)> = Vec::new();
    for &(dir, _, _) in &tiers {
        if let Ok(rd) = fs::read_dir(dir) {
            for e in rd.flatten() {
                let fname = e.file_name().to_string_lossy().to_lowercase();
                if let Some(stem) = fname.strip_suffix(".pak") {
                    if stem.starts_with("mv") && stem.ends_with('0') && stem.len() == 5 {
                        let dst = movies_dir.join(format!("{}.mp4", &stem[..4]));
                        movie_jobs.push((e.path(), dst));
                    }
                }
            }
        }
    }
    movie_jobs.sort_by(|a, b| a.1.cmp(&b.1));
    movie_jobs.dedup_by(|a, b| a.1 == b.1);
    movie_jobs
        .par_iter()
        .try_for_each(|(src, dst)| -> Result<()> {
            println!(
                "  [movie] {:?} -> {:?}",
                src.file_name().unwrap_or_default(),
                dst.file_name().unwrap_or_default()
            );
            transcode_movie(src, dst)
        })?;

    if sc_tmp.exists() {
        let _ = fs::remove_dir_all(&sc_tmp);
    }
    if !keep_staging
        && staging_root.exists()
        && main_data_dir.join("main_scripts.w2p").exists()
        && sc_data_dir.join("sc_scripts.w2p").exists()
    {
        let _ = fs::remove_dir_all(&staging_root);
    }

    // Optional Windows Saves import (`~/Library/Application Support/WHITE ALBUM 2*/Saves`) + `.app` assembly
    if let Some(s_dir) = &saves_src_dir {
        let dst = app_support_saves("Library/Application Support/WHITE ALBUM 2/Saves", "Saves");
        copy_windows_saves(s_dir, &dst)?;
    }
    let main_icon_src = find_case_insensitive(&main_dir, "wa2.exe");
    assemble_macos_app_bundle(
        &bundle_parent,
        "WHITE ALBUM 2.app",
        "WHITE ALBUM 2",
        "io.github.wa2mac.player",
        "AppIcon",
        main_icon_src.as_deref(),
    )?;

    if sc_data_dir.join("sc_scripts.w2p").exists() {
        if let Some(sc_s_dir) = &saves_sc_src_dir {
            let dst = app_support_saves(
                "Library/Application Support/WHITE ALBUM 2 Special Contents/Saves",
                "Saves Special",
            );
            copy_windows_saves(sc_s_dir, &dst)?;
        }
        let sc_icon_src = resolved_sc
            .as_deref()
            .and_then(find_special_icon_source)
            .or(main_icon_src);
        assemble_macos_app_bundle(
            &bundle_parent,
            "WHITE ALBUM 2 Special Contents.app",
            "WHITE ALBUM 2 Special Contents",
            "io.github.wa2mac.special",
            "SpecialAppIcon",
            sc_icon_src.as_deref(),
        )?;
    }

    println!(
        "=== Packing Complete in {:.1}s! Output at {bundle_parent:?} ===",
        t0.elapsed().as_secs_f64()
    );
    Ok(())
}
