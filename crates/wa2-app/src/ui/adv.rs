//! In-Game ADV / NovelMode HUD, Quick Bar (`sys_00010/00011.tga`),
//! Choices (`sys_00200.tga`), Page Cursor (`page_01/02.tga`), and Calendar (`calender_*.tga`).

use wa2_formats::save::PcSystemIni;
use wa2_render::{UiDrawCmd, VIRTUAL_H, VIRTUAL_W};
use wa2_vm::{text::strip_leaf_markup, AdvState, Wa2Vm, WaitState};

use super::{sprites, HitRectId, UiCanvas, UiController};

impl UiController {
    pub(super) fn emit_game_hud(
        &mut self,
        cmds: &mut Vec<UiDrawCmd>,
        vm: &Wa2Vm,
        prefs: &PcSystemIni,
    ) {
        if let Some(WaitState::Calendar(rem)) = vm.wait_state {
            emit_calendar(cmds, vm, rem);
            return;
        }
        let show_dialog = vm.adv_visible && vm.adv_state != AdvState::Hide;
        let show_quick_bar =
            show_dialog || (vm.adv_state != AdvState::Hide && self.cursor_pos.1 >= 648.0);
        if !show_dialog && !show_quick_bar {
            return;
        }

        if show_dialog {
            let prog = if vm.adv_state == AdvState::WaitClick {
                -1
            } else {
                vm.text_progress as i32
            };
            let layout = vm.current_text_layout(prog);

            if vm.novel_mode {
                let novel_a =
                    ((prefs.get("win_alpha_novel").clamp(0, 256) as f32) / 256.0) * vm.novel_alpha;
                cmds.push(UiDrawCmd::SolidRect {
                    dst: [0.0, 0.0, VIRTUAL_W, VIRTUAL_H],
                    color: [0.0, 0.0, 0.0, novel_a],
                });
                let origin = [80.0, 40.0];
                cmds.push(UiDrawCmd::PositionedGlyphs {
                    origin,
                    glyphs: layout.glyphs,
                    color: [0.98, 0.99, 1.0, vm.novel_alpha],
                    serif: true,
                });
                if vm.adv_state == AdvState::WaitClick {
                    self.emit_page_cursor(
                        cmds,
                        origin[0] + layout.end_x + 6.0,
                        origin[1] + layout.end_y + 2.0,
                        vm.wait_key,
                    );
                }
            } else {
                let win_key = if vm.bg_type >= 1 {
                    "win_alpha_vis"
                } else {
                    "win_alpha"
                };
                let win_alpha = (prefs.get(win_key).clamp(0, 256) as f32) / 256.0;
                cmds.push(UiDrawCmd::Texture {
                    tex_name: sprites::ADV_WINDOW_BG.name.to_string(),
                    src_px: None,
                    dst: sprites::ADV_WINDOW_BG.dst_at([16.0, 505.0]),
                    color: [1.0, 1.0, 1.0, win_alpha],
                });
                cmds.push(UiDrawCmd::Texture {
                    tex_name: sprites::ADV_WINDOW_FRAME.name.to_string(),
                    src_px: None,
                    dst: sprites::ADV_WINDOW_FRAME.dst_at([16.0, 505.0]),
                    color: [1.0, 1.0, 1.0, 1.0],
                });
                if !vm.speaker.is_empty() {
                    cmds.push(UiDrawCmd::PlainText {
                        pos: [277.0, 521.0],
                        text: vm.speaker.clone(),
                        size: 28.0,
                        color: [0.94, 0.97, 1.0, 1.0],
                        shadow: true,
                    });
                }
                let origin = [278.0, 562.0];
                cmds.push(UiDrawCmd::PositionedGlyphs {
                    origin,
                    glyphs: layout.glyphs,
                    color: [0.99, 0.99, 1.0, 1.0],
                    serif: true,
                });
                if vm.adv_state == AdvState::WaitClick && !vm.select_showing {
                    self.emit_page_cursor(
                        cmds,
                        origin[0] + layout.end_x + 6.0,
                        origin[1] + layout.end_y + 2.0,
                        vm.wait_key,
                    );
                }
            }
        }

        let interactive = self.modal.is_none() && self.confirm.is_none();
        let mut c = UiCanvas {
            cmds,
            zones: &mut self.hit_zones,
            hovered: self.hovered,
        };

        // Read / Auto / Skip status badges
        if vm.has_read_message {
            c.slice(sprites::ADV_BADGE_READ, [64.0, 668.0, 40.0, 40.0], 1.0);
        }
        if vm.auto_mode {
            c.slice(sprites::ADV_BADGE_AUTO, [104.0, 668.0, 40.0, 40.0], 1.0);
        }
        if vm.skip_mode || vm.ctrl_held_skip {
            c.slice(sprites::ADV_BADGE_SKIP, [144.0, 668.0, 40.0, 40.0], 1.0);
        }

        // 9 Quick Buttons + graphical tooltip strip on hover
        let cmd_alpha =
            ((prefs.get("win_alpha_command").clamp(64, 256) as f32) / 256.0).clamp(0.35, 1.0);
        let quick_defs: &[(usize, f32, f32, bool, u32)] = &[
            (0, 704.0, 0.0, vm.replay_mode == 0, 0),
            (1, 752.0, 40.0, vm.replay_mode == 0, 1),
            (2, 848.0, 120.0, vm.replay_mode == 0, 3),
            (3, 896.0, 160.0, vm.replay_mode == 0, 4),
            (4, 944.0, 80.0, true, 2),
            (5, 992.0, 200.0, !vm.backlogs.is_empty(), 5),
            (6, 1040.0, 240.0, true, if vm.auto_mode { 7 } else { 6 }),
            (
                7,
                1088.0,
                280.0,
                (vm.has_read_message || prefs.get("msg_cut_optin") == 1) && !vm.skip_disable,
                if vm.skip_mode { 9 } else { 8 },
            ),
            (8, 1136.0, 320.0, show_dialog, 10),
        ];
        for &(q_idx, dst_x, uv_x, enabled, tip_row) in quick_defs {
            let dst = [dst_x, 672.0, 48.0, 48.0];
            let id = HitRectId::AdvQuick(q_idx);
            let hov = enabled && interactive && c.is_hovered(id);
            let active_toggle = (q_idx == 6 && vm.auto_mode) || (q_idx == 7 && vm.skip_mode);
            let uv_y = if !enabled {
                80.0
            } else if active_toggle || hov {
                40.0
            } else {
                0.0
            };
            let alpha = if !enabled {
                0.38
            } else if hov || active_toggle {
                1.0
            } else {
                cmd_alpha
            };
            c.atlas(
                sprites::ADV_QUICK_ICON_ATLAS,
                [uv_x, uv_y, 40.0, 40.0],
                dst,
                alpha,
            );
            if hov {
                c.slice_at(
                    sprites::ADV_QUICK_TOOLTIPS.row(tip_row),
                    [976.0, 652.0],
                    0.96,
                );
            }
            if enabled && interactive {
                c.hit(dst, id);
            }
        }

        // Branching Choice Buttons
        if vm.select_showing {
            for (idx, ch) in vm.choices.iter().enumerate() {
                let dst = [248.0, 240.0 + idx as f32 * 82.0, 784.0, 72.0];
                let id = HitRectId::Choice(idx);
                let base_row = if ch.enabled { 0 } else { 1 };
                c.slice(sprites::ADV_CHOICE_BAR.row(base_row), dst, 0.96);
                if ch.enabled && interactive && c.is_hovered(id) {
                    let hov_sl = sprites::ADV_CHOICE_BAR.row(2);
                    c.tex_tinted(
                        hov_sl.tex,
                        Some(hov_sl.src_px),
                        dst,
                        [1.45, 1.45, 1.5, 0.95],
                    );
                }
                if ch.already_seen {
                    c.slice_at(
                        sprites::ADV_BADGE_SEEN_CHOICE,
                        [dst[0] + 80.0, dst[1] + 16.0],
                        1.0,
                    );
                }
                c.leaf_text(
                    [dst[0] + 118.0, dst[1] + 20.0],
                    strip_leaf_markup(&ch.text),
                    26.0,
                    if ch.enabled {
                        [0.98, 0.99, 1.0, 1.0]
                    } else {
                        [0.55, 0.58, 0.62, 0.85]
                    },
                );
                if ch.enabled && interactive {
                    c.hit(dst, id);
                }
            }
        }
    }

    fn emit_page_cursor(&self, cmds: &mut Vec<UiDrawCmd>, x: f32, y: f32, is_segment_wait: bool) {
        let (tex, total_frames) = if is_segment_wait {
            (sprites::PAGE_CURSOR_SEGMENT, 117u64)
        } else {
            (sprites::PAGE_CURSOR_PAGE_END, 120u64)
        };
        let frame = (self.page_cursor_tick % total_frames) as usize;
        let (col, row) = ((frame % 8) as f32, (frame / 8) as f32);
        cmds.push(UiDrawCmd::Texture {
            tex_name: tex.to_string(),
            src_px: Some([col * 30.0 + 1.0, row * 30.0 + 1.0, 28.0, 28.0]),
            dst: [x.min(1220.0), y.min(680.0), 28.0, 28.0],
            color: [1.0, 1.0, 1.0, 1.0],
        });
    }
}

fn emit_calendar(cmds: &mut Vec<UiDrawCmd>, vm: &Wa2Vm, rem: f32) {
    let elapsed = (4.0 - rem).clamp(0.0, 4.0);
    let alpha = if elapsed < 1.0 {
        elapsed
    } else if elapsed > 3.0 {
        (4.0 - elapsed).clamp(0.0, 1.0)
    } else {
        1.0
    };
    let bg_cal = if vm.game_flags.first().copied().unwrap_or(0) == 2 {
        sprites::CALENDAR_BG_SPRING
    } else {
        sprites::CALENDAR_BG_WINTER
    };
    let mut dummy = Vec::new();
    let mut c = UiCanvas {
        cmds,
        zones: &mut dummy,
        hovered: None,
    };
    c.sprite(bg_cal, [0.0, 0.0], alpha);
    let slide_x = 64.0 * (1.0 - elapsed / 4.0);
    let (m, d) = (vm.calendar.month.clamp(1, 12), vm.calendar.day.clamp(1, 31));
    let dow = if vm.calendar.day_of_week >= 0 {
        vm.calendar.day_of_week % 7
    } else {
        sakamoto_dow(vm.calendar.year.max(2007), m, d)
    };
    if m >= 10 {
        c.atlas(
            sprites::CALENDAR_DATE_DIGITS,
            [(m / 10) as f32 * 40.0, 0.0, 40.0, 48.0],
            [186.0 + slide_x, 180.0, 40.0, 48.0],
            alpha,
        );
    }
    c.atlas(
        sprites::CALENDAR_DATE_DIGITS,
        [(m % 10) as f32 * 40.0, 0.0, 40.0, 48.0],
        [226.0 + slide_x, 180.0, 40.0, 48.0],
        alpha,
    );
    c.atlas(
        sprites::CALENDAR_DATE_DIGITS,
        [440.0, 0.0, 32.0, 48.0],
        [266.0 + slide_x, 180.0, 32.0, 48.0],
        alpha,
    );
    if d >= 10 {
        c.atlas(
            sprites::CALENDAR_DATE_DIGITS,
            [(d / 10) as f32 * 40.0, 0.0, 40.0, 48.0],
            [298.0 + slide_x, 180.0, 40.0, 48.0],
            alpha,
        );
        c.atlas(
            sprites::CALENDAR_DATE_DIGITS,
            [(d % 10) as f32 * 40.0, 0.0, 40.0, 48.0],
            [338.0 + slide_x, 180.0, 40.0, 48.0],
            alpha,
        );
    } else {
        c.atlas(
            sprites::CALENDAR_DATE_DIGITS,
            [d as f32 * 40.0, 0.0, 40.0, 48.0],
            [298.0 + slide_x, 180.0, 40.0, 48.0],
            alpha,
        );
    }
    c.slice_at(
        sprites::CALENDAR_WEEKDAY_STRIP.col(dow as u32),
        [392.0 + slide_x, 192.0],
        alpha,
    );
}

fn sakamoto_dow(mut y: i32, m: i32, d: i32) -> i32 {
    const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    if m < 3 {
        y -= 1;
    }
    (y + y / 4 - y / 100 + y / 400 + T[(m.clamp(1, 12) - 1) as usize] + d) % 7
}
