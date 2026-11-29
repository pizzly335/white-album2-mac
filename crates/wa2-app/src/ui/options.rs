//! Authentic `grp.pak` Options Screen:
//! Renders original `sys_03100/03101/03102.tga` panels (`1024x464` at `(128, 128)`),
//! `sys_03200/03210/03220.tga` hover slices, `sys_03201/03211/03221.tga` active slices,
//! 21-notch progress bars, `sys_03010/03011.tga` page tabs, and `sys_03030.tga` Default button.

use wa2_formats::save::PcSystemIni;
use wa2_render::UiDrawCmd;

use super::{sprites, HitRectId, HitZone, UiCanvas};

const PANEL_X: f32 = 128.0;
const PANEL_Y: f32 = 128.0;

pub fn emit_options(
    cmds: &mut Vec<UiDrawCmd>,
    zones: &mut Vec<HitZone>,
    hovered: Option<HitRectId>,
    page: usize,
    prefs: &PcSystemIni,
    interactive: bool,
) {
    let mut c = UiCanvas {
        cmds,
        zones,
        hovered,
    };

    // 1. Base Page Panel (`1024x464` at `(128, 128)`)
    let (base_panel, hov_tex, sel_tex) = sprites::OPTIONS_PAGE_SHEETS[page.min(2)];
    c.sprite(base_panel, [PANEL_X, PANEL_Y], 1.0);

    let help_slice = std::cell::Cell::new(None::<sprites::AtlasSlice>);

    let emit_toggle = |c: &mut UiCanvas,
                       key: &'static str,
                       val: i32,
                       cur: i32,
                       rel: [f32; 4],
                       help: sprites::AtlasSlice| {
        let dst = [PANEL_X + rel[0], PANEL_Y + rel[1], rel[2], rel[3]];
        let id = HitRectId::OptToggle(key, val);
        let hov = interactive && c.is_hovered(id);
        if cur == val {
            c.atlas(sel_tex, rel, dst, 1.0);
        } else if hov {
            c.atlas(hov_tex, rel, dst, 1.0);
        }
        if hov {
            help_slice.set(Some(help));
        }
        if interactive {
            c.hit(dst, id);
        }
    };

    let emit_slider = |c: &mut UiCanvas,
                       key: &'static str,
                       notch: i32,
                       row_ry: f32,
                       help: sprites::AtlasSlice| {
        let clamped = notch.clamp(0, 21);
        if clamped > 0 {
            let fill_w = 334.0 * (clamped as f32 / 21.0);
            c.atlas(
                sprites::OPTIONS_SLIDER_FILL_ATLAS,
                [545.0, 121.0, fill_w, 18.0],
                [PANEL_X + 545.0, PANEL_Y + row_ry + 3.0, fill_w, 18.0],
                1.0,
            );
        }
        let dec_rel = [482.0, row_ry, 52.0, 36.0];
        let inc_rel = [890.0, row_ry, 52.0, 36.0];
        let dec_dst = [PANEL_X + dec_rel[0], PANEL_Y + dec_rel[1], 52.0, 36.0];
        let inc_dst = [PANEL_X + inc_rel[0], PANEL_Y + inc_rel[1], 52.0, 36.0];
        let bar_dst = [PANEL_X + 545.0, PANEL_Y + row_ry, 334.0, 24.0];

        let dec_id = HitRectId::OptSliderDec(key);
        let inc_id = HitRectId::OptSliderInc(key);
        let bar_id = HitRectId::OptSliderBar(key);
        if interactive && c.is_hovered(dec_id) {
            c.atlas(hov_tex, dec_rel, dec_dst, 1.0);
            help_slice.set(Some(help));
        }
        if interactive && c.is_hovered(inc_id) {
            c.atlas(hov_tex, inc_rel, inc_dst, 1.0);
            help_slice.set(Some(help));
        }
        if interactive && c.is_hovered(bar_id) {
            help_slice.set(Some(help));
        }
        if interactive {
            c.hit(dec_dst, dec_id);
            c.hit(bar_dst, bar_id);
            c.hit(inc_dst, inc_id);
        }
    };

    match page {
        0 => {
            let h = sprites::OPTIONS_HELP_P0;
            let cs = prefs.get("checkskip");
            emit_toggle(
                &mut c,
                "checkskip",
                0,
                cs,
                [458.0, 14.0, 252.0, 36.0],
                h.row(0),
            );
            emit_toggle(
                &mut c,
                "checkskip",
                1,
                cs,
                [714.0, 14.0, 252.0, 36.0],
                h.row(0),
            );

            let mw = prefs.get("msg_wait");
            let cur_mw = if mw == 0 {
                0
            } else if mw <= 4 {
                3
            } else if mw <= 8 {
                6
            } else {
                12
            };
            for (i, val) in [3, 6, 12, 0].into_iter().enumerate() {
                emit_toggle(
                    &mut c,
                    "msg_wait",
                    val,
                    cur_mw,
                    [456.0 + i as f32 * 128.0, 78.0, 128.0, 36.0],
                    h.row(1),
                );
            }

            let mc = prefs.get("msg_cut_optin");
            emit_toggle(
                &mut c,
                "msg_cut_optin",
                1,
                mc,
                [456.0, 116.0, 256.0, 38.0],
                h.row(2),
            );
            emit_toggle(
                &mut c,
                "msg_cut_optin",
                0,
                mc,
                [712.0, 116.0, 256.0, 38.0],
                h.row(2),
            );

            let auto_notch = ((prefs.get("auto_max").clamp(60, 600) - 60) * 21 + 270) / 540;
            emit_slider(&mut c, "auto_max", auto_notch, 158.0, h.row(3));

            let wt = prefs.get("wait");
            emit_toggle(&mut c, "wait", 1, wt, [458.0, 222.0, 256.0, 36.0], h.row(4));
            emit_toggle(&mut c, "wait", 0, wt, [714.0, 222.0, 252.0, 36.0], h.row(4));

            for (key, ry, h_row) in [
                ("win_alpha", 262.0, 5),
                ("win_alpha_vis", 302.0, 6),
                ("win_alpha_novel", 342.0, 7),
                ("win_alpha_command", 382.0, 8),
            ] {
                let n = (prefs.get(key).clamp(0, 256) * 21 + 128) / 256;
                emit_slider(&mut c, key, n, ry, h.row(h_row));
            }
        }
        1 => {
            let h = sprites::OPTIONS_HELP_P1;
            let yn = prefs.get("yes_no");
            emit_toggle(
                &mut c,
                "yes_no",
                1,
                yn,
                [458.0, 14.0, 252.0, 36.0],
                h.row(0),
            );
            emit_toggle(
                &mut c,
                "yes_no",
                0,
                yn,
                [714.0, 14.0, 252.0, 36.0],
                h.row(0),
            );

            let mv = prefs.get("mov_lv").clamp(0, 2);
            for (i, val) in [2, 1, 0].into_iter().enumerate() {
                emit_toggle(
                    &mut c,
                    "mov_lv",
                    val,
                    mv,
                    [458.0 + i as f32 * 170.0, 54.0, 168.0, 36.0],
                    h.row(1),
                );
            }

            for (key, ry) in [
                ("all_vol", 118.0),
                ("bgm_vol", 158.0),
                ("se_vol", 198.0),
                ("voice_vol", 238.0),
            ] {
                let n = (prefs.get(key).clamp(0, 256) * 21 + 128) / 256;
                emit_slider(&mut c, key, n, ry, h.row(2));
            }

            let pv = prefs.get("page_voice");
            emit_toggle(
                &mut c,
                "page_voice",
                1,
                pv,
                [457.0, 301.0, 253.0, 37.0],
                h.row(3),
            );
            emit_toggle(
                &mut c,
                "page_voice",
                0,
                pv,
                [714.0, 302.0, 252.0, 36.0],
                h.row(3),
            );

            let ev = prefs.get("ero_voice");
            emit_toggle(
                &mut c,
                "ero_voice",
                0,
                ev,
                [458.0, 342.0, 252.0, 36.0],
                h.row(4),
            );
            emit_toggle(
                &mut c,
                "ero_voice",
                1,
                ev,
                [714.0, 342.0, 252.0, 36.0],
                h.row(4),
            );
        }
        _ => {
            let h0 = sprites::OPTIONS_HELP_P2.row(0);
            const VOICE_KEYS: [&str; 10] = [
                "char_voice0",
                "char_voice1",
                "char_voice2",
                "char_voice3",
                "char_voice4",
                "char_voice5",
                "char_voice6",
                "char_voice7",
                "char_voice8",
                "char_voice9",
            ];
            for (row, &key) in VOICE_KEYS.iter().enumerate() {
                let ry = 14.0 + row as f32 * 40.0;
                let cur = prefs.get(key);
                emit_toggle(&mut c, key, 1, cur, [456.0, ry, 256.0, 36.0], h0);
                emit_toggle(&mut c, key, 0, cur, [712.0, ry, 256.0, 36.0], h0);
            }
        }
    }

    // Option Hover Help Banner
    if let Some(sl) = help_slice.get() {
        c.slice_at(sl, [168.0, 616.0], 0.96);
    }

    // 2. Top-Right 3-Page Tab Bar
    c.slice_at(sprites::OPTIONS_TAB_BAR.row(1), [528.0, 96.0], 1.0);
    c.slice_at(sprites::OPTIONS_TAB_BAR.row(0), [528.0, 96.0], 1.0);
    c.tabs(
        sprites::OPTIONS_PAGE_TABS,
        [688.0, 104.0],
        3,
        page,
        HitRectId::OptTab,
        interactive,
    );

    // 3. Bottom-Right Default Reset Button
    c.btn2(
        sprites::OPTIONS_DEFAULT_BTN,
        [967.0, 686.0],
        HitRectId::OptDefault,
        interactive,
    );
}

pub fn apply_slider_interaction(
    id: HitRectId,
    rect: [f32; 4],
    click_x: f32,
    key: &'static str,
    prefs: &mut PcSystemIni,
) {
    let cur_notch = if key == "auto_max" {
        ((prefs.get(key).clamp(60, 600) - 60) * 21 + 270) / 540
    } else {
        (prefs.get(key).clamp(0, 256) * 21 + 128) / 256
    };
    let next_notch = match id {
        HitRectId::OptSliderDec(_) => (cur_notch - 1).clamp(0, 21),
        HitRectId::OptSliderInc(_) => (cur_notch + 1).clamp(0, 21),
        HitRectId::OptSliderBar(_) => {
            let frac = ((click_x - rect[0]) / rect[2]).clamp(0.0, 1.0);
            (frac * 21.0).round() as i32
        }
        _ => cur_notch,
    };
    let raw = if key == "auto_max" {
        60 + (next_notch * 540) / 21
    } else {
        (next_notch * 256) / 21
    };
    prefs.set(key, raw);
}
