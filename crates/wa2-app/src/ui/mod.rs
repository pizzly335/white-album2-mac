//! Modular authentic `grp.pak` & `fnt.pak` UI controller for WHITE ALBUM 2 Extended Edition.

mod adv;
mod extras;
mod options;
mod saveload;
pub mod sprites;
mod title;

use std::collections::HashMap;
use std::io::Read;
use std::path::Path;
use wa2_audio::Wa2AudioEngine as Wa2Audio;
use wa2_formats::{
    save::{PcSaveData, PcSystemIni, SaveSystemTime, PC_SAVE_SIZE},
    w2p::W2pVfs,
};
use wa2_render::{UiDrawCmd, Wa2Renderer, VIRTUAL_H, VIRTUAL_W};
use wa2_vm::{
    tables::{
        BASE_DIGITAL_NOVEL_ENTRIES, DIGITAL_NOVEL_ENTRIES, EXTRA_EPISODE_ENTRIES,
        MINI_AFTER_ENTRIES,
    },
    text::strip_leaf_markup,
    AdvState, VoiceInfo, Wa2Vm,
};

use crate::paths::{current_local_system_time, AppEdition, BundlePaths};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HitRectId {
    TitleMain(usize),
    TitleStart(usize),
    TitleSpecial(usize),
    MiniAfterStory(usize),
    ExtraEpisodeStory(usize),
    DigitalNovelStory(usize),
    VoiceDramaGroup(usize),
    VoiceDramaTrack(usize),
    ModalExit,
    ReturnToTitle,
    AdvQuick(usize),
    Choice(usize),
    SaveTab(usize),
    SavePagePrev,
    SavePageNext,
    SaveQuickSlot,
    SaveSlot(usize),
    ConfirmYes,
    ConfirmNo,
    BacklogVoice(usize),
    OptTab(usize),
    OptSliderDec(&'static str),
    OptSliderInc(&'static str),
    OptSliderBar(&'static str),
    OptToggle(&'static str, i32),
    OptDefault,
    CgTab(usize),
    CgPagePrev,
    CgPageNext,
    CgCell(usize),
    BgmPagePrev,
    BgmPageNext,
    BgmTrack(usize),
    SceneTab(usize),
    ScenePagePrev,
    ScenePageNext,
    SceneCell(usize),
    VoiceCast(usize),
    VoiceCardBack,
}

/// Direction for controller focus navigation between hit zones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusDir {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Debug, Clone)]
pub struct HitZone {
    pub rect: [f32; 4],
    pub id: HitRectId,
}

impl HitZone {
    #[inline]
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.rect[0]
            && x <= self.rect[0] + self.rect[2]
            && y >= self.rect[1]
            && y <= self.rect[1] + self.rect[3]
    }
}

/// Concise UI draw + hit-zone builder eliminating repetitive `UiDrawCmd` struct boilerplate.
pub struct UiCanvas<'a> {
    pub cmds: &'a mut Vec<UiDrawCmd>,
    pub zones: &'a mut Vec<HitZone>,
    pub hovered: Option<HitRectId>,
}

impl<'a> UiCanvas<'a> {
    #[inline]
    pub fn is_hovered(&self, id: HitRectId) -> bool {
        self.hovered == Some(id)
    }

    #[inline]
    pub fn rect(&mut self, dst: [f32; 4], color: [f32; 4]) {
        self.cmds.push(UiDrawCmd::SolidRect { dst, color });
    }

    #[inline]
    pub fn tex(&mut self, name: &str, dst: [f32; 4], alpha: f32) {
        self.tex_tinted(name, None, dst, [1.0, 1.0, 1.0, alpha]);
    }

    #[inline]
    pub fn atlas(&mut self, name: &str, src_px: [f32; 4], dst: [f32; 4], alpha: f32) {
        self.tex_tinted(name, Some(src_px), dst, [1.0, 1.0, 1.0, alpha]);
    }

    #[inline]
    pub fn sprite(&mut self, sp: sprites::Tex, pos: [f32; 2], alpha: f32) {
        self.tex(sp.name, sp.dst_at(pos), alpha);
    }

    #[inline]
    pub fn slice(&mut self, sl: sprites::AtlasSlice, dst: [f32; 4], alpha: f32) {
        self.atlas(sl.tex, sl.src_px, dst, alpha);
    }

    #[inline]
    pub fn slice_at(&mut self, sl: sprites::AtlasSlice, pos: [f32; 2], alpha: f32) {
        self.atlas(sl.tex, sl.src_px, sl.dst_at(pos), alpha);
    }

    #[inline]
    pub fn btn2(
        &mut self,
        btn: sprites::VButton2,
        pos: [f32; 2],
        id: HitRectId,
        interactive: bool,
    ) {
        let hov = interactive && self.is_hovered(id);
        let sl = btn.state(hov);
        let dst = sl.dst_at(pos);
        self.slice(sl, dst, 1.0);
        if interactive {
            self.hit(dst, id);
        }
    }

    pub fn tabs(
        &mut self,
        strip: sprites::TabStrip,
        origin: [f32; 2],
        count: usize,
        active_page: usize,
        make_id: impl Fn(usize) -> HitRectId,
        interactive: bool,
    ) {
        for idx in 0..count {
            let id = make_id(idx);
            let hov = interactive && self.is_hovered(id);
            let sl = strip.tab(idx, active_page == idx, hov);
            let dst = sl.dst_at([origin[0] + idx as f32 * strip.cell[0], origin[1]]);
            self.slice(sl, dst, 1.0);
            if interactive {
                self.hit(dst, id);
            }
        }
    }

    pub fn page_arrows(
        &mut self,
        arrows: sprites::PageArrows,
        prev_pos: [f32; 2],
        next_pos: [f32; 2],
        prev_id: HitRectId,
        next_id: HitRectId,
        interactive: bool,
        alpha: f32,
    ) {
        let prev_hov = interactive && self.is_hovered(prev_id);
        let next_hov = interactive && self.is_hovered(next_id);
        let prev_sl = arrows.prev(prev_hov);
        let next_sl = arrows.next(next_hov);
        let prev_r = prev_sl.dst_at(prev_pos);
        let next_r = next_sl.dst_at(next_pos);
        self.slice(prev_sl, prev_r, alpha);
        self.slice(next_sl, next_r, alpha);
        if interactive {
            self.hit(prev_r, prev_id);
            self.hit(next_r, next_id);
        }
    }

    #[inline]
    pub fn tex_tinted(
        &mut self,
        name: &str,
        src_px: Option<[f32; 4]>,
        dst: [f32; 4],
        color: [f32; 4],
    ) {
        self.cmds.push(UiDrawCmd::Texture {
            tex_name: name.to_string(),
            src_px,
            dst,
            color,
        });
    }

    #[inline]
    pub fn dyn_tex(&mut self, key: &str, src_px: Option<[f32; 4]>, dst: [f32; 4], alpha: f32) {
        self.cmds.push(UiDrawCmd::DynamicTexture {
            key: key.to_string(),
            src_px,
            dst,
            color: [1.0, 1.0, 1.0, alpha],
        });
    }

    /// Main `本体80.tga` (`40x40` cell, `31x31` glyph + `袋影80.tga` shadow) bitmap text.
    #[inline]
    pub fn leaf_text(
        &mut self,
        pos: [f32; 2],
        text: impl Into<String>,
        size: f32,
        color: [f32; 4],
    ) {
        self.cmds.push(UiDrawCmd::PlainText {
            pos,
            text: text.into(),
            size,
            color,
            shadow: true,
        });
    }

    /// Unshadowed `本体80.tga` (`Shadow = false`) bitmap text for dark UI cards.
    #[inline]
    pub fn leaf_text_flat(
        &mut self,
        pos: [f32; 2],
        text: impl Into<String>,
        size: f32,
        color: [f32; 4],
    ) {
        self.cmds.push(UiDrawCmd::PlainText {
            pos,
            text: text.into(),
            size,
            color,
            shadow: false,
        });
    }

    /// Original `sys_00019.tga` (`140x16`) italic ice-cyan bitmap numerals (`0123456789/:`).
    pub fn bitmap_digits(&mut self, pos: [f32; 2], s: &str, scale: f32, alpha: f32) {
        let mut cx = pos[0];
        let h = 16.0 * scale;
        for ch in s.chars() {
            let slice: Option<(f32, f32)> = match ch {
                '0' => Some((0.0, 12.0)),
                '1' => Some((12.0, 11.0)),
                '2' => Some((23.0, 12.0)),
                '3' => Some((35.0, 12.0)),
                '4' => Some((47.0, 12.0)),
                '5' => Some((59.0, 13.0)),
                '6' => Some((72.0, 12.0)),
                '7' => Some((85.0, 11.0)),
                '8' => Some((96.0, 12.0)),
                '9' => Some((109.0, 11.0)),
                '/' => Some((120.0, 12.0)),
                ':' => Some((132.0, 7.0)),
                ' ' => {
                    cx += 7.0 * scale;
                    None
                }
                _ => None,
            };
            if let Some((sx, sw)) = slice {
                let dw = sw * scale;
                self.atlas(
                    sprites::CYAN_BITMAP_DIGITS,
                    [sx, 0.0, sw, 16.0],
                    [cx, pos[1], dw, h],
                    alpha,
                );
                cx += (sw - 1.0) * scale;
            }
        }
    }

    #[inline]
    pub fn hit(&mut self, rect: [f32; 4], id: HitRectId) {
        self.zones.push(HitZone { rect, id });
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TitleSubmenu {
    Root,
    InitialStart,
    Special,
    MiniAfter,
    ExtraEpisode,
    DigitalNovel,
    VoiceDrama {
        drama: Option<usize>,
        playing: Option<(usize, usize)>,
    },
}

/// Extended Edition Voice Drama groups mapped 1-to-1 to `sc:t0100.tga` & `sc:sys_04101.tga` rows.
pub struct VoiceDramaGroup {
    pub sc_t0100_row: u32,
    pub tracks: &'static [(&'static str, u32)],
}

pub const VOICE_DRAMA_GROUPS: &[VoiceDramaGroup] = &[
    VoiceDramaGroup {
        sc_t0100_row: 14, // Group 0 (`bgm_080_a..g`)
        tracks: &[
            ("bgm_080_a.ogg", 0),
            ("bgm_080_b.ogg", 1),
            ("bgm_080_c.ogg", 2),
            ("bgm_080_d.ogg", 3),
            ("bgm_080_e.ogg", 4),
            ("bgm_080_f.ogg", 5),
            ("bgm_080_g.ogg", 6),
        ],
    },
    VoiceDramaGroup {
        sc_t0100_row: 15, // Group 1 (`bgm_081_a..e`)
        tracks: &[
            ("bgm_081_a.ogg", 7),
            ("bgm_081_b.ogg", 8),
            ("bgm_081_c.ogg", 9),
            ("bgm_081_d.ogg", 10),
            ("bgm_081_e.ogg", 11),
        ],
    },
    VoiceDramaGroup {
        sc_t0100_row: 16, // Group 2 (`bgm_082_a..d`)
        tracks: &[
            ("bgm_082_a.ogg", 12),
            ("bgm_082_b.ogg", 13),
            ("bgm_082_c.ogg", 14),
            ("bgm_082_d.ogg", 15),
        ],
    },
    VoiceDramaGroup {
        sc_t0100_row: 17, // Group 3 (`bgm_083`)
        tracks: &[("bgm_083.ogg", 16)],
    },
    VoiceDramaGroup {
        sc_t0100_row: 18, // Group 4 (`bgm_084_a..b`)
        tracks: &[("bgm_084_a.ogg", 17), ("bgm_084_b.ogg", 18)],
    },
    VoiceDramaGroup {
        sc_t0100_row: 19, // Group 5 (`bgm_085_a..e`)
        tracks: &[
            ("bgm_085_a.ogg", 19),
            ("bgm_085_b.ogg", 20),
            ("bgm_085_c.ogg", 21),
            ("bgm_085_d.ogg", 22),
            ("bgm_085_e.ogg", 23),
        ],
    },
];

#[derive(Debug, Clone)]
pub struct SaveSlotSummary {
    pub timestamp: SaveSystemTime,
    pub script_name: String,
    pub month: i32,
    pub day: i32,
    pub preview: String,
    pub thumb_key: String,
}

#[derive(Debug, Clone)]
pub enum ConfirmAction {
    SaveSlot(usize),
    LoadSlot(usize),
    LoadQuick,
    ResetDefaults,
    ReturnToTitle,
}

#[derive(Debug, Clone)]
pub struct ConfirmDialog {
    pub prompt: String,
    pub action: ConfirmAction,
}

#[derive(Debug, Clone)]
pub enum ModalScreen {
    SaveLoad {
        save_mode: bool,
        page: usize,
        newest_slot: Option<usize>,
    },
    Backlog {
        scroll: usize,
    },
    Options {
        page: usize,
    },
    CgGallery {
        page: usize,
        viewer: Option<(Vec<i32>, usize)>,
    },
    BgmPlayer {
        page: usize,
        playing_pos: Option<usize>,
    },
    SceneReplay {
        page: usize,
    },
    VoiceMessage {
        active_card: Option<usize>,
    },
}

#[derive(Debug, Clone)]
pub enum UiAction {
    None,
    StartChapter { script: String, replay_mode: i32 },
    LoadFromSave(Box<PcSaveData>),
    QuitApp,
}

pub struct UiController {
    pub edition: AppEdition,
    pub title_sub: TitleSubmenu,
    pub title_intro_sec: f32,
    pub modal: Option<ModalScreen>,
    pub confirm: Option<ConfirmDialog>,
    pub toast: Option<(String, f32)>,
    pub cursor_pos: (f32, f32),
    pub hovered: Option<HitRectId>,
    pub hit_zones: Vec<HitZone>,
    pub page_cursor_tick: u64,
    pub save_summaries: HashMap<usize, SaveSlotSummary>,
    pub quick_summary: Option<SaveSlotSummary>,
}

impl UiController {
    pub fn new(edition: AppEdition) -> Self {
        Self {
            edition,
            title_sub: TitleSubmenu::Root,
            title_intro_sec: 0.0,
            modal: None,
            confirm: None,
            toast: None,
            cursor_pos: (-100.0, -100.0),
            hovered: None,
            hit_zones: Vec::with_capacity(64),
            page_cursor_tick: 0,
            save_summaries: HashMap::new(),
            quick_summary: None,
        }
    }

    pub fn show_toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), 1.5));
    }

    /// Open Return-to-Title confirmation dialog if `yes_no == 1`, else return `true` to exit immediately.
    pub fn request_return_to_title(&mut self, prefs: &PcSystemIni) -> bool {
        if prefs.get("yes_no") == 1 {
            self.confirm = Some(ConfirmDialog {
                prompt: "タイトル画面に戻ります。\nよろしいですか？".into(),
                action: ConfirmAction::ReturnToTitle,
            });
            false
        } else {
            true
        }
    }

    pub fn navigate_title_back(&mut self, audio: &mut Wa2Audio, vfs: &W2pVfs) {
        audio.play_sys_se(vfs, 9213);
        match self.title_sub {
            TitleSubmenu::VoiceDrama {
                drama: Some(_),
                playing,
            } => {
                if playing.is_some() {
                    audio.play_bgm(vfs, 31, true, 255, 0.2);
                }
                self.title_sub = TitleSubmenu::VoiceDrama {
                    drama: None,
                    playing: None,
                };
            }
            TitleSubmenu::VoiceDrama { playing, .. } => {
                if playing.is_some() {
                    audio.play_bgm(vfs, 31, true, 255, 0.2);
                }
                self.title_sub = TitleSubmenu::Root;
            }
            TitleSubmenu::MiniAfter | TitleSubmenu::ExtraEpisode => {
                self.title_sub = TitleSubmenu::Root;
            }
            TitleSubmenu::DigitalNovel => {
                self.title_sub = if self.edition.is_special() {
                    TitleSubmenu::Root
                } else {
                    TitleSubmenu::Special
                };
            }
            _ => {
                self.title_sub = TitleSubmenu::Root;
            }
        }
    }

    pub fn tick(&mut self, dt: f32) {
        self.title_intro_sec = (self.title_intro_sec + dt).min(10.0);
        self.page_cursor_tick = self.page_cursor_tick.wrapping_add(1);
        if let Some((_, rem)) = &mut self.toast {
            *rem -= dt;
            if *rem <= 0.0 {
                self.toast = None;
            }
        }
    }

    pub fn update_hover(&mut self, x: f32, y: f32, audio: &mut Wa2Audio, vfs: &W2pVfs) {
        self.cursor_pos = (x, y);
        let next = self
            .hit_zones
            .iter()
            .rev()
            .find(|z| z.contains(x, y))
            .map(|z| z.id);
        if next != self.hovered {
            if next.is_some() {
                audio.play_sys_se(vfs, 9211);
            }
            self.hovered = next;
        }
    }

    /// Controller focus: hover the nearest hit zone in `dir` from the hovered one (or the
    /// top-left zone when nothing is hovered), moving the virtual cursor to its centre so a
    /// following primary click lands on it.
    pub fn move_focus(&mut self, dir: FocusDir, audio: &mut Wa2Audio, vfs: &W2pVfs) {
        let center = |z: &HitZone| (z.rect[0] + z.rect[2] * 0.5, z.rect[1] + z.rect[3] * 0.5);
        // A slider bar's centre is a value (50%), not a control: focus its −/+ buttons instead.
        let focusable = |z: &&HitZone| !matches!(z.id, HitRectId::OptSliderBar(_));
        let current = self
            .hovered
            .and_then(|id| self.hit_zones.iter().rev().find(|z| z.id == id));
        let target = match current {
            None => self.hit_zones.iter().filter(focusable).min_by(|a, b| {
                let (ca, cb) = (center(a), center(b));
                (ca.1, ca.0)
                    .partial_cmp(&(cb.1, cb.0))
                    .unwrap_or(std::cmp::Ordering::Equal)
            }),
            Some(cur) => {
                let (cx, cy) = center(cur);
                self.hit_zones
                    .iter()
                    .filter(focusable)
                    .filter(|z| z.id != cur.id)
                    .filter_map(|z| {
                        let (dx, dy) = (center(z).0 - cx, center(z).1 - cy);
                        let (along, across) = match dir {
                            FocusDir::Up => (-dy, dx.abs()),
                            FocusDir::Down => (dy, dx.abs()),
                            FocusDir::Left => (-dx, dy.abs()),
                            FocusDir::Right => (dx, dy.abs()),
                        };
                        (along > 1.0).then_some((along + across * 2.0, z))
                    })
                    .min_by(|a, b| a.0.total_cmp(&b.0))
                    .map(|(_, z)| z)
            }
        };
        if let Some((x, y)) = target.map(center) {
            self.update_hover(x, y, audio, vfs);
        }
    }

    /// Centre of the first visible hit zone matching `pred` (used for controller page buttons).
    pub fn zone_center(&self, pred: impl Fn(HitRectId) -> bool) -> Option<(f32, f32)> {
        self.hit_zones
            .iter()
            .find(|z| pred(z.id))
            .map(|z| (z.rect[0] + z.rect[2] * 0.5, z.rect[1] + z.rect[3] * 0.5))
    }

    pub fn build_ui_draws(
        &mut self,
        in_title: bool,
        vm: &Wa2Vm,
        audio: &Wa2Audio,
        vfs: &W2pVfs,
        renderer: &mut Wa2Renderer,
    ) -> Vec<UiDrawCmd> {
        self.hit_zones.clear();
        let mut cmds = Vec::with_capacity(256);

        if in_title {
            self.emit_title_screen(&mut cmds, &vm.sys_sav, audio, vfs, renderer);
        } else {
            self.emit_game_hud(&mut cmds, vm, &vm.prefs);
        }

        if let Some(modal) = self.modal.clone() {
            self.emit_modal(&mut cmds, &modal, in_title, vm, audio, vfs, renderer);
        }

        if let Some(conf) = self.confirm.clone() {
            self.emit_confirm_dialog(&mut cmds, &conf);
        }

        if let Some((msg, rem)) = &self.toast {
            let alpha = (rem * 2.5).clamp(0.0, 1.0);
            let mut c = UiCanvas {
                cmds: &mut cmds,
                zones: &mut self.hit_zones,
                hovered: self.hovered,
            };
            c.sprite(sprites::TOAST_BANNER_FRAME, [400.0, 304.0], alpha);
            let w_est: f32 = msg
                .chars()
                .map(|ch| if ch.is_ascii() { 20.0 * 0.56 } else { 20.0 })
                .sum();
            let tx = (640.0 - w_est * 0.5).round().max(420.0);
            c.leaf_text([tx, 349.0], msg.clone(), 20.0, [0.98, 0.99, 1.0, alpha]);
        }

        cmds
    }

    fn emit_modal(
        &mut self,
        cmds: &mut Vec<UiDrawCmd>,
        modal: &ModalScreen,
        in_title: bool,
        vm: &Wa2Vm,
        audio: &Wa2Audio,
        vfs: &W2pVfs,
        renderer: &mut Wa2Renderer,
    ) {
        if let ModalScreen::CgGallery {
            viewer: Some((list, cur_idx)),
            ..
        } = modal
        {
            extras::emit_cg_viewer(cmds, list, *cur_idx, vfs, renderer);
            return;
        }

        cmds.push(UiDrawCmd::SolidRect {
            dst: [0.0, 0.0, VIRTUAL_W, VIRTUAL_H],
            color: [0.02, 0.04, 0.08, 0.74],
        });

        let header = match modal {
            ModalScreen::SaveLoad {
                save_mode: true, ..
            } => sprites::HEADER_SAVE,
            ModalScreen::SaveLoad {
                save_mode: false, ..
            } => sprites::HEADER_LOAD,
            ModalScreen::Backlog { .. } => sprites::HEADER_BACKLOG,
            ModalScreen::Options { .. } => sprites::HEADER_OPTIONS,
            ModalScreen::BgmPlayer { .. } => sprites::HEADER_BGM_MODE,
            ModalScreen::CgGallery { .. } => sprites::HEADER_CG_MODE,
            ModalScreen::SceneReplay { .. } => sprites::HEADER_SCENE_REPLAY,
            ModalScreen::VoiceMessage { .. } => sprites::HEADER_VOICE_MSG,
        };

        let show_watermark = match modal {
            ModalScreen::Backlog { .. } | ModalScreen::VoiceMessage { .. } => false,
            ModalScreen::SaveLoad {
                save_mode: false, ..
            } => false, // QuickSave occupies top-left on Load
            _ => true,
        };
        if show_watermark {
            let wm = if self.edition.is_special() {
                sprites::MODAL_WATERMARK_SC
            } else {
                sprites::MODAL_WATERMARK_MAIN
            };
            cmds.push(UiDrawCmd::Texture {
                tex_name: wm.name.to_string(),
                src_px: None,
                dst: wm.dst_at([40.0, 0.0]),
                color: [1.0, 1.0, 1.0, 0.65],
            });
        }

        let interactive = self.confirm.is_none();
        match modal {
            ModalScreen::SaveLoad {
                save_mode,
                page,
                newest_slot,
            } => self.emit_save_load(cmds, *save_mode, *page, *newest_slot, interactive),
            ModalScreen::Backlog { scroll } => extras::emit_backlog(
                cmds,
                &mut self.hit_zones,
                self.hovered,
                vm,
                *scroll,
                interactive,
            ),
            ModalScreen::Options { page } => options::emit_options(
                cmds,
                &mut self.hit_zones,
                self.hovered,
                *page,
                &vm.prefs,
                interactive,
            ),
            ModalScreen::CgGallery { page, .. } => extras::emit_cg_gallery(
                cmds,
                &mut self.hit_zones,
                self.hovered,
                *page,
                &vm.sys_sav,
                &vm.tables,
                vfs,
                interactive,
            ),
            ModalScreen::BgmPlayer { page, playing_pos } => extras::emit_bgm_player(
                cmds,
                &mut self.hit_zones,
                self.hovered,
                *page,
                *playing_pos,
                &vm.sys_sav,
                &vm.tables,
                audio,
                interactive,
            ),
            ModalScreen::SceneReplay { page } => extras::emit_scene_replay(
                cmds,
                &mut self.hit_zones,
                self.hovered,
                *page,
                &vm.sys_sav,
                &vm.tables,
                vfs,
                interactive,
            ),
            ModalScreen::VoiceMessage { active_card } => {
                extras::emit_voice_message(
                    cmds,
                    &mut self.hit_zones,
                    self.hovered,
                    *active_card,
                    interactive,
                );
                if active_card.is_some() {
                    return;
                }
            }
        }

        let mut c = UiCanvas {
            cmds,
            zones: &mut self.hit_zones,
            hovered: self.hovered,
        };
        c.sprite(header, [0.0, 0.0], 1.0);
        c.sprite(sprites::MODAL_BOTTOM_BAR, [0.0, 664.0], 1.0);

        // Live BGM peak level meter + miniature Now-Playing track title
        let peak = audio.bgm_peak();
        if peak > 0.002 {
            let mw = (192.0 * peak).clamp(2.0, 192.0);
            c.atlas(
                sprites::BGM_LEVEL_METER_BAR,
                [0.0, 0.0, mw, 8.0],
                [16.0, 686.0, mw, 8.0],
                1.0,
            );
        }
        let active_bgm = audio.active_bgm_id();
        if let Some(pos) = vm
            .tables
            .bgm_slot_ids
            .iter()
            .position(|&id| id == active_bgm)
        {
            if pos < sprites::BGM_MINI_TITLE_STRIP.rows as usize {
                c.slice_at(
                    sprites::BGM_MINI_TITLE_STRIP.row(pos as u32),
                    [16.0, 698.0],
                    1.0,
                );
            }
        }

        // Mid-game Return-to-Title button in Options (`sys_03030.tga` matching cyan frame + `14pt本体.tga` Gothic)
        if !in_title && matches!(modal, ModalScreen::Options { .. }) {
            let rt_r = [790.0, 686.0, 160.0, 24.0];
            let hov = interactive && c.is_hovered(HitRectId::ReturnToTitle);
            let border_col = if hov {
                [0.62, 0.98, 1.0, 0.96]
            } else {
                [0.36, 0.80, 0.86, 0.82]
            };
            // Matching 1px cyan rounded pill outline identical to `sys_03030.tga` (`初期設定に戻す`)
            c.rect([rt_r[0], rt_r[1], rt_r[2], 1.5], border_col);
            c.rect([rt_r[0], rt_r[1] + rt_r[3] - 1.5, rt_r[2], 1.5], border_col);
            c.rect([rt_r[0], rt_r[1], 1.5, rt_r[3]], border_col);
            c.rect([rt_r[0] + rt_r[2] - 1.5, rt_r[1], 1.5, rt_r[3]], border_col);
            if hov {
                c.rect(
                    [rt_r[0] + 1.5, rt_r[1] + 1.5, rt_r[2] - 3.0, rt_r[3] - 3.0],
                    [0.25, 0.85, 0.95, 0.22],
                );
            }
            c.leaf_text(
                [rt_r[0] + 24.0, rt_r[1] + 4.0],
                "タイトルへ戻る",
                16.0,
                if hov {
                    [0.85, 1.0, 1.0, 1.0]
                } else {
                    [0.64, 0.92, 0.96, 0.96]
                },
            );
            if interactive {
                c.hit(rt_r, HitRectId::ReturnToTitle);
            }
        }

        c.btn2(
            sprites::MODAL_EXIT_BTN,
            [1191.0, 686.0],
            HitRectId::ModalExit,
            interactive,
        );
    }

    fn emit_confirm_dialog(&mut self, cmds: &mut Vec<UiDrawCmd>, conf: &ConfirmDialog) {
        let mut c = UiCanvas {
            cmds,
            zones: &mut self.hit_zones,
            hovered: self.hovered,
        };
        c.rect([0.0, 0.0, VIRTUAL_W, VIRTUAL_H], [0.0, 0.0, 0.0, 0.50]);
        c.sprite(sprites::CONFIRM_DIALOG_FRAME, [368.0, 252.0], 1.0);

        let lines: Vec<&str> = conf.prompt.lines().collect();
        let base_y = if lines.len() > 1 { 291.0 } else { 305.0 };
        for (i, line) in lines.iter().enumerate() {
            let w_est: f32 = line
                .chars()
                .map(|ch| if ch.is_ascii() { 20.0 * 0.56 } else { 20.0 })
                .sum();
            let tx = (640.0 - w_est * 0.5).round().max(396.0);
            c.leaf_text(
                [tx, base_y + i as f32 * 28.0],
                (*line).to_string(),
                20.0,
                [0.98, 0.99, 1.0, 1.0],
            );
        }

        let yes_r = [470.0, 370.0, 160.0, 40.0];
        let no_r = [646.0, 370.0, 160.0, 40.0];
        let yes_y = if c.is_hovered(HitRectId::ConfirmYes) {
            40.0
        } else {
            0.0
        };
        let no_y = if c.is_hovered(HitRectId::ConfirmNo) {
            40.0
        } else {
            0.0
        };
        c.atlas(
            sprites::CONFIRM_YES_NO_ATLAS,
            [0.0, yes_y, 160.0, 40.0],
            yes_r,
            1.0,
        );
        c.atlas(
            sprites::CONFIRM_YES_NO_ATLAS,
            [160.0, no_y, 160.0, 40.0],
            no_r,
            1.0,
        );
        c.hit(yes_r, HitRectId::ConfirmYes);
        c.hit(no_r, HitRectId::ConfirmNo);
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "UI widget/modal methods bind virtual rect coordinates, state, and audio/VFS handles"
    )]
    pub fn handle_left_click(
        &mut self,
        x: f32,
        y: f32,
        in_title: bool,
        paths: &BundlePaths,
        vm: &mut Wa2Vm,
        audio: &mut Wa2Audio,
        vfs: &W2pVfs,
        renderer: &mut Wa2Renderer,
    ) -> UiAction {
        if let Some(ModalScreen::CgGallery {
            viewer: Some((list, cur_idx)),
            ..
        }) = &mut self.modal
        {
            audio.play_sys_se(vfs, 9212);
            if *cur_idx + 1 < list.len() {
                *cur_idx += 1;
            } else if let Some(ModalScreen::CgGallery { viewer, .. }) = &mut self.modal {
                *viewer = None;
            }
            return UiAction::None;
        }

        let Some(hit) = self
            .hit_zones
            .iter()
            .rev()
            .find(|z| z.contains(x, y))
            .cloned()
        else {
            if let Some(ModalScreen::VoiceMessage {
                active_card: Some(_),
            }) = &mut self.modal
            {
                audio.stop_voice(0, 0.05);
                if let Some(ModalScreen::VoiceMessage { active_card }) = &mut self.modal {
                    *active_card = None;
                }
                return UiAction::None;
            }
            if !in_title && self.modal.is_none() && self.confirm.is_none() {
                if vm.prefs.get("page_voice") == 0
                    && vm.adv_state == AdvState::WaitClick
                    && !vm.wait_key
                {
                    audio.stop_voice(0, 0.05);
                }
                let _ = vm.user_advance(vfs);
            }
            return UiAction::None;
        };

        match hit.id {
            HitRectId::ConfirmYes => {
                audio.play_sys_se(vfs, 8905);
                if let Some(conf) = self.confirm.take() {
                    return self.execute_confirm_action(conf.action, paths, vm, audio, renderer);
                }
            }
            HitRectId::ConfirmNo => {
                audio.play_sys_se(vfs, 9015);
                self.confirm = None;
            }
            HitRectId::TitleMain(idx) => {
                audio.play_sys_se(vfs, 9212);
                match idx {
                    0 => self.title_sub = TitleSubmenu::InitialStart,
                    1 => self.open_save_load(false, paths, renderer),
                    2 => self.modal = Some(ModalScreen::Options { page: 0 }),
                    3 => self.title_sub = TitleSubmenu::Special,
                    _ => return UiAction::QuitApp,
                }
            }
            HitRectId::TitleStart(idx) => match idx {
                0..=2 => {
                    audio.play_sys_se(vfs, 8905);
                    let script = ["1001", "2001", "3001"][idx];
                    return UiAction::StartChapter {
                        script: script.to_string(),
                        replay_mode: 0,
                    };
                }
                _ => {
                    audio.play_sys_se(vfs, 9213);
                    self.title_sub = TitleSubmenu::Root;
                }
            },
            HitRectId::TitleSpecial(code) => {
                if code == 6 {
                    self.navigate_title_back(audio, vfs);
                    return UiAction::None;
                }
                audio.play_sys_se(vfs, 9212);
                match code {
                    0 => self.title_sub = TitleSubmenu::MiniAfter,
                    7 => self.title_sub = TitleSubmenu::ExtraEpisode,
                    8 => self.title_sub = TitleSubmenu::DigitalNovel,
                    5 => {
                        self.title_sub = TitleSubmenu::VoiceDrama {
                            drama: None,
                            playing: None,
                        };
                    }
                    1 => {
                        audio.play_bgm(vfs, 41, true, 255, 0.2);
                        self.modal = Some(ModalScreen::CgGallery {
                            page: 0,
                            viewer: None,
                        });
                    }
                    2 => {
                        audio.play_bgm(vfs, 15, true, 255, 0.2);
                        self.modal = Some(ModalScreen::SceneReplay { page: 0 });
                    }
                    3 => {
                        if vm.sys_sav.read_sys_flag(0x68) == 1
                            && vm.sys_sav.read_sys_flag(0xA3) == 1
                        {
                            vm.sys_sav.write_sys_flag(100 + 0x22, 1);
                        }
                        audio.stop_bgm(0.1);
                        self.modal = Some(ModalScreen::BgmPlayer {
                            page: 0,
                            playing_pos: None,
                        });
                    }
                    4 if title::is_all_clear(&vm.sys_sav) => {
                        audio.stop_bgm(0.1);
                        self.modal = Some(ModalScreen::VoiceMessage { active_card: None });
                    }
                    _ => {}
                }
            }
            HitRectId::MiniAfterStory(idx) => {
                if let Some(entry) = MINI_AFTER_ENTRIES.get(idx) {
                    audio.play_sys_se(vfs, 8905);
                    return UiAction::StartChapter {
                        script: entry.script.to_string(),
                        replay_mode: 0,
                    };
                }
            }
            HitRectId::ExtraEpisodeStory(idx) => {
                if let Some(entry) = EXTRA_EPISODE_ENTRIES.get(idx) {
                    audio.play_sys_se(vfs, 8905);
                    return UiAction::StartChapter {
                        script: entry.script.to_string(),
                        replay_mode: 0,
                    };
                }
            }
            HitRectId::DigitalNovelStory(idx) => {
                let table = if self.edition.is_special() {
                    DIGITAL_NOVEL_ENTRIES
                } else {
                    BASE_DIGITAL_NOVEL_ENTRIES
                };
                if let Some(entry) = table.get(idx) {
                    audio.play_sys_se(vfs, 8905);
                    return UiAction::StartChapter {
                        script: entry.script.to_string(),
                        replay_mode: 0,
                    };
                }
            }
            HitRectId::VoiceDramaGroup(d_idx) => {
                audio.play_sys_se(vfs, 9212);
                self.title_sub = TitleSubmenu::VoiceDrama {
                    drama: Some(d_idx),
                    playing: None,
                };
            }
            HitRectId::VoiceDramaTrack(t_idx) => {
                if let TitleSubmenu::VoiceDrama {
                    drama: Some(d_idx),
                    playing,
                } = &mut self.title_sub
                {
                    if let Some(&(ogg_key, _)) = VOICE_DRAMA_GROUPS
                        .get(*d_idx)
                        .and_then(|g| g.tracks.get(t_idx))
                    {
                        audio.play_sys_se(vfs, 9212);
                        if audio.play_raw_ogg_bgm(vfs, ogg_key, 255) {
                            *playing = Some((*d_idx, t_idx));
                        }
                    }
                }
            }
            HitRectId::ReturnToTitle => {
                audio.play_sys_se(vfs, 9212);
                if self.request_return_to_title(&vm.prefs) {
                    let _ = self.execute_confirm_action(
                        ConfirmAction::ReturnToTitle,
                        paths,
                        vm,
                        audio,
                        renderer,
                    );
                }
            }
            HitRectId::ModalExit => self.close_modal(in_title, paths, &vm.prefs, audio, vfs),
            HitRectId::VoiceCardBack => {
                audio.play_sys_se(vfs, 9213);
                audio.stop_voice(0, 0.05);
                if let Some(ModalScreen::VoiceMessage { active_card }) = &mut self.modal {
                    *active_card = None;
                }
            }
            HitRectId::AdvQuick(q_idx) => {
                audio.play_sys_se(vfs, 9212);
                match q_idx {
                    0 => self.perform_save_slot(None, paths, vm, renderer),
                    1 => {
                        if let Some(sav) = read_pc_save_file(&paths.quick_save_path()) {
                            self.show_toast("クイックロードしました");
                            return UiAction::LoadFromSave(Box::new(sav));
                        }
                    }
                    2 => self.open_save_load(true, paths, renderer),
                    3 => self.open_save_load(false, paths, renderer),
                    4 => self.modal = Some(ModalScreen::Options { page: 0 }),
                    5 => {
                        let scroll = vm.backlogs.len().saturating_sub(4);
                        self.modal = Some(ModalScreen::Backlog { scroll });
                    }
                    6 => vm.auto_mode = !vm.auto_mode,
                    7 => vm.skip_mode = !vm.skip_mode,
                    8 => {
                        vm.adv_visible = false;
                        vm.adv_state = AdvState::Hide;
                    }
                    _ => {}
                }
            }
            HitRectId::Choice(idx) => {
                let _ = vm.choose_option(vfs, idx);
                let _ = vm.sys_sav.save(&paths.sys_sav_path());
            }
            HitRectId::SaveTab(tab) => {
                audio.play_sys_se(vfs, 9015);
                let save_mode = matches!(
                    self.modal,
                    Some(ModalScreen::SaveLoad {
                        save_mode: true,
                        ..
                    })
                );
                let newest = self.refresh_save_page(paths, renderer, tab);
                self.modal = Some(ModalScreen::SaveLoad {
                    save_mode,
                    page: tab,
                    newest_slot: newest,
                });
            }
            HitRectId::SavePagePrev | HitRectId::SavePageNext => {
                audio.play_sys_se(vfs, 9015);
                if let Some(ModalScreen::SaveLoad {
                    save_mode, page, ..
                }) = self.modal
                {
                    let next_page = if hit.id == HitRectId::SavePagePrev {
                        (page + 9) % 10
                    } else {
                        (page + 1) % 10
                    };
                    let newest = self.refresh_save_page(paths, renderer, next_page);
                    self.modal = Some(ModalScreen::SaveLoad {
                        save_mode,
                        page: next_page,
                        newest_slot: newest,
                    });
                }
            }
            HitRectId::SaveQuickSlot => {
                if self.quick_summary.is_some() {
                    audio.play_sys_se(vfs, 9212);
                    let action = ConfirmAction::LoadQuick;
                    if vm.prefs.get("yes_no") == 1 {
                        self.confirm = Some(ConfirmDialog {
                            prompt: "クイックセーブデータをロードします。\nよろしいですか？".into(),
                            action,
                        });
                    } else {
                        return self.execute_confirm_action(action, paths, vm, audio, renderer);
                    }
                }
            }
            HitRectId::SaveSlot(slot) => {
                let save_mode = matches!(
                    self.modal,
                    Some(ModalScreen::SaveLoad {
                        save_mode: true,
                        ..
                    })
                );
                audio.play_sys_se(vfs, 9212);
                let exists = self.save_summaries.contains_key(&slot);
                let action = if save_mode {
                    ConfirmAction::SaveSlot(slot)
                } else {
                    ConfirmAction::LoadSlot(slot)
                };
                if vm.prefs.get("yes_no") == 1 && (!save_mode || exists) {
                    self.confirm = Some(ConfirmDialog {
                        prompt: if save_mode {
                            "データを上書きします。\nよろしいですか？".into()
                        } else {
                            "データをロードします。\nよろしいですか？".into()
                        },
                        action,
                    });
                } else {
                    return self.execute_confirm_action(action, paths, vm, audio, renderer);
                }
            }
            HitRectId::BacklogVoice(idx) => {
                if let Some(entry) = vm.backlogs.get(idx) {
                    if let Some(VoiceInfo {
                        label,
                        id,
                        chr,
                        volume,
                    }) = entry.voices.first().cloned()
                    {
                        audio.play_voice(
                            vfs,
                            &vm.prefs,
                            vm.ero_mode,
                            label,
                            id,
                            chr,
                            volume,
                            false,
                            0,
                        );
                    }
                }
            }
            HitRectId::OptTab(tab) => {
                audio.play_sys_se(vfs, 9015);
                self.modal = Some(ModalScreen::Options { page: tab });
            }
            HitRectId::OptSliderDec(key)
            | HitRectId::OptSliderInc(key)
            | HitRectId::OptSliderBar(key) => {
                audio.play_sys_se(vfs, 9212);
                options::apply_slider_interaction(hit.id, hit.rect, x, key, &mut vm.prefs);
                audio.sync_volumes_from_prefs(&vm.prefs);
            }
            HitRectId::OptToggle(key, val) => {
                audio.play_sys_se(vfs, 9212);
                vm.prefs.set(key, val);
                audio.sync_volumes_from_prefs(&vm.prefs);
            }
            HitRectId::OptDefault => {
                audio.play_sys_se(vfs, 9212);
                if vm.prefs.get("yes_no") == 1 {
                    self.confirm = Some(ConfirmDialog {
                        prompt: "設定を初期状態に戻します。\nよろしいですか？".into(),
                        action: ConfirmAction::ResetDefaults,
                    });
                } else {
                    let _ = self.execute_confirm_action(
                        ConfirmAction::ResetDefaults,
                        paths,
                        vm,
                        audio,
                        renderer,
                    );
                }
            }
            HitRectId::CgTab(tab) => {
                audio.play_sys_se(vfs, 9015);
                self.modal = Some(ModalScreen::CgGallery {
                    page: tab,
                    viewer: None,
                });
            }
            HitRectId::CgPagePrev | HitRectId::CgPageNext => {
                audio.play_sys_se(vfs, 9015);
                if let Some(ModalScreen::CgGallery { page, viewer }) = &mut self.modal {
                    *page = if hit.id == HitRectId::CgPagePrev {
                        (*page + 13) % 14
                    } else {
                        (*page + 1) % 14
                    };
                    *viewer = None;
                }
            }
            HitRectId::CgCell(cell_i) => {
                if let Some(ModalScreen::CgGallery { page, viewer }) = &mut self.modal {
                    let slots = vm
                        .tables
                        .cg_slots
                        .get(*page * 12 + cell_i)
                        .map(Vec::as_slice)
                        .unwrap_or(&[]);
                    let list: Vec<i32> = slots
                        .iter()
                        .copied()
                        .filter(|&cid| {
                            vm.sys_sav.get_cg_flag(cid as usize) != 0
                                || vm.sys_sav.get_cg_flag(1_000_000 + cid as usize) != 0
                        })
                        .collect();
                    if !list.is_empty() {
                        audio.play_sys_se(vfs, 9212);
                        *viewer = Some((list, 0));
                    }
                }
            }
            HitRectId::BgmPagePrev | HitRectId::BgmPageNext => {
                audio.play_sys_se(vfs, 9213);
                if let Some(ModalScreen::BgmPlayer { page, .. }) = &mut self.modal {
                    *page = (*page + 1) % 2;
                }
            }
            HitRectId::BgmTrack(pos) => {
                if let Some(&bgm_id) = vm.tables.bgm_slot_ids.get(pos) {
                    audio.play_sys_se(vfs, 9212);
                    audio.play_bgm(vfs, bgm_id, true, 255, 0.0);
                    if let Some(ModalScreen::BgmPlayer { playing_pos, .. }) = &mut self.modal {
                        *playing_pos = Some(pos);
                    }
                }
            }
            HitRectId::SceneTab(tab) => {
                audio.play_sys_se(vfs, 9015);
                self.modal = Some(ModalScreen::SceneReplay { page: tab });
            }
            HitRectId::ScenePagePrev | HitRectId::ScenePageNext => {
                audio.play_sys_se(vfs, 9015);
                if let Some(ModalScreen::SceneReplay { page }) = &mut self.modal {
                    *page = (*page + 1) % 2;
                }
            }
            HitRectId::SceneCell(idx) => {
                if let Some(slot) = vm.tables.scene_replay_slots.get(idx) {
                    audio.play_sys_se(vfs, 8905);
                    self.modal = None;
                    let target = if vfs.exists("9999.bnr") {
                        "9999"
                    } else {
                        slot.entry_script.as_str()
                    };
                    return UiAction::StartChapter {
                        script: target.to_string(),
                        replay_mode: (idx + 1) as i32,
                    };
                }
            }
            HitRectId::VoiceCast(char_id) => {
                audio.play_sys_se(vfs, 9212);
                audio.play_voice(
                    vfs,
                    &vm.prefs,
                    false,
                    9500,
                    char_id as i32,
                    (char_id + 1) as i32,
                    255,
                    false,
                    0,
                );
                if let Some(ModalScreen::VoiceMessage { active_card }) = &mut self.modal {
                    *active_card = Some(char_id);
                }
            }
        }
        UiAction::None
    }

    fn execute_confirm_action(
        &mut self,
        action: ConfirmAction,
        paths: &BundlePaths,
        vm: &mut Wa2Vm,
        audio: &mut Wa2Audio,
        renderer: &mut Wa2Renderer,
    ) -> UiAction {
        match action {
            ConfirmAction::SaveSlot(slot) => {
                self.perform_save_slot(Some(slot), paths, vm, renderer);
                if let Some(ModalScreen::SaveLoad { page, .. }) = self.modal {
                    let newest = self.refresh_save_page(paths, renderer, page);
                    self.modal = Some(ModalScreen::SaveLoad {
                        save_mode: true,
                        page,
                        newest_slot: newest,
                    });
                }
            }
            ConfirmAction::LoadSlot(slot) => {
                if let Some(sav) = read_pc_save_file(&paths.slot_save_path(slot)) {
                    self.modal = None;
                    self.show_toast("データをロードしました");
                    return UiAction::LoadFromSave(Box::new(sav));
                }
            }
            ConfirmAction::LoadQuick => {
                if let Some(sav) = read_pc_save_file(&paths.quick_save_path()) {
                    self.modal = None;
                    self.show_toast("クイックロードしました");
                    return UiAction::LoadFromSave(Box::new(sav));
                }
            }
            ConfirmAction::ResetDefaults => {
                vm.prefs = PcSystemIni::default();
                audio.sync_volumes_from_prefs(&vm.prefs);
                let _ = vm.prefs.save(&paths.system_ini_path());
                self.show_toast("設定を初期状態に戻しました");
            }
            ConfirmAction::ReturnToTitle => {
                let _ = vm.sys_sav.save(&paths.sys_sav_path());
                let _ = vm.prefs.save(&paths.system_ini_path());
                self.modal = None;
                vm.commands.push(wa2_vm::EngineCommand::OpenTitleMenu);
            }
        }
        UiAction::None
    }

    pub fn perform_save_slot(
        &mut self,
        slot: Option<usize>,
        paths: &BundlePaths,
        vm: &mut Wa2Vm,
        renderer: &mut Wa2Renderer,
    ) {
        if vm.stack.is_empty() {
            return;
        }
        let thumb_rgba = renderer.capture_128x128_thumbnail();
        let sav = vm.capture_pc_save(thumb_rgba, current_local_system_time());
        let dst_path = match slot {
            Some(s) => paths.slot_save_path(s),
            None => paths.quick_save_path(),
        };
        if std::fs::write(&dst_path, sav.to_pc_bytes()).is_ok() {
            let _ = vm.sys_sav.save(&paths.sys_sav_path());
            match slot {
                Some(_) => self.show_toast("データをセーブしました"),
                None => self.show_toast("クイックセーブしました"),
            }
        }
    }

    pub fn close_modal(
        &mut self,
        in_title: bool,
        paths: &BundlePaths,
        prefs: &PcSystemIni,
        audio: &mut Wa2Audio,
        vfs: &W2pVfs,
    ) {
        audio.play_sys_se(vfs, 9213);
        if self.confirm.is_some() {
            self.confirm = None;
            return;
        }
        if let Some(ModalScreen::CgGallery {
            viewer: Some(_),
            page,
        }) = &self.modal
        {
            self.modal = Some(ModalScreen::CgGallery {
                page: *page,
                viewer: None,
            });
            return;
        }
        if let Some(ModalScreen::VoiceMessage {
            active_card: Some(_),
        }) = &self.modal
        {
            audio.stop_voice(0, 0.05);
            self.modal = Some(ModalScreen::VoiceMessage { active_card: None });
            return;
        }
        if matches!(self.modal, Some(ModalScreen::Options { .. })) {
            let _ = prefs.save(&paths.system_ini_path());
        }
        if in_title
            && matches!(
                self.modal,
                Some(
                    ModalScreen::CgGallery { .. }
                        | ModalScreen::BgmPlayer { .. }
                        | ModalScreen::SceneReplay { .. }
                        | ModalScreen::VoiceMessage { .. }
                )
            )
        {
            audio.stop_voice(0, 0.05);
            audio.play_bgm(vfs, 31, true, 255, 0.2);
        }
        self.modal = None;
    }

    pub fn refresh_save_page(
        &mut self,
        paths: &BundlePaths,
        renderer: &mut Wa2Renderer,
        page: usize,
    ) -> Option<usize> {
        let start = page * 10;
        for slot in start..(start + 10).min(100) {
            if let Some(sav) = read_pc_save_file(&paths.slot_save_path(slot)) {
                let key = format!("__sav_thumb_{slot:02}");
                renderer.upload_dynamic_rgba(&key, 128, 128, &sav.thumbnail_rgba);
                self.save_summaries
                    .insert(slot, build_slot_summary(&sav, key));
            } else {
                self.save_summaries.remove(&slot);
            }
        }

        self.quick_summary = read_pc_save_file(&paths.quick_save_path()).map(|sav| {
            let key = "__sav_thumb_Q".to_string();
            renderer.upload_dynamic_rgba(&key, 128, 128, &sav.thumbnail_rgba);
            build_slot_summary(&sav, key)
        });

        let mut best: Option<(u64, usize)> = None;
        let mut hdr = [0u8; 24];
        for slot in 0..100 {
            let p = paths.slot_save_path(slot);
            let Ok(mut f) = std::fs::File::open(&p) else {
                continue;
            };
            if f.metadata()
                .map(|m| m.len() == PC_SAVE_SIZE as u64)
                .unwrap_or(false)
                && f.read_exact(&mut hdr).is_ok()
            {
                let yr = u16::from_le_bytes([hdr[8], hdr[9]]) as u64;
                let mo = u16::from_le_bytes([hdr[10], hdr[11]]) as u64;
                let dy = u16::from_le_bytes([hdr[14], hdr[15]]) as u64;
                let hr = u16::from_le_bytes([hdr[16], hdr[17]]) as u64;
                let mn = u16::from_le_bytes([hdr[18], hdr[19]]) as u64;
                let sc = u16::from_le_bytes([hdr[20], hdr[21]]) as u64;
                let stamp = ((((yr * 13 + mo) * 32 + dy) * 24 + hr) * 60 + mn) * 60 + sc;
                if best.map(|(b, _)| stamp > b).unwrap_or(true) {
                    best = Some((stamp, slot));
                }
            }
        }
        best.map(|(_, s)| s)
    }

    pub fn open_save_load(
        &mut self,
        save_mode: bool,
        paths: &BundlePaths,
        renderer: &mut Wa2Renderer,
    ) {
        let cur_page = match &self.modal {
            Some(ModalScreen::SaveLoad { page, .. }) => *page,
            _ => 0,
        };
        let newest = self.refresh_save_page(paths, renderer, cur_page);
        self.modal = Some(ModalScreen::SaveLoad {
            save_mode,
            page: cur_page,
            newest_slot: newest,
        });
    }
}

pub fn read_pc_save_file(path: &Path) -> Option<PcSaveData> {
    let bytes = std::fs::read(path).ok()?;
    (bytes.len() == PC_SAVE_SIZE)
        .then(|| PcSaveData::from_pc_bytes(&bytes).ok())
        .flatten()
}

fn build_slot_summary(sav: &PcSaveData, thumb_key: String) -> SaveSlotSummary {
    let script_name = sav
        .vm_slots
        .first()
        .map(|s| s.script_name.clone())
        .unwrap_or_default();
    let raw_preview = if !sav.preview_text.trim().is_empty() {
        sav.preview_text.trim().to_string()
    } else {
        strip_leaf_markup(&sav.full_text)
    };
    let chs: Vec<char> = raw_preview.chars().collect();
    let preview = if chs.len() > 14 {
        format!("{}…", chs[..13].iter().collect::<String>())
    } else {
        raw_preview
    };
    SaveSlotSummary {
        timestamp: sav.timestamp,
        script_name,
        month: sav.calendar.month,
        day: sav.calendar.day,
        preview,
        thumb_key,
    }
}
