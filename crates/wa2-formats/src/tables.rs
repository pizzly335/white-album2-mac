//! Runtime-loaded engine metadata tables extracted from the user's `WA2.exe` during packing.
//!
//! Keeps the Rust source repository completely free of `WA2.exe` `.rdata`/`.data` asset tables.

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

use crate::kcap::decode_cp932_cstr;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SceneReplaySlot {
    pub thumb_cg_id: i32,
    pub chapter: u8,
    pub entry_script: String,
    pub sys_flag_slot: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EngineTables {
    pub script_list: Vec<String>,
    pub select_scripts: Vec<i32>,
    pub bgm_slot_ids: Vec<i32>,
    pub scene_replay_slots: Vec<SceneReplaySlot>,
    pub cg_slots: Vec<Vec<i32>>,
}

impl EngineTables {
    pub fn load_or_default(path: &Path) -> Self {
        fs::read(path)
            .ok()
            .and_then(|raw| serde_json::from_slice(&raw).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_vec_pretty(self)?;
        fs::write(path, json).with_context(|| format!("Failed writing {path:?}"))
    }
}

#[inline]
fn le_u16(b: &[u8], off: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(off..off + 2)?.try_into().ok()?))
}

#[inline]
fn le_u32(b: &[u8], off: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(off..off + 4)?.try_into().ok()?))
}

#[inline]
fn le_i32(b: &[u8], off: usize) -> Option<i32> {
    Some(i32::from_le_bytes(b.get(off..off + 4)?.try_into().ok()?))
}

/// Extract `SCRIPT_LIST`, `SELECT_SCRIPTS`, `CG_SLOTS`, `SCENE_REPLAY_SLOTS`, and `BGM_SLOT_IDS`
/// directly from the PE `.data` and `.rdata` sections of the user's `WA2.exe`.
pub fn extract_pe_engine_tables(pe: &[u8]) -> Result<EngineTables> {
    if pe.len() < 0x100 || pe.get(0..2) != Some(b"MZ") {
        bail!("Not a valid Windows PE executable");
    }
    let pe_off = le_u32(pe, 0x3C).context("Missing PE offset")? as usize;
    let num_sec = le_u16(pe, pe_off + 6).context("Missing PE section count")? as usize;
    let opt_sz = le_u16(pe, pe_off + 20).context("Missing PE optional header size")? as usize;
    let img_base = le_u32(pe, pe_off + 52).context("Missing PE image base")?;

    let mut sections: Vec<(String, u32, usize, usize)> = Vec::with_capacity(num_sec);
    for i in 0..num_sec {
        let s = pe_off + 24 + opt_sz + i * 40;
        let name_raw = pe.get(s..s + 8).context("Truncated PE section table")?;
        let end = name_raw.iter().position(|&c| c == 0).unwrap_or(8);
        let name = String::from_utf8_lossy(&name_raw[..end]).into_owned();
        let rva = le_u32(pe, s + 12).context("Missing section RVA")?;
        let rsz = le_u32(pe, s + 16).context("Missing section size")? as usize;
        let roff = le_u32(pe, s + 20).context("Missing section file offset")? as usize;
        sections.push((name, img_base.wrapping_add(rva), roff, rsz));
    }

    let cstr_at_va = |va: u32| -> Option<String> {
        for (_, sva, roff, rsz) in &sections {
            let off_in_sec = va.checked_sub(*sva)? as usize;
            if off_in_sec < *rsz {
                let fo = roff.checked_add(off_in_sec)?;
                let tail = pe.get(fo..(fo + 128).min(pe.len()))?;
                let nul = tail.iter().position(|&b| b == 0)?;
                return Some(decode_cp932_cstr(&tail[..nul]));
            }
        }
        None
    };

    let (_, _, data_off, data_sz) = sections
        .iter()
        .find(|(n, _, _, _)| n == ".data")
        .cloned()
        .context("No .data section found in WA2.exe")?;
    let data_end = (data_off + data_sz).min(pe.len());

    // 1. Locate `SCRIPT_LIST` (`"1001"`, `"1002"`, `"1003"`, ...) and `SELECT_SCRIPTS` right before `-1`
    let mut script_list_fo = None;
    let mut fo = data_off;
    while fo + 12 <= data_end {
        if let (Some(v0), Some(v1), Some(v2)) =
            (le_u32(pe, fo), le_u32(pe, fo + 4), le_u32(pe, fo + 8))
        {
            if cstr_at_va(v0).as_deref() == Some("1001")
                && cstr_at_va(v1).as_deref() == Some("1002")
                && cstr_at_va(v2).as_deref() == Some("1003")
            {
                script_list_fo = Some(fo);
                break;
            }
        }
        fo += 4;
    }
    let sl_fo = script_list_fo.context("Could not locate SCRIPT_LIST in WA2.exe .data")?;

    let mut script_list = Vec::with_capacity(192);
    let mut cur = sl_fo;
    while let Some(va) = le_u32(pe, cur) {
        if va == 0 {
            break;
        }
        let Some(s) = cstr_at_va(va).filter(|s| !s.is_empty()) else {
            break;
        };
        script_list.push(s.to_lowercase());
        cur += 4;
    }

    let mut select_scripts = Vec::new();
    if sl_fo >= data_off + 8 && le_i32(pe, sl_fo - 4) == Some(-1) {
        let mut back = sl_fo - 4;
        while back >= data_off + 4 {
            let Some(v) = le_i32(pe, back - 4) else { break };
            if (1000..=9999).contains(&v) {
                select_scripts.push(v);
                back -= 4;
            } else {
                break;
            }
        }
        select_scripts.reverse();
    }

    // 2. Locate `CG_SLOTS` (`168 × [i32; 10]`), followed immediately by `SCENE_REPLAY_SLOTS` (`24 × 20B`) and `BGM_SLOT_IDS`
    let mut pat = [0u8; 80];
    pat[0..4].copy_from_slice(&100_100i32.to_le_bytes());
    pat[40..44].copy_from_slice(&100_200i32.to_le_bytes());
    let cg_rel = pe[data_off..data_end]
        .windows(80)
        .position(|w| w == pat)
        .context("Could not locate CG_SLOTS in WA2.exe .data")?;
    let cg_fo = data_off + cg_rel;

    let mut cg_slots = Vec::with_capacity(168);
    for i in 0..168 {
        let base = cg_fo + i * 40;
        let mut group = Vec::new();
        for k in 0..10 {
            if let Some(id) = le_i32(pe, base + k * 4).filter(|&v| v > 0) {
                group.push(id);
            }
        }
        cg_slots.push(group);
    }

    let scene_fo = cg_fo + 168 * 40;
    let mut scene_replay_slots = Vec::with_capacity(24);
    for i in 0..24 {
        let base = scene_fo + i * 20;
        let scr_va = le_u32(pe, base).context("Truncated SCENE_REPLAY_SLOTS")?;
        let flag = le_i32(pe, base + 4).context("Truncated SCENE_REPLAY_SLOTS")?;
        let cg = le_i32(pe, base + 8).context("Truncated SCENE_REPLAY_SLOTS")?;
        let chap = le_i32(pe, base + 12).context("Truncated SCENE_REPLAY_SLOTS")?;
        let entry_script = cstr_at_va(scr_va).unwrap_or_default().to_lowercase();
        scene_replay_slots.push(SceneReplaySlot {
            thumb_cg_id: cg,
            chapter: chap.clamp(0, 2) as u8,
            entry_script,
            sys_flag_slot: flag.max(0) as usize,
        });
    }

    let after_scenes = scene_fo + 24 * 20;
    let mut bgm_sig = [0u8; 16];
    bgm_sig[0..4].copy_from_slice(&4i32.to_le_bytes());
    bgm_sig[4..8].copy_from_slice(&1i32.to_le_bytes());
    bgm_sig[8..12].copy_from_slice(&2i32.to_le_bytes());
    bgm_sig[12..16].copy_from_slice(&3i32.to_le_bytes());
    let bgm_rel = pe[after_scenes..(after_scenes + 256).min(data_end)]
        .windows(16)
        .position(|w| w == bgm_sig)
        .unwrap_or(0);
    let mut bgm_fo = after_scenes + bgm_rel;
    let mut bgm_slot_ids = Vec::with_capacity(63);
    while let Some(id) = le_i32(pe, bgm_fo) {
        if id <= 0 {
            break;
        }
        bgm_slot_ids.push(id);
        bgm_fo += 4;
    }

    Ok(EngineTables {
        script_list,
        select_scripts,
        bgm_slot_ids,
        scene_replay_slots,
        cg_slots,
    })
}
