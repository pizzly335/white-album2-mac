//! Authentic Title Screens for both standalone applications:
//! - `AppEdition::Main` (`WHITE ALBUM 2.app` / `WA2.exe`): Root, Chapter Select (`IC`/`CC`/`Coda`),
//!   Special Contents (`Digital Novel`, `CG Mode`, `Scene Replay`, `Music Mode`, `Voice Message`),
//!   and the 2 base-game Digital Novels (`5000`, `5100`).
//! - `AppEdition::Special` (`WHITE ALBUM 2 Special Contents.app` / `WA2_Special.exe`): Dedicated
//!   `t0000.tga` / `t0011.tga` / `t0100.tga` (`400x40` 1:1 native buttons) / `t0200.tga` / `t0201.tga`
//!   Special Contents menu (`Mini After Story`, 2-column 9-story `Digital Novel`, `Voice Drama` with
//!   `bg_voicedrama.tga`, `Extra Episode`, `Load`, `Options`, `Exit`).

use wa2_audio::Wa2AudioEngine as Wa2Audio;
use wa2_formats::{save::PcSysSav, w2p::W2pVfs};
use wa2_render::{UiDrawCmd, Wa2Renderer, VIRTUAL_H, VIRTUAL_W};
use wa2_vm::tables::{
    BASE_DIGITAL_NOVEL_ENTRIES, DIGITAL_NOVEL_ENTRIES, EXTRA_EPISODE_ENTRIES, MINI_AFTER_ENTRIES,
};

use crate::paths::AppEdition;

use super::{sprites, HitRectId, TitleSubmenu, UiCanvas, UiController, VOICE_DRAMA_GROUPS};

/// True only when all 5 heroines' endings have been cleared (`4030.bnr` route flags):
/// - `0`: Introductory Chapter (`1013.bnr`)
/// - `22`: Koharu (`2322.bnr`)
/// - `23`: Chiaki (`2412.bnr`)
/// - `24`: Setsuna CC (`2413.bnr`)
/// - `25`: Mari (`2517.bnr`)
/// - `30`: Setsuna Coda True (`3024.bnr`)
/// - `32`: Kazusa Coda True (`3909.bnr`)
pub fn is_all_clear(sys_sav: &PcSysSav) -> bool {
    [0usize, 22, 23, 24, 25, 30, 32]
        .into_iter()
        .all(|f| sys_sav.read_sys_flag(f) != 0)
}

fn has_any_cg_unlocked(sys_sav: &PcSysSav) -> bool {
    sys_sav
        .raw_bytes()
        .get(0x80000..0x268480)
        .is_some_and(|s| s.iter().any(|&b| b != 0))
}

fn has_any_scene_unlocked(sys_sav: &PcSysSav) -> bool {
    sys_sav.read_sys_flag(80) != 0 || (300..=322).any(|f| sys_sav.read_sys_flag(f) != 0)
}

fn has_any_bgm_unlocked(sys_sav: &PcSysSav) -> bool {
    (101..=170).any(|f| sys_sav.read_sys_flag(f) != 0)
}

fn emit_snow(cmds: &mut Vec<UiDrawCmd>, renderer: &Wa2Renderer) {
    let mut snow_quads = Vec::new();
    renderer.weather_sim.emit_quads(&mut snow_quads);
    for sq in &snow_quads {
        cmds.push(UiDrawCmd::Texture {
            tex_name: sq.tex_name.to_string(),
            src_px: sq.src_px,
            dst: sq.dst_rect,
            color: [1.0, 1.0, 1.0, sq.alpha],
        });
    }
}

impl UiController {
    pub(super) fn emit_title_screen(
        &mut self,
        cmds: &mut Vec<UiDrawCmd>,
        sys_sav: &PcSysSav,
        audio: &Wa2Audio,
        vfs: &W2pVfs,
        renderer: &mut Wa2Renderer,
    ) {
        match self.edition {
            AppEdition::Main => self.emit_main_title_screen(cmds, sys_sav, vfs, renderer),
            AppEdition::Special => self.emit_special_title_screen(cmds, audio, vfs, renderer),
        }
    }

    fn emit_main_title_screen(
        &mut self,
        cmds: &mut Vec<UiDrawCmd>,
        sys_sav: &PcSysSav,
        vfs: &W2pVfs,
        renderer: &mut Wa2Renderer,
    ) {
        let ic_clear = sys_sav.read_sys_flag(0) != 0;
        let coda_unlocked = ic_clear
            && (sys_sav.read_sys_flag(1) != 0
                || sys_sav.read_sys_flag(21) != 0
                || sys_sav.read_sys_flag(4) != 0
                || sys_sav.read_sys_flag(5) != 0);
        let coda_clear = sys_sav.read_sys_flag(4) != 0;

        let bg_tex = if !ic_clear && vfs.exists(sprites::TITLE_BG_IC_NIGHT) {
            sprites::TITLE_BG_IC_NIGHT
        } else if coda_clear && vfs.exists(sprites::TITLE_BG_CODA_CLEAR_OPT) {
            sprites::TITLE_BG_CODA_CLEAR_OPT
        } else {
            sprites::TITLE_BG_SNOW_STREET
        };
        let pan_t = (self.title_intro_sec / 2.5).clamp(0.0, 1.0);
        if let Some((tw, th)) = renderer.texture_size(vfs, bg_tex) {
            let extra_h = (th as f32 - 720.0).max(0.0);
            let src_y = extra_h * (1.0 - pan_t);
            cmds.push(UiDrawCmd::Texture {
                tex_name: bg_tex.to_string(),
                src_px: Some([0.0, src_y, tw as f32, 720.0f32.min(th as f32)]),
                dst: [0.0, 0.0, VIRTUAL_W, VIRTUAL_H],
                color: [1.0, 1.0, 1.0, 1.0],
            });
        }
        emit_snow(cmds, renderer);

        let (logo_sp, logo_pos) = if !ic_clear && vfs.exists(sprites::TITLE_LOGO_IC.name) {
            (sprites::TITLE_LOGO_IC, [256.0, 1.0])
        } else if !coda_unlocked && vfs.exists(sprites::TITLE_LOGO_CC.name) {
            (sprites::TITLE_LOGO_CC, [264.0, 1.0])
        } else if vfs.exists(sprites::TITLE_LOGO_MAIN.name) {
            (sprites::TITLE_LOGO_MAIN, [264.0, 1.0])
        } else {
            (sprites::TITLE_LOGO_CC, [264.0, 1.0])
        };
        let (copy_sp, copy_pos) = if !ic_clear && vfs.exists(sprites::TITLE_COPYRIGHT_IC.name) {
            (sprites::TITLE_COPYRIGHT_IC, [1056.0, 670.0])
        } else {
            (sprites::TITLE_COPYRIGHT, [998.0, 678.0])
        };
        let logo_alpha = ((self.title_intro_sec - 0.3) / 1.0).clamp(0.0, 1.0);
        let has_hover_col = renderer
            .texture_size(vfs, sprites::TITLE_BTNS_MAIN.tex)
            .is_none_or(|(w, _)| w >= 640);

        let mut c = UiCanvas {
            cmds,
            zones: &mut self.hit_zones,
            hovered: self.hovered,
        };
        c.sprite(logo_sp, logo_pos, logo_alpha);
        c.sprite(copy_sp, copy_pos, logo_alpha);

        if self.modal.is_some() || self.confirm.is_some() {
            return;
        }

        let hover_desc = std::cell::Cell::new(None::<u32>);
        let emit_btn = |c: &mut UiCanvas, id: HitRectId, dst: [f32; 4], row: u32, enabled: bool| {
            let hov = enabled && c.is_hovered(id);
            if hov {
                c.slice(sprites::TITLE_BTN_RIBBON.row(1), dst, 0.92);
                hover_desc.set(Some(row));
            } else if enabled {
                c.slice(sprites::TITLE_BTN_RIBBON.row(0), dst, 0.28);
            }
            let alpha = if !enabled {
                0.38
            } else if hov {
                1.0
            } else {
                0.95
            };
            c.slice(
                sprites::TITLE_BTNS_MAIN.item(row, hov, has_hover_col),
                dst,
                alpha,
            );
            if enabled {
                c.hit(dst, id);
            }
        };

        let emit_footer = |c: &mut UiCanvas, div_row: u32| {
            if let Some(row) = hover_desc.get() {
                c.slice(
                    sprites::TITLE_HOVER_DESC_MAIN.row(row),
                    [496.0, 630.0, 288.0, 20.0],
                    0.96,
                );
            }
            c.slice(
                sprites::TITLE_SECTION_DIVIDER_MAIN.row(div_row),
                [496.0, 648.0, 288.0, 40.0],
                0.95,
            );
        };

        match self.title_sub {
            TitleSubmenu::Root => {
                for (i, row) in [0u32, 1, 2, 3].into_iter().enumerate() {
                    emit_btn(
                        &mut c,
                        HitRectId::TitleMain(i),
                        [480.0, 352.0 + i as f32 * 44.0, 320.0, 40.0],
                        row,
                        true,
                    );
                }
                emit_btn(
                    &mut c,
                    HitRectId::TitleMain(4),
                    [480.0, 584.0, 320.0, 40.0],
                    4,
                    true,
                );
                emit_footer(&mut c, 0);
            }
            TitleSubmenu::InitialStart => {
                emit_btn(
                    &mut c,
                    HitRectId::TitleStart(0),
                    [480.0, 352.0, 320.0, 40.0],
                    5,
                    true,
                );
                emit_btn(
                    &mut c,
                    HitRectId::TitleStart(1),
                    [480.0, 396.0, 320.0, 40.0],
                    6,
                    ic_clear,
                );
                emit_btn(
                    &mut c,
                    HitRectId::TitleStart(2),
                    [480.0, 440.0, 320.0, 40.0],
                    7,
                    coda_unlocked,
                );
                emit_btn(
                    &mut c,
                    HitRectId::TitleStart(3),
                    [480.0, 584.0, 320.0, 40.0],
                    8,
                    true,
                );
                emit_footer(&mut c, 1);
            }
            TitleSubmenu::Special => {
                let cg_ok = ic_clear || has_any_cg_unlocked(sys_sav);
                let replay_ok = ic_clear || has_any_scene_unlocked(sys_sav);
                let bgm_ok = ic_clear || has_any_bgm_unlocked(sys_sav);
                let voice_msg_ok = is_all_clear(sys_sav);

                for (i, (code, row, en)) in [
                    (8usize, 9u32, ic_clear),
                    (1, 10, cg_ok),
                    (2, 11, replay_ok),
                    (3, 12, bgm_ok),
                    (4, 13, voice_msg_ok),
                ]
                .into_iter()
                .enumerate()
                {
                    emit_btn(
                        &mut c,
                        HitRectId::TitleSpecial(code),
                        [480.0, 340.0 + i as f32 * 44.0, 320.0, 40.0],
                        row,
                        en,
                    );
                }
                emit_btn(
                    &mut c,
                    HitRectId::TitleSpecial(6),
                    [480.0, 584.0, 320.0, 40.0],
                    8,
                    true,
                );
                emit_footer(&mut c, 2);
            }
            TitleSubmenu::DigitalNovel => {
                for (i, entry) in BASE_DIGITAL_NOVEL_ENTRIES.iter().enumerate() {
                    emit_btn(
                        &mut c,
                        HitRectId::DigitalNovelStory(i),
                        [480.0, 352.0 + i as f32 * 48.0, 320.0, 40.0],
                        entry.t0100_row,
                        true,
                    );
                }
                emit_btn(
                    &mut c,
                    HitRectId::TitleSpecial(6),
                    [480.0, 584.0, 320.0, 40.0],
                    8,
                    true,
                );
                emit_footer(&mut c, 3);
            }
            _ => {}
        }
    }

    fn emit_special_title_screen(
        &mut self,
        cmds: &mut Vec<UiDrawCmd>,
        audio: &Wa2Audio,
        vfs: &W2pVfs,
        renderer: &mut Wa2Renderer,
    ) {
        let in_drama_player = matches!(
            self.title_sub,
            TitleSubmenu::VoiceDrama { drama: Some(_), .. }
        );
        if in_drama_player && vfs.exists(sprites::VOICE_DRAMA_BG.name) {
            let _ = renderer.texture_size(vfs, sprites::VOICE_DRAMA_BG.name);
            cmds.push(UiDrawCmd::Texture {
                tex_name: sprites::VOICE_DRAMA_BG.name.to_string(),
                src_px: None,
                dst: [0.0, 0.0, VIRTUAL_W, VIRTUAL_H],
                color: [1.0, 1.0, 1.0, 1.0],
            });
        } else {
            let pan_t = (self.title_intro_sec / 2.5).clamp(0.0, 1.0);
            if let Some((tw, th)) = renderer.texture_size(vfs, sprites::TITLE_BG_SNOW_STREET) {
                let target_y = 136.0f32.min((th as f32 - 720.0).max(0.0));
                let src_y = target_y * pan_t;
                cmds.push(UiDrawCmd::Texture {
                    tex_name: sprites::TITLE_BG_SNOW_STREET.to_string(),
                    src_px: Some([0.0, src_y, tw as f32, 720.0f32.min(th as f32)]),
                    dst: [0.0, 0.0, VIRTUAL_W, VIRTUAL_H],
                    color: [1.0, 1.0, 1.0, 1.0],
                });
            }
            emit_snow(cmds, renderer);
        }

        let logo_alpha = ((self.title_intro_sec - 0.3) / 1.0).clamp(0.0, 1.0);
        let mut c = UiCanvas {
            cmds,
            zones: &mut self.hit_zones,
            hovered: self.hovered,
        };
        if !in_drama_player {
            c.sprite(sprites::TITLE_LOGO_SPECIAL, [264.0, 0.0], logo_alpha);
        } else {
            c.rect([0.0, 0.0, VIRTUAL_W, VIRTUAL_H], [0.02, 0.04, 0.08, 0.36]);
        }
        c.sprite(sprites::TITLE_COPYRIGHT, [992.0, 684.0], logo_alpha);

        if self.modal.is_some() || self.confirm.is_some() {
            return;
        }

        let hover_desc = std::cell::Cell::new(None::<u32>);
        // Exact `WA2_Special.exe` 1:1 button layout (`400x40` `t0100.tga` + centered `320x40` `t0101.tga`).
        let emit_sc_btn = |c: &mut UiCanvas, id: HitRectId, pos: [f32; 2], row: u32| {
            let dst = [pos[0], pos[1], 400.0, 40.0];
            let rib_dst = [pos[0] + 40.0, pos[1], 320.0, 40.0];
            let hov = c.is_hovered(id);
            if hov {
                c.slice(sprites::TITLE_BTN_RIBBON.row(1), rib_dst, 0.92);
                hover_desc.set(Some(row));
            } else {
                c.slice(sprites::TITLE_BTN_RIBBON.row(0), rib_dst, 0.28);
            }
            c.slice(
                sprites::TITLE_BTNS_SC.item(row, hov, true),
                dst,
                if hov { 1.0 } else { 0.95 },
            );
            c.hit(dst, id);
        };

        let emit_sc_footer = |c: &mut UiCanvas, div_row: u32| {
            if let Some(row) = hover_desc.get() {
                c.slice(
                    sprites::TITLE_HOVER_DESC_SC.row(row),
                    [496.0, 630.0, 288.0, 20.0],
                    0.96,
                );
            }
            c.slice(
                sprites::TITLE_SECTION_DIVIDER_SC.row(div_row),
                [496.0, 648.0, 288.0, 40.0],
                0.95,
            );
        };

        match self.title_sub {
            TitleSubmenu::Root => {
                // `WA2_Special.exe` Root (`0x4bd020`): Mini After, Digital Novel, Voice Drama, Extra Episode
                // + Load (`row 21`), Options (`row 22`), Exit (`row 24`).
                emit_sc_btn(&mut c, HitRectId::TitleSpecial(0), [440.0, 312.0], 0);
                emit_sc_btn(&mut c, HitRectId::TitleSpecial(8), [440.0, 352.0], 1);
                emit_sc_btn(&mut c, HitRectId::TitleSpecial(5), [440.0, 392.0], 2);
                emit_sc_btn(&mut c, HitRectId::TitleSpecial(7), [440.0, 432.0], 3);
                emit_sc_btn(&mut c, HitRectId::TitleMain(1), [440.0, 512.0], 21);
                emit_sc_btn(&mut c, HitRectId::TitleMain(2), [440.0, 552.0], 22);
                emit_sc_btn(&mut c, HitRectId::TitleMain(4), [440.0, 592.0], 24);
                emit_sc_footer(&mut c, 0);
            }
            TitleSubmenu::MiniAfter => {
                for (i, entry) in MINI_AFTER_ENTRIES.iter().enumerate() {
                    emit_sc_btn(
                        &mut c,
                        HitRectId::MiniAfterStory(i),
                        [440.0, 312.0 + i as f32 * 40.0],
                        entry.t0100_row,
                    );
                }
                emit_sc_btn(&mut c, HitRectId::TitleMain(1), [440.0, 512.0], 21);
                emit_sc_btn(&mut c, HitRectId::TitleMain(2), [440.0, 552.0], 22);
                emit_sc_btn(&mut c, HitRectId::TitleSpecial(6), [440.0, 592.0], 23);
                emit_sc_footer(&mut c, 1);
            }
            TitleSubmenu::ExtraEpisode => {
                for (i, entry) in EXTRA_EPISODE_ENTRIES.iter().enumerate() {
                    emit_sc_btn(
                        &mut c,
                        HitRectId::ExtraEpisodeStory(i),
                        [440.0, 312.0 + i as f32 * 40.0],
                        entry.t0100_row,
                    );
                }
                emit_sc_btn(&mut c, HitRectId::TitleMain(1), [440.0, 512.0], 21);
                emit_sc_btn(&mut c, HitRectId::TitleMain(2), [440.0, 552.0], 22);
                emit_sc_btn(&mut c, HitRectId::TitleSpecial(6), [440.0, 592.0], 23);
                emit_sc_footer(&mut c, 4);
            }
            TitleSubmenu::DigitalNovel => {
                // `WA2_Special.exe` 2-column 9-story layout (`0..6` at `x = 220`, `6..9` at `x = 660`)
                for (i, entry) in DIGITAL_NOVEL_ENTRIES.iter().enumerate() {
                    let pos = if i < 6 {
                        [220.0, 240.0 + i as f32 * 40.0]
                    } else {
                        [660.0, 320.0 + (i - 6) as f32 * 40.0]
                    };
                    emit_sc_btn(
                        &mut c,
                        HitRectId::DigitalNovelStory(i),
                        pos,
                        entry.t0100_row,
                    );
                }
                emit_sc_btn(&mut c, HitRectId::TitleMain(1), [440.0, 512.0], 21);
                emit_sc_btn(&mut c, HitRectId::TitleMain(2), [440.0, 552.0], 22);
                emit_sc_btn(&mut c, HitRectId::TitleSpecial(6), [440.0, 592.0], 23);
                emit_sc_footer(&mut c, 2);
            }
            TitleSubmenu::VoiceDrama { drama, playing } => {
                if let Some(d_idx) = drama {
                    if let Some(group) = VOICE_DRAMA_GROUPS.get(d_idx) {
                        c.slice(
                            sprites::TITLE_BTNS_SC.item(group.sc_t0100_row, true, true),
                            [440.0, 268.0, 400.0, 40.0],
                            1.0,
                        );
                        for (t_i, &(_, title_row)) in group.tracks.iter().enumerate() {
                            let col = t_i / 4;
                            let row = t_i % 4;
                            let bx = if group.tracks.len() > 4 {
                                236.0 + col as f32 * 412.0
                            } else {
                                440.0
                            };
                            let by = 336.0 + row as f32 * 40.0;
                            let dst = [bx, by, 400.0, 32.0];
                            let id = HitRectId::VoiceDramaTrack(t_i);
                            let hov = c.is_hovered(id);
                            let is_playing = playing == Some((d_idx, t_i));
                            c.slice(sprites::BGM_TRACK_BTN.unlocked(is_playing, hov), dst, 1.0);
                            c.slice_at(
                                sprites::VOICE_DRAMA_TRACK_TITLES.row(title_row),
                                [bx + 36.0, by + 5.0],
                                1.0,
                            );
                            c.hit(dst, id);
                        }

                        let peak = audio.bgm_peak();
                        if peak > 0.002 {
                            let mw = (192.0 * peak).clamp(2.0, 192.0);
                            c.atlas(
                                sprites::BGM_LEVEL_METER_BAR,
                                [0.0, 0.0, mw, 8.0],
                                [544.0, 524.0, mw, 8.0],
                                1.0,
                            );
                        }
                    }
                    emit_sc_btn(&mut c, HitRectId::TitleMain(2), [440.0, 552.0], 22);
                    emit_sc_btn(&mut c, HitRectId::TitleSpecial(6), [440.0, 592.0], 23);
                    emit_sc_footer(&mut c, 3);
                } else {
                    // `WA2_Special.exe` Voice Drama group menu (`0x4bd080`): 6 centered groups + Options + Back
                    for (d_i, group) in VOICE_DRAMA_GROUPS.iter().enumerate() {
                        emit_sc_btn(
                            &mut c,
                            HitRectId::VoiceDramaGroup(d_i),
                            [440.0, 312.0 + d_i as f32 * 40.0],
                            group.sc_t0100_row,
                        );
                    }
                    emit_sc_btn(&mut c, HitRectId::TitleMain(2), [440.0, 552.0], 22);
                    emit_sc_btn(&mut c, HitRectId::TitleSpecial(6), [440.0, 592.0], 23);
                    emit_sc_footer(&mut c, 3);
                }
            }
            _ => {}
        }
    }
}
