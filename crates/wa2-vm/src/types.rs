//! Core value, frame, stage, and command types for the Leaf `.bnr` virtual machine.

use std::collections::BTreeMap;
use wa2_formats::{image::AniSpec, save::SavedJumpFrame};

#[derive(Debug, Clone)]
pub enum Wa2Val {
    Int(i32),
    Float(f32),
    Str(String),
}

impl Wa2Val {
    pub fn as_i32(&self) -> i32 {
        match self {
            Wa2Val::Int(v) => *v,
            Wa2Val::Float(f) => *f as i32,
            Wa2Val::Str(s) => s.parse::<i32>().unwrap_or(0),
        }
    }
    pub fn as_f32(&self) -> f32 {
        match self {
            Wa2Val::Int(v) => *v as f32,
            Wa2Val::Float(f) => *f,
            Wa2Val::Str(s) => s.parse::<f32>().unwrap_or(0.0),
        }
    }
    pub fn as_str(&self) -> String {
        match self {
            Wa2Val::Str(s) => s.clone(),
            Wa2Val::Int(v) => v.to_string(),
            Wa2Val::Float(f) => f.to_string(),
        }
    }
    pub fn is_float(&self) -> bool {
        matches!(self, Wa2Val::Float(_))
    }
}

#[derive(Debug, Clone, Copy)]
pub struct VmVar {
    pub cmd_type: u32, // 1=Global, 2=Local, 3=Str, 5=Literal
    pub val_type: i32, // -1/0=Ref, 3=Int, 4=Float
    pub value0: u32,
    pub int_val: i32,
    pub float_val: f32,
}

impl VmVar {
    pub fn int_lit(v: i32) -> Self {
        Self {
            cmd_type: 5,
            val_type: 3,
            value0: 0,
            int_val: v,
            float_val: 0.0,
        }
    }
    pub fn float_lit(v: f32) -> Self {
        Self {
            cmd_type: 5,
            val_type: 4,
            value0: 0,
            int_val: 0,
            float_val: v,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ScriptFrame {
    pub script_name: String,
    pub bnr: Vec<u8>,
    pub texts: Vec<String>,
    pub points: BTreeMap<i32, u32>,
    pub pc: u32,
    pub exit: bool,
    pub local_ints: [i32; 26],
    pub local_floats: [f32; 26],
    pub jumps: Vec<SavedJumpFrame>,
    pub args: Vec<VmVar>,
    pub last_func_id: u32,
    pub cur_message_idx: i32,
}

impl ScriptFrame {
    pub fn read_u32(&mut self) -> u32 {
        let p = self.pc as usize;
        if p + 4 > self.bnr.len() {
            self.pc = self.bnr.len() as u32;
            return 0;
        }
        let v = u32::from_le_bytes([
            self.bnr[p],
            self.bnr[p + 1],
            self.bnr[p + 2],
            self.bnr[p + 3],
        ]);
        self.pc += 4;
        v
    }
    pub fn read_f32(&mut self) -> f32 {
        f32::from_bits(self.read_u32())
    }
}

#[derive(Debug, Clone)]
pub enum EngineCommand {
    PlayBgm {
        id: i32,
        loop_flag: bool,
        volume: i32,
        fade_secs: f32,
    },
    StopBgm {
        fade_secs: f32,
    },
    SetBgmVolume {
        volume: i32,
        fade_secs: f32,
    },
    PlaySeOneShot {
        id: i32,
        volume: i32,
    },
    PlaySeChannel {
        channel: usize,
        id: i32,
        loop_flag: bool,
        fade_secs: f32,
        volume: i32,
    },
    StopSeChannel {
        channel: usize,
        fade_secs: f32,
    },
    SetSeChannelVolume {
        channel: usize,
        volume: i32,
        fade_secs: f32,
    },
    PlayVoice {
        label: i32,
        id: i32,
        chr: i32,
        volume: i32,
        loop_flag: bool,
        channel: usize,
    },
    StopVoice {
        channel: usize,
        fade_secs: f32,
    },
    SetVoiceVolume {
        channel: usize,
        volume: i32,
        fade_secs: f32,
    },
    PlaySysSe {
        id: i32,
    },
    PlayMovie {
        name: String,
        can_skip: bool,
    },
    StopAllAudio,
    OpenTitleMenu,
    OpenCalendar,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdvState {
    ParseText,
    WaitClick,
    End,
    Hide,
}

#[derive(Debug, Clone)]
pub struct ActiveChar {
    pub id: i32,
    pub no: i32,
    pub pos: usize,
    pub tex_path: String,
    pub prev_tex_path: Option<String>,
    pub fade_elapsed: f32,
    pub fade_duration: f32,
    pub exiting: bool,
}

#[derive(Debug, Clone)]
pub struct BgTransition {
    pub prev_bg_path: String,
    pub prev_offset: (f32, f32),
    pub prev_scale: (f32, f32),
    pub mask_bmp: Option<String>,
    pub elapsed: f32,
    pub duration: f32,
}

#[derive(Debug, Clone)]
pub struct ShakeAnim {
    pub shake_type: i32,
    pub strength: f32,
    pub elapsed: f32,
    pub duration: f32,
}

impl ShakeAnim {
    pub fn current_offset(&self) -> (f32, f32) {
        if self.elapsed >= self.duration || self.strength <= 0.0 {
            return (0.0, 0.0);
        }
        let tick = (self.elapsed * 60.0) as i32;
        let cycle = tick / 2;
        let frac = (self.elapsed * 60.0) - (cycle * 2) as f32;
        let amp = if frac <= 1.0 { frac } else { 2.0 - frac } * self.strength;
        match self.shake_type {
            1 | 0x201 => (if cycle % 2 == 0 { -amp } else { amp }, 0.0),
            9 => match cycle % 4 {
                0 => (-amp, 0.0),
                1 => (amp, 0.0),
                2 => (0.0, -amp),
                _ => (0.0, amp),
            },
            _ => (0.0, 0.0),
        }
    }
}

#[derive(Debug, Clone)]
pub struct BmpOverlay {
    pub id: i32,
    pub path: String,
    pub ani: Option<AniSpec>,
    pub ani_frame_idx: usize,
    pub ani_tick_left: i32,
    pub visible: bool,
    pub z_layer: i32,
    pub blend_mode: i32, // 1=alpha, 3=add, 4=luma, 6=inv-luma
    pub alpha: f32,
    pub target_alpha: f32,
    pub fade_speed: f32,
    pub x: f32,
    pub y: f32,
    pub scale_x: f32,
    pub scale_y: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct WeatherState {
    pub flag: i32,
    pub speed_x: i32,
    pub speed_y: i32,
    pub turbulence: i32,
    pub count: i32,
    pub flag2: i32,
    pub z_index_mode: i32,
}

#[derive(Debug, Clone)]
pub struct VoiceInfo {
    pub label: i32,
    pub id: i32,
    pub chr: i32,
    pub volume: i32,
}

#[derive(Debug, Clone)]
pub struct BacklogEntry {
    pub speaker: String,
    pub text: String,
    pub segment: usize,
    pub voices: Vec<VoiceInfo>,
}

#[derive(Debug, Clone)]
pub struct ChoiceItem {
    pub text: String,
    pub flag_id: i32,
    pub cmp_val: i32,
    pub v3: i32,
    pub enabled: bool,
    pub already_seen: bool,
}

#[derive(Debug, Clone)]
pub enum WaitState {
    Frames { rem: f32, click_skippable: bool },
    TimerTargetMs(u64),
    Voice(usize),
    Se(usize),
    Movie(String),
    Calendar(f32),
}
