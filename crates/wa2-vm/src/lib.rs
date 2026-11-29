//! Complete Leaf `.bnr` (`LSCR`) virtual machine, stage state machine, and Windows `.sav` serializer.

mod ops;
mod snapshot;
mod syscalls;
pub mod tables;
pub mod text;
pub mod types;

pub use types::*;

use anyhow::{Context, Result};
use std::collections::BTreeMap;
use std::sync::Arc;
use wa2_formats::{
    save::{CalendarDate, PcSysSav, PcSystemIni},
    script::{parse_bnr_entry_points, GlobalVarDef},
    tables::EngineTables,
    w2p::W2pVfs,
};

use text::layout_leaf_text;

pub struct Wa2Vm {
    pub stack: Vec<ScriptFrame>,
    pub global_var_defs: Vec<GlobalVarDef>,
    pub game_flags: Vec<i32>,
    pub sys_sav: PcSysSav,
    pub prefs: PcSystemIni,
    pub tables: Arc<EngineTables>,
    pub commands: Vec<EngineCommand>,

    pub adv_state: AdvState,
    pub adv_visible: bool,
    pub novel_mode: bool,
    pub novel_alpha: f32,
    pub ero_mode: bool,
    pub demo_mode: bool,
    pub replay_mode: i32,
    pub skip_mode: bool,
    pub ctrl_held_skip: bool,
    pub auto_mode: bool,
    pub auto_timer: Option<f32>,
    pub skip_disable: bool,
    pub is_click_this_frame: bool,

    pub script_idx: usize,
    pub cur_message_idx: i32,
    pub has_read_message: bool,
    pub speaker: String,
    pub text: String,
    pub text_segment: usize,
    pub text_progress: f32,
    pub parse_mode: i32,
    pub wait_key: bool,

    pub bg_path: String,
    pub bg_id: i32,
    pub bg_type: i32,
    pub bg_show: bool,
    pub bg_offset: (f32, f32),
    pub bg_scale: (f32, f32),
    pub bg_pan: Option<((f32, f32), (f32, f32), f32, f32)>,
    pub bg_zoom: Option<((f32, f32), (f32, f32), f32, f32)>,
    pub bg_transition: Option<BgTransition>,

    pub time_mode: i32,
    pub effect_amp: String,
    pub fb_color: [f32; 3],
    pub fb_anim: Option<([f32; 3], [f32; 3], f32, f32)>,

    pub staged_chars: Vec<(i32, i32, usize)>,
    pub active_chars: Vec<ActiveChar>,
    pub bmps: BTreeMap<i32, BmpOverlay>,
    pub shake: Option<ShakeAnim>,
    pub weather: Option<WeatherState>,

    pub bgm_id: i32,
    pub bgm_loop: i32,
    pub bgm_vol: i32,
    pub loop_ses: BTreeMap<usize, (i32, i32)>,
    pub voice_label: i32,
    pub line_voices: Vec<VoiceInfo>,
    pub backlogs: Vec<BacklogEntry>,

    pub choices: Vec<ChoiceItem>,
    pub select_showing: bool,
    pub select_sys_slot: usize,

    pub calendar: CalendarDate,
    pub wait_state: Option<WaitState>,
    pub clock_ms: u64,
    pub timer_start_ms: u64,
}

impl Wa2Vm {
    pub fn new(sys_sav: PcSysSav, prefs: PcSystemIni) -> Self {
        Self::with_tables(sys_sav, prefs, Arc::new(EngineTables::default()))
    }

    pub fn with_tables(sys_sav: PcSysSav, prefs: PcSystemIni, tables: Arc<EngineTables>) -> Self {
        Self {
            stack: Vec::new(),
            global_var_defs: Vec::new(),
            game_flags: vec![0; 29],
            sys_sav,
            prefs,
            tables,
            commands: Vec::new(),
            adv_state: AdvState::End,
            adv_visible: false,
            novel_mode: false,
            novel_alpha: 1.0,
            ero_mode: false,
            demo_mode: false,
            replay_mode: 0,
            skip_mode: false,
            ctrl_held_skip: false,
            auto_mode: false,
            auto_timer: None,
            skip_disable: false,
            is_click_this_frame: false,
            script_idx: 0,
            cur_message_idx: 0,
            has_read_message: false,
            speaker: String::new(),
            text: String::new(),
            text_segment: 0,
            text_progress: 0.0,
            parse_mode: 2,
            wait_key: false,
            bg_path: String::new(),
            bg_id: -1,
            bg_type: 0,
            bg_show: false,
            bg_offset: (0.0, 0.0),
            bg_scale: (1.0, 1.0),
            bg_pan: None,
            bg_zoom: None,
            bg_transition: None,
            time_mode: 0,
            effect_amp: String::new(),
            fb_color: [0.5, 0.5, 0.5],
            fb_anim: None,
            staged_chars: Vec::new(),
            active_chars: Vec::new(),
            bmps: BTreeMap::new(),
            shake: None,
            weather: None,
            bgm_id: -1,
            bgm_loop: 1,
            bgm_vol: 255,
            loop_ses: BTreeMap::new(),
            voice_label: 1001,
            line_voices: Vec::new(),
            backlogs: Vec::new(),
            choices: Vec::new(),
            select_showing: false,
            select_sys_slot: 900,
            calendar: CalendarDate::default(),
            wait_state: None,
            clock_ms: 0,
            timer_start_ms: 0,
        }
    }

    pub fn can_skip(&self) -> bool {
        (self.skip_mode || self.ctrl_held_skip)
            && (self.has_read_message || self.prefs.get("msg_cut_optin") == 1)
            && !self.skip_disable
    }

    pub fn animations_blocking(&self) -> bool {
        self.bg_transition.is_some()
            || self.fb_anim.is_some()
            || self.shake.is_some()
            || self
                .active_chars
                .iter()
                .any(|c| c.fade_elapsed < c.fade_duration)
    }

    pub fn finish_all_animations(&mut self) {
        self.bg_transition = None;
        if let Some((_, dst, _, _)) = self.fb_anim.take() {
            self.fb_color = dst;
        }
        if let Some((_, dst, _, _)) = self.bg_pan.take() {
            self.bg_offset = dst;
        }
        if let Some((_, dst, _, _)) = self.bg_zoom.take() {
            self.bg_scale = dst;
        }
        self.shake = None;
        self.active_chars.retain(|c| !c.exiting);
        for c in &mut self.active_chars {
            c.prev_tex_path = None;
            c.fade_elapsed = c.fade_duration;
        }
    }

    pub fn reset_stage(&mut self, stop_modes: bool) {
        self.staged_chars.clear();
        self.active_chars.clear();
        self.choices.clear();
        self.select_showing = false;
        self.line_voices.clear();
        self.bgm_id = -1;
        self.bg_path.clear();
        self.bg_id = -1;
        self.bg_type = 0;
        self.bg_show = false;
        self.bg_offset = (0.0, 0.0);
        self.bg_scale = (1.0, 1.0);
        self.bg_transition = None;
        self.bg_pan = None;
        self.bg_zoom = None;
        self.novel_mode = false;
        self.novel_alpha = 1.0;
        self.effect_amp.clear();
        self.demo_mode = false;
        self.fb_color = [0.5, 0.5, 0.5];
        self.fb_anim = None;
        self.skip_disable = false;
        self.wait_state = None;
        self.speaker.clear();
        self.text.clear();
        self.text_segment = 0;
        self.text_progress = 0.0;
        self.wait_key = false;
        self.adv_state = AdvState::End;
        self.adv_visible = false;
        self.ero_mode = false;
        self.bmps.clear();
        self.weather = None;
        self.shake = None;
        self.loop_ses.clear();
        if stop_modes {
            self.auto_mode = false;
            self.auto_timer = None;
            self.skip_mode = false;
        }
        self.commands.push(EngineCommand::StopAllAudio);
    }

    pub fn load_script_frame(vfs: &W2pVfs, name: &str, entry_id: i32) -> Result<ScriptFrame> {
        let lower = name.to_lowercase();
        let bnr_key = format!("{lower}.bnr");
        let txt_key = format!("{lower}.txt.json");
        let bnr = vfs
            .read(&bnr_key)?
            .with_context(|| format!("Script bytecode not found: {bnr_key}"))?;
        let points = parse_bnr_entry_points(&bnr)?;
        let texts: Vec<String> = if let Some(tb) = vfs.read(&txt_key)? {
            serde_json::from_slice(&tb)?
        } else {
            Vec::new()
        };
        let pc = points
            .get(&entry_id)
            .or_else(|| points.get(&0))
            .copied()
            .unwrap_or(12);
        Ok(ScriptFrame {
            script_name: lower,
            bnr,
            texts,
            points,
            pc,
            exit: false,
            local_ints: [0; 26],
            local_floats: [0.0; 26],
            jumps: Vec::new(),
            args: Vec::new(),
            last_func_id: 0,
            cur_message_idx: 0,
        })
    }

    /// Load `Global.vrb` definitions (`global.vrb.json`) from the mounted VFS if not yet loaded,
    /// resetting `game_flags` to each variable's `initial_value`.
    pub fn load_global_vars(&mut self, vfs: &W2pVfs) {
        if self.global_var_defs.is_empty() {
            if let Ok(Some(bytes)) = vfs.read("global.vrb.json") {
                if let Ok(defs) = serde_json::from_slice::<Vec<GlobalVarDef>>(&bytes) {
                    if !defs.is_empty() {
                        self.global_var_defs = defs;
                    }
                }
            }
        }
        let len = self.global_var_defs.len().max(29);
        self.game_flags = vec![0; len];
        for (i, def) in self.global_var_defs.iter().enumerate() {
            self.game_flags[i] = def.initial_value;
        }
    }

    pub fn start_script(&mut self, vfs: &W2pVfs, name: &str, entry_id: i32) -> Result<()> {
        self.reset_stage(true);
        self.calendar = CalendarDate::default();
        self.load_global_vars(vfs);
        self.backlogs.clear();
        self.stack.clear();
        let frame = Self::load_script_frame(vfs, name, entry_id)?;
        self.update_script_idx(&frame.script_name);
        if let Ok(num) = frame
            .script_name
            .split('_')
            .next()
            .unwrap_or("1001")
            .parse::<i32>()
        {
            self.voice_label = num;
        }
        self.stack.push(frame);
        Ok(())
    }

    pub(crate) fn update_script_idx(&mut self, script_name: &str) {
        let lower = script_name.to_lowercase();
        if let Some(pos) = self.tables.script_list.iter().position(|s| s == &lower) {
            if pos != self.script_idx {
                if matches!(pos, 29..=31) {
                    self.sys_sav
                        .mark_message_read(self.script_idx, self.cur_message_idx.max(0) as usize);
                } else {
                    self.cur_message_idx = 0;
                    self.script_idx = pos;
                }
            }
            self.has_read_message = self
                .sys_sav
                .is_message_read(self.script_idx, self.cur_message_idx.max(0) as usize);
        }
    }

    /// Execute `.bnr` instructions until the VM yields for dialogue, choice, timer, transition, or video.
    pub fn run_until_yield(&mut self, vfs: &W2pVfs) -> Result<()> {
        let mut safety_steps = 0usize;
        while !self.stack.is_empty() && safety_steps < 200_000 {
            safety_steps += 1;
            let cont = self.step_one_instruction(vfs)?;

            if let Some(frame) = self.stack.last_mut() {
                while let Some(top_j) = frame.jumps.last() {
                    if (2..=7).contains(&top_j.jump_type) && top_j.end_pos == frame.pc {
                        frame.jumps.pop();
                    } else {
                        break;
                    }
                }
            }

            let frame_done = self
                .stack
                .last()
                .map(|f| f.exit || (f.pc as usize) >= f.bnr.len())
                .unwrap_or(false);
            if frame_done {
                if self.stack.len() > 1 {
                    self.stack.pop();
                    if let Some(caller) = self.stack.last() {
                        let cname = caller.script_name.clone();
                        self.update_script_idx(&cname);
                    }
                    continue;
                } else {
                    self.stack.clear();
                    self.commands.push(EngineCommand::OpenTitleMenu);
                    break;
                }
            }
            if !cont {
                break;
            }
        }
        Ok(())
    }

    fn step_one_instruction(&mut self, vfs: &W2pVfs) -> Result<bool> {
        let Some(f) = self.stack.last_mut() else {
            return Ok(false);
        };
        if f.script_name == "2313" && f.pc == 215_304 {
            f.pc = 215_300;
        }
        let cmd = f.read_u32();
        match cmd {
            0 => self.exec_jump_flag(),
            1..=3 => {
                if let Some(f) = self.stack.last_mut() {
                    let v = f.read_u32() as i32;
                    f.args.push(VmVar {
                        cmd_type: cmd,
                        val_type: -1,
                        value0: 0,
                        int_val: v,
                        float_val: 0.0,
                    });
                }
                Ok(true)
            }
            4 => {
                let Some(f) = self.stack.last_mut() else {
                    return Ok(false);
                };
                let func_id = f.read_u32();
                f.last_func_id = func_id;
                self.exec_syscall(vfs, func_id)
            }
            5 => {
                if let Some(f) = self.stack.last_mut() {
                    let vtype = f.read_u32() as i32;
                    let var = if vtype == 4 {
                        VmVar::float_lit(f.read_f32())
                    } else {
                        VmVar {
                            cmd_type: 5,
                            val_type: vtype,
                            value0: 0,
                            int_val: f.read_u32() as i32,
                            float_val: 0.0,
                        }
                    };
                    f.args.push(var);
                }
                Ok(true)
            }
            6 => {
                self.exec_calc();
                Ok(true)
            }
            _ => Ok(true),
        }
    }

    /// Pick choice option `idx` (`0..choices.len()`).
    pub fn choose_option(&mut self, vfs: &W2pVfs, idx: usize) -> Result<()> {
        if !self.select_showing || idx >= self.choices.len() || !self.choices[idx].enabled {
            return Ok(());
        }
        if let Some(target_var) = self.stack.last().and_then(|f| f.args.last().copied()) {
            let updated = self.assign_var(target_var, Wa2Val::Int(idx as i32));
            if let Some(slot) = self.stack.last_mut().and_then(|f| f.args.last_mut()) {
                *slot = updated;
            }
        }
        let prev = self.sys_sav.read_sys_flag(self.select_sys_slot);
        self.sys_sav
            .write_sys_flag(self.select_sys_slot, prev | (1 << idx));
        self.choices.clear();
        self.select_showing = false;
        self.adv_state = AdvState::End;
        self.commands.push(EngineCommand::PlaySysSe { id: 9212 });
        self.run_until_yield(vfs)
    }

    /// Advance dialogue / animations on user click / Enter / Wheel-Down.
    pub fn user_advance(&mut self, vfs: &W2pVfs) -> Result<()> {
        if self.select_showing {
            return Ok(());
        }
        if !self.adv_visible && self.adv_state == AdvState::Hide {
            self.adv_visible = true;
            self.adv_state = AdvState::WaitClick;
            return Ok(());
        }
        if self.skip_mode {
            self.skip_mode = false;
            return Ok(());
        }
        if let Some(ws) = self.wait_state.clone() {
            match ws {
                WaitState::Calendar(_)
                | WaitState::Frames {
                    click_skippable: true,
                    ..
                }
                | WaitState::TimerTargetMs(_) => {
                    self.wait_state = None;
                    self.finish_all_animations();
                    return self.run_until_yield(vfs);
                }
                WaitState::Voice(ch) => {
                    self.wait_state = None;
                    self.commands.push(EngineCommand::StopVoice {
                        channel: ch,
                        fade_secs: 0.05,
                    });
                    self.finish_all_animations();
                    return self.run_until_yield(vfs);
                }
                WaitState::Se(ch) => {
                    self.wait_state = None;
                    self.commands.push(EngineCommand::StopSeChannel {
                        channel: ch,
                        fade_secs: 0.05,
                    });
                    self.finish_all_animations();
                    return self.run_until_yield(vfs);
                }
                _ => {}
            }
        }
        if self.animations_blocking() {
            self.finish_all_animations();
            return self.run_until_yield(vfs);
        }
        if self.adv_state == AdvState::ParseText {
            let layout = self.current_text_layout(-1);
            self.text_progress = 9999.0;
            self.wait_key = layout.wait_key;
            self.adv_state = AdvState::WaitClick;
            return Ok(());
        }
        if self.adv_state == AdvState::WaitClick {
            self.auto_timer = None;
            if self.wait_key {
                self.text_segment += 1;
                self.text_progress = 0.0;
                self.wait_key = false;
                self.adv_state = AdvState::ParseText;
                if let Some(bl) = self.backlogs.last_mut() {
                    bl.segment = self.text_segment;
                }
            } else {
                self.adv_state = AdvState::End;
                self.run_until_yield(vfs)?;
            }
        }
        Ok(())
    }

    pub fn current_text_layout(&self, override_progress: i32) -> text::TextLayoutResult {
        let max_chars = if self.novel_mode { 39 } else { 28 };
        let prog = override_progress.max(-1);
        layout_leaf_text(&self.text, prog, self.text_segment, 28.0, max_chars, 13.0)
    }

    /// Advance timers, animations, typewriter, Auto-mode, and Skip-mode by `dt` seconds.
    pub fn tick(
        &mut self,
        vfs: &W2pVfs,
        dt: f32,
        voice0_remaining: f32,
        voice_active: &dyn Fn(usize) -> bool,
        se_active: &dyn Fn(usize) -> bool,
        movie_playing: bool,
    ) -> Result<()> {
        let dt = dt.clamp(0.0, 0.1);
        self.clock_ms += (dt * 1000.0) as u64;

        if self.can_skip() && !self.select_showing && !movie_playing {
            self.finish_all_animations();
            self.wait_state = None;
            if matches!(self.adv_state, AdvState::ParseText | AdvState::WaitClick) {
                if self.wait_key {
                    self.text_segment += 1;
                    self.wait_key = false;
                    self.text_progress = 9999.0;
                } else {
                    self.adv_state = AdvState::End;
                    self.run_until_yield(vfs)?;
                }
                return Ok(());
            } else if self.adv_state == AdvState::End && !self.stack.is_empty() {
                self.run_until_yield(vfs)?;
                return Ok(());
            }
        }

        if let Some(tr) = &mut self.bg_transition {
            tr.elapsed += dt;
            if tr.elapsed >= tr.duration {
                self.bg_transition = None;
            }
        }
        if let Some((src, dst, el, dur)) = &mut self.fb_anim {
            *el += dt;
            let t = (*el / *dur).clamp(0.0, 1.0);
            for k in 0..3 {
                self.fb_color[k] = src[k] + (dst[k] - src[k]) * t;
            }
            if *el >= *dur {
                self.fb_color = *dst;
                self.fb_anim = None;
            }
        }
        if let Some((src, dst, el, dur)) = &mut self.bg_pan {
            *el += dt;
            let t = (*el / *dur).clamp(0.0, 1.0);
            self.bg_offset = (src.0 + (dst.0 - src.0) * t, src.1 + (dst.1 - src.1) * t);
            if *el >= *dur {
                self.bg_offset = *dst;
                self.bg_pan = None;
            }
        }
        if let Some((src, dst, el, dur)) = &mut self.bg_zoom {
            *el += dt;
            let t = (*el / *dur).clamp(0.0, 1.0);
            self.bg_scale = (src.0 + (dst.0 - src.0) * t, src.1 + (dst.1 - src.1) * t);
            if *el >= *dur {
                self.bg_scale = *dst;
                self.bg_zoom = None;
            }
        }
        if let Some(sh) = &mut self.shake {
            sh.elapsed += dt;
            if sh.elapsed >= sh.duration {
                self.shake = None;
            }
        }
        for c in &mut self.active_chars {
            if c.fade_elapsed < c.fade_duration {
                c.fade_elapsed = (c.fade_elapsed + dt).min(c.fade_duration);
                if c.fade_elapsed >= c.fade_duration {
                    c.prev_tex_path = None;
                }
            }
        }
        self.active_chars
            .retain(|c| !(c.exiting && c.fade_elapsed >= c.fade_duration));

        for bmp in self.bmps.values_mut() {
            if bmp.fade_speed > 0.0 {
                let diff = bmp.target_alpha - bmp.alpha;
                let step = bmp.fade_speed * dt;
                if diff.abs() <= step {
                    bmp.alpha = bmp.target_alpha;
                    bmp.fade_speed = 0.0;
                } else {
                    bmp.alpha += diff.signum() * step;
                }
            }
            if let Some(ani) = &bmp.ani {
                if !ani.frames.is_empty() {
                    bmp.ani_tick_left -= 1;
                    if bmp.ani_tick_left <= 0 {
                        bmp.ani_frame_idx = (bmp.ani_frame_idx + 1) % ani.frames.len();
                        bmp.ani_tick_left = ani.frames[bmp.ani_frame_idx].0.max(1);
                    }
                }
            }
        }

        if let Some(ws) = self.wait_state.clone() {
            let done = match ws {
                WaitState::Frames {
                    rem,
                    click_skippable,
                } => {
                    let next = rem - dt;
                    if next <= 0.0 {
                        true
                    } else {
                        self.wait_state = Some(WaitState::Frames {
                            rem: next,
                            click_skippable,
                        });
                        false
                    }
                }
                WaitState::Calendar(rem) => {
                    let next = rem - dt;
                    if next <= 0.0 {
                        true
                    } else {
                        self.wait_state = Some(WaitState::Calendar(next));
                        false
                    }
                }
                WaitState::TimerTargetMs(t) => self.clock_ms >= t,
                WaitState::Voice(ch) => !voice_active(ch),
                WaitState::Se(ch) => !se_active(ch),
                WaitState::Movie(_) => !movie_playing,
            };
            if done {
                self.wait_state = None;
                self.run_until_yield(vfs)?;
            }
            return Ok(());
        }

        if self.adv_state == AdvState::ParseText {
            let msg_wait = self.prefs.get("msg_wait");
            if msg_wait <= 0 {
                self.text_progress = 9999.0;
            } else {
                let rate = if self.demo_mode { 2.0 } else { msg_wait as f32 };
                self.text_progress += rate * (dt * 60.0);
            }
            let layout = self.current_text_layout(self.text_progress as i32);
            if layout.parse_end {
                self.wait_key = layout.wait_key;
                self.adv_state = if layout.wait_key || self.parse_mode == 2 {
                    AdvState::WaitClick
                } else {
                    AdvState::End
                };
            }
        }

        if self.adv_state == AdvState::WaitClick && (self.auto_mode || self.demo_mode) {
            if let Some(rem) = &mut self.auto_timer {
                *rem -= dt;
                if *rem <= 0.0 && voice0_remaining <= 0.01 {
                    self.auto_timer = None;
                    self.user_advance(vfs)?;
                }
            } else {
                let base_wait = if self.demo_mode {
                    137.0 / 60.0
                } else {
                    (self.prefs.get("auto_max").max(20) as f32) / 60.0
                };
                self.auto_timer = Some(voice0_remaining.max(0.0) + base_wait);
            }
        }

        if self.adv_state == AdvState::End
            && !self.animations_blocking()
            && self.wait_state.is_none()
            && !self.select_showing
            && !self.stack.is_empty()
        {
            self.run_until_yield(vfs)?;
        }

        self.is_click_this_frame = false;
        Ok(())
    }
}
