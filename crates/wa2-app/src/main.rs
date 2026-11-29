//! Native Apple Silicon (`aarch64-apple-darwin`) Entry Point for `WHITE ALBUM 2.app`
//! and `WHITE ALBUM 2 Special Contents.app`.

mod gamepad;
mod paths;
mod ui;

use anyhow::Result;
use gamepad::{Gamepad, PadButton};
use paths::{file_exists_nonempty, AppEdition, BundlePaths};
use std::sync::Arc;
use std::time::Instant;
use ui::{FocusDir, HitRectId, ModalScreen, TitleSubmenu, UiAction, UiController};
use wa2_audio::Wa2AudioEngine as Wa2Audio;
use wa2_formats::{
    save::{PcSaveData, PcSysSav, PcSystemIni},
    tables::EngineTables,
    w2p::{W2pArchive, W2pVfs},
};
use wa2_render::{MacVideoPlayer, UiDrawCmd, Wa2Renderer, VIRTUAL_H, VIRTUAL_W};
use wa2_vm::{AdvState, EngineCommand, Wa2Vm};
use winit::{
    application::ApplicationHandler,
    dpi::LogicalSize,
    event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    keyboard::{KeyCode, ModifiersState, PhysicalKey},
    window::{Fullscreen, Window, WindowId},
};

#[derive(Debug, Clone, PartialEq, Eq)]
enum AppMode {
    BootLogo,
    BootOpening,
    Title,
    InGame,
    ScriptMovie { can_skip: bool },
}

struct Wa2MacApp {
    paths: BundlePaths,
    vfs: W2pVfs,
    audio: Wa2Audio,
    vm: Wa2Vm,
    ui: UiController,

    mode: AppMode,
    video_player: Option<MacVideoPlayer>,
    movie_start: Option<Instant>,
    window: Option<Arc<Window>>,
    renderer: Option<Wa2Renderer>,
    modifiers: ModifiersState,
    last_frame: Instant,
    last_wheel_step: Instant,
    gamepad: Gamepad,
    headless_smoke: bool,
}

impl Wa2MacApp {
    fn new(paths: BundlePaths, headless_smoke: bool) -> Result<Self> {
        let open_in = |dir: &std::path::Path, name: &str| -> Result<Option<W2pArchive>> {
            let p = dir.join(name);
            p.exists().then(|| W2pArchive::open(&p)).transpose()
        };
        let mount = |vfs: &mut W2pVfs, pfx: Option<&str>, arc: &Option<W2pArchive>| {
            if let Some(a) = arc {
                vfs.mount_archive(pfx, a.clone());
            }
        };

        let ic_gfx = open_in(&paths.base_data_dir, "ic_gfx.w2p")?;
        let main_gfx = open_in(&paths.base_data_dir, "main_gfx.w2p")?;
        let ic_audio = open_in(&paths.base_data_dir, "ic_audio.w2p")?;
        let main_audio = open_in(&paths.base_data_dir, "main_audio.w2p")?;
        let main_scripts = open_in(&paths.base_data_dir, "main_scripts.w2p")?;

        let mut vfs = W2pVfs::new();
        match paths.edition {
            AppEdition::Main => {
                mount(&mut vfs, None, &ic_gfx);
                mount(&mut vfs, Some("ic:"), &ic_gfx);
                mount(&mut vfs, None, &main_gfx);
                mount(&mut vfs, None, &ic_audio);
                mount(&mut vfs, None, &main_audio);
                mount(&mut vfs, None, &main_scripts);
            }
            AppEdition::Special => {
                let sc_gfx = open_in(&paths.sc_data_dir, "sc_gfx.w2p")?;
                let sc_audio = open_in(&paths.sc_data_dir, "sc_audio.w2p")?;
                let sc_scripts = open_in(&paths.sc_data_dir, "sc_scripts.w2p")?;
                mount(&mut vfs, None, &ic_gfx);
                mount(&mut vfs, None, &main_gfx);
                mount(&mut vfs, None, &sc_gfx);
                mount(&mut vfs, None, &ic_audio);
                mount(&mut vfs, None, &main_audio);
                mount(&mut vfs, None, &sc_audio);
                mount(&mut vfs, None, &main_scripts);
                mount(&mut vfs, None, &sc_scripts);
            }
        }

        let edition = paths.edition;
        let sys_sav = PcSysSav::load_or_create(&paths.sys_sav_path())?;
        let prefs = PcSystemIni::load_or_default(&paths.system_ini_path());
        let tables = Arc::new(EngineTables::load_or_default(&paths.engine_tables_path()));
        let audio = Wa2Audio::new(&prefs);
        let vm = Wa2Vm::with_tables(sys_sav, prefs, tables);

        Ok(Self {
            paths,
            vfs,
            audio,
            vm,
            ui: UiController::new(edition),
            mode: AppMode::BootLogo,
            video_player: None,
            movie_start: None,
            window: None,
            renderer: None,
            modifiers: ModifiersState::empty(),
            last_frame: Instant::now(),
            last_wheel_step: Instant::now(),
            gamepad: Gamepad::default(),
            headless_smoke,
        })
    }

    fn flush_persistent_state(&self) {
        let _ = self.vm.sys_sav.save(&self.paths.sys_sav_path());
        let _ = self.vm.prefs.save(&self.paths.system_ini_path());
    }

    fn enter_boot_sequence(&mut self) {
        if self.vm.prefs.get("mov_lv") > 0 {
            let p = self.paths.movie_path("mv00");
            if file_exists_nonempty(&p, 1024) && self.start_movie_playback("mv00") {
                self.mode = AppMode::BootLogo;
                return;
            }
        }
        self.enter_boot_opening_or_title();
    }

    fn enter_boot_opening_or_title(&mut self) {
        if !self.paths.edition.is_special() && self.vm.prefs.get("mov_lv") > 0 {
            // Original `WA2.exe` OP movie progression:
            // Only play an OP movie on boot once that OP has been seen in-game (`220` Coda, `210` CC, `202` IC).
            let op_name = if self.vm.sys_sav.read_sys_flag(220) != 0 {
                Some("mv20")
            } else if self.vm.sys_sav.read_sys_flag(210) != 0 {
                Some("mv10")
            } else if self.vm.sys_sav.read_sys_flag(202) != 0 {
                Some("mv02")
            } else {
                None
            };
            if let Some(op) = op_name {
                let p = self.paths.movie_path(op);
                if file_exists_nonempty(&p, 1024) && self.start_movie_playback(op) {
                    self.mode = AppMode::BootOpening;
                    return;
                }
            }
        }
        self.enter_title_screen();
    }

    fn enter_title_screen(&mut self) {
        self.stop_movie_playback();
        if let Some(r) = &mut self.renderer {
            r.weather_sim.clear();
        }
        self.mode = AppMode::Title;
        self.ui.title_sub = TitleSubmenu::Root;
        self.ui.title_intro_sec = 0.0;
        self.ui.modal = None;
        self.audio.stop_all();
        self.audio.play_bgm(&self.vfs, 31, true, 255, 0.4);
    }

    fn start_movie_playback(&mut self, name: &str) -> bool {
        let p = self.paths.movie_path(name);
        match MacVideoPlayer::open(&p) {
            Ok(player) => {
                if let Some(r) = &mut self.renderer {
                    if player.has_frame {
                        r.upload_dynamic_bgra(
                            "__video",
                            player.width,
                            player.height,
                            player.current_bgra(),
                        );
                    }
                }
                self.audio.stop_bgm(0.0);
                self.audio.play_movie_audio_file(&p);
                self.movie_start = Some(Instant::now());
                self.video_player = Some(player);
                true
            }
            Err(e) => {
                log::warn!("Skipping video {name} ({e})");
                false
            }
        }
    }

    fn stop_movie_playback(&mut self) {
        self.video_player = None;
        self.movie_start = None;
        self.audio.stop_movie_audio();
        if let Some(r) = &mut self.renderer {
            r.remove_dynamic_texture("__video");
        }
    }

    fn reset_vm_preserving_state(&mut self) {
        let sys_sav = std::mem::replace(&mut self.vm.sys_sav, PcSysSav::new_empty());
        let prefs = self.vm.prefs.clone();
        let tables = Arc::clone(&self.vm.tables);
        self.vm = Wa2Vm::with_tables(sys_sav, prefs, tables);
    }

    fn start_chapter(&mut self, script: &str, replay_mode: i32) {
        self.stop_movie_playback();
        self.audio.stop_all();
        self.reset_vm_preserving_state();
        self.vm.replay_mode = replay_mode;
        if let Err(e) = self.vm.start_script(&self.vfs, script, 0) {
            log::error!("Failed to start script {script}: {e:?}");
            self.enter_title_screen();
            return;
        }
        self.mode = AppMode::InGame;
        self.ui.modal = None;
        self.step_vm(0.016);
    }

    fn load_save_state(&mut self, sav: PcSaveData) {
        self.stop_movie_playback();
        self.audio.stop_all();
        self.reset_vm_preserving_state();
        if let Err(e) = self.vm.restore_pc_save(&self.vfs, &sav) {
            log::error!("Failed to restore save: {e:?}");
            return;
        }
        self.mode = AppMode::InGame;
        self.ui.modal = None;
        self.drain_vm_commands();
    }

    fn drain_vm_commands(&mut self) {
        let cmds = std::mem::take(&mut self.vm.commands);
        for cmd in cmds {
            match cmd {
                EngineCommand::PlayBgm {
                    id,
                    loop_flag,
                    volume,
                    fade_secs,
                } => {
                    self.audio
                        .play_bgm(&self.vfs, id, loop_flag, volume, fade_secs);
                }
                EngineCommand::StopBgm { fade_secs } => {
                    self.audio.stop_bgm(fade_secs);
                }
                EngineCommand::SetBgmVolume { volume, fade_secs } => {
                    self.audio.set_bgm_volume(volume, fade_secs);
                }
                EngineCommand::PlaySeOneShot { id, volume } => {
                    self.audio.play_se_oneshot(&self.vfs, id, volume);
                }
                EngineCommand::PlaySeChannel {
                    channel,
                    id,
                    loop_flag,
                    fade_secs,
                    volume,
                } => {
                    self.audio
                        .play_se_channel(&self.vfs, channel, id, loop_flag, fade_secs, volume);
                }
                EngineCommand::StopSeChannel { channel, fade_secs } => {
                    self.audio.stop_se_channel(channel, fade_secs);
                }
                EngineCommand::SetSeChannelVolume {
                    channel,
                    volume,
                    fade_secs,
                } => {
                    self.audio.set_se_channel_vol(channel, volume, fade_secs);
                }
                EngineCommand::PlayVoice {
                    label,
                    id,
                    chr,
                    volume,
                    loop_flag,
                    channel,
                } => {
                    self.audio.play_voice(
                        &self.vfs,
                        &self.vm.prefs,
                        self.vm.ero_mode,
                        label,
                        id,
                        chr,
                        volume,
                        loop_flag,
                        channel,
                    );
                }
                EngineCommand::StopVoice { channel, fade_secs } => {
                    self.audio.stop_voice(channel, fade_secs);
                }
                EngineCommand::SetVoiceVolume {
                    channel,
                    volume,
                    fade_secs,
                } => {
                    self.audio.set_voice_volume(channel, volume, fade_secs);
                }
                EngineCommand::PlaySysSe { id } => {
                    self.audio.play_sys_se(&self.vfs, id);
                }
                EngineCommand::PlayMovie { name, can_skip } => {
                    if self.vm.prefs.get("mov_lv") > 0 && self.start_movie_playback(&name) {
                        self.mode = AppMode::ScriptMovie { can_skip };
                    }
                }
                EngineCommand::StopAllAudio => {
                    self.audio.stop_all();
                }
                EngineCommand::OpenTitleMenu => {
                    let _ = self.vm.sys_sav.save(&self.paths.sys_sav_path());
                    self.enter_title_screen();
                    return;
                }
                EngineCommand::OpenCalendar => {}
            }
        }
    }

    fn step_vm(&mut self, dt: f32) {
        let v0_rem = self.audio.voice_remaining_secs(0);
        let audio_ref = &self.audio;
        let movie_playing = matches!(self.mode, AppMode::ScriptMovie { .. });
        if let Err(e) = self.vm.tick(
            &self.vfs,
            dt,
            v0_rem,
            &|ch| audio_ref.is_voice_active(ch),
            &|ch| audio_ref.is_se_active(ch),
            movie_playing,
        ) {
            log::error!("VM tick error: {e:?}");
        }
        self.drain_vm_commands();
        if self.mode == AppMode::InGame && self.vm.stack.is_empty() {
            let _ = self.vm.sys_sav.save(&self.paths.sys_sav_path());
            self.enter_title_screen();
        }
    }

    fn handle_ui_action(&mut self, action: UiAction, event_loop: &ActiveEventLoop) {
        match action {
            UiAction::None => {}
            UiAction::StartChapter {
                script,
                replay_mode,
            } => self.start_chapter(&script, replay_mode),
            UiAction::LoadFromSave(sav) => self.load_save_state(*sav),
            UiAction::QuitApp => {
                self.flush_persistent_state();
                event_loop.exit();
            }
        }
    }

    fn toggle_fullscreen(&mut self) {
        if let Some(win) = &self.window {
            if win.fullscreen().is_some() {
                win.set_fullscreen(None);
            } else {
                win.set_fullscreen(Some(Fullscreen::Borderless(None)));
            }
        }
    }

    fn update_and_render(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        let dt = now
            .duration_since(self.last_frame)
            .as_secs_f32()
            .clamp(0.001, 0.1);
        self.last_frame = now;
        self.ui.tick(dt);

        match self.mode.clone() {
            AppMode::BootLogo | AppMode::BootOpening | AppMode::ScriptMovie { .. } => {
                let mut finished = true;
                let wall_t = self
                    .movie_start
                    .map(|t0| t0.elapsed().as_secs_f64())
                    .unwrap_or(0.0);
                let master_t = match self.audio.movie_audio_time_secs() {
                    Some(at) if at > 0.001 => at,
                    _ => wall_t,
                };
                if let Some(vp) = &mut self.video_player {
                    if vp.step_to_time(master_t) {
                        if let Some(r) = &mut self.renderer {
                            r.upload_dynamic_bgra(
                                "__video",
                                vp.width,
                                vp.height,
                                vp.current_bgra(),
                            );
                        }
                    }
                    finished = vp.finished;
                }
                if finished {
                    match self.mode {
                        AppMode::BootLogo => self.enter_boot_opening_or_title(),
                        AppMode::BootOpening => self.enter_title_screen(),
                        AppMode::ScriptMovie { .. } => {
                            self.stop_movie_playback();
                            self.mode = AppMode::InGame;
                            self.step_vm(0.016);
                        }
                        _ => {}
                    }
                }
            }
            AppMode::Title => {
                if let Some(r) = &mut self.renderer {
                    r.weather_sim
                        .sync_and_step(3 | 0x100 | 0xe00, 0, 3, 0, 400, dt);
                }
            }
            AppMode::InGame => {
                if self.ui.modal.is_none() && self.ui.confirm.is_none() {
                    self.step_vm(dt);
                }
            }
        }

        // Auto-close VoiceMessage active card once voice ch 0 finishes
        if let Some(ModalScreen::VoiceMessage {
            active_card: Some(_),
        }) = &self.ui.modal
        {
            if !self.audio.is_voice_active(0) {
                self.ui.modal = Some(ModalScreen::VoiceMessage { active_card: None });
            }
        }

        let Some(mut renderer) = self.renderer.take() else {
            return;
        };

        let res = match self.mode {
            AppMode::BootLogo | AppMode::BootOpening | AppMode::ScriptMovie { .. } => {
                let draws = vec![UiDrawCmd::DynamicTexture {
                    key: "__video".to_string(),
                    src_px: None,
                    dst: [0.0, 0.0, VIRTUAL_W, VIRTUAL_H],
                    color: [1.0, 1.0, 1.0, 1.0],
                }];
                renderer.render_frame(None, &self.vfs, &draws, dt)
            }
            AppMode::Title => {
                let draws =
                    self.ui
                        .build_ui_draws(true, &self.vm, &self.audio, &self.vfs, &mut renderer);
                renderer.render_frame(None, &self.vfs, &draws, dt)
            }
            AppMode::InGame => {
                let draws =
                    self.ui
                        .build_ui_draws(false, &self.vm, &self.audio, &self.vfs, &mut renderer);
                renderer.render_frame(Some(&self.vm), &self.vfs, &draws, dt)
            }
        };

        self.renderer = Some(renderer);
        if let Err(e) = res {
            log::error!("Render error: {e:?}");
        }

        if self.headless_smoke && self.ui.title_intro_sec > 0.25 {
            self.flush_persistent_state();
            event_loop.exit();
        }
    }
}

/// Input actions shared by mouse, keyboard and game controller.
impl Wa2MacApp {
    /// Left click / controller ○ on a menu: click at the (virtual) cursor position.
    fn primary_click(&mut self, event_loop: &ActiveEventLoop) {
        match self.mode {
            AppMode::BootLogo => {
                if self.paths.edition.is_special()
                    || self.vm.sys_sav.read_sys_flag(202) != 0
                    || self.vm.sys_sav.read_sys_flag(210) != 0
                    || self.vm.sys_sav.read_sys_flag(220) != 0
                    || self.vm.sys_sav.read_sys_flag(0) != 0
                {
                    self.enter_boot_opening_or_title();
                }
                return;
            }
            AppMode::BootOpening => {
                self.enter_title_screen();
                return;
            }
            AppMode::ScriptMovie { .. } => {
                self.skip_movie_if_allowed();
                return;
            }
            _ => {}
        }

        let (vx, vy) = self.ui.cursor_pos;
        let in_title = self.mode == AppMode::Title;
        let Some(mut renderer) = self.renderer.take() else {
            return;
        };
        let action = self.ui.handle_left_click(
            vx,
            vy,
            in_title,
            &self.paths,
            &mut self.vm,
            &mut self.audio,
            &self.vfs,
            &mut renderer,
        );
        self.renderer = Some(renderer);
        self.handle_ui_action(action, event_loop);
        if self.mode == AppMode::InGame {
            self.drain_vm_commands();
        }
    }

    /// Right click / controller ×: close a screen, go back, or hide/show the message window.
    fn secondary_click(&mut self) {
        if self.ui.modal.is_some() || self.ui.confirm.is_some() {
            let in_title = self.mode == AppMode::Title;
            self.ui.close_modal(
                in_title,
                &self.paths,
                &self.vm.prefs,
                &mut self.audio,
                &self.vfs,
            );
        } else if self.mode == AppMode::Title && self.ui.title_sub != TitleSubmenu::Root {
            self.ui.navigate_title_back(&mut self.audio, &self.vfs);
        } else if self.mode == AppMode::InGame {
            if self.vm.adv_state == AdvState::Hide {
                self.vm.adv_visible = true;
                self.vm.adv_state = AdvState::WaitClick;
            } else if self.vm.adv_visible && self.vm.adv_state == AdvState::WaitClick {
                self.vm.adv_visible = false;
                self.vm.adv_state = AdvState::Hide;
            }
        }
    }

    fn skip_movie_if_allowed(&mut self) {
        if let AppMode::ScriptMovie { can_skip } = self.mode {
            if can_skip || self.vm.prefs.get("msg_cut_optin") == 1 {
                self.stop_movie_playback();
                self.mode = AppMode::InGame;
                self.step_vm(0.016);
            }
        }
    }

    /// In game with no screen or dialog open on top of the story.
    fn in_game_idle(&self) -> bool {
        self.mode == AppMode::InGame && self.ui.modal.is_none() && self.ui.confirm.is_none()
    }

    fn advance_text(&mut self) {
        if self.vm.prefs.get("page_voice") == 0
            && self.vm.adv_state == AdvState::WaitClick
            && !self.vm.wait_key
        {
            self.audio.stop_voice(0, 0.05);
        }
        let _ = self.vm.user_advance(&self.vfs);
        self.drain_vm_commands();
    }

    fn open_backlog(&mut self) {
        if !self.vm.backlogs.is_empty() {
            let scroll = self.vm.backlogs.len().saturating_sub(4);
            self.ui.modal = Some(ModalScreen::Backlog { scroll });
        }
    }

    /// Scroll the open backlog by `delta` entries; scrolling past the newest entry closes it.
    /// Returns `false` when the backlog isn't open.
    fn backlog_scroll(&mut self, delta: isize) -> bool {
        let max_s = self.vm.backlogs.len().saturating_sub(4);
        let Some(ModalScreen::Backlog { scroll }) = &mut self.ui.modal else {
            return false;
        };
        if delta < 0 {
            *scroll = scroll.saturating_sub(delta.unsigned_abs());
        } else if *scroll < max_s {
            *scroll = (*scroll + delta.unsigned_abs()).min(max_s);
        } else {
            self.ui.modal = None;
        }
        true
    }

    fn open_options(&mut self) {
        self.audio.play_sys_se(&self.vfs, 9212);
        self.ui.modal = Some(ModalScreen::Options { page: 0 });
    }

    fn quick_save(&mut self) {
        if let Some(mut r) = self.renderer.take() {
            self.ui
                .perform_save_slot(None, &self.paths, &mut self.vm, &mut r);
            self.renderer = Some(r);
        }
    }

    fn quick_load(&mut self) {
        if let Some(sav) = ui::read_pc_save_file(&self.paths.quick_save_path()) {
            self.load_save_state(sav);
        }
    }

    fn poll_gamepad(&mut self, event_loop: &ActiveEventLoop) {
        if !self.window.as_ref().is_some_and(|w| w.has_focus()) {
            if self.gamepad.reset() {
                self.vm.ctrl_held_skip = false;
            }
            return;
        }
        let frame = self.gamepad.poll(Instant::now());
        if let Some(held) = frame.square_changed {
            self.vm.ctrl_held_skip = held;
        }
        for b in frame.pressed {
            self.handle_pad_button(b, event_loop);
        }
    }

    /// PS3 edition controls: ○ confirm/advance, × hide window/back, △ system menu, □ (hold) skip,
    /// L1/R1 page switch/backlog, L2 quick save, R2 quick load, START auto, D-pad/stick cursor.
    fn handle_pad_button(&mut self, b: PadButton, event_loop: &ActiveEventLoop) {
        let story_idle = self.in_game_idle() && !self.vm.select_showing;
        match b {
            PadButton::Circle => self.pad_confirm(event_loop),
            PadButton::Cross if matches!(self.mode, AppMode::InGame | AppMode::Title) => {
                self.secondary_click();
            }
            PadButton::Triangle if self.in_game_idle() => self.open_options(),
            PadButton::L1 | PadButton::R1 => {
                self.pad_page(if b == PadButton::L1 { -1 } else { 1 }, event_loop);
            }
            PadButton::L2 if self.in_game_idle() && self.vm.replay_mode == 0 => self.quick_save(),
            PadButton::R2 if self.in_game_idle() && self.vm.replay_mode == 0 => self.quick_load(),
            PadButton::Start if self.in_game_idle() => self.vm.auto_mode = !self.vm.auto_mode,
            PadButton::Up if story_idle => self.open_backlog(),
            PadButton::Up | PadButton::Down | PadButton::Left | PadButton::Right => {
                let dir = match b {
                    PadButton::Up => FocusDir::Up,
                    PadButton::Down => FocusDir::Down,
                    PadButton::Left => FocusDir::Left,
                    _ => FocusDir::Right,
                };
                let handled = match dir {
                    FocusDir::Up => self.backlog_scroll(-1),
                    FocusDir::Down => self.backlog_scroll(1),
                    _ => false,
                };
                if !handled && !story_idle && matches!(self.mode, AppMode::InGame | AppMode::Title)
                {
                    self.ui.move_focus(dir, &mut self.audio, &self.vfs);
                }
            }
            _ => {}
        }
    }

    /// ○: advance the story, or click the focused menu item / choice.
    fn pad_confirm(&mut self, event_loop: &ActiveEventLoop) {
        if !matches!(self.mode, AppMode::InGame | AppMode::Title) {
            self.primary_click(event_loop); // boot logo, opening, script movie
            return;
        }
        if self.in_game_idle() && !self.vm.select_showing {
            self.advance_text();
            return;
        }
        let in_cg_viewer = matches!(
            self.ui.modal,
            Some(ModalScreen::CgGallery {
                viewer: Some(_),
                ..
            })
        );
        let hovered = self.ui.hovered;
        if !in_cg_viewer
            && hovered
                .and_then(|h| self.ui.zone_center(|id| id == h))
                .is_none()
        {
            // Nothing focused on this screen yet: the first ○ focuses its first item.
            self.ui
                .move_focus(FocusDir::Down, &mut self.audio, &self.vfs);
        } else {
            self.primary_click(event_loop);
        }
    }

    /// L1 / R1: open the backlog from the story, scroll it by a page, or flip a screen's pages.
    fn pad_page(&mut self, delta: isize, event_loop: &ActiveEventLoop) {
        if self.backlog_scroll(delta * 4) {
            return;
        }
        if self.in_game_idle() && !self.vm.select_showing {
            self.open_backlog();
            return;
        }
        let next = delta > 0;
        let arrow = self.ui.zone_center(|id| {
            if next {
                matches!(
                    id,
                    HitRectId::SavePageNext
                        | HitRectId::CgPageNext
                        | HitRectId::BgmPageNext
                        | HitRectId::ScenePageNext
                )
            } else {
                matches!(
                    id,
                    HitRectId::SavePagePrev
                        | HitRectId::CgPagePrev
                        | HitRectId::BgmPagePrev
                        | HitRectId::ScenePagePrev
                )
            }
        });
        let tab = match self.ui.modal {
            Some(ModalScreen::Options { page }) => page
                .checked_add_signed(delta)
                .and_then(|p| self.ui.zone_center(|id| id == HitRectId::OptTab(p))),
            _ => None,
        };
        if let Some((x, y)) = arrow.or(tab) {
            self.ui.update_hover(x, y, &mut self.audio, &self.vfs);
            self.primary_click(event_loop);
        }
    }
}

impl ApplicationHandler for Wa2MacApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title(self.paths.edition.window_title())
            .with_inner_size(LogicalSize::new(1280.0, 720.0))
            .with_min_inner_size(LogicalSize::new(640.0, 360.0));
        match event_loop.create_window(attrs) {
            Ok(win) => {
                let arc_win = Arc::new(win);
                match Wa2Renderer::new(Arc::clone(&arc_win)) {
                    Ok(renderer) => {
                        self.window = Some(arc_win);
                        self.renderer = Some(renderer);
                        if self.headless_smoke {
                            self.enter_title_screen();
                        } else {
                            self.enter_boot_sequence();
                        }
                    }
                    Err(e) => {
                        log::error!("Failed to initialize Metal renderer: {e:?}");
                        event_loop.exit();
                    }
                }
            }
            Err(e) => {
                log::error!("Failed to create window: {e:?}");
                event_loop.exit();
            }
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        match event {
            WindowEvent::CloseRequested => {
                self.flush_persistent_state();
                event_loop.exit();
            }
            WindowEvent::Resized(new_size) => {
                if let Some(r) = &mut self.renderer {
                    r.resize(new_size.width, new_size.height);
                }
            }
            WindowEvent::ModifiersChanged(m) => {
                self.modifiers = m.state();
                self.vm.ctrl_held_skip = self.modifiers.control_key();
            }
            WindowEvent::CursorMoved { position, .. } => {
                if let Some(r) = &self.renderer {
                    let (vx, vy) = r.window_to_virtual(position.x, position.y);
                    self.ui.update_hover(vx, vy, &mut self.audio, &self.vfs);
                }
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => self.primary_click(event_loop),
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Right,
                ..
            } => self.secondary_click(),
            WindowEvent::MouseWheel { delta, .. } => {
                if self.last_wheel_step.elapsed().as_millis() < 120 {
                    return;
                }
                let dy = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(p) => (p.y as f32) / 24.0,
                };
                if dy.abs() < 0.25 {
                    return;
                }
                self.last_wheel_step = Instant::now();

                if self.backlog_scroll(if dy > 0.0 { -1 } else { 1 }) {
                    return;
                }

                if self.mode == AppMode::InGame
                    && self.ui.modal.is_none()
                    && self.ui.confirm.is_none()
                {
                    if dy > 0.0 {
                        self.open_backlog();
                    } else if dy < 0.0 {
                        self.advance_text();
                    }
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                let pressed = event.state == ElementState::Pressed;
                let PhysicalKey::Code(code) = event.physical_key else {
                    return;
                };
                if matches!(code, KeyCode::ControlLeft | KeyCode::ControlRight) {
                    self.vm.ctrl_held_skip = pressed;
                    return;
                }
                if !pressed || event.repeat {
                    return;
                }

                if (self.modifiers.super_key() && code == KeyCode::KeyF) || code == KeyCode::F11 {
                    self.toggle_fullscreen();
                    return;
                }
                if self.modifiers.super_key() && code == KeyCode::KeyQ {
                    self.flush_persistent_state();
                    event_loop.exit();
                    return;
                }

                match code {
                    KeyCode::Escape => {
                        if matches!(self.mode, AppMode::BootOpening) {
                            self.enter_title_screen();
                        } else if self.ui.modal.is_some() || self.ui.confirm.is_some() {
                            let in_title = self.mode == AppMode::Title;
                            self.ui.close_modal(
                                in_title,
                                &self.paths,
                                &self.vm.prefs,
                                &mut self.audio,
                                &self.vfs,
                            );
                        } else if self.mode == AppMode::Title
                            && self.ui.title_sub != TitleSubmenu::Root
                        {
                            self.ui.navigate_title_back(&mut self.audio, &self.vfs);
                        } else if self.mode == AppMode::InGame {
                            self.audio.play_sys_se(&self.vfs, 9213);
                            if self.ui.request_return_to_title(&self.vm.prefs) {
                                self.flush_persistent_state();
                                self.enter_title_screen();
                            }
                        }
                    }
                    KeyCode::KeyO | KeyCode::F4 | KeyCode::F10
                        if self.mode == AppMode::InGame && self.ui.modal.is_none() =>
                    {
                        self.open_options();
                    }
                    KeyCode::Space | KeyCode::Enter => match self.mode {
                        AppMode::BootLogo | AppMode::BootOpening => self.enter_title_screen(),
                        AppMode::ScriptMovie { .. } => self.skip_movie_if_allowed(),
                        AppMode::InGame if self.ui.modal.is_none() && self.ui.confirm.is_none() => {
                            self.advance_text();
                        }
                        _ => {}
                    },
                    KeyCode::KeyA if self.mode == AppMode::InGame && self.ui.modal.is_none() => {
                        self.vm.auto_mode = !self.vm.auto_mode;
                    }
                    KeyCode::KeyF if self.mode == AppMode::InGame && self.ui.modal.is_none() => {
                        self.vm.skip_mode = !self.vm.skip_mode;
                    }
                    KeyCode::KeyB | KeyCode::ArrowUp | KeyCode::PageUp
                        if self.mode == AppMode::InGame && self.ui.modal.is_none() =>
                    {
                        self.open_backlog();
                    }
                    KeyCode::KeyS | KeyCode::F2
                        if self.mode == AppMode::InGame
                            && self.ui.modal.is_none()
                            && self.vm.replay_mode == 0 =>
                    {
                        if let Some(mut r) = self.renderer.take() {
                            self.ui.open_save_load(true, &self.paths, &mut r);
                            self.renderer = Some(r);
                        }
                    }
                    KeyCode::KeyL | KeyCode::F3
                        if self.mode == AppMode::InGame
                            && self.ui.modal.is_none()
                            && self.vm.replay_mode == 0 =>
                    {
                        if let Some(mut r) = self.renderer.take() {
                            self.ui.open_save_load(false, &self.paths, &mut r);
                            self.renderer = Some(r);
                        }
                    }
                    KeyCode::KeyQ | KeyCode::F5
                        if self.mode == AppMode::InGame
                            && self.ui.modal.is_none()
                            && self.vm.replay_mode == 0 =>
                    {
                        self.quick_save();
                    }
                    KeyCode::KeyW | KeyCode::F9
                        if self.mode == AppMode::InGame
                            && self.ui.modal.is_none()
                            && self.vm.replay_mode == 0 =>
                    {
                        self.quick_load();
                    }
                    _ => {}
                }
            }
            WindowEvent::RedrawRequested => {
                self.poll_gamepad(event_loop);
                self.update_and_render(event_loop);
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        event_loop.set_control_flow(ControlFlow::Poll);
        if let Some(win) = &self.window {
            win.request_redraw();
        }
    }
}

fn main() -> Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    let headless_smoke = std::env::args().any(|a| a == "--smoke-test");
    let paths = BundlePaths::discover()?;
    log::info!(
        "{} | BaseData: {:?} | ScData: {:?} | Saves: {:?}",
        paths.edition.window_title(),
        paths.base_data_dir,
        paths.sc_data_dir,
        paths.saves_dir
    );

    if std::env::args().any(|a| a == "--verify-bundle") {
        let app = Wa2MacApp::new(paths, true)?;
        println!(
            "VERIFY_BUNDLE_OK: edition={:?} vfs_keys={} tables_scripts={} ic_clear={} cc_clear={}",
            app.paths.edition,
            app.vfs.all_keys().len(),
            app.vm.tables.script_list.len(),
            app.vm.sys_sav.read_sys_flag(0),
            app.vm.sys_sav.read_sys_flag(1)
        );
        return Ok(());
    }

    let event_loop = EventLoop::new()?;
    let mut app = Wa2MacApp::new(paths, headless_smoke)?;
    event_loop.run_app(&mut app)?;
    Ok(())
}
