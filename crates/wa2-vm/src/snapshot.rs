//! Exact Windows `save_XX.sav` (`348,112` B) snapshot capture & restore for `Wa2Vm`.

use anyhow::{bail, Result};
use wa2_formats::{
    save::{
        PcSaveData, SaveSystemTime, SavedCharSprite, SavedChoiceOption, SavedLoopSe, SavedVmArg,
        SavedVmSlot,
    },
    script::GlobalVarDef,
    w2p::W2pVfs,
};

use crate::{text::strip_leaf_markup, types::*, Wa2Vm};

impl Wa2Vm {
    /// Snapshot current VM + stage state into a genuine `348,112`-byte Windows `PcSaveData` struct.
    pub fn capture_pc_save(
        &self,
        thumbnail_rgba: Vec<u8>,
        timestamp: SaveSystemTime,
    ) -> PcSaveData {
        let plain = strip_leaf_markup(&self.text);
        let preview_chars: Vec<char> = plain.chars().collect();
        let preview_text = if preview_chars.len() > 12 {
            let mut s: String = preview_chars[..12].iter().collect();
            s.push('…');
            s
        } else {
            plain
        };

        let flag0 = self.game_flags.first().copied().unwrap_or(0);
        let flag4 = self.game_flags.get(4).copied().unwrap_or(0);
        let calendar_stamp = (((flag0 + (self.calendar.month * 100 + self.calendar.day) * 10) * 10)
            + flag4)
            .max(0) as u32;

        let sprites = self
            .active_chars
            .iter()
            .filter(|c| !c.exiting)
            .enumerate()
            .map(|(idx, c)| SavedCharSprite {
                slot_index: idx,
                chr_id: c.id,
                pose_no: c.no,
                pos_slot: c.pos as i32,
                alpha: 255,
            })
            .collect();

        let choices = self
            .choices
            .iter()
            .map(|c| SavedChoiceOption {
                text: c.text.clone(),
                v1: c.flag_id,
                v2: c.cmp_val,
                v3: c.v3,
            })
            .collect();

        let loop_ses = self
            .loop_ses
            .iter()
            .map(|(&ch, &(sid, vol))| SavedLoopSe {
                channel: ch,
                sound_id: sid,
                volume: vol,
            })
            .collect();

        let weather = self
            .weather
            .map(|w| [1, w.flag, w.speed_x, w.speed_y, w.count, w.z_index_mode]);

        // Slot 0 in `WA2.exe` is top of stack (current active script); slots 1..4 are callers
        let vm_slots = self
            .stack
            .iter()
            .rev()
            .take(5)
            .map(|frame| {
                let pmode = if self.select_showing {
                    209
                } else if frame.last_func_id != 0 {
                    frame.last_func_id
                } else {
                    131
                };
                let args = frame
                    .args
                    .iter()
                    .map(|a| SavedVmArg {
                        cmd_type: a.cmd_type,
                        val_type: a.val_type.max(0) as u32,
                        value0: a.value0,
                        float_bits: a.float_val.to_bits(),
                        int_value: a.int_val,
                    })
                    .collect();
                SavedVmSlot {
                    script_name: frame.script_name.clone(),
                    script_pak: String::new(),
                    parse_mode: pmode,
                    cur_message_idx: frame.cur_message_idx,
                    script_pos: frame.pc,
                    args,
                    local_ints: frame.local_ints,
                    local_floats: frame.local_floats,
                    jumps: frame.jumps.clone(),
                }
            })
            .collect();

        let global_vars = self
            .global_var_defs
            .iter()
            .enumerate()
            .map(|(i, def)| {
                (
                    def.name.clone(),
                    self.game_flags.get(i).copied().unwrap_or(0),
                )
            })
            .collect();

        PcSaveData {
            version: 2,
            calendar_stamp,
            timestamp,
            preview_text,
            thumbnail_rgba,
            bg_show: self.bg_show,
            bg_id: self.bg_id,
            bg_type: self.bg_type,
            bg_x: self.bg_offset.0 as i32,
            bg_y: self.bg_offset.1 as i32,
            bg_scale_x: self.bg_scale.0,
            bg_scale_y: self.bg_scale.1,
            time_mode: self.time_mode,
            amp_slots: [String::new(), String::new(), self.effect_amp.clone()],
            sprites,
            text_segment: self.text_segment as u16,
            full_text: self.text.clone(),
            speaker_name: self.speaker.clone(),
            choices,
            novel_mode: self.novel_mode,
            ero_mode: self.ero_mode,
            bgm_id: self.bgm_id,
            bgm_loop: self.bgm_loop,
            bgm_volume: self.bgm_vol,
            loop_ses,
            fb_color: [
                (self.fb_color[0] * 255.0).round() as i32,
                (self.fb_color[1] * 255.0).round() as i32,
                (self.fb_color[2] * 255.0).round() as i32,
            ],
            voice_label: self.voice_label,
            weather,
            calendar: self.calendar,
            vm_slots,
            global_vars,
            raw_template: None,
        }
    }

    /// Restore full VM + stage + audio state from a Windows `PcSaveData` (`save_XX.sav` / `save_Q.sav`).
    pub fn restore_pc_save(&mut self, vfs: &W2pVfs, save: &PcSaveData) -> Result<()> {
        if save.vm_slots.is_empty() {
            bail!("Save contains no VM script frame");
        }
        self.reset_stage(true);
        self.backlogs.clear();
        self.load_global_vars(vfs);

        if self.global_var_defs.is_empty() && !save.global_vars.is_empty() {
            self.global_var_defs = save
                .global_vars
                .iter()
                .enumerate()
                .map(|(index, (name, _))| GlobalVarDef {
                    index,
                    var_type: 3,
                    name: name.clone(),
                    initial_value: 0,
                })
                .collect();
        }
        let needed_len = self
            .global_var_defs
            .len()
            .max(save.global_vars.len())
            .max(29);
        if self.game_flags.len() < needed_len {
            self.game_flags.resize(needed_len, 0);
        }
        for (i, (name, val)) in save.global_vars.iter().enumerate() {
            if let Some(pos) = self.global_var_defs.iter().position(|d| &d.name == name) {
                self.game_flags[pos] = *val;
            } else if i < self.game_flags.len() {
                self.game_flags[i] = *val;
            }
        }

        self.stack.clear();
        for slot in save.vm_slots.iter().rev() {
            let mut frame = Self::load_script_frame(vfs, &slot.script_name, 0)?;
            frame.pc = slot.script_pos;
            frame.last_func_id = slot.parse_mode;
            frame.cur_message_idx = slot.cur_message_idx;
            frame.local_ints = slot.local_ints;
            frame.local_floats = slot.local_floats;
            frame.jumps = slot.jumps.clone();
            frame.args = slot
                .args
                .iter()
                .map(|a| VmVar {
                    cmd_type: if a.cmd_type == 0 { 5 } else { a.cmd_type },
                    val_type: if a.cmd_type == 0 {
                        3
                    } else {
                        a.val_type as i32
                    },
                    value0: a.value0,
                    int_val: a.int_value,
                    float_val: f32::from_bits(a.float_bits),
                })
                .collect();
            self.stack.push(frame);
        }

        let Some(top_script) = self.stack.last().map(|f| f.script_name.clone()) else {
            anyhow::bail!("Save contains no active VM frames");
        };
        self.update_script_idx(&top_script);

        self.calendar = save.calendar;
        self.time_mode = save.time_mode;
        self.voice_label = if save.voice_label > 0 {
            save.voice_label
        } else {
            top_script
                .split('_')
                .next()
                .and_then(|s| s.parse().ok())
                .unwrap_or(1001)
        };
        self.effect_amp = save
            .amp_slots
            .iter()
            .rev()
            .find(|s| !s.is_empty())
            .cloned()
            .unwrap_or_default()
            .to_lowercase();

        self.bg_show = save.bg_show;
        self.bg_id = save.bg_id;
        self.bg_type = save.bg_type;
        self.bg_offset = (save.bg_x as f32, save.bg_y as f32);
        self.bg_scale = (
            if save.bg_scale_x > 0.0 {
                save.bg_scale_x
            } else {
                1.0
            },
            if save.bg_scale_y > 0.0 {
                save.bg_scale_y
            } else {
                1.0
            },
        );
        if self.bg_show && self.bg_id >= 0 {
            self.bg_path = match self.bg_type {
                1 => format!("v{:06}.tga", self.bg_id),
                2 => {
                    let h = format!("h{:06}.tga", self.bg_id);
                    if vfs.exists(&h) {
                        h
                    } else {
                        format!("v{:06}.tga", self.bg_id)
                    }
                }
                _ => format!(
                    "b{:04}{:01}{:01}.tga",
                    self.bg_id / 10,
                    self.bg_id % 10,
                    self.time_mode
                ),
            };
        }

        self.staged_chars.clear();
        self.active_chars.clear();
        for sp in &save.sprites {
            self.stage_char(sp.chr_id, sp.pose_no, sp.pos_slot.clamp(0, 10) as usize);
        }
        self.commit_staged_chars(0.0);

        self.fb_color = if save.fb_color == [0, 0, 0] && self.bg_show {
            [0.5, 0.5, 0.5]
        } else {
            [
                (save.fb_color[0].clamp(0, 255) as f32) / 255.0,
                (save.fb_color[1].clamp(0, 255) as f32) / 255.0,
                (save.fb_color[2].clamp(0, 255) as f32) / 255.0,
            ]
        };

        if let Some(w) = save.weather {
            self.weather = Some(WeatherState {
                flag: w[1],
                speed_x: w[2],
                speed_y: w[3],
                turbulence: 0,
                count: w[4],
                flag2: 0,
                z_index_mode: w[5],
            });
        }

        self.novel_mode = save.novel_mode;
        self.ero_mode = save.ero_mode;
        self.speaker = save.speaker_name.clone();
        self.text = save.full_text.clone();
        self.text_segment = save.text_segment as usize;
        self.text_progress = 9999.0;
        self.cur_message_idx = save.vm_slots[0].cur_message_idx;
        self.parse_mode = if save.vm_slots[0].parse_mode == 0x82 {
            1
        } else {
            2
        };
        self.has_read_message = true;
        self.adv_visible = true;
        self.adv_state = AdvState::WaitClick;
        self.wait_key = self.current_text_layout(-1).wait_key;

        if !self.text.is_empty() {
            self.backlogs.push(BacklogEntry {
                speaker: self.speaker.clone(),
                text: self.text.clone(),
                segment: self.text_segment,
                voices: Vec::new(),
            });
        }

        if !save.choices.is_empty() || save.vm_slots[0].parse_mode == 209 {
            let script_num = self
                .stack
                .last()
                .and_then(|f| f.script_name.split('_').next())
                .and_then(|s| s.parse::<i32>().ok())
                .unwrap_or(0);
            let node_off = self
                .stack
                .last()
                .and_then(|f| f.args.last())
                .map(|v| self.eval_var(v).as_i32())
                .unwrap_or(0);
            let sel_pos = self
                .tables
                .select_scripts
                .iter()
                .position(|&s| s == script_num)
                .unwrap_or(0);
            let sys_slot = 900 + 4 * sel_pos + node_off.max(0) as usize;
            self.select_sys_slot = sys_slot;
            let mask = self.sys_sav.read_sys_flag(sys_slot);

            self.choices = save
                .choices
                .iter()
                .enumerate()
                .map(|(i, c)| {
                    let actual = if c.v1 == 99 || c.v1 < 0 {
                        0
                    } else {
                        self.sys_sav.read_sys_flag(c.v1 as usize)
                    };
                    ChoiceItem {
                        text: c.text.clone(),
                        flag_id: c.v1,
                        cmp_val: c.v2,
                        v3: c.v3,
                        enabled: actual == c.v2,
                        already_seen: (mask & (1 << i)) != 0,
                    }
                })
                .collect();
            self.select_showing = !self.choices.is_empty();
        }

        if save.bgm_id > 0 {
            self.bgm_id = save.bgm_id;
            self.bgm_loop = save.bgm_loop;
            self.bgm_vol = save.bgm_volume;
            self.commands.push(EngineCommand::PlayBgm {
                id: save.bgm_id,
                loop_flag: save.bgm_loop != 0,
                volume: save.bgm_volume,
                fade_secs: 0.0,
            });
        }
        for se in &save.loop_ses {
            self.loop_ses.insert(se.channel, (se.sound_id, se.volume));
            self.commands.push(EngineCommand::PlaySeChannel {
                channel: se.channel,
                id: se.sound_id,
                loop_flag: true,
                fade_secs: 0.0,
                volume: se.volume,
            });
        }
        Ok(())
    }
}
