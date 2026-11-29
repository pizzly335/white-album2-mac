//! Leaf `.bnr` syscall dispatch (`LFScriptFunc` `0x00..0x12` & `LFScriptFuncEx` `0x80..0xEE`).

use anyhow::Result;
use wa2_formats::{image::AniSpec, save::CalendarDate, w2p::W2pVfs};

use crate::{tables, types::*, Wa2Vm};

impl Wa2Vm {
    fn clear_top_args(&mut self) {
        if let Some(f) = self.stack.last_mut() {
            f.args.clear();
        }
    }

    fn push_top_arg(&mut self, var: VmVar) {
        if let Some(f) = self.stack.last_mut() {
            f.args.push(var);
        }
    }

    pub(crate) fn exec_syscall(&mut self, vfs: &W2pVfs, func_id: u32) -> Result<bool> {
        match func_id {
            0x00 => {
                let (target, entry_id) = (self.arg_str(0), self.arg_i32(1, 0));
                self.reset_stage(false);
                self.stack.clear();
                let frame = Self::load_script_frame(vfs, &target, entry_id)?;
                self.update_script_idx(&frame.script_name);
                if let Ok(num) = frame
                    .script_name
                    .split('_')
                    .next()
                    .unwrap_or("")
                    .parse::<i32>()
                {
                    self.voice_label = num;
                }
                self.stack.push(frame);
                Ok(false)
            }
            0x01 => {
                let (target, entry_id) = (self.arg_str(0), self.arg_i32(1, 0));
                let frame = Self::load_script_frame(vfs, &target, entry_id)?;
                self.update_script_idx(&frame.script_name);
                self.stack.push(frame);
                Ok(false)
            }
            0x02 => {
                let entry_id = self.arg_i32(0, 0);
                let Some(cur_name) = self.stack.last().map(|f| f.script_name.clone()) else {
                    return Ok(false);
                };
                let frame = Self::load_script_frame(vfs, &cur_name, entry_id)?;
                self.stack.push(frame);
                Ok(false)
            }
            0x03 | 0x05 => Ok(false),
            0x04 | 0x08 | 0x0F | 0x10 | 0x12 => Ok(true),
            0x06 => {
                if let Some(v) = self.stack.last_mut().and_then(|f| f.args.pop()) {
                    let iv = self.eval_var(&v).as_i32();
                    self.push_top_arg(VmVar::int_lit(iv));
                }
                Ok(true)
            }
            0x07 => {
                if let Some(v) = self.stack.last_mut().and_then(|f| f.args.pop()) {
                    let fv = self.eval_var(&v).as_f32();
                    self.push_top_arg(VmVar::float_lit(fv));
                }
                Ok(true)
            }
            0x09..=0x0E | 0x11 => {
                if let Some(v) = self.stack.last_mut().and_then(|f| f.args.pop()) {
                    let fv = self.eval_var(&v).as_f32();
                    let out = match func_id {
                        0x09 => fv.to_radians().sin(),
                        0x0A => fv.to_radians().cos(),
                        0x0B => fv.to_radians().tan(),
                        0x0C => fv.clamp(-1.0, 1.0).asin().to_degrees(),
                        0x0D => fv.clamp(-1.0, 1.0).acos().to_degrees(),
                        0x0E => fv.atan().to_degrees(),
                        _ => fv.max(0.0).sqrt(),
                    };
                    self.push_top_arg(VmVar::float_lit(out));
                }
                Ok(true)
            }

            // --- Extended LFScriptFuncEx (0x80..0xEE) ---
            0x80 | 0x81 => Ok(true),
            0x82 | 0x83 | 0x85 => self.sys_set_message(func_id),
            0x84 => {
                if self.prefs.get("page_voice") == 1 {
                    self.commands.push(EngineCommand::StopVoice {
                        channel: 0,
                        fade_secs: 0.0,
                    });
                }
                self.line_voices.clear();
                self.speaker.clear();
                Ok(true)
            }
            0x86 => {
                self.skip_disable = false;
                Ok(true)
            }
            0x87 | 0x8E | 0x91 | 0xE0 => Ok(false),
            0x88 => {
                self.demo_mode = self.arg_i32(0, 0) > 0;
                if self.demo_mode {
                    self.auto_mode = false;
                    self.auto_timer = None;
                }
                Ok(true)
            }
            0x89 => {
                let lbl = self.arg_i32(1, -1);
                if lbl != -1 {
                    self.voice_label = lbl;
                }
                Ok(true)
            }
            0x8A => {
                let (chr, vol, lp) = (
                    self.arg_i32(0, 0),
                    self.arg_i32(1, 256),
                    self.arg_i32(2, 0) == 1,
                );
                let (ch, id) = (self.arg_i32(3, 0).max(0) as usize, self.arg_i32(4, 0));
                self.emit_voice(self.voice_label, id, chr, vol, lp, ch, true);
                Ok(true)
            }
            0x8B => {
                let (chr, id, raw_lbl) =
                    (self.arg_i32(0, 0), self.arg_i32(1, 0), self.arg_i32(2, -1));
                let label = if raw_lbl == -1 {
                    self.voice_label
                } else {
                    raw_lbl
                };
                let (vol, lp, ch) = (
                    self.arg_i32(3, 256),
                    self.arg_i32(4, 0) == 1,
                    self.arg_i32(5, 0).max(0) as usize,
                );
                self.emit_voice(label, id, chr, vol, lp, ch, false);
                Ok(true)
            }
            0x8C => {
                let ch = self.arg_i32(1, 0).max(0) as usize;
                self.clear_top_args();
                if !self.can_skip() {
                    self.wait_state = Some(WaitState::Voice(ch));
                    Ok(false)
                } else {
                    Ok(true)
                }
            }
            0x8D => {
                let (fade, ch) = (
                    self.arg_i32(0, 0) as f32 / 60.0,
                    self.arg_i32(1, 0).max(0) as usize,
                );
                self.commands.push(EngineCommand::StopVoice {
                    channel: ch,
                    fade_secs: fade,
                });
                Ok(true)
            }
            0x8F => {
                self.adv_visible = false;
                self.adv_state = AdvState::End;
                Ok(false)
            }
            0x90 | 0xDF => {
                let is_str = self
                    .stack
                    .last()
                    .and_then(|f| f.args.first())
                    .map(|v| v.cmd_type == 3)
                    .unwrap_or(false);
                self.speaker = if is_str {
                    self.arg_str(0)
                } else {
                    String::new()
                };
                Ok(true)
            }
            0x92..=0x95 | 0xE1..=0xE4 => self.sys_set_bg_or_cg(vfs, func_id),
            0x96 | 0xE7 => {
                let (stype, strength, frames) = (
                    self.arg_i32(0, 0),
                    self.arg_i32(1, 0) as f32,
                    self.arg_i32(2, 0).max(0),
                );
                if !self.can_skip() && frames > 0 && strength > 0.0 {
                    self.shake = Some(ShakeAnim {
                        shake_type: stype,
                        strength,
                        elapsed: 0.0,
                        duration: frames as f32 / 60.0,
                    });
                    Ok(false)
                } else {
                    Ok(true)
                }
            }
            0x97 => {
                self.shake = None;
                Ok(true)
            }
            0x98 | 0x99 => {
                let base = usize::from(func_id == 0x98);
                let frames = self.arg_i32(base, 0);
                let dst = [
                    self.arg_i32(base + 1, 128) as f32 / 255.0,
                    self.arg_i32(base + 2, 128) as f32 / 255.0,
                    self.arg_i32(base + 3, 128) as f32 / 255.0,
                ];
                let dur = if self.can_skip() {
                    0.0
                } else {
                    frames.max(0) as f32 / 60.0
                };
                if dur > 0.0 {
                    self.fb_anim = Some((self.fb_color, dst, 0.0, dur));
                    Ok(false)
                } else {
                    self.fb_color = dst;
                    Ok(true)
                }
            }
            0x9A => {
                let (cid, no, pos) = (
                    self.arg_i32(0, 0),
                    self.arg_i32(1, 0),
                    self.arg_i32(2, 1).clamp(0, 10) as usize,
                );
                let dur = if self.can_skip() {
                    0.0
                } else {
                    self.arg_i32(5, 0).max(0) as f32 / 60.0
                };
                self.stage_char(cid, no, pos);
                self.commit_staged_chars(dur);
                Ok(dur == 0.0)
            }
            0x9B => {
                self.stage_char(
                    self.arg_i32(0, 0),
                    self.arg_i32(1, 0),
                    self.arg_i32(2, 1).clamp(0, 10) as usize,
                );
                Ok(true)
            }
            0x9C => {
                let cid = self.arg_i32(0, -1);
                let dur = if self.can_skip() {
                    0.0
                } else {
                    self.arg_i32(2, 0).max(0) as f32 / 60.0
                };
                self.unstage_char(cid);
                self.commit_staged_chars(dur);
                Ok(dur == 0.0)
            }
            0x9D => {
                self.unstage_char(self.arg_i32(0, -1));
                Ok(true)
            }
            0x9E => {
                let (id, fade, lp, vol) = (
                    self.arg_i32(0, -1),
                    self.arg_i32(1, 0).max(0) as f32 / 60.0,
                    self.arg_i32(2, 1),
                    self.arg_i32(3, 255),
                );
                if id <= 0 {
                    self.bgm_id = -1;
                    self.commands
                        .push(EngineCommand::StopBgm { fade_secs: fade });
                } else {
                    self.bgm_id = id;
                    self.bgm_loop = lp;
                    self.bgm_vol = vol;
                    self.sys_sav.write_sys_flag(100 + id as usize, 1);
                    self.commands.push(EngineCommand::PlayBgm {
                        id,
                        loop_flag: lp != 0,
                        volume: vol,
                        fade_secs: fade,
                    });
                }
                Ok(true)
            }
            0x9F => {
                let fade = self.arg_i32(0, 0).max(0) as f32 / 60.0;
                self.bgm_id = -1;
                self.commands
                    .push(EngineCommand::StopBgm { fade_secs: fade });
                Ok(true)
            }
            0xA0 | 0xA2 | 0xA3 | 0xE8 => Ok(true),
            0xA1 => {
                let (vol, fade) = (
                    self.arg_i32(0, 255),
                    self.arg_i32(1, 0).max(0) as f32 / 60.0,
                );
                self.bgm_vol = vol;
                self.commands.push(EngineCommand::SetBgmVolume {
                    volume: vol,
                    fade_secs: fade,
                });
                Ok(true)
            }
            0xA4 => {
                let (id, vol) = (self.arg_i32(0, 0), self.arg_i32(1, 255));
                self.clear_top_args();
                if !self.can_skip() {
                    self.commands
                        .push(EngineCommand::PlaySeOneShot { id, volume: vol });
                }
                Ok(true)
            }
            0xA5 => {
                let ch = self.arg_i32(0, 0).clamp(0, 15) as usize;
                let (id, fade, lp, vol) = (
                    self.arg_i32(1, 0),
                    self.arg_i32(2, 0).max(0) as f32 / 60.0,
                    self.arg_i32(3, 0) != 0,
                    self.arg_i32(4, 255),
                );
                self.clear_top_args();
                if lp {
                    self.loop_ses.insert(ch, (id, vol));
                } else {
                    self.loop_ses.remove(&ch);
                }
                self.commands.push(EngineCommand::PlaySeChannel {
                    channel: ch,
                    id,
                    loop_flag: lp,
                    fade_secs: fade,
                    volume: vol,
                });
                Ok(true)
            }
            0xA6 => {
                let (ch, fade) = (self.arg_i32(0, 0), self.arg_i32(1, 0).max(0) as f32 / 60.0);
                self.clear_top_args();
                let range = if ch < 0 {
                    0..16
                } else {
                    (ch as usize).min(15)..((ch as usize).min(15) + 1)
                };
                for c in range {
                    self.loop_ses.remove(&c);
                    self.commands.push(EngineCommand::StopSeChannel {
                        channel: c,
                        fade_secs: fade,
                    });
                }
                Ok(true)
            }
            0xA7 => {
                let ch = self.arg_i32(0, 0).clamp(0, 15) as usize;
                let (vol, fade) = (
                    self.arg_i32(1, 255),
                    self.arg_i32(2, 0).max(0) as f32 / 60.0,
                );
                self.clear_top_args();
                if let Some(entry) = self.loop_ses.get_mut(&ch) {
                    entry.1 = vol;
                }
                self.commands.push(EngineCommand::SetSeChannelVolume {
                    channel: ch,
                    volume: vol,
                    fade_secs: fade,
                });
                Ok(true)
            }
            0xA8 | 0xA9 => {
                let ch = self.arg_i32(0, 0).clamp(0, 15) as usize;
                self.clear_top_args();
                if !self.can_skip() {
                    self.wait_state = Some(WaitState::Se(ch));
                    Ok(false)
                } else {
                    Ok(true)
                }
            }
            0xAA => {
                self.time_mode = self.arg_i32(0, 0);
                Ok(true)
            }
            0xAB => Ok(true),
            0xAC => {
                let s = self.arg_str(0).to_lowercase();
                self.effect_amp = if s == "off" { String::new() } else { s };
                Ok(true)
            }
            0xAD | 0xE5 => {
                self.weather = Some(WeatherState {
                    flag: self.arg_i32(0, 0),
                    speed_x: self.arg_i32(1, 0),
                    speed_y: self.arg_i32(2, 0),
                    count: self.arg_i32(3, 100),
                    flag2: self.arg_i32(4, 0),
                    z_index_mode: self.arg_i32(5, 0),
                    turbulence: if func_id == 0xE5 {
                        self.arg_i32(6, 0)
                    } else {
                        0
                    },
                });
                Ok(true)
            }
            0xAE | 0xE6 => {
                if let Some(mut w) = self.weather {
                    let (sx, sy, cnt, idx) = (
                        self.arg_i32(0, -1000),
                        self.arg_i32(1, -1000),
                        self.arg_i32(2, -1000),
                        self.arg_i32(4, -1000),
                    );
                    if sx != -1000 {
                        w.speed_x = sx;
                    }
                    if sy != -1000 {
                        w.speed_y = sy;
                    }
                    if cnt != -1000 {
                        w.count = cnt;
                    }
                    if idx != -1000 {
                        w.z_index_mode = idx;
                    }
                    self.weather = Some(w);
                }
                Ok(true)
            }
            0xAF => {
                self.weather = None;
                Ok(true)
            }
            0xB0..=0xC0 => self.sys_bmp(vfs, func_id),
            0xC1 => {
                let (mv, flag_slot) = (
                    self.arg_str(0).to_lowercase(),
                    self.arg_i32(1, 0).max(0) as usize,
                );
                self.skip_mode = false;
                self.commands.push(EngineCommand::StopAllAudio);
                let already_seen = self.sys_sav.read_sys_flag(flag_slot) == 1;
                if !already_seen {
                    self.sys_sav.write_sys_flag(flag_slot, 1);
                }
                if self.prefs.get("mov_lv") == 0 {
                    Ok(true)
                } else {
                    self.wait_state = Some(WaitState::Movie(mv.clone()));
                    self.commands.push(EngineCommand::PlayMovie {
                        name: mv,
                        can_skip: already_seen,
                    });
                    Ok(false)
                }
            }
            0xC2 | 0xEC => {
                let frames = self.arg_i32(0, 0).max(0);
                let click_skippable = self.arg_i32(1, 0) == 0;
                if !self.can_skip() && frames > 0 {
                    self.wait_state = Some(WaitState::Frames {
                        rem: frames as f32 / 60.0,
                        click_skippable,
                    });
                    Ok(false)
                } else {
                    Ok(true)
                }
            }
            0xC3 => {
                self.timer_start_ms = self.clock_ms;
                Ok(true)
            }
            0xC4 => {
                let target_delta = self.arg_i32(0, 0).max(0) as u64;
                self.clear_top_args();
                let target = self.timer_start_ms + target_delta;
                if !self.can_skip() && self.clock_ms < target {
                    self.wait_state = Some(WaitState::TimerTargetMs(target));
                    Ok(false)
                } else {
                    self.timer_start_ms = self.clock_ms.saturating_sub(target_delta);
                    Ok(true)
                }
            }
            0xC5 => {
                self.commands.push(EngineCommand::OpenTitleMenu);
                Ok(false)
            }
            0xC6 => {
                let slot = self.arg_i32(0, 0);
                let val = if slot == 99 || slot < 0 {
                    0
                } else {
                    self.sys_sav.read_sys_flag(slot as usize)
                };
                self.push_top_arg(VmVar::int_lit(val));
                Ok(true)
            }
            0xC7 => {
                let (slot, val) = (self.arg_i32(0, 0), self.arg_i32(1, 0));
                if slot >= 0 && slot != 99 {
                    self.sys_sav.write_sys_flag(slot as usize, val);
                }
                Ok(true)
            }
            0xC8 | 0xCF => Ok(true),
            0xC9 => {
                let id = (self.arg_i32(0, 0) * 10 + self.arg_i32(1, 0)).max(0) as usize;
                self.sys_sav.set_cg_flag(id, self.arg_i32(2, 1) as u8);
                Ok(true)
            }
            0xCA => {
                let id = 1_000_000 + (self.arg_i32(0, 0) * 10 + self.arg_i32(1, 0)).max(0) as usize;
                self.sys_sav.set_cg_flag(id, self.arg_i32(2, 1) as u8);
                Ok(true)
            }
            0xCB => {
                let (y, m, d, mut dow) = (
                    self.arg_i32(0, 2007),
                    self.arg_i32(1, 11),
                    self.arg_i32(2, 1),
                    self.arg_i32(3, -1),
                );
                if dow == -1 {
                    let (mut yy, mut mm) = (y, m);
                    if mm <= 2 {
                        yy -= 1;
                        mm += 12;
                    }
                    dow = (d + yy + yy / 4 - yy / 100 + yy / 400 + (13 * mm + 8) / 5).rem_euclid(7);
                }
                self.calendar = CalendarDate {
                    year: y,
                    month: m,
                    day: d,
                    day_of_week: dow,
                };
                let dur = if self.can_skip() { 0.4 } else { 4.0 };
                self.wait_state = Some(WaitState::Calendar(dur));
                self.commands.push(EngineCommand::OpenCalendar);
                Ok(false)
            }
            0xCC => {
                let dt = (self.clock_ms.saturating_sub(self.timer_start_ms)) as i32;
                self.push_top_arg(VmVar::int_lit(dt));
                Ok(true)
            }
            0xCD | 0xED | 0xEE => {
                let sk = i32::from(self.can_skip());
                self.push_top_arg(VmVar::int_lit(sk));
                Ok(true)
            }
            0xCE => {
                self.push_top_arg(VmVar::int_lit(i32::from(self.is_click_this_frame)));
                Ok(true)
            }
            0xD0 => {
                let (text, flag_id, cmp_val, v3) = (
                    self.arg_str(0),
                    self.arg_i32(1, 99),
                    self.arg_i32(2, 0),
                    self.arg_i32(3, 0),
                );
                let actual = if flag_id == 99 || flag_id < 0 {
                    0
                } else {
                    self.sys_sav.read_sys_flag(flag_id as usize)
                };
                self.choices.push(ChoiceItem {
                    text,
                    flag_id,
                    cmp_val,
                    v3,
                    enabled: actual == cmp_val,
                    already_seen: false,
                });
                Ok(true)
            }
            0xD1 => {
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
                for (i, ch) in self.choices.iter_mut().enumerate() {
                    ch.already_seen = (mask & (1 << i)) != 0;
                }
                self.select_showing = true;
                self.skip_mode = false;
                Ok(false)
            }
            0xD2 => {
                let (tx, ty, frames) = (
                    self.arg_i32(0, 0) as f32,
                    self.arg_i32(1, 0) as f32,
                    self.arg_i32(2, 0).max(0),
                );
                if frames == 0 || self.can_skip() {
                    self.bg_offset = (tx, ty);
                } else {
                    self.bg_pan = Some((self.bg_offset, (tx, ty), 0.0, frames as f32 / 60.0));
                }
                Ok(true)
            }
            0xD3 => {
                let (sx, sy, frames) = (
                    self.arg_f32(0, 1.0).max(0.01),
                    self.arg_f32(1, 1.0).max(0.01),
                    self.arg_i32(2, 0).max(0),
                );
                if frames == 0 || self.can_skip() {
                    self.bg_scale = (sx, sy);
                } else {
                    self.bg_zoom = Some((self.bg_scale, (sx, sy), 0.0, frames as f32 / 60.0));
                }
                Ok(true)
            }
            0xD4 | 0xD7..=0xDA => Ok(true),
            0xD5 | 0xD6 => {
                if let Some((_, dst, _, _)) = self.bg_pan.take() {
                    self.bg_offset = dst;
                }
                if let Some((_, dst, _, _)) = self.bg_zoom.take() {
                    self.bg_scale = dst;
                }
                Ok(true)
            }
            0xDB => {
                self.skip_mode = false;
                self.ctrl_held_skip = false;
                Ok(true)
            }
            0xDC => {
                self.novel_mode = self.arg_i32(0, 0) != 0;
                self.novel_alpha = 1.0;
                Ok(true)
            }
            0xDD => {
                self.ero_mode = self.arg_i32(0, 0) == 1;
                Ok(true)
            }
            0xDE => {
                self.push_top_arg(VmVar::int_lit(self.replay_mode));
                Ok(true)
            }
            0xE9 => {
                self.novel_alpha = 0.0;
                Ok(true)
            }
            0xEA => {
                self.novel_alpha = 1.0;
                Ok(true)
            }
            0xEB => {
                let (vol, fade, ch) = (
                    self.arg_i32(0, 256),
                    self.arg_i32(1, 0).max(0) as f32 / 60.0,
                    self.arg_i32(2, 0).max(0) as usize,
                );
                self.commands.push(EngineCommand::SetVoiceVolume {
                    channel: ch,
                    volume: vol,
                    fade_secs: fade,
                });
                Ok(true)
            }
            _ => Ok(true),
        }
    }

    fn sys_set_message(&mut self, func_id: u32) -> Result<bool> {
        let (msg, idx, clear_flag) = (self.arg_str(0), self.arg_i32(1, 0), self.arg_i32(2, 1));
        if func_id == 0x85 {
            self.skip_disable = true;
        }
        self.wait_key = false;
        if clear_flag == 0 {
            self.text
                .push_str(if self.novel_mode && !self.text.is_empty() {
                    "\\k\\n"
                } else {
                    "\\k"
                });
            self.text.push_str(&msg);
        } else {
            self.text = msg;
            self.text_segment = 0;
            self.backlogs.push(BacklogEntry {
                speaker: self.speaker.clone(),
                text: String::new(),
                segment: 0,
                voices: Vec::new(),
            });
            if self.backlogs.len() > 100 {
                self.backlogs.remove(0);
            }
        }
        self.text_progress = 0.0;
        self.parse_mode = if func_id == 0x82 { 1 } else { 2 };
        self.cur_message_idx = idx;
        if let Some(f) = self.stack.last_mut() {
            f.cur_message_idx = idx;
        }
        self.adv_visible = true;
        self.adv_state = if self.can_skip() || self.prefs.get("msg_wait") == 0 {
            AdvState::WaitClick
        } else {
            AdvState::ParseText
        };

        let midx = idx.max(0) as usize;
        if self.sys_sav.is_message_read(self.script_idx, midx) {
            self.has_read_message = true;
        } else {
            self.has_read_message = false;
            self.sys_sav.mark_message_read(self.script_idx, midx);
            if self.prefs.get("msg_cut_optin") == 0 {
                self.skip_mode = false;
            }
        }
        if let Some(bl) = self.backlogs.last_mut() {
            bl.speaker = self.speaker.clone();
            bl.text = self.text.clone();
            bl.segment = self.text_segment;
            bl.voices = self.line_voices.clone();
        }
        Ok(false)
    }

    fn emit_voice(
        &mut self,
        label: i32,
        id: i32,
        chr: i32,
        volume: i32,
        loop_flag: bool,
        channel: usize,
        sync_backlog: bool,
    ) {
        if channel == 0 {
            self.line_voices.push(VoiceInfo {
                label,
                id,
                chr,
                volume,
            });
            if sync_backlog {
                if let Some(bl) = self.backlogs.last_mut() {
                    bl.voices = self.line_voices.clone();
                }
            }
        }
        if !self.can_skip() || self.demo_mode || channel != 0 {
            self.commands.push(EngineCommand::PlayVoice {
                label,
                id,
                chr,
                volume,
                loop_flag,
                channel,
            });
        }
    }

    fn sys_set_bg_or_cg(&mut self, vfs: &W2pVfs, func_id: u32) -> Result<bool> {
        let is_v2_scale = matches!(func_id, 0xE1..=0xE4);
        let keep_chars = matches!(func_id, 0x93 | 0xE2);
        let img_type = match func_id {
            0x94 | 0xE3 => 1,
            0x95 | 0xE4 => 2,
            _ => 0,
        };
        let (efc, b1, b2) = (self.arg_i32(0, 0), self.arg_i32(1, -1), self.arg_i32(2, 0));
        let frames = if self.can_skip() {
            0
        } else {
            self.arg_i32(3, 0).max(0)
        };
        let (off_x, x, y) = (
            self.arg_i32(4, 0) as f32,
            self.arg_i32(5, 0) as f32,
            self.arg_i32(6, 0) as f32,
        );
        let (sx, sy) = if is_v2_scale {
            (self.arg_f32(7, 1.0), self.arg_f32(8, 1.0))
        } else {
            let (w, h) = (self.arg_i32(7, 1280), self.arg_i32(8, 720));
            (
                if w > 0 { w as f32 / 1280.0 } else { 1.0 },
                if h > 0 { h as f32 / 720.0 } else { 1.0 },
            )
        };

        self.finish_all_animations();
        let (prev_path, prev_off, prev_sc) = (self.bg_path.clone(), self.bg_offset, self.bg_scale);

        if b1 >= 0 {
            let id = b1 * 10 + b2;
            self.bg_id = id;
            self.bg_type = img_type;
            self.bg_show = true;
            self.bg_path = match img_type {
                1 => {
                    self.sys_sav.set_cg_flag(id as usize, 1);
                    format!("v{id:06}.tga")
                }
                2 => {
                    self.sys_sav.set_cg_flag(1_000_000 + id as usize, 1);
                    let h_name = format!("h{id:06}.tga");
                    if vfs.exists(&h_name) {
                        h_name
                    } else {
                        format!("v{id:06}.tga")
                    }
                }
                _ => format!("b{b1:04}{b2:01}{:01}.tga", self.time_mode),
            };
        } else if b1 == -2 {
            self.bg_show = false;
            self.bg_path.clear();
        }

        self.bg_offset = (x - off_x, y);
        self.bg_scale = (sx.max(0.01), sy.max(0.01));

        let dur = frames as f32 / 60.0;
        if dur > 0.0 {
            self.bg_transition = Some(BgTransition {
                prev_bg_path: prev_path,
                prev_offset: prev_off,
                prev_scale: prev_sc,
                mask_bmp: (efc >= 128).then(|| format!("f0{:03}.bmp", efc & 0x7F)),
                elapsed: 0.0,
                duration: dur,
            });
        }
        if keep_chars {
            self.commit_staged_chars(dur);
        } else {
            self.clear_all_chars(dur);
        }
        Ok(dur == 0.0)
    }

    fn sys_bmp(&mut self, vfs: &W2pVfs, func_id: u32) -> Result<bool> {
        let slot = self.arg_i32(0, 0);
        match func_id {
            0xB0 | 0xB1 => {
                let (path, z) = (self.arg_str(1).to_lowercase(), self.arg_i32(2, 0));
                let ani = (func_id == 0xB1)
                    .then(|| {
                        vfs.read(&format!("{path}.json"))
                            .ok()
                            .flatten()
                            .and_then(|b| serde_json::from_slice::<AniSpec>(&b).ok())
                    })
                    .flatten();
                let init_ticks = ani
                    .as_ref()
                    .and_then(|a| a.frames.first())
                    .map(|f| f.0)
                    .unwrap_or(1);
                self.bmps.insert(
                    slot,
                    BmpOverlay {
                        id: slot,
                        path,
                        ani,
                        ani_frame_idx: 0,
                        ani_tick_left: init_ticks,
                        visible: true,
                        z_layer: z,
                        blend_mode: 1,
                        alpha: 1.0,
                        target_alpha: 1.0,
                        fade_speed: 0.0,
                        x: 0.0,
                        y: 0.0,
                        scale_x: 1.0,
                        scale_y: 1.0,
                    },
                );
            }
            0xB4 => {
                self.bmps.remove(&slot);
            }
            0xB7 => {
                let disp = self.arg_i32(1, 1) != 0;
                if let Some(b) = self.bmps.get_mut(&slot) {
                    b.visible = disp;
                }
            }
            0xB8 => {
                let z = self.arg_i32(1, 0);
                if let Some(b) = self.bmps.get_mut(&slot) {
                    b.z_layer = z;
                }
            }
            0xB9 => {
                let mode = self.arg_i32(1, 1);
                let alpha = (self.arg_i32(2, 255).clamp(0, 255) as f32) / 255.0;
                let frames = self.arg_i32(3, 0).max(0);
                let skip = self.can_skip();
                if let Some(b) = self.bmps.get_mut(&slot) {
                    b.blend_mode = mode;
                    b.target_alpha = alpha;
                    if frames == 0 || skip {
                        b.alpha = alpha;
                        b.fade_speed = 0.0;
                    } else {
                        b.fade_speed = (alpha - b.alpha).abs() / (frames as f32 / 60.0);
                    }
                }
            }
            0xBC => {
                let (x, y) = (self.arg_f32(1, 0.0), self.arg_f32(2, 0.0));
                if let Some(b) = self.bmps.get_mut(&slot) {
                    b.x = x;
                    b.y = y;
                }
            }
            0xBE => {
                let (x, y, w, h) = (
                    self.arg_f32(1, 0.0),
                    self.arg_f32(2, 0.0),
                    self.arg_f32(3, 1280.0),
                    self.arg_f32(4, 720.0),
                );
                if let Some(b) = self.bmps.get_mut(&slot) {
                    b.x = x;
                    b.y = y;
                    b.scale_x = (w / 1280.0).max(0.01);
                    b.scale_y = (h / 720.0).max(0.01);
                }
            }
            0xBF => {
                let scale = self.arg_f32(3, 1.0);
                if let Some(b) = self.bmps.get_mut(&slot) {
                    b.scale_x = scale;
                    b.scale_y = scale;
                }
            }
            _ => {}
        }
        Ok(true)
    }

    pub(crate) fn stage_char(&mut self, id: i32, no: i32, pos: usize) {
        if no % 10000 == 4000 {
            self.unstage_char(id);
            return;
        }
        self.staged_chars
            .retain(|&(cid, _, cpos)| cid != id && cpos != pos);
        self.staged_chars.push((id, no, pos));
    }

    pub(crate) fn unstage_char(&mut self, id: i32) {
        if id < 0 {
            self.staged_chars.clear();
        } else {
            self.staged_chars.retain(|&(cid, _, _)| cid != id);
        }
    }

    pub(crate) fn commit_staged_chars(&mut self, dur: f32) {
        let mut next_list: Vec<ActiveChar> = Vec::new();
        for &(id, no, pos) in &self.staged_chars {
            let Some(prefix) = tables::char_prefix(id) else {
                continue;
            };
            let tex_path = format!("{prefix}{no:06}.tga");
            let prev_tex = self
                .active_chars
                .iter()
                .find(|c| (c.pos == pos || c.id == id) && !c.exiting)
                .map(|c| c.tex_path.clone());
            let changed = prev_tex.as_deref() != Some(tex_path.as_str());
            next_list.push(ActiveChar {
                id,
                no,
                pos,
                tex_path,
                prev_tex_path: (dur > 0.0 && changed).then_some(prev_tex).flatten(),
                fade_elapsed: 0.0,
                fade_duration: if changed { dur } else { 0.0 },
                exiting: false,
            });
        }
        if dur > 0.0 {
            for old in &self.active_chars {
                if !old.exiting && !next_list.iter().any(|n| n.pos == old.pos || n.id == old.id) {
                    let mut out = old.clone();
                    out.exiting = true;
                    out.fade_elapsed = 0.0;
                    out.fade_duration = dur;
                    next_list.push(out);
                }
            }
        }
        self.active_chars = next_list;
    }

    pub(crate) fn clear_all_chars(&mut self, dur: f32) {
        self.staged_chars.clear();
        if dur <= 0.0 {
            self.active_chars.clear();
        } else {
            self.active_chars.retain(|c| !c.exiting);
            for c in &mut self.active_chars {
                c.exiting = true;
                c.fade_elapsed = 0.0;
                c.fade_duration = dur;
            }
        }
    }
}
