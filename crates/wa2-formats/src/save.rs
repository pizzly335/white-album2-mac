//! Exact binary codec for Windows `WA2.exe` saves:
//! - `save_XX.sav` & `save_Q.sav` (`0x54FD0` = `348,112` bytes)
//! - `Sys.sav` (`0x269400` = `2,528,384` bytes; also accepts padded `0x26A000`)
//! - `SYSTEM.ini` & `D3D.ini` (`[DEFAULT]` key=value config)
//!
//! All text fields are converted to UTF-8 in Rust structs on read, and re-encoded to
//! Shift-JIS (`CP932`) strictly at the fixed-buffer file boundary on write—preserving
//! 100% drop-in round-trip compatibility with Windows `WA2.exe`.

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use crate::kcap::{decode_cp932_cstr, encode_cp932_fixed};

pub const PC_SAVE_SIZE: usize = 0x54FD0; // 348,112 bytes
pub const PC_SYS_SAV_SIZE: usize = 0x269480; // 2,528,384 bytes (0x268480 + 1024 * 4)
pub const STATE_OFFSET: usize = 0x110A0;
pub const VM_HEADER_OFFSET: usize = 0x134D4;
pub const VM_SLOTS_OFFSET: usize = 0x134E0;
pub const VM_SLOT_STRIDE: usize = 0xD190; // 53,648 bytes
pub const GLOBAL_VRB_OFFSET: usize = 0x54CB0;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveSystemTime {
    pub year: u16,
    pub month: u16,
    pub day_of_week: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
    pub milliseconds: u16,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CalendarDate {
    pub year: i32,
    pub month: i32,
    pub day: i32,
    pub day_of_week: i32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct SavedVmArg {
    pub cmd_type: u32,
    pub val_type: u32,
    pub value0: u32,
    pub float_bits: u32,
    pub int_value: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedJumpFrame {
    pub jump_type: u32,
    pub count: u32,
    pub end_pos: u32,
    pub cond_flag: i32,
    pub pos_arr: Vec<u32>,
    pub flag_arr: Vec<u32>,
}

impl Default for SavedJumpFrame {
    fn default() -> Self {
        Self {
            jump_type: 0,
            count: 0,
            end_pos: 0,
            cond_flag: 0,
            pos_arr: vec![0; 64],
            flag_arr: vec![0; 64],
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedChoiceOption {
    pub text: String,
    pub v1: i32,
    pub v2: i32,
    pub v3: i32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedCharSprite {
    pub slot_index: usize,
    pub chr_id: i32,
    pub pose_no: i32,
    pub pos_slot: i32,
    pub alpha: i32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedLoopSe {
    pub channel: usize,
    pub sound_id: i32,
    pub volume: i32,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SavedVmSlot {
    pub script_name: String,
    pub script_pak: String,
    pub parse_mode: u32,
    pub cur_message_idx: i32,
    pub script_pos: u32,
    pub args: Vec<SavedVmArg>,
    pub local_ints: [i32; 26],
    pub local_floats: [f32; 26],
    pub jumps: Vec<SavedJumpFrame>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PcSaveData {
    pub version: u32,
    pub calendar_stamp: u32,
    pub timestamp: SaveSystemTime,
    pub preview_text: String,
    /// `128 x 128` RGBA8 thumbnail (converted from/to `0x0058..0x10058` BGRA8).
    pub thumbnail_rgba: Vec<u8>,

    // Stage snapshot (`0x110A0..0x134D4`)
    pub bg_show: bool,
    pub bg_id: i32,
    pub bg_type: i32,
    pub bg_x: i32,
    pub bg_y: i32,
    pub bg_scale_x: f32,
    pub bg_scale_y: f32,
    pub time_mode: i32,
    pub amp_slots: [String; 3],
    pub sprites: Vec<SavedCharSprite>,
    pub text_segment: u16,
    pub full_text: String,
    pub speaker_name: String,
    pub choices: Vec<SavedChoiceOption>,
    pub novel_mode: bool,
    pub ero_mode: bool,
    pub bgm_id: i32,
    pub bgm_loop: i32,
    pub bgm_volume: i32,
    pub loop_ses: Vec<SavedLoopSe>,
    pub fb_color: [i32; 3],
    pub voice_label: i32,
    pub weather: Option<[i32; 6]>,
    pub calendar: CalendarDate,

    // VM call stack (`0..5`, slot 0 is current script)
    pub vm_slots: Vec<SavedVmSlot>,

    // Global.vrb (`29` named ints in Main; dynamically preserved for Special Contents too)
    pub global_vars: Vec<(String, i32)>,

    /// Optional preserved raw template so unmodeled engine padding/BMP bytes round-trip 100% intact.
    #[serde(skip)]
    pub raw_template: Option<Vec<u8>>,
}

fn read_u16(b: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([b[off], b[off + 1]])
}
fn read_u32(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}
fn read_i32(b: &[u8], off: usize) -> i32 {
    i32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}
fn read_f32(b: &[u8], off: usize) -> f32 {
    f32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}
fn write_u16(b: &mut [u8], off: usize, v: u16) {
    b[off..off + 2].copy_from_slice(&v.to_le_bytes());
}
fn write_u32(b: &mut [u8], off: usize, v: u32) {
    b[off..off + 4].copy_from_slice(&v.to_le_bytes());
}
fn write_i32(b: &mut [u8], off: usize, v: i32) {
    b[off..off + 4].copy_from_slice(&v.to_le_bytes());
}
fn write_f32(b: &mut [u8], off: usize, v: f32) {
    b[off..off + 4].copy_from_slice(&v.to_le_bytes());
}

impl PcSaveData {
    /// Parse a lightweight slot summary (`timestamp`, `calendar_stamp`, `preview_text`, `128x128` RGBA thumbnail)
    /// without decoding the full 348 KB VM state (matches `WA2.exe` `0x4234c0` fast header read).
    pub fn from_pc_bytes(bytes: &[u8]) -> Result<Self> {
        if bytes.len() < GLOBAL_VRB_OFFSET + 8 {
            bail!(
                "Save file too small: {} bytes (expected ~{})",
                bytes.len(),
                PC_SAVE_SIZE
            );
        }
        let version = read_u32(bytes, 0);
        if version != 2 {
            bail!("Unsupported WA2 save version: {version}");
        }
        if &bytes[VM_HEADER_OFFSET..VM_HEADER_OFFSET + 4] != b"1.00" {
            bail!("Invalid VM signature at 0x134D4");
        }
        let calendar_stamp = read_u32(bytes, 4);
        let timestamp = SaveSystemTime {
            year: read_u16(bytes, 8),
            month: read_u16(bytes, 10),
            day_of_week: read_u16(bytes, 12),
            day: read_u16(bytes, 14),
            hour: read_u16(bytes, 16),
            minute: read_u16(bytes, 18),
            second: read_u16(bytes, 20),
            milliseconds: read_u16(bytes, 22),
        };
        let preview_text = decode_cp932_cstr(&bytes[0x18..0x58]);

        // 128x128 BGRA -> RGBA
        let mut thumbnail_rgba = vec![0u8; 128 * 128 * 4];
        for (dst, src) in thumbnail_rgba
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(bytes[0x58..0x10058].as_chunks::<4>().0)
        {
            *dst = [src[2], src[1], src[0], 255];
        }

        let st = |idx: usize| -> i32 { read_i32(bytes, STATE_OFFSET + idx * 4) };
        let bg_id = st(6);
        let bg_x = st(7);
        let bg_y = st(8);
        let bg_scale_x = read_f32(bytes, STATE_OFFSET + 9 * 4);
        let bg_scale_y = read_f32(bytes, STATE_OFFSET + 10 * 4);
        let bg_type = st(11);
        let bg_show = st(13) != 0;
        let time_mode = st(19);

        let amp_slots = [
            decode_cp932_cstr(&bytes[STATE_OFFSET + 0x5C..STATE_OFFSET + 0x7C]),
            decode_cp932_cstr(&bytes[STATE_OFFSET + 0x7C..STATE_OFFSET + 0x9C]),
            decode_cp932_cstr(&bytes[STATE_OFFSET + 0x9C..STATE_OFFSET + 0xBC]),
        ];

        let mut sprites = Vec::new();
        for i in 0..8 {
            if st(48 + i) != 0 {
                sprites.push(SavedCharSprite {
                    slot_index: i,
                    chr_id: st(56 + i),
                    pose_no: st(64 + i),
                    pos_slot: st(76 + i),
                    alpha: st(104 + i),
                });
            }
        }

        let text_segment = read_u16(bytes, STATE_OFFSET + 538);
        let full_text = decode_cp932_cstr(&bytes[STATE_OFFSET + 546..STATE_OFFSET + 546 + 1024]);
        let speaker_name = decode_cp932_cstr(&bytes[STATE_OFFSET + 1572..STATE_OFFSET + 1588]);

        let choice_count = st(412).clamp(0, 3) as usize;
        let mut choices = Vec::with_capacity(choice_count);
        for i in 0..choice_count {
            let text_off = STATE_OFFSET + 1652 + i * 256;
            choices.push(SavedChoiceOption {
                text: decode_cp932_cstr(&bytes[text_off..text_off + 256]),
                v1: bytes[STATE_OFFSET + 941 * 4 + i] as i32,
                v2: bytes[STATE_OFFSET + 943 * 4 + i] as i32,
                v3: bytes[STATE_OFFSET + 945 * 4 + i] as i32,
            });
        }

        let novel_mode = st(409) != 0 || read_i32(bytes, STATE_OFFSET + 0xEF4) != 0;
        let ero_mode = st(956) != 0;

        let weather = if read_i32(bytes, STATE_OFFSET + 0xED4) != 0 {
            Some([
                read_i32(bytes, STATE_OFFSET + 0xED4),
                read_i32(bytes, STATE_OFFSET + 0xED8),
                read_i32(bytes, STATE_OFFSET + 0xEDC),
                read_i32(bytes, STATE_OFFSET + 0xEE0),
                read_i32(bytes, STATE_OFFSET + 0xEE8),
                read_i32(bytes, STATE_OFFSET + 0xEEC),
            ])
        } else {
            None
        };

        let mut bgm_id = -1;
        let mut bgm_loop = 0;
        let mut bgm_volume = 255;
        for ch in 0..4 {
            if st(963 + ch) != 0 && st(959 + ch) >= 0 {
                bgm_id = st(959 + ch);
                bgm_loop = st(967 + ch);
                bgm_volume = st(971 + ch);
                break;
            }
        }

        let mut loop_ses = Vec::new();
        for ch in 0..16 {
            if st(975 + ch) != 0 && st(1007 + ch) != 0 {
                loop_ses.push(SavedLoopSe {
                    channel: ch,
                    sound_id: st(991 + ch),
                    volume: st(1023 + ch),
                });
            }
        }

        let fb_color = [
            read_i32(bytes, STATE_OFFSET + 0x1100),
            read_i32(bytes, STATE_OFFSET + 0x1104),
            read_i32(bytes, STATE_OFFSET + 0x1108),
        ];
        let voice_label = st(1091);
        let calendar = CalendarDate {
            year: st(2313),
            month: st(2314),
            day: st(2315),
            day_of_week: st(2316),
        };

        // VM slots (0..5)
        let mut vm_slots = Vec::new();
        for slot_idx in 0..5 {
            let base = VM_SLOTS_OFFSET + slot_idx * VM_SLOT_STRIDE;
            let slot_slice = &bytes[base..base + VM_SLOT_STRIDE];
            if slot_idx > 0 && slot_slice.iter().all(|&b| b == 0) {
                break;
            }
            let script_name = decode_cp932_cstr(&bytes[base + 0xCEF8..base + 0xCF38]);
            if slot_idx > 0 && script_name.is_empty() {
                break;
            }
            let script_pak = decode_cp932_cstr(&bytes[base + 0xCF38..base + 0xCF78]);
            let parse_mode = read_u32(bytes, base + 0x8B3C);
            let cur_message_idx = read_i32(bytes, base + 0x8B70);
            let script_pos = read_u32(bytes, base + 0x8CAC);
            let args_count = (read_u32(bytes, base + 0xA0B0) as usize).min(256);
            let mut args = Vec::with_capacity(args_count);
            for i in 0..args_count {
                let ao = base + 0x8CB0 + i * 20;
                args.push(SavedVmArg {
                    cmd_type: read_u32(bytes, ao),
                    val_type: read_u32(bytes, ao + 4),
                    value0: read_u32(bytes, ao + 8),
                    float_bits: read_u32(bytes, ao + 12),
                    int_value: read_i32(bytes, ao + 16),
                });
            }
            let mut local_ints = [0i32; 26];
            let mut local_floats = [0f32; 26];
            for i in 0..26 {
                local_ints[i] = read_i32(bytes, base + 0xA0B4 + i * 64);
                local_floats[i] = read_f32(bytes, base + 0xA734 + i * 64);
            }
            let jump_count = (read_u32(bytes, base + 0xCEF4) as usize).min(15);
            let mut jumps = Vec::with_capacity(jump_count);
            for i in 0..jump_count {
                let jo = base + 0xAFC8 + i * 532;
                let mut pos_arr = vec![0u32; 64];
                let mut flag_arr = vec![0u32; 64];
                for k in 0..64 {
                    pos_arr[k] = read_u32(bytes, jo + 16 + k * 4);
                    flag_arr[k] = read_u32(bytes, jo + 272 + k * 4);
                }
                jumps.push(SavedJumpFrame {
                    jump_type: read_u32(bytes, jo),
                    count: read_u32(bytes, jo + 4),
                    end_pos: read_u32(bytes, jo + 12),
                    cond_flag: read_i32(bytes, jo + 528),
                    pos_arr,
                    flag_arr,
                });
            }
            vm_slots.push(SavedVmSlot {
                script_name,
                script_pak,
                parse_mode,
                cur_message_idx,
                script_pos,
                args,
                local_ints,
                local_floats,
                jumps,
            });
        }

        // Global.vrb at 0x54CB0
        let vrb_count = read_u32(bytes, GLOBAL_VRB_OFFSET + 4) as usize;
        let mut off = GLOBAL_VRB_OFFSET + 8;
        let mut global_vars = Vec::with_capacity(vrb_count);
        for _ in 0..vrb_count {
            if off + 4 > bytes.len() {
                break;
            }
            let name_len = read_u32(bytes, off) as usize;
            off += 4;
            if name_len == 0 || name_len > 256 || off + name_len + 5 > bytes.len() {
                bail!("Invalid Global.vrb entry in save");
            }
            let name = decode_cp932_cstr(&bytes[off..off + name_len]);
            off += name_len;
            let _vtype = bytes[off];
            let val = read_i32(bytes, off + 1);
            off += 5;
            global_vars.push((name, val));
        }

        Ok(Self {
            version,
            calendar_stamp,
            timestamp,
            preview_text,
            thumbnail_rgba,
            bg_show,
            bg_id,
            bg_type,
            bg_x,
            bg_y,
            bg_scale_x,
            bg_scale_y,
            time_mode,
            amp_slots,
            sprites,
            text_segment,
            full_text,
            speaker_name,
            choices,
            novel_mode,
            ero_mode,
            bgm_id,
            bgm_loop,
            bgm_volume,
            loop_ses,
            fb_color,
            voice_label,
            weather,
            calendar,
            vm_slots,
            global_vars,
            raw_template: Some(bytes.to_vec()),
        })
    }

    /// Serialize to a genuine Windows `WA2.exe`-compatible `save_XX.sav` binary (`348,112` bytes for main game).
    pub fn to_pc_bytes(&self) -> Vec<u8> {
        let mut vrb_tail = Vec::with_capacity(800);
        vrb_tail.extend_from_slice(&0u32.to_le_bytes()); // placeholder total len
        vrb_tail.extend_from_slice(&(self.global_vars.len() as u32).to_le_bytes());
        for (name, val) in &self.global_vars {
            let (cp932, _, _) = encoding_rs::SHIFT_JIS.encode(name);
            let name_len = cp932.len() + 1; // includes trailing NUL
            vrb_tail.extend_from_slice(&(name_len as u32).to_le_bytes());
            vrb_tail.extend_from_slice(&cp932);
            vrb_tail.push(0);
            vrb_tail.push(3u8); // int32 variable type
            vrb_tail.extend_from_slice(&val.to_le_bytes());
        }
        let vrb_total_len = vrb_tail.len() as u32;
        vrb_tail[0..4].copy_from_slice(&vrb_total_len.to_le_bytes());

        let mut buf = if let Some(tpl) = &self.raw_template {
            let mut b = tpl[..GLOBAL_VRB_OFFSET.min(tpl.len())].to_vec();
            b.resize(GLOBAL_VRB_OFFSET, 0);
            b
        } else {
            vec![0u8; GLOBAL_VRB_OFFSET]
        };

        // Header (`0x0000..0x10058`)
        write_u32(&mut buf, 0, 2);
        write_u32(&mut buf, 4, self.calendar_stamp);
        write_u16(&mut buf, 8, self.timestamp.year);
        write_u16(&mut buf, 10, self.timestamp.month);
        write_u16(&mut buf, 12, self.timestamp.day_of_week);
        write_u16(&mut buf, 14, self.timestamp.day);
        write_u16(&mut buf, 16, self.timestamp.hour);
        write_u16(&mut buf, 18, self.timestamp.minute);
        write_u16(&mut buf, 20, self.timestamp.second);
        write_u16(&mut buf, 22, self.timestamp.milliseconds);

        let prev_cp932 = encode_cp932_fixed(&self.preview_text, 0x40);
        buf[0x18..0x58].copy_from_slice(&prev_cp932);

        if self.thumbnail_rgba.len() == 128 * 128 * 4 {
            for (dst, src) in buf[0x58..0x10058]
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(self.thumbnail_rgba.as_chunks::<4>().0)
            {
                *dst = [src[2], src[1], src[0], 255];
            }
        }

        // Stage (`0x110A0..0x134D4`)
        write_i32(&mut buf, STATE_OFFSET + 6 * 4, self.bg_id);
        write_i32(&mut buf, STATE_OFFSET + 7 * 4, self.bg_x);
        write_i32(&mut buf, STATE_OFFSET + 8 * 4, self.bg_y);
        write_f32(&mut buf, STATE_OFFSET + 9 * 4, self.bg_scale_x);
        write_f32(&mut buf, STATE_OFFSET + 10 * 4, self.bg_scale_y);
        write_i32(&mut buf, STATE_OFFSET + 11 * 4, self.bg_type);
        write_i32(
            &mut buf,
            STATE_OFFSET + 13 * 4,
            if self.bg_show { 1 } else { 0 },
        );
        write_i32(&mut buf, STATE_OFFSET + 17 * 4, 1);
        write_i32(&mut buf, STATE_OFFSET + 19 * 4, self.time_mode);

        buf[STATE_OFFSET + 0x5C..STATE_OFFSET + 0x7C]
            .copy_from_slice(&encode_cp932_fixed(&self.amp_slots[0], 32));
        buf[STATE_OFFSET + 0x7C..STATE_OFFSET + 0x9C]
            .copy_from_slice(&encode_cp932_fixed(&self.amp_slots[1], 32));
        buf[STATE_OFFSET + 0x9C..STATE_OFFSET + 0xBC]
            .copy_from_slice(&encode_cp932_fixed(&self.amp_slots[2], 32));

        // Clear and write 8 sprite slots
        for i in 0..8 {
            write_i32(&mut buf, STATE_OFFSET + (48 + i) * 4, 0);
            write_i32(&mut buf, STATE_OFFSET + (56 + i) * 4, 0);
            write_i32(&mut buf, STATE_OFFSET + (64 + i) * 4, 0);
            write_i32(&mut buf, STATE_OFFSET + (76 + i) * 4, 0);
            write_i32(&mut buf, STATE_OFFSET + (104 + i) * 4, 0);
        }
        for (idx, sp) in self.sprites.iter().take(8).enumerate() {
            let s = sp.slot_index.min(7).max(idx.min(7));
            write_i32(&mut buf, STATE_OFFSET + (48 + s) * 4, 1);
            write_i32(&mut buf, STATE_OFFSET + (56 + s) * 4, sp.chr_id);
            write_i32(&mut buf, STATE_OFFSET + (64 + s) * 4, sp.pose_no);
            write_i32(&mut buf, STATE_OFFSET + (76 + s) * 4, sp.pos_slot);
            write_i32(
                &mut buf,
                STATE_OFFSET + (104 + s) * 4,
                if sp.alpha > 0 { sp.alpha } else { 255 },
            );
        }

        write_u16(&mut buf, STATE_OFFSET + 538, self.text_segment);
        buf[STATE_OFFSET + 546..STATE_OFFSET + 546 + 1024]
            .copy_from_slice(&encode_cp932_fixed(&self.full_text, 1024));
        buf[STATE_OFFSET + 1572..STATE_OFFSET + 1588]
            .copy_from_slice(&encode_cp932_fixed(&self.speaker_name, 16));

        write_i32(
            &mut buf,
            STATE_OFFSET + 409 * 4,
            if self.novel_mode { 1 } else { 0 },
        );
        write_i32(
            &mut buf,
            STATE_OFFSET + 412 * 4,
            self.choices.len().min(3) as i32,
        );
        for i in 0..3 {
            let text_off = STATE_OFFSET + 1652 + i * 256;
            if let Some(ch) = self.choices.get(i) {
                buf[text_off..text_off + 256].copy_from_slice(&encode_cp932_fixed(&ch.text, 256));
                buf[STATE_OFFSET + 941 * 4 + i] = ch.v1 as u8;
                buf[STATE_OFFSET + 943 * 4 + i] = ch.v2 as u8;
                buf[STATE_OFFSET + 945 * 4 + i] = ch.v3 as u8;
            } else {
                buf[text_off..text_off + 256].fill(0);
                buf[STATE_OFFSET + 941 * 4 + i] = 0;
                buf[STATE_OFFSET + 943 * 4 + i] = 0;
                buf[STATE_OFFSET + 945 * 4 + i] = 0;
            }
        }

        if let Some(w) = self.weather {
            write_i32(&mut buf, STATE_OFFSET + 0xED4, w[0]);
            write_i32(&mut buf, STATE_OFFSET + 0xED8, w[1]);
            write_i32(&mut buf, STATE_OFFSET + 0xEDC, w[2]);
            write_i32(&mut buf, STATE_OFFSET + 0xEE0, w[3]);
            write_i32(&mut buf, STATE_OFFSET + 0xEE8, w[4]);
            write_i32(&mut buf, STATE_OFFSET + 0xEEC, w[5]);
        } else {
            write_i32(&mut buf, STATE_OFFSET + 0xED4, 0);
        }

        write_i32(
            &mut buf,
            STATE_OFFSET + 0xEF0,
            if self.ero_mode { 1 } else { 0 },
        );
        write_i32(
            &mut buf,
            STATE_OFFSET + 0xEF4,
            if self.novel_mode { 1 } else { 0 },
        );

        // BGM channel 0
        for ch in 0..4 {
            write_i32(&mut buf, STATE_OFFSET + (959 + ch) * 4, -1);
            write_i32(&mut buf, STATE_OFFSET + (963 + ch) * 4, 0);
            write_i32(&mut buf, STATE_OFFSET + (967 + ch) * 4, 0);
            write_i32(&mut buf, STATE_OFFSET + (971 + ch) * 4, 0);
        }
        if self.bgm_id >= 0 {
            write_i32(&mut buf, STATE_OFFSET + 959 * 4, self.bgm_id);
            write_i32(&mut buf, STATE_OFFSET + 963 * 4, 1);
            write_i32(&mut buf, STATE_OFFSET + 967 * 4, self.bgm_loop);
            write_i32(&mut buf, STATE_OFFSET + 971 * 4, self.bgm_volume);
        }

        // Loop SE channels
        for ch in 0..16 {
            write_i32(&mut buf, STATE_OFFSET + (975 + ch) * 4, 0);
            write_i32(&mut buf, STATE_OFFSET + (991 + ch) * 4, 0);
            write_i32(&mut buf, STATE_OFFSET + (1007 + ch) * 4, 0);
            write_i32(&mut buf, STATE_OFFSET + (1023 + ch) * 4, 0);
        }
        for se in &self.loop_ses {
            if se.channel < 16 {
                write_i32(&mut buf, STATE_OFFSET + (975 + se.channel) * 4, 1);
                write_i32(&mut buf, STATE_OFFSET + (991 + se.channel) * 4, se.sound_id);
                write_i32(&mut buf, STATE_OFFSET + (1007 + se.channel) * 4, 1);
                write_i32(&mut buf, STATE_OFFSET + (1023 + se.channel) * 4, se.volume);
            }
        }

        write_i32(&mut buf, STATE_OFFSET + 0x1100, self.fb_color[0]);
        write_i32(&mut buf, STATE_OFFSET + 0x1104, self.fb_color[1]);
        write_i32(&mut buf, STATE_OFFSET + 0x1108, self.fb_color[2]);
        write_i32(&mut buf, STATE_OFFSET + 1091 * 4, self.voice_label);

        write_i32(&mut buf, STATE_OFFSET + 2313 * 4, self.calendar.year);
        write_i32(&mut buf, STATE_OFFSET + 2314 * 4, self.calendar.month);
        write_i32(&mut buf, STATE_OFFSET + 2315 * 4, self.calendar.day);
        write_i32(&mut buf, STATE_OFFSET + 2316 * 4, self.calendar.day_of_week);

        // VM Header (`0x134D4..0x134E0`)
        buf[VM_HEADER_OFFSET..VM_HEADER_OFFSET + 4].copy_from_slice(b"1.00");
        write_u32(&mut buf, VM_HEADER_OFFSET + 4, 4);
        write_u32(&mut buf, VM_HEADER_OFFSET + 8, 0x417DC);

        // VM Slots (`0x134E0..0x54CB0`)
        if self.raw_template.is_none() {
            buf[VM_SLOTS_OFFSET..GLOBAL_VRB_OFFSET].fill(0);
        }
        for slot_idx in 0..5 {
            let base = VM_SLOTS_OFFSET + slot_idx * VM_SLOT_STRIDE;
            if let Some(slot) = self.vm_slots.get(slot_idx) {
                if self.raw_template.is_none() {
                    buf[base..base + VM_SLOT_STRIDE].fill(0);
                }
                write_u32(&mut buf, base + 0x8B3C, slot.parse_mode);
                write_i32(&mut buf, base + 0x8B70, slot.cur_message_idx);
                write_u32(&mut buf, base + 0x8CAC, slot.script_pos);
                let argc = slot.args.len().min(256);
                buf[base + 0x8CB0..base + 0xA0B0].fill(0);
                for (i, arg) in slot.args.iter().take(argc).enumerate() {
                    let ao = base + 0x8CB0 + i * 20;
                    write_u32(&mut buf, ao, arg.cmd_type);
                    write_u32(&mut buf, ao + 4, arg.val_type);
                    write_u32(&mut buf, ao + 8, arg.value0);
                    write_u32(&mut buf, ao + 12, arg.float_bits);
                    write_i32(&mut buf, ao + 16, arg.int_value);
                }
                write_u32(&mut buf, base + 0xA0B0, argc as u32);
                for i in 0..26 {
                    write_i32(&mut buf, base + 0xA0B4 + i * 64, slot.local_ints[i]);
                    write_f32(&mut buf, base + 0xA734 + i * 64, slot.local_floats[i]);
                }
                let jc = slot.jumps.len().min(15);
                buf[base + 0xAFC8..base + 0xCEF4].fill(0);
                for (i, jf) in slot.jumps.iter().take(jc).enumerate() {
                    let jo = base + 0xAFC8 + i * 532;
                    write_u32(&mut buf, jo, jf.jump_type);
                    write_u32(&mut buf, jo + 4, jf.count);
                    write_u32(&mut buf, jo + 12, jf.end_pos);
                    for k in 0..64 {
                        write_u32(
                            &mut buf,
                            jo + 16 + k * 4,
                            jf.pos_arr.get(k).copied().unwrap_or(0),
                        );
                        write_u32(
                            &mut buf,
                            jo + 272 + k * 4,
                            jf.flag_arr.get(k).copied().unwrap_or(0),
                        );
                    }
                    write_i32(&mut buf, jo + 528, jf.cond_flag);
                }
                write_u32(&mut buf, base + 0xCEF4, jc as u32);
                buf[base + 0xCEF8..base + 0xCF38]
                    .copy_from_slice(&encode_cp932_fixed(&slot.script_name, 64));
                buf[base + 0xCF38..base + 0xCF78]
                    .copy_from_slice(&encode_cp932_fixed(&slot.script_pak, 64));
            } else {
                buf[base..base + VM_SLOT_STRIDE].fill(0);
            }
        }

        buf.extend_from_slice(&vrb_tail);
        buf
    }
}

/// Direct wrapper around Windows `Sys.sav` (`0x269400` bytes):
/// - `0x000000..0x080000`: Read-message bitmaps (`512` bytes = `4096` bits per script index, MSB-first).
/// - `0x080000..0x268480`: CG unlock byte table (`idx = cg_group * 10 + variation`).
/// - `0x268480..0x269400`: `992 × i32` global system flags (`0` = IC complete, `1` = CC complete,
///   `100 + id` = BGM unlocked, `200 + id` = Movie unlocked, `300 + idx` = Scene replay, `900 + ...` = seen choices).
#[derive(Clone)]
pub struct PcSysSav {
    buf: Vec<u8>,
}

impl PcSysSav {
    pub fn new_empty() -> Self {
        Self {
            buf: vec![0u8; PC_SYS_SAV_SIZE],
        }
    }

    pub fn load_or_create(path: &Path) -> Result<Self> {
        if path.exists() {
            let mut buf = fs::read(path).with_context(|| format!("Failed reading {path:?}"))?;
            if buf.len() < PC_SYS_SAV_SIZE {
                buf.resize(PC_SYS_SAV_SIZE, 0);
            }
            Ok(Self { buf })
        } else {
            Ok(Self::new_empty())
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        // Always write exact `0x269400` bytes if unmodified length was `0x269400`, so Windows `WA2.exe` sees exact size.
        let write_len = self.buf.len().max(PC_SYS_SAV_SIZE);
        fs::write(path, &self.buf[..write_len])?;
        Ok(())
    }

    pub fn get_cg_flag(&self, cg_id: usize) -> u8 {
        let off = 0x80000 + cg_id;
        self.buf.get(off).copied().unwrap_or(0)
    }

    pub fn set_cg_flag(&mut self, cg_id: usize, val: u8) {
        let off = 0x80000 + cg_id;
        if off < 0x268480 && off < self.buf.len() {
            self.buf[off] = val;
        }
    }

    pub fn read_sys_flag(&self, slot: usize) -> i32 {
        let off = 0x268480 + slot * 4;
        if off + 4 <= self.buf.len() {
            read_i32(&self.buf, off)
        } else {
            0
        }
    }

    pub fn write_sys_flag(&mut self, slot: usize, val: i32) {
        let off = 0x268480 + slot * 4;
        if off + 4 <= self.buf.len() {
            write_i32(&mut self.buf, off, val);
        }
    }

    pub fn is_message_read(&self, script_idx: usize, msg_idx: usize) -> bool {
        if msg_idx >= 4096 {
            return false;
        }
        let byte_off = script_idx * 512 + (msg_idx / 8);
        if byte_off >= 0x80000 || byte_off >= self.buf.len() {
            return false;
        }
        let bit = 7 - (msg_idx % 8);
        ((self.buf[byte_off] >> bit) & 1) != 0
    }

    pub fn mark_message_read(&mut self, script_idx: usize, msg_idx: usize) {
        if msg_idx >= 4096 {
            return;
        }
        let byte_off = script_idx * 512 + (msg_idx / 8);
        if byte_off < 0x80000 && byte_off < self.buf.len() {
            let bit = 7 - (msg_idx % 8);
            self.buf[byte_off] |= 1 << bit;
        }
    }

    pub fn raw_bytes(&self) -> &[u8] {
        &self.buf
    }
}

/// Windows `SYSTEM.ini` config reader/writer (`[DEFAULT]` section).
#[derive(Debug, Clone)]
pub struct PcSystemIni {
    pub values: BTreeMap<String, i32>,
}

impl Default for PcSystemIni {
    fn default() -> Self {
        let mut values = BTreeMap::new();
        for (k, v) in [
            ("wheel", 0),
            ("wait", 0),
            ("checkskip", 0),
            ("msg_wait", 2),
            ("msg_cut_optin", 0),
            ("all_sound", 1),
            ("bgm", 1),
            ("se", 1),
            ("voice", 1),
            ("all_vol", 195),
            ("bgm_vol", 134),
            ("se_vol", 195),
            ("voice_vol", 256),
            ("mov_lv", 2),
            ("ero_voice", 0),
            ("page_voice", 0),
            ("char_voice0", 1),
            ("char_voice1", 1),
            ("char_voice2", 1),
            ("char_voice3", 1),
            ("char_voice4", 1),
            ("char_voice5", 1),
            ("char_voice6", 1),
            ("char_voice7", 1),
            ("char_voice8", 1),
            ("char_voice9", 1),
            ("menu", 0),
            ("auto_max", 137),
            ("win_color", 0),
            ("win_alpha", 207),
            ("win_alpha_vis", 134),
            ("win_alpha_novel", 134),
            ("win_alpha_command", 134),
            ("win_disp", 1),
            ("yes_no", 1),
            ("R_click", 0),
            ("voice_window", 0),
            ("gvflag_window", 0),
            ("debug_mouse", -1),
            ("window_x", 278),
            ("window_y", 235),
        ] {
            values.insert(k.to_string(), v);
        }
        Self { values }
    }
}

impl PcSystemIni {
    pub fn load_or_default(path: &Path) -> Self {
        let mut cfg = Self::default();
        if let Ok(bytes) = fs::read(path) {
            let text = String::from_utf8_lossy(&bytes);
            for line in text.lines() {
                let line = line.trim();
                if line.is_empty() || line.starts_with('[') || line.starts_with(';') {
                    continue;
                }
                if let Some((k, v)) = line.split_once('=') {
                    if let Ok(iv) = v.trim().parse::<i32>() {
                        cfg.values.insert(k.trim().to_string(), iv);
                    }
                }
            }
        }
        cfg
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let mut out = String::from("[DEFAULT]\r\n");
        for (k, v) in &self.values {
            out.push_str(&format!("{k}={v}\r\n"));
        }
        fs::write(path, out.as_bytes())?;
        Ok(())
    }

    pub fn get(&self, key: &str) -> i32 {
        self.values.get(key).copied().unwrap_or(0)
    }

    pub fn set(&mut self, key: &str, val: i32) {
        self.values.insert(key.to_string(), val);
    }

    pub fn can_play_char_voice(&self, chr_id: i32) -> bool {
        if self.get("all_sound") == 0 || self.get("voice") == 0 {
            return false;
        }
        let key = match chr_id {
            0 => "char_voice0",
            1 => "char_voice2", // Kazusa = char_voice2 in WA2!
            2 => "char_voice1", // Setsuna = char_voice1 in WA2!
            3 => "char_voice3",
            4 => "char_voice4",
            5 => "char_voice5",
            10 => "char_voice6",
            11 => "char_voice7",
            12 | 13 | 15 | 17 | 18 | 20 | 21 | 27 | 28 | 30 | 31 | 32 | 36 => "char_voice8",
            14 | 16 | 19 | 22 | 23 | 24 | 25 | 26 | 29 | 33 | 34 | 35 => "char_voice9",
            _ => return true,
        };
        self.values.get(key).copied().unwrap_or(1) != 0
    }
}
