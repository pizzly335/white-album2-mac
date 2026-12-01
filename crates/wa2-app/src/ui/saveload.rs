//! Authentic 100-slot Save / Load Screen (`WA2.exe` `grp.pak` + `fnt.pak`):
//! - Save (`save_mode == true`): `sys_01010.tga` teal top row (`y = 0..96`) + `sys_01011.tga` orange hover frame
//! - Load (`save_mode == false`): `sys_01010.tga` blue bottom row (`y = 96..192`) + `sys_02011.tga` cyan hover frame
//!   + `sys_00015.tga` / `sys_02030.tga` / `sys_02031.tga` Quick-Save Data widget
//! - `sys_00019.tga` italic cyan bitmap digits (`0123456789/:`), `sc:sys_01016.tga` 37-chapter title sheet,
//!   `sys_01015.tga` month sheet, full `160x20` `sys_01014.tga` `NEW DATA` badge, `sys_01022.tga` bottom caption
//!   & page arrows, and the `本体80.tga` (`fnt.pak`) bitmap font (mip-filtered down to `20px`/`16px`)
//!   for dialogue previews.

use wa2_render::UiDrawCmd;

use super::{sprites, HitRectId, UiCanvas, UiController};

impl UiController {
    pub(super) fn emit_save_load(
        &mut self,
        cmds: &mut Vec<UiDrawCmd>,
        save_mode: bool,
        page: usize,
        newest_slot: Option<usize>,
        interactive: bool,
    ) {
        let is_sc = self.edition.is_special();
        let cat_strip = if is_sc {
            sprites::SAVE_CHAPTER_STRIP_SC
        } else {
            sprites::SAVE_CHAPTER_STRIP_MAIN
        };

        let mut c = UiCanvas {
            cmds,
            zones: &mut self.hit_zones,
            hovered: self.hovered,
        };

        // 1. Top Page Tab Bar (`1..10`)
        c.slice_at(sprites::SAVE_TAB_BAR.row(1), [440.0, 64.0], 1.0);
        c.slice_at(sprites::SAVE_TAB_BAR.row(0), [440.0, 64.0], 1.0);
        c.tabs(
            sprites::SAVE_PAGE_TABS,
            [624.0, 70.0],
            10,
            page,
            HitRectId::SaveTab,
            interactive,
        );

        // 2. Quick-Save Data Slot on Load Screen
        if !save_mode {
            let q_pos = [16.0, 48.0];
            let q_id = HitRectId::SaveQuickSlot;
            let q_hov = interactive && c.is_hovered(q_id);
            c.sprite(sprites::QUICKSAVE_HEADER_LABEL, [220.0, 34.0], 0.95);
            if let Some(qs) = self.quick_summary.clone() {
                let q_sl = sprites::QUICKSAVE_SLOT_CARD.row(1);
                let q_rect = q_sl.dst_at(q_pos);
                c.slice(q_sl, q_rect, 1.0);
                c.dyn_tex(
                    &qs.thumb_key,
                    Some([0.0, 18.0, 128.0, 92.0]),
                    [q_rect[0] + 22.0, q_rect[1] + 6.0, 68.0, 40.0],
                    1.0,
                );
                c.bitmap_digits(
                    [q_rect[0] + 98.0, q_rect[1] + 9.0],
                    &format!(
                        "{:04} {:02}/{:02} {:02}:{:02}",
                        qs.timestamp.year,
                        qs.timestamp.month,
                        qs.timestamp.day,
                        qs.timestamp.hour,
                        qs.timestamp.minute
                    ),
                    0.85,
                    0.96,
                );
                let q_prev: String = qs.preview.chars().take(11).collect();
                c.leaf_text_flat(
                    [q_rect[0] + 98.0, q_rect[1] + 26.0],
                    q_prev,
                    16.0,
                    [0.98, 0.99, 1.0, 1.0],
                );
                if q_hov {
                    c.sprite(sprites::QUICKSAVE_HOVER_FRAME, q_pos, 0.96);
                }
                if interactive {
                    c.hit(q_rect, q_id);
                }
            } else {
                c.slice_at(sprites::QUICKSAVE_SLOT_CARD.row(0), q_pos, 0.92);
            }
        }

        // 3. 10 DataSlots (`2x5` grid at `(8, 108)`, `632x96` each)
        let slot_theme_y = if save_mode { 0.0 } else { 96.0 };
        let hov_frame = if save_mode {
            sprites::SAVE_SLOT_HOVER_FRAME
        } else {
            sprites::LOAD_SLOT_HOVER_FRAME
        };

        for local_i in 0..10usize {
            let slot = page * 10 + local_i;
            let (col, row) = (local_i % 2, local_i / 2);
            let sx = 8.0 + col as f32 * 632.0;
            let sy = 108.0 + row as f32 * 96.0;
            let rect = [sx, sy, 632.0, 96.0];
            let id = HitRectId::SaveSlot(slot);
            let hov = interactive && c.is_hovered(id);
            let num_str = if slot + 1 >= 100 {
                format!("{}", slot + 1)
            } else {
                format!("{:02}", slot + 1)
            };
            let num_x = if slot + 1 >= 100 {
                sx + 12.0
            } else {
                sx + 20.0
            };

            if let Some(sum) = self.save_summaries.get(&slot).cloned() {
                c.atlas(
                    sprites::SAVE_SLOT_CARD_ATLAS,
                    [632.0, slot_theme_y, 632.0, 96.0],
                    rect,
                    1.0,
                );
                c.dyn_tex(
                    &sum.thumb_key,
                    Some([0.0, 18.0, 128.0, 92.0]),
                    [sx + 54.0, sy + 10.0, 128.0, 72.0],
                    1.0,
                );
                c.bitmap_digits([num_x, sy + 24.0], &num_str, 1.0, 0.98);
                c.bitmap_digits(
                    [sx + 192.0, sy + 20.0],
                    &format!(
                        "{:04} {:02}/{:02} {:02}:{:02}",
                        sum.timestamp.year,
                        sum.timestamp.month,
                        sum.timestamp.day,
                        sum.timestamp.hour,
                        sum.timestamp.minute
                    ),
                    1.0,
                    0.96,
                );

                let cat_row = category_row(&sum.script_name, is_sc);
                c.slice_at(cat_strip.row(cat_row), [sx + 376.0, sy + 16.0], 1.0);
                if (sum.script_name.starts_with('2') || sum.script_name.starts_with('3'))
                    && sum.month >= 1
                {
                    let m = sum.month.clamp(1, 12) - 1;
                    let mx = ((m / 4) * 40) as f32;
                    let my = ((m % 4) * 24) as f32;
                    c.atlas(
                        sprites::SAVE_MONTH_ATLAS,
                        [mx, my, 40.0, 24.0],
                        [sx + 540.0, sy + 16.0, 40.0, 24.0],
                        1.0,
                    );
                    c.bitmap_digits(
                        [sx + 584.0, sy + 20.0],
                        &format!("{:02}", sum.day),
                        1.0,
                        0.98,
                    );
                }

                c.leaf_text_flat(
                    [sx + 198.0, sy + 44.0],
                    sum.preview,
                    20.0,
                    [0.98, 0.99, 1.0, 1.0],
                );

                if newest_slot == Some(slot) {
                    c.slice_at(sprites::SAVE_NEW_DATA_BADGE, [sx + 182.0, sy + 66.0], 1.0);
                }
                if hov {
                    c.sprite(hov_frame, [sx, sy], 0.94);
                }
                if interactive {
                    c.hit(rect, id);
                }
            } else {
                c.atlas(
                    sprites::SAVE_SLOT_CARD_ATLAS,
                    [0.0, slot_theme_y, 632.0, 96.0],
                    rect,
                    0.95,
                );
                c.bitmap_digits([num_x, sy + 24.0], &num_str, 1.0, 0.55);
                if hov && save_mode {
                    c.sprite(hov_frame, [sx, sy], 0.90);
                }
                if interactive && save_mode {
                    c.hit(rect, id);
                }
            }
        }

        // 4. Bottom Save/Load Caption & Prev/Next Page Buttons
        let footer_cap = if save_mode {
            sprites::SAVE_FOOTER_CAPTION
        } else {
            sprites::LOAD_FOOTER_CAPTION
        };
        c.slice_at(footer_cap, [496.0, 612.0], 1.0);
        c.page_arrows(
            sprites::SAVE_FOOTER_ARROWS,
            [436.0, 600.0],
            [796.0, 600.0],
            HitRectId::SavePagePrev,
            HitRectId::SavePageNext,
            interactive,
            1.0,
        );
    }
}

fn category_row(script: &str, has_sc: bool) -> u32 {
    if let Ok(num) = script.parse::<u32>() {
        if (5000..=5004).contains(&num) {
            return 6 + (num - 5000);
        }
        if (5100..=5104).contains(&num) {
            return 11 + (num - 5100);
        }
        if has_sc && (5200..=5208).contains(&num) {
            return 21 + (num - 5200);
        }
        if has_sc && (7300..=7301).contains(&num) {
            return 34 + (num - 7300);
        }
    }
    match script {
        s if s.starts_with('1') => 0,
        s if s.starts_with('2') => 1,
        s if s.starts_with('3') => 2,
        s if has_sc && s.starts_with("60") => 16,
        s if has_sc && s.starts_with("61") => 17,
        s if has_sc && s.starts_with('4') => 18,
        s if has_sc && s.starts_with("54") => 19,
        s if has_sc && s.starts_with("53") => 20,
        s if has_sc && s.starts_with("52") => 30,
        s if has_sc && s.starts_with("70") => 31,
        s if has_sc && s.starts_with("71") => 32,
        s if has_sc && s.starts_with("72") => 33,
        s if has_sc && s.starts_with("73") => 36,
        _ => 3,
    }
}
