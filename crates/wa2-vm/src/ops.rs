//! Expression ALU (`cmd 6`) and structured control-flow jumps (`cmd 0`) for `Wa2Vm`.

use anyhow::Result;
use wa2_formats::save::SavedJumpFrame;

use crate::{types::*, Wa2Vm};

impl Wa2Vm {
    pub(crate) fn eval_var(&self, var: &VmVar) -> Wa2Val {
        let top = self.stack.last();
        if var.val_type == 4 {
            return Wa2Val::Float(var.float_val);
        }
        if var.val_type == 3 && var.cmd_type == 5 {
            return Wa2Val::Int(var.int_val);
        }
        match var.cmd_type {
            1 => Wa2Val::Int(
                self.game_flags
                    .get(var.int_val.max(0) as usize)
                    .copied()
                    .unwrap_or(0),
            ),
            2 => {
                let Some(f) = top else { return Wa2Val::Int(0) };
                let idx = var.int_val.max(0) as usize;
                if idx >= 26 {
                    Wa2Val::Float(f.local_floats[(idx - 26) % 26])
                } else {
                    Wa2Val::Int(f.local_ints[idx])
                }
            }
            3 => {
                if var.int_val == 0 {
                    Wa2Val::Str("春希".to_string())
                } else if var.int_val > 0 {
                    let s = top
                        .and_then(|f| f.texts.get(var.int_val as usize))
                        .cloned()
                        .unwrap_or_default();
                    Wa2Val::Str(s)
                } else {
                    Wa2Val::Str(String::new())
                }
            }
            _ => {
                if var.val_type == 4 {
                    Wa2Val::Float(var.float_val)
                } else {
                    Wa2Val::Int(var.int_val)
                }
            }
        }
    }

    pub(crate) fn assign_var(&mut self, mut target: VmVar, val: Wa2Val) -> VmVar {
        match target.cmd_type {
            1 => {
                let idx = target.int_val.max(0) as usize;
                if idx < self.game_flags.len() {
                    self.game_flags[idx] = val.as_i32();
                }
            }
            2 => {
                if let Some(f) = self.stack.last_mut() {
                    let idx = target.int_val.max(0) as usize;
                    if idx >= 26 {
                        f.local_floats[(idx - 26) % 26] = val.as_f32();
                    } else {
                        f.local_ints[idx] = val.as_i32();
                    }
                }
            }
            5 => {
                if val.is_float() {
                    target.val_type = 4;
                    target.float_val = val.as_f32();
                } else {
                    target.val_type = 3;
                    target.int_val = val.as_i32();
                }
            }
            _ => {}
        }
        target
    }

    pub(crate) fn arg_val(&self, idx: usize) -> Option<Wa2Val> {
        self.stack
            .last()
            .and_then(|f| f.args.get(idx))
            .map(|v| self.eval_var(v))
    }
    pub(crate) fn arg_i32(&self, idx: usize, def: i32) -> i32 {
        self.arg_val(idx).map(|v| v.as_i32()).unwrap_or(def)
    }
    pub(crate) fn arg_f32(&self, idx: usize, def: f32) -> f32 {
        self.arg_val(idx).map(|v| v.as_f32()).unwrap_or(def)
    }
    pub(crate) fn arg_str(&self, idx: usize) -> String {
        self.arg_val(idx).map(|v| v.as_str()).unwrap_or_default()
    }

    fn top_cond_i32(&self) -> i32 {
        self.stack
            .last()
            .and_then(|f| f.args.last().copied())
            .map(|v| self.eval_var(&v).as_i32())
            .unwrap_or(0)
    }

    pub(crate) fn exec_jump_flag(&mut self) -> Result<bool> {
        let cond = self.top_cond_i32();
        let Some(f) = self.stack.last_mut() else {
            return Ok(false);
        };
        let sub = f.read_u32();
        match sub {
            0 => return Ok(false),
            1 => f.exit = true,
            2 => {
                let (p0, end) = (f.read_u32(), f.read_u32());
                if f.jumps.len() < 15 {
                    let mut jf = SavedJumpFrame {
                        jump_type: 2,
                        end_pos: end,
                        ..Default::default()
                    };
                    jf.pos_arr[0] = p0;
                    f.jumps.push(jf);
                }
            }
            3 => {
                if f.jumps.last().is_some_and(|j| j.cond_flag != 0) {
                    if let Some(j) = f.jumps.last() {
                        f.pc = j.end_pos;
                    }
                } else {
                    let next_else = f.read_u32();
                    if let Some(j) = f.jumps.last_mut() {
                        j.jump_type = 3;
                        j.pos_arr[0] = next_else;
                    }
                }
            }
            4 => {
                if let Some(j) = f.jumps.last() {
                    if j.cond_flag != 0 {
                        f.pc = j.end_pos;
                    }
                }
            }
            5 => {
                let (end, p0, p1, p2) = (f.read_u32(), f.read_u32(), f.read_u32(), f.read_u32());
                if f.jumps.len() < 15 {
                    let mut jf = SavedJumpFrame {
                        jump_type: 5,
                        end_pos: end,
                        ..Default::default()
                    };
                    jf.pos_arr[0] = p0;
                    jf.pos_arr[1] = p1;
                    jf.pos_arr[2] = p2;
                    f.jumps.push(jf);
                }
            }
            6 => {
                let end = f.read_u32();
                if f.jumps.len() < 15 {
                    f.jumps.push(SavedJumpFrame {
                        jump_type: 6,
                        end_pos: end,
                        ..Default::default()
                    });
                }
            }
            7 => {
                let cnt = f.read_u32().min(64);
                let mut jf = SavedJumpFrame {
                    jump_type: 7,
                    count: cnt,
                    ..Default::default()
                };
                for i in 0..(cnt as usize) {
                    jf.pos_arr[i] = f.read_u32();
                    jf.flag_arr[i] = f.read_u32();
                }
                jf.end_pos = f.read_u32();
                if f.jumps.len() < 15 {
                    f.jumps.push(jf);
                }
            }
            10 => {
                while let Some(top) = f.jumps.last() {
                    if matches!(top.jump_type, 5..=7) {
                        break;
                    }
                    f.jumps.pop();
                }
            }
            11 => {
                while let Some(top) = f.jumps.last() {
                    if top.jump_type == 5 {
                        f.pc = top.pos_arr[2];
                        break;
                    } else if top.jump_type == 6 {
                        f.pc = top.pos_arr[0];
                        break;
                    }
                    f.jumps.pop();
                }
            }
            12 => {
                f.pc = f.read_u32();
            }
            13 => {
                if let Some(j) = f.jumps.last_mut() {
                    j.cond_flag = cond;
                    if cond == 0 {
                        f.pc = if j.pos_arr[0] != 0 {
                            j.pos_arr[0]
                        } else {
                            j.end_pos
                        };
                    }
                }
            }
            14 => {
                if let Some(j) = f.jumps.last_mut() {
                    j.cond_flag = cond;
                    f.pc = if cond == 0 { j.end_pos } else { j.pos_arr[2] };
                }
            }
            15 => {
                if let Some(j) = f.jumps.last_mut() {
                    j.cond_flag = cond;
                    if cond == 0 {
                        f.pc = j.end_pos;
                    }
                }
            }
            16 => {
                if let Some(j) = f.jumps.last_mut() {
                    j.cond_flag = cond;
                    if j.jump_type == 7 {
                        let matched = (0..(j.count as usize).min(64))
                            .find(|&i| j.flag_arr[i] as i32 == cond)
                            .map(|i| j.pos_arr[i]);
                        f.pc = matched.unwrap_or(j.end_pos);
                    }
                }
            }
            _ => {}
        }
        f.args.clear();
        Ok(true)
    }

    pub(crate) fn exec_calc(&mut self) {
        let Some(op) = self.stack.last_mut().map(ScriptFrame::read_u32) else {
            return;
        };
        if op > 0x1E || op == 0x1C || op == 0x1D {
            return;
        }
        if op == 0x1E {
            if let Some(f) = self.stack.last_mut() {
                f.args.clear();
            }
            return;
        }

        if (0x17..=0x1A).contains(&op) {
            let Some(top_var) = self.stack.last().and_then(|f| f.args.last().copied()) else {
                return;
            };
            let cur = self.eval_var(&top_var);
            let next = match op {
                0x17 if cur.is_float() => Wa2Val::Float(-cur.as_f32()),
                0x17 => Wa2Val::Int(-cur.as_i32()),
                0x18 => Wa2Val::Int(i32::from(cur.as_i32() == 0)),
                0x19 if cur.is_float() => Wa2Val::Float(cur.as_f32() + 1.0),
                0x19 => Wa2Val::Int(cur.as_i32() + 1),
                0x1A if cur.is_float() => Wa2Val::Float(cur.as_f32() - 1.0),
                _ => Wa2Val::Int(cur.as_i32() - 1),
            };
            let updated = self.assign_var(top_var, next);
            if let Some(slot) = self.stack.last_mut().and_then(|f| f.args.last_mut()) {
                *slot = updated;
            }
            return;
        }

        let (Some(a_var), Some(b_var)) = ({
            if let Some(f) = self.stack.last_mut().filter(|f| f.args.len() >= 2) {
                (f.args.pop(), f.args.last().copied())
            } else {
                (None, None)
            }
        }) else {
            return;
        };
        let (a, b) = (self.eval_var(&a_var), self.eval_var(&b_var));

        if op == 0x1B {
            if let Some(b_slot) = self.stack.last_mut().and_then(|f| f.args.last_mut()) {
                b_slot.val_type = a.as_i32();
            }
            return;
        }

        if op <= 7 {
            let (bi, ai) = (b.as_i32(), a.as_i32());
            let new_val = match op {
                0 => a,
                1 => Wa2Val::Int(bi.wrapping_add(ai)),
                2 => Wa2Val::Int(bi.wrapping_sub(ai)),
                3 => Wa2Val::Int(bi.wrapping_mul(ai)),
                4 => Wa2Val::Int(if ai != 0 { bi / ai } else { 0 }),
                5 => Wa2Val::Int(if ai != 0 { bi % ai } else { 0 }),
                6 => Wa2Val::Int(bi & ai),
                _ => Wa2Val::Int(bi | ai),
            };
            let updated = self.assign_var(b_var, new_val);
            if let Some(b_slot) = self.stack.last_mut().and_then(|f| f.args.last_mut()) {
                *b_slot = updated;
            }
            return;
        }

        let both_int = !a.is_float() && !b.is_float();
        let (bi, ai, bf, af) = (b.as_i32(), a.as_i32(), b.as_f32(), a.as_f32());
        let res_var = match op {
            8 => VmVar::int_lit(i32::from(if both_int {
                bi == ai
            } else {
                (bf - af).abs() < 1e-5
            })),
            9 => VmVar::int_lit(i32::from(if both_int { bi < ai } else { bf < af })),
            0x0A => VmVar::int_lit(i32::from(if both_int { bi > ai } else { bf > af })),
            0x0B => VmVar::int_lit(i32::from(if both_int { bi <= ai } else { bf <= af })),
            0x0C => VmVar::int_lit(i32::from(if both_int { bi >= ai } else { bf >= af })),
            0x0D => VmVar::int_lit(i32::from(bi != 0 && ai != 0)),
            0x0E => VmVar::int_lit(i32::from(bi != 0 || ai != 0)),
            0x0F => VmVar::int_lit(i32::from(if both_int {
                bi != ai
            } else {
                (bf - af).abs() >= 1e-5
            })),
            0x10 if both_int => VmVar::int_lit(bi.wrapping_add(ai)),
            0x10 => VmVar::float_lit(bf + af),
            0x11 if both_int => VmVar::int_lit(bi.wrapping_sub(ai)),
            0x11 => VmVar::float_lit(bf - af),
            0x12 if both_int => VmVar::int_lit(bi.wrapping_mul(ai)),
            0x12 => VmVar::float_lit(bf * af),
            0x13 if both_int => VmVar::int_lit(if ai != 0 { bi / ai } else { 0 }),
            0x13 => VmVar::float_lit(if af != 0.0 { bf / af } else { 0.0 }),
            0x14 => VmVar::int_lit(if ai != 0 { bi % ai } else { 0 }),
            0x15 => VmVar::int_lit(if both_int { bi & ai } else { 0 }),
            0x16 => VmVar::int_lit(bi | ai),
            _ => VmVar::int_lit(0),
        };
        if let Some(f) = self.stack.last_mut() {
            let _ = f.args.pop();
            f.args.push(res_var);
        }
    }
}
