//! Authentic Extras & Backlog Screens (Music Mode, CG Gallery, Scene Replay, Backlog,
//! and Cast Voice Messages) using original `grp.pak` sprite sheets.

use wa2_audio::Wa2AudioEngine as Wa2Audio;
use wa2_formats::{save::PcSysSav, tables::EngineTables, w2p::W2pVfs};
use wa2_render::{UiDrawCmd, Wa2Renderer, VIRTUAL_H, VIRTUAL_W};
use wa2_vm::{text::strip_leaf_markup, Wa2Vm};

use super::{sprites, HitRectId, HitZone, UiCanvas};

/// Column-to-character mapping for `VOICE_MSG_CAST_SHEET`:
/// Col 0 = Chiaki (`3`), Col 1 = Setsuna (`1`), Col 2 = Kazusa (`0`), Col 3 = Koharu (`2`), Col 4 = Mari (`4`).
pub const VOICE_COL_MAP: [usize; 5] = [3, 1, 0, 2, 4];

#[expect(
    clippy::too_many_arguments,
    reason = "UI modal emitter passes canvas, state, and audio context"
)]
pub fn emit_bgm_player(
    cmds: &mut Vec<UiDrawCmd>,
    zones: &mut Vec<HitZone>,
    hovered: Option<HitRectId>,
    page: usize,
    playing_pos: Option<usize>,
    sys_sav: &PcSysSav,
    tables: &EngineTables,
    audio: &Wa2Audio,
    interactive: bool,
) {
    let mut c = UiCanvas {
        cmds,
        zones,
        hovered,
    };

    let (start, count) = if page == 0 {
        (0usize, 31usize)
    } else {
        (31usize, 32usize)
    };
    let active_bgm = audio.active_bgm_id();

    for i in 0..count {
        let pos = start + i;
        let Some(&bgm_id) = tables.bgm_slot_ids.get(pos) else {
            break;
        };
        let (col, row) = (i / 13, i % 13);
        let bx = 40.0 + col as f32 * 400.0;
        let by = 88.0 + row as f32 * 32.0;
        let dst = [bx, by, 400.0, 32.0];
        let id = HitRectId::BgmTrack(pos);

        let unlocked = sys_sav.read_sys_flag(100 + bgm_id as usize) != 0;
        let is_playing = playing_pos == Some(pos) || active_bgm == bgm_id;

        if unlocked {
            let hov = interactive && c.is_hovered(id);
            c.slice(sprites::BGM_TRACK_BTN.unlocked(is_playing, hov), dst, 1.0);
            c.slice_at(
                sprites::BGM_TRACK_TITLES.row(pos as u32),
                [bx + 36.0, by + 5.0],
                1.0,
            );
            if interactive {
                c.hit(dst, id);
            }
        } else {
            c.slice(sprites::BGM_TRACK_BTN.locked(), dst, 0.9);
        }
    }

    // Bottom Now-Playing Title & Composer Banner
    c.sprite(sprites::BGM_NOW_PLAYING_BANNER, [128.0, 540.0], 1.0);
    let cur_pos =
        playing_pos.or_else(|| tables.bgm_slot_ids.iter().position(|&id| id == active_bgm));
    if let Some(pos) = cur_pos {
        c.slice_at(
            sprites::BGM_TRACK_TITLES.row(pos as u32),
            [168.0, 564.0],
            1.0,
        );
        c.slice_at(
            sprites::BGM_COMPOSER_STRIP.row(pos as u32),
            [548.0, 564.0],
            1.0,
        );
    }

    // Bottom Page Indicator + Prev/Next
    c.sprite(sprites::BGM_FOOTER_CAPTION, [496.0, 612.0], 1.0);
    c.page_arrows(
        sprites::STD_PAGE_ARROWS,
        [436.0, 604.0],
        [798.0, 604.0],
        HitRectId::BgmPagePrev,
        HitRectId::BgmPageNext,
        interactive,
        1.0,
    );
}

pub fn emit_cg_viewer(
    cmds: &mut Vec<UiDrawCmd>,
    list: &[i32],
    cur_idx: usize,
    vfs: &W2pVfs,
    renderer: &mut Wa2Renderer,
) {
    if let Some(&cg_id) = list.get(cur_idx) {
        let v_tex = format!("v{cg_id:06}.tga");
        let chosen = if vfs.exists(&v_tex) {
            v_tex
        } else {
            format!("h{cg_id:06}.tga")
        };
        let _ = renderer.texture_size(vfs, &chosen);
        cmds.push(UiDrawCmd::Texture {
            tex_name: chosen,
            src_px: None,
            dst: [0.0, 0.0, VIRTUAL_W, VIRTUAL_H],
            color: [1.0, 1.0, 1.0, 1.0],
        });
    }
}

pub fn emit_cg_gallery(
    cmds: &mut Vec<UiDrawCmd>,
    zones: &mut Vec<HitZone>,
    hovered: Option<HitRectId>,
    page: usize,
    sys_sav: &PcSysSav,
    tables: &EngineTables,
    vfs: &W2pVfs,
    interactive: bool,
) {
    let mut c = UiCanvas {
        cmds,
        zones,
        hovered,
    };
    c.sprite(sprites::GALLERY_TAB_BAR_LINE, [280.0, 86.0], 1.0);
    c.tabs(
        sprites::GALLERY_PAGE_TABS,
        [440.0, 70.0],
        14,
        page,
        HitRectId::CgTab,
        interactive,
    );

    for i in 0..12usize {
        let idx = page * 12 + i;
        let (col, row) = (i % 4, i / 4);
        let (cx, cy) = (96.0 + col as f32 * 272.0, 114.0 + row as f32 * 162.0);
        let pos = [cx, cy];
        let rect = sprites::GALLERY_CELL_FRAME.dst_at(pos);
        let slots = tables.cg_slots.get(idx).map(Vec::as_slice).unwrap_or(&[]);
        if slots.is_empty() {
            c.sprite(sprites::GALLERY_CELL_FRAME, pos, 0.95);
            continue;
        }
        let unlocked: Vec<i32> = slots
            .iter()
            .copied()
            .filter(|&cid| {
                sys_sav.get_cg_flag(cid as usize) != 0
                    || sys_sav.get_cg_flag(1_000_000 + cid as usize) != 0
            })
            .collect();
        if let Some(&first_cg) = unlocked.first() {
            let id = HitRectId::CgCell(i);
            let hov = interactive && c.is_hovered(id);
            let thumb = format!("tv{first_cg:06}.tga");
            let tname = if vfs.exists(&thumb) {
                thumb
            } else {
                format!("v{first_cg:06}.tga")
            };
            c.tex_tinted(
                &tname,
                None,
                [cx + 8.0, cy + 4.0, 256.0, 144.0],
                if hov {
                    [1.14, 1.14, 1.18, 1.0]
                } else {
                    [1.0, 1.0, 1.0, 1.0]
                },
            );
            let frame = if hov {
                sprites::GALLERY_CELL_HOVER
            } else {
                sprites::GALLERY_CELL_FRAME
            };
            c.sprite(frame, pos, 1.0);
            c.bitmap_digits(
                [cx + 18.0, cy + 128.0],
                &format!("{}/{}", unlocked.len(), slots.len()),
                1.0,
                0.96,
            );
            if interactive {
                c.hit(rect, id);
            }
        } else {
            let lock_sp = if page < 3 {
                sprites::GALLERY_LOCKED_IC
            } else if page < 10 {
                sprites::GALLERY_LOCKED_CC
            } else {
                sprites::GALLERY_LOCKED_CODA
            };
            c.sprite(lock_sp, pos, 0.95);
        }
    }

    c.sprite(sprites::CG_FOOTER_CAPTION, [496.0, 612.0], 1.0);
    c.page_arrows(
        sprites::GALLERY_PAGE_ARROWS,
        [436.0, 600.0],
        [796.0, 600.0],
        HitRectId::CgPagePrev,
        HitRectId::CgPageNext,
        interactive,
        1.0,
    );
}

pub fn emit_scene_replay(
    cmds: &mut Vec<UiDrawCmd>,
    zones: &mut Vec<HitZone>,
    hovered: Option<HitRectId>,
    page: usize,
    sys_sav: &PcSysSav,
    tables: &EngineTables,
    vfs: &W2pVfs,
    interactive: bool,
) {
    let mut c = UiCanvas {
        cmds,
        zones,
        hovered,
    };
    c.sprite(sprites::GALLERY_TAB_BAR_LINE, [280.0, 86.0], 1.0);
    c.tabs(
        sprites::GALLERY_PAGE_TABS,
        [1160.0, 70.0],
        2,
        page,
        HitRectId::SceneTab,
        interactive,
    );

    let mut hovered_scene: Option<usize> = None;
    for i in 0..12usize {
        let idx = page * 12 + i;
        let Some(slot) = tables.scene_replay_slots.get(idx) else {
            break;
        };
        let (cg_id, chap, flag_slot) = (slot.thumb_cg_id, slot.chapter, slot.sys_flag_slot);
        let (col, row) = (i % 4, i / 4);
        let (cx, cy) = (96.0 + col as f32 * 272.0, 114.0 + row as f32 * 162.0);
        let pos = [cx, cy];
        let rect = sprites::GALLERY_CELL_FRAME.dst_at(pos);
        let unlocked = sys_sav.read_sys_flag(flag_slot) != 0;

        if unlocked {
            let id = HitRectId::SceneCell(idx);
            let hov = interactive && c.is_hovered(id);
            if hov {
                hovered_scene = Some(idx);
            }
            let thumb = format!("tv{cg_id:06}.tga");
            let tname = if vfs.exists(&thumb) {
                thumb
            } else {
                format!("v{cg_id:06}.tga")
            };
            c.tex_tinted(
                &tname,
                None,
                [cx + 8.0, cy + 4.0, 256.0, 144.0],
                if hov {
                    [1.14, 1.14, 1.18, 1.0]
                } else {
                    [1.0, 1.0, 1.0, 1.0]
                },
            );
            let frame = if hov {
                sprites::GALLERY_CELL_HOVER
            } else {
                sprites::GALLERY_CELL_FRAME
            };
            c.sprite(frame, pos, 1.0);
            if interactive {
                c.hit(rect, id);
            }
        } else {
            let lock_sp = match chap {
                0 => sprites::GALLERY_LOCKED_IC,
                1 => sprites::GALLERY_LOCKED_CC,
                _ => sprites::GALLERY_LOCKED_CODA,
            };
            c.sprite(lock_sp, pos, 0.95);
        }
    }

    c.sprite(sprites::SCENE_TITLE_HEADER, [856.0, 628.0], 0.95);
    if let Some(s_idx) = hovered_scene {
        c.slice_at(
            sprites::SCENE_TITLE_STRIP.row(s_idx as u32),
            [856.0, 608.0],
            1.0,
        );
    }

    c.sprite(sprites::SCENE_FOOTER_CAPTION, [496.0, 612.0], 1.0);
    c.page_arrows(
        sprites::GALLERY_PAGE_ARROWS,
        [436.0, 600.0],
        [796.0, 600.0],
        HitRectId::ScenePagePrev,
        HitRectId::ScenePageNext,
        interactive,
        1.0,
    );
}

pub fn emit_backlog(
    cmds: &mut Vec<UiDrawCmd>,
    zones: &mut Vec<HitZone>,
    hovered: Option<HitRectId>,
    vm: &Wa2Vm,
    scroll: usize,
    interactive: bool,
) {
    let mut c = UiCanvas {
        cmds,
        zones,
        hovered,
    };
    c.sprite(sprites::BACKLOG_PANEL_BG, [215.0, 0.0], 0.95);

    let total = vm.backlogs.len();
    let max_scroll = total.saturating_sub(4);
    let start = scroll.min(max_scroll);

    for row in 0..4usize {
        let Some(entry) = vm.backlogs.get(start + row) else {
            break;
        };
        let bx = 215.0;
        let by = 44.0 + row as f32 * 154.0;

        let v_pos = [bx + 20.0, by + 4.0];
        if !entry.voices.is_empty() {
            let id = HitRectId::BacklogVoice(start + row);
            let v_row = if interactive && c.is_hovered(id) {
                2
            } else {
                1
            };
            let sl = sprites::BACKLOG_VOICE_BTN.row(v_row);
            let v_dst = sl.dst_at(v_pos);
            c.slice(sl, v_dst, 1.0);
            if interactive {
                c.hit(v_dst, id);
            }
        } else {
            c.slice_at(sprites::BACKLOG_VOICE_BTN.row(0), v_pos, 0.55);
        }

        if !entry.speaker.is_empty() {
            c.leaf_text(
                [bx + 62.0, by + 4.0],
                entry.speaker.clone(),
                24.0,
                [0.86, 0.95, 1.0, 1.0],
            );
        }
        let clean = wrap_lines(&strip_leaf_markup(&entry.text), 30);
        c.leaf_text([bx + 63.0, by + 40.0], clean, 22.0, [0.98, 0.99, 1.0, 1.0]);
    }

    c.slice_at(sprites::BACKLOG_SCROLL_TOP, [1062.0, 36.0], 1.0);
    c.slice(
        sprites::BACKLOG_SCROLL_TRACK,
        [1062.0, 84.0, 32.0, 532.0],
        1.0,
    );
    c.slice_at(sprites::BACKLOG_SCROLL_BOTTOM, [1062.0, 616.0], 1.0);
    let frac = if max_scroll == 0 {
        1.0
    } else {
        (start as f32 / max_scroll as f32).clamp(0.0, 1.0)
    };
    let thumb_y = 88.0 + frac * (524.0 - 88.0);
    c.slice_at(sprites::BACKLOG_SCROLL_THUMB, [1070.0, thumb_y], 1.0);
}

pub fn emit_voice_message(
    cmds: &mut Vec<UiDrawCmd>,
    zones: &mut Vec<HitZone>,
    hovered: Option<HitRectId>,
    active_card: Option<usize>,
    interactive: bool,
) {
    let mut c = UiCanvas {
        cmds,
        zones,
        hovered,
    };
    if let Some(char_id) = active_card {
        if let Some(&card) = sprites::VOICE_MSG_CAST_CARDS.get(char_id) {
            c.sprite(card, [0.0, 0.0], 1.0);
        }
        c.btn2(
            sprites::VOICE_CARD_BACK_BTN,
            [1054.0, 624.0],
            HitRectId::VoiceCardBack,
            interactive,
        );
        return;
    }

    c.tex_tinted(
        sprites::VOICE_MSG_CAST_SHEET.name,
        None,
        [0.0, 0.0, VIRTUAL_W, VIRTUAL_H],
        [0.50, 0.50, 0.52, 1.0],
    );
    for (col_idx, &char_id) in VOICE_COL_MAP.iter().enumerate() {
        let x = col_idx as f32 * 256.0;
        let rect = [x, 40.0, 256.0, 624.0];
        let id = HitRectId::VoiceCast(char_id);
        if interactive && c.is_hovered(id) {
            c.atlas(
                sprites::VOICE_MSG_CAST_SHEET.name,
                [x, 0.0, 256.0, 720.0],
                [x, 0.0, 256.0, 720.0],
                1.0,
            );
        }
        if interactive {
            c.hit(rect, id);
        }
    }
    c.sprite(sprites::VOICE_MSG_FOOTER_CAPTION, [496.0, 608.0], 1.0);
}

fn wrap_lines(s: &str, max_chars: usize) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    let (mut col, mut lines) = (0usize, 0usize);
    for ch in s.chars() {
        if lines >= 3 {
            out.push('…');
            break;
        }
        out.push(ch);
        col += 1;
        if col >= max_chars {
            col = 0;
            lines += 1;
            if lines < 3 {
                out.push('\n');
            }
        }
    }
    out
}
