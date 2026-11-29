//! Leaf `.bnr` bytecode header, `.txt` UTF-8 string pool, and `Global.vrb` parsers.

use anyhow::{bail, Result};
use encoding_rs::SHIFT_JIS;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const LSCR_MAGIC: &[u8; 4] = b"LSCR";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GlobalVarDef {
    pub index: usize,
    pub var_type: u8,
    pub name: String,
    pub initial_value: i32,
}

/// Parse `Global.vrb` (Shift-JIS CSV lines `type,name,init_val`) into UTF-8 definitions.
pub fn parse_global_vrb(cp932_bytes: &[u8]) -> Vec<GlobalVarDef> {
    let end = cp932_bytes
        .iter()
        .position(|&b| b == 0)
        .unwrap_or(cp932_bytes.len());
    let (decoded, _, _) = SHIFT_JIS.decode(&cp932_bytes[..end]);
    let mut out = Vec::new();
    for line in decoded.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut parts = trimmed.splitn(3, ',');
        let Some(t_str) = parts.next() else {
            continue;
        };
        let Some(name) = parts.next() else {
            continue;
        };
        let val_str = parts.next().unwrap_or("0");
        let var_type = t_str.trim().parse::<u8>().unwrap_or(3);
        let initial_value = val_str.trim().parse::<i32>().unwrap_or(0);
        out.push(GlobalVarDef {
            index: out.len(),
            var_type,
            name: name.trim().to_string(),
            initial_value,
        });
    }
    out
}

/// Convert a Shift-JIS `<script>.txt` comma-separated string pool into pure UTF-8 `Vec<String>`.
pub fn decode_script_txt_to_utf8(cp932_bytes: &[u8]) -> Vec<String> {
    let end = cp932_bytes
        .iter()
        .position(|&b| b == 0)
        .unwrap_or(cp932_bytes.len());
    let (decoded, _, _) = SHIFT_JIS.decode(&cp932_bytes[..end]);
    decoded.split(',').map(|s| s.to_string()).collect()
}

/// Validate a decompressed `.bnr` script header and return its entry-point map `(entry_id -> byte_offset)`.
pub fn parse_bnr_entry_points(bnr: &[u8]) -> Result<BTreeMap<i32, u32>> {
    if bnr.len() < 12 || &bnr[0..4] != LSCR_MAGIC {
        bail!("Invalid LSCR magic in .bnr (len={})", bnr.len());
    }
    let point_count = u32::from_le_bytes([bnr[8], bnr[9], bnr[10], bnr[11]]) as usize;
    if 12 + point_count * 8 > bnr.len() {
        bail!("LSCR entry point table exceeds .bnr size");
    }
    let mut points = BTreeMap::new();
    for i in 0..point_count {
        let base = 12 + i * 8;
        let id = i32::from_le_bytes([bnr[base], bnr[base + 1], bnr[base + 2], bnr[base + 3]]);
        let off = u32::from_le_bytes([bnr[base + 4], bnr[base + 5], bnr[base + 6], bnr[base + 7]]);
        points.insert(id, off);
    }
    Ok(points)
}
