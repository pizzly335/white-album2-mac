//! Leaf `KCAP` archive reader (`*.pak`).

use anyhow::{bail, Context, Result};
use encoding_rs::SHIFT_JIS;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use crate::lzss;

pub const KCAP_MAGIC: &[u8; 4] = b"KCAP";
pub const FOLDER_FLAG: u32 = 0xCCCC_CCCC;

#[derive(Debug, Clone)]
pub struct KcapEntry {
    /// Clean UTF-8 normalized lowercase filename.
    pub name: String,
    pub flag: u32,
    pub offset: u64,
    pub length: u64,
}

impl KcapEntry {
    pub fn is_folder(&self) -> bool {
        self.flag == FOLDER_FLAG || self.length == 0 && self.name.is_empty()
    }

    pub fn is_compressed(&self) -> bool {
        self.flag == 1
    }
}

pub fn decode_cp932_cstr(raw: &[u8]) -> String {
    let nul_pos = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
    let (cow, _, _) = SHIFT_JIS.decode(&raw[..nul_pos]);
    cow.into_owned()
}

pub fn encode_cp932_fixed(text: &str, size: usize) -> Vec<u8> {
    let mut out = vec![0u8; size];
    if size == 0 {
        return out;
    }
    // Truncate on character boundaries so we never split a Shift-JIS lead/trail pair.
    let mut used = 0usize;
    for ch in text.chars() {
        let mut buf = [0u8; 4];
        let s = ch.encode_utf8(&mut buf);
        let (encoded, _, _) = SHIFT_JIS.encode(s);
        if used + encoded.len() >= size {
            break;
        }
        out[used..used + encoded.len()].copy_from_slice(&encoded);
        used += encoded.len();
    }
    out
}

pub fn read_kcap_index(path: &Path) -> Result<Vec<KcapEntry>> {
    let mut f = File::open(path).with_context(|| format!("Failed to open KCAP {path:?}"))?;
    let file_len = f.metadata()?.len();
    let mut hdr = [0u8; 16];
    f.read_exact(&mut hdr)?;
    if &hdr[0..4] != KCAP_MAGIC {
        bail!("Not a KCAP archive: {path:?}");
    }
    let count = u32::from_le_bytes([hdr[12], hdr[13], hdr[14], hdr[15]]) as usize;
    let table_bytes = count.checked_mul(44).context("KCAP entry count overflow")?;
    if 16 + table_bytes as u64 > file_len {
        bail!("KCAP directory exceeds file size in {path:?}");
    }
    let mut table = vec![0u8; table_bytes];
    f.read_exact(&mut table)?;

    let mut entries = Vec::with_capacity(count);
    for rec in table.as_chunks::<44>().0 {
        let flag = u32::from_le_bytes([rec[0], rec[1], rec[2], rec[3]]);
        let name = decode_cp932_cstr(&rec[4..28]).to_lowercase();
        let offset = u64::from(u32::from_le_bytes([rec[36], rec[37], rec[38], rec[39]]));
        let length = u64::from(u32::from_le_bytes([rec[40], rec[41], rec[42], rec[43]]));
        entries.push(KcapEntry {
            name,
            flag,
            offset,
            length,
        });
    }
    Ok(entries)
}

pub fn read_kcap_entry_raw(file: &mut File, entry: &KcapEntry) -> Result<Vec<u8>> {
    file.seek(SeekFrom::Start(entry.offset))?;
    let mut buf = vec![0u8; entry.length as usize];
    file.read_exact(&mut buf)?;
    Ok(buf)
}

pub fn read_kcap_entry_decoded(file: &mut File, entry: &KcapEntry) -> Result<Vec<u8>> {
    let raw = read_kcap_entry_raw(file, entry)?;
    if entry.is_compressed() {
        lzss::decompress_with_header(&raw)
    } else {
        Ok(raw)
    }
}
