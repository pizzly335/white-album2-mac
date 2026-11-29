//! Leaf `LAC\0` archive reader — supports BOTH:
//! 1. Game audio archives (`BGM.PAK`, `SE.PAK`, `VOICE.PAK`): 40-byte entries with XOR-`0xFF` Shift-JIS names.
//! 2. Disc installer archives (`disc1Data.LAC`, `disc1Data_1.LAC`): 120-byte entries with un-XORed Shift-JIS paths and concatenated payloads.

use anyhow::{bail, Context, Result};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use crate::kcap::decode_cp932_cstr;

pub const LAC_MAGIC: &[u8; 4] = b"LAC\0";

#[derive(Debug, Clone)]
pub struct LacAudioEntry {
    pub name: String,
    pub size: u64,
    pub offset: u64,
}

#[derive(Debug, Clone)]
pub struct LacInstallerEntry {
    pub rel_path: String,
    pub size: u64,
    pub offset: u64,
}

/// Read a 40-byte-record game audio `LAC\0` archive (`BGM.PAK`, `SE.PAK`, `VOICE.PAK`).
pub fn read_lac_audio_index(path: &Path) -> Result<Vec<LacAudioEntry>> {
    let mut f = File::open(path).with_context(|| format!("Failed to open LAC {path:?}"))?;
    let file_len = f.metadata()?.len();
    let mut hdr = [0u8; 8];
    f.read_exact(&mut hdr)?;
    if &hdr[0..4] != LAC_MAGIC {
        bail!("Not a LAC archive: {path:?}");
    }
    let count = u32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]) as usize;
    let table_bytes = count.checked_mul(40).context("LAC count overflow")?;
    if 8 + table_bytes as u64 > file_len {
        bail!("LAC table exceeds file size in {path:?}");
    }
    let mut table = vec![0u8; table_bytes];
    f.read_exact(&mut table)?;

    let mut out = Vec::with_capacity(count);
    for rec in table.as_chunks::<40>().0 {
        let mut name_buf = [0u8; 32];
        for (i, &b) in rec[0..32].iter().enumerate() {
            name_buf[i] = if b != 0 { !b } else { 0 };
        }
        let name = decode_cp932_cstr(&name_buf).to_lowercase();
        let size = u64::from(u32::from_le_bytes([rec[32], rec[33], rec[34], rec[35]]));
        let offset = u64::from(u32::from_le_bytes([rec[36], rec[37], rec[38], rec[39]]));
        if !name.is_empty() && size > 0 {
            out.push(LacAudioEntry { name, size, offset });
        }
    }
    Ok(out)
}

/// Read a 120-byte-record installer `LAC\0` archive (`disc1Data.LAC`, `disc1Data_1.LAC`).
pub fn read_lac_installer_index(path: &Path) -> Result<Vec<LacInstallerEntry>> {
    let mut f =
        File::open(path).with_context(|| format!("Failed to open installer LAC {path:?}"))?;
    let file_len = f.metadata()?.len();
    let mut hdr = [0u8; 8];
    f.read_exact(&mut hdr)?;
    if &hdr[0..4] != LAC_MAGIC {
        bail!("Not an installer LAC archive: {path:?}");
    }
    let count = u32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]) as usize;
    let table_bytes = count
        .checked_mul(120)
        .context("Installer LAC count overflow")?;
    if 8 + table_bytes as u64 > file_len {
        bail!("Installer LAC directory exceeds file size in {path:?}");
    }
    let mut table = vec![0u8; table_bytes];
    f.read_exact(&mut table)?;

    let mut cur_payload_offset = 8u64 + table_bytes as u64;
    let mut entries = Vec::new();
    for rec in table.as_chunks::<120>().0 {
        let raw_name = decode_cp932_cstr(&rec[0..64]);
        let size = u64::from(u32::from_le_bytes([rec[76], rec[77], rec[78], rec[79]]));
        if raw_name.is_empty() || size == 0 {
            continue;
        }
        if cur_payload_offset + size > file_len {
            bail!(
                "Installer LAC entry '{raw_name}' overruns file ({cur_payload_offset} + {size} > {file_len})"
            );
        }
        let rel_path = raw_name.replace('\\', "/");
        entries.push(LacInstallerEntry {
            rel_path,
            size,
            offset: cur_payload_offset,
        });
        cur_payload_offset += size;
    }
    Ok(entries)
}

/// Stream-extract an installer `LAC\0` archive into `out_dir` with clean UTF-8 paths.
pub fn extract_lac_installer(lac_path: &Path, out_dir: &Path) -> Result<Vec<PathBuf>> {
    let entries = read_lac_installer_index(lac_path)?;
    let mut f = File::open(lac_path)?;
    let mut written = Vec::with_capacity(entries.len());
    let mut buf = vec![0u8; 4 * 1024 * 1024];

    for entry in entries {
        let mut target = out_dir.to_path_buf();
        for comp in entry.rel_path.split('/') {
            if !comp.is_empty() && comp != "." && comp != ".." {
                target.push(comp);
            }
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        f.seek(SeekFrom::Start(entry.offset))?;
        let mut out = File::create(&target)?;
        let mut left = entry.size as usize;
        while left > 0 {
            let chunk = left.min(buf.len());
            f.read_exact(&mut buf[..chunk])?;
            out.write_all(&buf[..chunk])?;
            left -= chunk;
        }
        written.push(target);
    }
    Ok(written)
}
