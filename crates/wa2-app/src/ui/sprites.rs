//! Compile-time catalog of all Leaf `grp.pak` (`ic_gfx.w2p`, `main_gfx.w2p`, `sc_gfx.w2p`)
//! UI textures, multi-state button sheets, tab strips, and row-indexed label atlases.
//!
//! Keeps raw `"sys_xxxxx.tga"` / `"t0xxxx.tga"` archive keys and UV coordinates in one
//! documented, unit-tested place while preserving `.w2p` filenames for `.bnr` `LoadBmp` compatibility.

// ============================================================================
// Zero-Cost Compile-Time Sprite & Atlas Descriptor Types
// ============================================================================

/// Whole-texture UI sprite with its canonical virtual-canvas draw size `[w, h]`.
#[derive(Debug, Clone, Copy)]
pub struct Tex {
    pub name: &'static str,
    pub size: [f32; 2],
}

impl Tex {
    pub const fn new(name: &'static str, w: f32, h: f32) -> Self {
        Self { name, size: [w, h] }
    }

    #[inline]
    pub const fn dst_at(self, pos: [f32; 2]) -> [f32; 4] {
        [pos[0], pos[1], self.size[0], self.size[1]]
    }
}

/// Fixed pixel sub-rectangle `[x, y, w, h]` inside a sprite atlas.
#[derive(Debug, Clone, Copy)]
pub struct AtlasSlice {
    pub tex: &'static str,
    pub src_px: [f32; 4],
}

impl AtlasSlice {
    pub const fn new(tex: &'static str, x: f32, y: f32, w: f32, h: f32) -> Self {
        Self {
            tex,
            src_px: [x, y, w, h],
        }
    }

    #[inline]
    pub const fn dst_at(self, pos: [f32; 2]) -> [f32; 4] {
        [pos[0], pos[1], self.src_px[2], self.src_px[3]]
    }
}

/// 2-row vertical button sheet (`row 0` = normal, `row 1` = hovered).
#[derive(Debug, Clone, Copy)]
pub struct VButton2 {
    pub tex: &'static str,
    pub size: [f32; 2],
}

impl VButton2 {
    pub const fn new(tex: &'static str, w: f32, h: f32) -> Self {
        Self { tex, size: [w, h] }
    }

    #[inline]
    pub fn state(self, hovered: bool) -> AtlasSlice {
        let y = if hovered { self.size[1] } else { 0.0 };
        AtlasSlice::new(self.tex, 0.0, y, self.size[0], self.size[1])
    }
}

/// Vertical strip of `rows` uniform-height slices (`[0.0, row * row_h, w, row_h]`).
#[derive(Debug, Clone, Copy)]
pub struct RowStrip {
    pub tex: &'static str,
    pub cell: [f32; 2],
    pub rows: u32,
}

impl RowStrip {
    pub const fn new(tex: &'static str, w: f32, row_h: f32, rows: u32) -> Self {
        Self {
            tex,
            cell: [w, row_h],
            rows,
        }
    }

    #[inline]
    pub fn row(self, idx: u32) -> AtlasSlice {
        debug_assert!(idx < self.rows);
        AtlasSlice::new(
            self.tex,
            0.0,
            idx as f32 * self.cell[1],
            self.cell[0],
            self.cell[1],
        )
    }
}

/// Horizontal strip of `cols` uniform-width slices (`[col * col_w, 0.0, col_w, h]`).
#[derive(Debug, Clone, Copy)]
pub struct ColStrip {
    pub tex: &'static str,
    pub cell: [f32; 2],
    pub cols: u32,
}

impl ColStrip {
    pub const fn new(tex: &'static str, col_w: f32, h: f32, cols: u32) -> Self {
        Self {
            tex,
            cell: [col_w, h],
            cols,
        }
    }

    #[inline]
    pub fn col(self, idx: u32) -> AtlasSlice {
        debug_assert!(idx < self.cols);
        AtlasSlice::new(
            self.tex,
            idx as f32 * self.cell[0],
            0.0,
            self.cell[0],
            self.cell[1],
        )
    }
}

/// 2-column vertical menu button sheet (`col 0` = normal, `col 1` = hover; `rows` entries).
#[derive(Debug, Clone, Copy)]
pub struct TwoColButtonStrip {
    pub tex: &'static str,
    pub cell: [f32; 2],
    pub rows: u32,
}

impl TwoColButtonStrip {
    pub const fn new(tex: &'static str, w: f32, row_h: f32, rows: u32) -> Self {
        Self {
            tex,
            cell: [w, row_h],
            rows,
        }
    }

    #[inline]
    pub fn item(self, row: u32, hovered: bool, has_hover_col: bool) -> AtlasSlice {
        debug_assert!(row < self.rows);
        let x = if hovered && has_hover_col {
            self.cell[0]
        } else {
            0.0
        };
        AtlasSlice::new(
            self.tex,
            x,
            row as f32 * self.cell[1],
            self.cell[0],
            self.cell[1],
        )
    }
}

/// Horizontal page-tab sheet (`col = tab * w`; `row 0` = active, `row 1` = hover, `row 2` = idle).
#[derive(Debug, Clone, Copy)]
pub struct TabStrip {
    pub tex: &'static str,
    pub cell: [f32; 2],
    pub cols: u32,
}

impl TabStrip {
    pub const fn new(tex: &'static str, w: f32, h: f32, cols: u32) -> Self {
        Self {
            tex,
            cell: [w, h],
            cols,
        }
    }

    #[inline]
    pub fn tab(self, col: usize, active: bool, hovered: bool) -> AtlasSlice {
        debug_assert!((col as u32) < self.cols);
        let row = if active {
            0.0
        } else if hovered {
            1.0
        } else {
            2.0
        };
        AtlasSlice::new(
            self.tex,
            col as f32 * self.cell[0],
            row * self.cell[1],
            self.cell[0],
            self.cell[1],
        )
    }
}

/// 4-state BGM / Voice Drama track button sheet (`0` = locked, `1` = normal, `2` = playing, `3` = hover).
#[derive(Debug, Clone, Copy)]
pub struct TrackBtn4 {
    pub tex: &'static str,
    pub size: [f32; 2],
}

impl TrackBtn4 {
    pub const fn new(tex: &'static str, w: f32, h: f32) -> Self {
        Self { tex, size: [w, h] }
    }

    #[inline]
    pub fn locked(self) -> AtlasSlice {
        AtlasSlice::new(self.tex, 0.0, 0.0, self.size[0], self.size[1])
    }

    #[inline]
    pub fn unlocked(self, is_playing: bool, hovered: bool) -> AtlasSlice {
        let row = if is_playing {
            2.0
        } else if hovered {
            3.0
        } else {
            1.0
        };
        AtlasSlice::new(
            self.tex,
            0.0,
            row * self.size[1],
            self.size[0],
            self.size[1],
        )
    }
}

/// Prev/Next 2-col × 2-row arrow button sheet (`col 0` = normal, `col 1` = hover; `row 0` = Prev, `row 1` = Next).
#[derive(Debug, Clone, Copy)]
pub struct PageArrows {
    pub tex: &'static str,
    pub size: [f32; 2],
    pub next_y: f32,
}

impl PageArrows {
    pub const fn new(tex: &'static str, w: f32, h: f32, next_y: f32) -> Self {
        Self {
            tex,
            size: [w, h],
            next_y,
        }
    }

    #[inline]
    pub fn prev(self, hovered: bool) -> AtlasSlice {
        let x = if hovered { self.size[0] } else { 0.0 };
        AtlasSlice::new(self.tex, x, 0.0, self.size[0], self.size[1])
    }

    #[inline]
    pub fn next(self, hovered: bool) -> AtlasSlice {
        let x = if hovered { self.size[0] } else { 0.0 };
        AtlasSlice::new(self.tex, x, self.next_y, self.size[0], self.size[1])
    }
}

// ============================================================================
// 1. Title Screen & Special Contents (`t0xxx.tga` / `ic:t0xxx.tga` / `bg_voicedrama.tga`)
// ============================================================================

/// Pre-IC clear nighttime illuminated street backdrop (`ic_gfx.w2p`).
pub const TITLE_BG_IC_NIGHT: &str = "ic:t0000.tga";
/// Main daytime snowy street / Special Contents backdrop (`t0000.tga`, `1280x1080` vertical pan).
pub const TITLE_BG_SNOW_STREET: &str = "t0000.tga";
/// Optional post-Coda clear title backdrop probe (`t0001.tga`).
pub const TITLE_BG_CODA_CLEAR_OPT: &str = "t0001.tga";
/// Voice Drama player full-screen illustration (`bg_voicedrama.tga` in `sc_gfx.w2p`).
pub const VOICE_DRAMA_BG: Tex = Tex::new("bg_voicedrama.tga", 1280.0, 720.0);

/// Title logo: `"WHITE ALBUM2 -introductory chapter-"` (`ic_gfx.w2p`).
pub const TITLE_LOGO_IC: Tex = Tex::new("ic:t0010.tga", 768.0, 450.0);
/// Title logo: `"WHITE ALBUM2 -closing chapter-"` (`main_gfx.w2p`).
pub const TITLE_LOGO_CC: Tex = Tex::new("t0010.tga", 752.0, 448.0);
/// Title logo: `"WHITE ALBUM2"` unified main logo (`main_gfx.w2p`, or `"WHITE ALBUM2 Special Contents"` in `sc_gfx.w2p`).
pub const TITLE_LOGO_MAIN: Tex = Tex::new("t0011.tga", 752.0, 448.0);
pub const TITLE_LOGO_SPECIAL: Tex = Tex::new("t0011.tga", 752.0, 448.0);

/// Bottom-right `"©AQUAPLUS"` copyright notice (`ic:t0020.tga` pre-IC clear, else `t0020.tga`).
pub const TITLE_COPYRIGHT_IC: Tex = Tex::new("ic:t0020.tga", 200.0, 40.0);
pub const TITLE_COPYRIGHT: Tex = Tex::new("t0020.tga", 264.0, 24.0);

/// `WA2.exe` main title menu buttons (`main_gfx.w2p` `t0100.tga`, `640x640`, 16 rows × `320x40`):
/// `0:「最初から始める」`, `1:「続きから始める」`, `2:「オプション」`, `3:「スペシャルコンテンツ」`,
/// `4:「ゲーム終了」`, `5:「introductory chapter」`, `6:「closing chapter」`, `7:「coda」`,
/// `8:「戻る」`, `9:「デジタルノベル」`, `10:「CGモード」`, `11:「シーンリプレイ」`,
/// `12:「音楽モード」`, `13:「ボイスメッセージ」`, `14..15`: base Digital Novels (`5000`, `5100`).
pub const TITLE_BTNS_MAIN: TwoColButtonStrip = TwoColButtonStrip::new("t0100.tga", 320.0, 40.0, 16);

/// `WA2_Special.exe` Special Contents buttons (`sc_gfx.w2p` `t0100.tga`, `800x1040`, 26 rows × `400x40`):
/// `0:「ミニアフターストーリー」`, `1:「デジタルノベル」`, `2:「ボイスドラマ」`, `3:「エクストラエピソード」`,
/// `4..20`: bonus episode/novel/drama titles, `21:「ロード」`, `22:「オプション」`, `23:「戻る」`,
/// `24:「ゲーム終了」`, `25`: 9th Digital Novel (`7300`).
pub const TITLE_BTNS_SC: TwoColButtonStrip = TwoColButtonStrip::new("t0100.tga", 400.0, 40.0, 26);

/// Feathered translucent button backing & bright hover ribbon (`320x80`: row 0 idle, row 1 hover).
pub const TITLE_BTN_RIBBON: RowStrip = RowStrip::new("t0101.tga", 320.0, 40.0, 2);

/// Hovered button Japanese footer descriptions (`288x20` per row).
pub const TITLE_HOVER_DESC_MAIN: RowStrip = RowStrip::new("t0200.tga", 288.0, 20.0, 16);
pub const TITLE_HOVER_DESC_SC: RowStrip = RowStrip::new("t0200.tga", 288.0, 20.0, 26);

/// `WA2.exe` bottom-center section divider (`0: MAIN MENU`, `1: CHAPTER SELECT`, `2: SPECIAL CONTENTS`, `3: DIGITAL NOVEL`).
pub const TITLE_SECTION_DIVIDER_MAIN: RowStrip = RowStrip::new("t0201.tga", 288.0, 40.0, 4);
/// `WA2_Special.exe` section divider (`0: SPECIAL CONTENTS`, `1: MINI AFTER STORY`, `2: DIGITAL NOVEL`, `3: VOICE DRAMA`, `4: EXTRA EPISODE`).
pub const TITLE_SECTION_DIVIDER_SC: RowStrip = RowStrip::new("t0201.tga", 288.0, 40.0, 5);

// ============================================================================
// 2. Common Modal Chrome (`BasePage`), Dialogs & Bitmap Numerals
// ============================================================================

/// Top header bar: `「SAVE — セーブする箇所を選択してください」`.
pub const HEADER_SAVE: Tex = Tex::new("sys_01000.tga", 1280.0, 40.0);
/// Top header bar: `「LOAD — ロードするデータを選択してください」`.
pub const HEADER_LOAD: Tex = Tex::new("sys_02000.tga", 1280.0, 40.0);
/// Top header bar: `「BACKLOG — バックログ」`.
pub const HEADER_BACKLOG: Tex = Tex::new("sys_00032.tga", 1280.0, 40.0);
/// Top header bar: `「OPTION — 環境設定」`.
pub const HEADER_OPTIONS: Tex = Tex::new("sys_03000.tga", 1280.0, 36.0);
/// Top header bar: `「SOUND MODE — 音楽モード」`.
pub const HEADER_BGM_MODE: Tex = Tex::new("sys_04000.tga", 1280.0, 40.0);
/// Top header bar: `「CG MODE — CG鑑賞モード」`.
pub const HEADER_CG_MODE: Tex = Tex::new("sys_05000.tga", 1280.0, 36.0);
/// Top header bar: `「SCENE REPLAY — シーンリプレイ」`.
pub const HEADER_SCENE_REPLAY: Tex = Tex::new("sys_06000.tga", 1280.0, 36.0);
/// Top header bar: `「VOICE MESSAGE — ボイスメッセージ」`.
pub const HEADER_VOICE_MSG: Tex = Tex::new("sys_07000.tga", 1280.0, 40.0);

/// Top-left translucent crest watermark inside modal screens (`304x168` in `main_gfx`, `304x184` in `sc_gfx`).
pub const MODAL_WATERMARK_MAIN: Tex = Tex::new("sys_04010.tga", 304.0, 168.0);
pub const MODAL_WATERMARK_SC: Tex = Tex::new("sys_04010.tga", 304.0, 184.0);

/// Common bottom bar with Leaf / AQUAPLUS branding (`1280x56` at `y = 664`).
pub const MODAL_BOTTOM_BAR: Tex = Tex::new("sys_09000.tga", 1280.0, 56.0);
/// Bottom-right modal `「戻る」` / `EXIT` button (`56x24`, 2 vertical states).
pub const MODAL_EXIT_BTN: VButton2 = VButton2::new("sys_09100.tga", 56.0, 24.0);

/// Live BGM level meter bar (`192x8` max width) & miniature Now-Playing Japanese track title strip (`264x16` × 63 rows).
pub const BGM_LEVEL_METER_BAR: &str = "sys_00301.tga";
pub const BGM_MINI_TITLE_STRIP: RowStrip = RowStrip::new("sys_00300.tga", 264.0, 16.0, 63);

/// Italic ice-cyan proportional bitmap digits (`"0123456789/:"`, `140x16`).
pub const CYAN_BITMAP_DIGITS: &str = "sys_00019.tga";

/// Confirmation dialog frame (`544x216`) and `「はい」` (col 0) / `「いいえ」` (col 1) button atlas (`320x80`).
pub const CONFIRM_DIALOG_FRAME: Tex = Tex::new("sys_00100.tga", 544.0, 216.0);
pub const CONFIRM_YES_NO_ATLAS: &str = "sys_00101.tga";
/// Transient toast notification frame (`480x112`).
pub const TOAST_BANNER_FRAME: Tex = Tex::new("sys_00110.tga", 480.0, 112.0);

/// Shared Prev/Next (`◀` / `▶`) page arrow buttons (`48x60` for BGM; `48x64` for CG/SceneReplay).
pub const STD_PAGE_ARROWS: PageArrows = PageArrows::new("sys_03020.tga", 48.0, 60.0, 64.0);
pub const GALLERY_PAGE_ARROWS: PageArrows = PageArrows::new("sys_05020.tga", 48.0, 64.0, 64.0);

// ============================================================================
// 3. In-Game ADV HUD, Choices, Page Cursor & Calendar
// ============================================================================

/// Translucent ADV dialogue window fill (`sys_00001.tga`) & decorative border (`sys_00000.tga`).
pub const ADV_WINDOW_BG: Tex = Tex::new("sys_00001.tga", 1248.0, 208.0);
pub const ADV_WINDOW_FRAME: Tex = Tex::new("sys_00000.tga", 1248.0, 208.0);

/// ADV status badges (`sys_00011.tga`): `既読` check, `AUTO`, `SKIP`, and seen-choice check.
pub const ADV_BADGE_READ: AtlasSlice = AtlasSlice::new("sys_00011.tga", 212.0, 64.0, 32.0, 32.0);
pub const ADV_BADGE_AUTO: AtlasSlice = AtlasSlice::new("sys_00011.tga", 248.0, 64.0, 32.0, 32.0);
pub const ADV_BADGE_SKIP: AtlasSlice = AtlasSlice::new("sys_00011.tga", 288.0, 64.0, 32.0, 32.0);
pub const ADV_BADGE_SEEN_CHOICE: AtlasSlice = ADV_BADGE_READ;

/// 9 bottom-right ADV quick-action buttons (`Q.SAVE`, `Q.LOAD`, `SAVE`, `LOAD`, `OPTION`, `LOG`, `AUTO`, `SKIP`, `HIDE`).
pub const ADV_QUICK_ICON_ATLAS: &str = "sys_00010.tga";
/// Japanese hover tooltips for the 9 ADV quick buttons (`208x16` × 11 rows: `「クイックセーブします」`..`「ウィンドウを消去します」`).
pub const ADV_QUICK_TOOLTIPS: RowStrip = RowStrip::new("sys_00012.tga", 208.0, 16.0, 11);

/// Branching choice button bar (`784x72` × 3 rows: `0` enabled, `1` disabled, `2` hover glow).
pub const ADV_CHOICE_BAR: RowStrip = RowStrip::new("sys_00200.tga", 784.0, 72.0, 3);

/// Animated click-wait cursor sheets (`8` cols × `30x30` cells: `\k` segment wait vs end-of-page wait).
pub const PAGE_CURSOR_SEGMENT: &str = "page_01.tga";
pub const PAGE_CURSOR_PAGE_END: &str = "page_02.tga";

/// Date transition calendar backdrops, numerals (`0..9` + `/`, `472x48`), and 7-column weekday strip (`SUN..SAT`, `728x32`).
pub const CALENDAR_BG_WINTER: Tex = Tex::new("calender_00.tga", 1280.0, 720.0);
pub const CALENDAR_BG_SPRING: Tex = Tex::new("calender_01.tga", 1280.0, 720.0);
pub const CALENDAR_DATE_DIGITS: &str = "calender_10.tga";
pub const CALENDAR_WEEKDAY_STRIP: ColStrip = ColStrip::new("calender_11.tga", 104.0, 32.0, 7);

// ============================================================================
// 4. 100-Slot Save / Load Screen (`saveload.rs`)
// ============================================================================

/// Save/Load top-right tab bar backdrop (`840x48` × 2 layers) & `01..10` page tabs (`64x32` × 10 cols).
pub const SAVE_TAB_BAR: RowStrip = RowStrip::new("sys_01020.tga", 840.0, 48.0, 2);
pub const SAVE_PAGE_TABS: TabStrip = TabStrip::new("sys_01021.tga", 64.0, 32.0, 10);

/// `QUICK SAVE DATA` header label (`112x16`), 2-state card (`320x56`: `NO DATA` / occupied), and hover frame.
pub const QUICKSAVE_HEADER_LABEL: Tex = Tex::new("sys_02031.tga", 112.0, 16.0);
pub const QUICKSAVE_SLOT_CARD: RowStrip = RowStrip::new("sys_00015.tga", 320.0, 56.0, 2);
pub const QUICKSAVE_HOVER_FRAME: Tex = Tex::new("sys_02030.tga", 320.0, 56.0);

/// Main `632x96` Save/Load slot card sheet (`col 0` = `NO DATA`, `col 1` = occupied; `row 0` = Save teal, `row 1` = Load blue).
pub const SAVE_SLOT_CARD_ATLAS: &str = "sys_01010.tga";
pub const SAVE_SLOT_HOVER_FRAME: Tex = Tex::new("sys_01011.tga", 632.0, 96.0);
pub const LOAD_SLOT_HOVER_FRAME: Tex = Tex::new("sys_02011.tga", 632.0, 96.0);

/// `NEW DATA` badge (`160x20`), 3×4 month grid (`1月..12月`, `40x24`), and Japanese chapter/story title strips (`248x24`).
pub const SAVE_NEW_DATA_BADGE: AtlasSlice = AtlasSlice::new("sys_01014.tga", 0.0, 0.0, 160.0, 20.0);
pub const SAVE_MONTH_ATLAS: &str = "sys_01015.tga";
pub const SAVE_CHAPTER_STRIP_MAIN: RowStrip = RowStrip::new("sys_01016.tga", 248.0, 24.0, 16);
pub const SAVE_CHAPTER_STRIP_SC: RowStrip = RowStrip::new("sys_01016.tga", 248.0, 24.0, 37);

/// Bottom `SAVE` / `LOAD` mode caption (`288x40`) + Prev/Next page arrows (`48x64`).
pub const SAVE_FOOTER_ARROWS: PageArrows = PageArrows::new("sys_01022.tga", 48.0, 64.0, 64.0);
pub const SAVE_FOOTER_CAPTION: AtlasSlice =
    AtlasSlice::new("sys_01022.tga", 144.0, 0.0, 288.0, 40.0);
pub const LOAD_FOOTER_CAPTION: AtlasSlice =
    AtlasSlice::new("sys_01022.tga", 144.0, 40.0, 288.0, 40.0);

// ============================================================================
// 5. Options / Config Screen (`options.rs`)
// ============================================================================

/// 3 Options pages `(base_panel, hover_slice_sheet, selected_slice_sheet)` (`1024x464` each):
/// - Page 0: `「表示・文字設定」` (text speed, skip mode, auto speed, window opacity)
/// - Page 1: `「システム・音量設定」` (confirm prompts, movie quality, master/BGM/SE/voice volumes)
/// - Page 2: `「キャラクター別音声設定」` (per-character voice ON/OFF toggles)
pub const OPTIONS_PAGE_SHEETS: [(Tex, &str, &str); 3] = [
    (
        Tex::new("sys_03100.tga", 1024.0, 464.0),
        "sys_03200.tga",
        "sys_03201.tga",
    ),
    (
        Tex::new("sys_03101.tga", 1024.0, 464.0),
        "sys_03210.tga",
        "sys_03211.tga",
    ),
    (
        Tex::new("sys_03102.tga", 1024.0, 464.0),
        "sys_03220.tga",
        "sys_03221.tga",
    ),
];
/// 21-notch slider progress fill bar (`Rect(545, 121, 334, 18)` inside `sys_03211.tga`).
pub const OPTIONS_SLIDER_FILL_ATLAS: &str = "sys_03211.tga";

/// Per-page Japanese hover help descriptions (`944x24` per row, e.g. `「メッセージの表示速度を設定します」`).
pub const OPTIONS_HELP_P0: RowStrip = RowStrip::new("sys_03040.tga", 944.0, 24.0, 9);
pub const OPTIONS_HELP_P1: RowStrip = RowStrip::new("sys_03041.tga", 944.0, 24.0, 5);
pub const OPTIONS_HELP_P2: RowStrip = RowStrip::new("sys_03042.tga", 944.0, 24.0, 1);

/// Top-right 3-page Options tab bar (`756x48`) & Japanese category tabs (`192x32` × 3 cols).
pub const OPTIONS_TAB_BAR: RowStrip = RowStrip::new("sys_03010.tga", 756.0, 48.0, 2);
pub const OPTIONS_PAGE_TABS: TabStrip = TabStrip::new("sys_03011.tga", 192.0, 32.0, 3);
/// Bottom-right `「初期設定に戻す」` (Reset Defaults) button (`208x24`, 2 vertical states).
pub const OPTIONS_DEFAULT_BTN: VButton2 = VButton2::new("sys_03030.tga", 208.0, 24.0);

// ============================================================================
// 6. Extras: BGM Player, CG Gallery, Scene Replay, Backlog & Voice Message
// ============================================================================

/// 4-state BGM & Voice Drama track button (`400x32`: `？？？` locked / normal / playing / hover).
pub const BGM_TRACK_BTN: TrackBtn4 = TrackBtn4::new("sys_04100.tga", 400.0, 32.0);
/// Pre-rendered Japanese BGM track titles (`main_gfx` `sys_04101.tga`, 63 rows) & Voice Drama chapter titles (`sc_gfx` `sys_04101.tga`, 24 rows).
pub const BGM_TRACK_TITLES: RowStrip = RowStrip::new("sys_04101.tga", 344.0, 24.0, 63);
pub const VOICE_DRAMA_TRACK_TITLES: RowStrip = RowStrip::new("sys_04101.tga", 344.0, 24.0, 24);
/// BGM Now-Playing banner (`1024x56`), composer/artist credit strip (`512x24` × 63 rows), and `SOUND MODE` footer.
pub const BGM_NOW_PLAYING_BANNER: Tex = Tex::new("sys_04030.tga", 1024.0, 56.0);
pub const BGM_COMPOSER_STRIP: RowStrip = RowStrip::new("sys_04031.tga", 512.0, 24.0, 63);
pub const BGM_FOOTER_CAPTION: Tex = Tex::new("sys_04021.tga", 288.0, 40.0);

/// CG Gallery & Scene Replay shared tab bar underline (`1000x24`) and `01..14` page tabs (`60x32`).
pub const GALLERY_TAB_BAR_LINE: Tex = Tex::new("sys_05200.tga", 1000.0, 24.0);
pub const GALLERY_PAGE_TABS: TabStrip = TabStrip::new("sys_05201.tga", 60.0, 32.0, 14);
/// Gallery thumbnail cell frames (`272x160`: normal border, hover highlight, and IC/CC/Coda locked cards).
pub const GALLERY_CELL_FRAME: Tex = Tex::new("sys_05903.tga", 272.0, 160.0);
pub const GALLERY_CELL_HOVER: Tex = Tex::new("sys_05110.tga", 272.0, 160.0);
pub const GALLERY_LOCKED_IC: Tex = Tex::new("sys_05900.tga", 272.0, 160.0);
pub const GALLERY_LOCKED_CC: Tex = Tex::new("sys_05901.tga", 272.0, 160.0);
pub const GALLERY_LOCKED_CODA: Tex = Tex::new("sys_05902.tga", 272.0, 160.0);
pub const CG_FOOTER_CAPTION: Tex = Tex::new("sys_05021.tga", 288.0, 40.0);

/// Scene Replay `SCENE TITLE` header (`288x24`), 24 Japanese scene titles (`288x16`), and `SCENE REPLAY` footer.
pub const SCENE_TITLE_HEADER: Tex = Tex::new("sys_05300.tga", 288.0, 24.0);
pub const SCENE_TITLE_STRIP: RowStrip = RowStrip::new("sys_05301.tga", 288.0, 16.0, 24);
pub const SCENE_FOOTER_CAPTION: Tex = Tex::new("sys_06021.tga", 288.0, 40.0);

/// Backlog translucent center panel (`879x720`), 3-state speaker voice replay icon (`28x28`), and scrollbar parts.
pub const BACKLOG_PANEL_BG: Tex = Tex::new("sys_00033.tga", 879.0, 720.0);
pub const BACKLOG_VOICE_BTN: RowStrip = RowStrip::new("sys_00031.tga", 28.0, 28.0, 3);
pub const BACKLOG_SCROLL_TOP: AtlasSlice = AtlasSlice::new("sys_00030.tga", 0.0, 0.0, 32.0, 48.0);
pub const BACKLOG_SCROLL_TRACK: AtlasSlice =
    AtlasSlice::new("sys_00030.tga", 0.0, 48.0, 32.0, 544.0);
pub const BACKLOG_SCROLL_BOTTOM: AtlasSlice =
    AtlasSlice::new("sys_00030.tga", 0.0, 592.0, 32.0, 48.0);
pub const BACKLOG_SCROLL_THUMB: AtlasSlice =
    AtlasSlice::new("sys_00030.tga", 64.0, 48.0, 16.0, 88.0);

/// All-clear `VOICE MESSAGE` 5-heroine portrait sheet (`1280x720`), cast comment cards, footer & `「戻る」` button (`160x40`).
pub const VOICE_MSG_CAST_SHEET: Tex = Tex::new("sys_07100.tga", 1280.0, 720.0);
pub const VOICE_MSG_CAST_CARDS: [Tex; 5] = [
    Tex::new("sys_07200.tga", 1280.0, 720.0),
    Tex::new("sys_07201.tga", 1280.0, 720.0),
    Tex::new("sys_07202.tga", 1280.0, 720.0),
    Tex::new("sys_07203.tga", 1280.0, 720.0),
    Tex::new("sys_07204.tga", 1280.0, 720.0),
];
pub const VOICE_MSG_FOOTER_CAPTION: Tex = Tex::new("sys_07021.tga", 288.0, 40.0);
pub const VOICE_CARD_BACK_BTN: VButton2 = VButton2::new("sys_07020.tga", 160.0, 40.0);

// ============================================================================
// Automated `.w2p` Existence & Pixel-Bounds Verification Test
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use wa2_formats::{image::decode_tga_rgba, w2p::W2pVfs};

    fn check_exists_in(vfs: &W2pVfs, label: &str, tex: &str) {
        let bytes = vfs
            .read(tex)
            .unwrap_or_else(|e| panic!("[{label}] VFS error reading {tex}: {e}"))
            .unwrap_or_else(|| panic!("[{label}] Missing UI texture in .w2p VFS: {tex}"));
        let img =
            decode_tga_rgba(&bytes).unwrap_or_else(|e| panic!("[{label}] Invalid TGA {tex}: {e}"));
        assert!(img.width > 0 && img.height > 0);
    }

    fn check_rect_in(
        vfs: &W2pVfs,
        label: &str,
        tex: &str,
        max_w: f32,
        max_h: f32,
        errors: &mut Vec<String>,
    ) {
        let bytes = vfs
            .read(tex)
            .unwrap_or_else(|e| panic!("[{label}] VFS error reading {tex}: {e}"))
            .unwrap_or_else(|| panic!("[{label}] Missing UI texture in .w2p VFS: {tex}"));
        let img =
            decode_tga_rgba(&bytes).unwrap_or_else(|e| panic!("[{label}] Invalid TGA {tex}: {e}"));
        assert!(img.width > 0 && img.height > 0);
        if max_w > img.width as f32 + 0.01 || max_h > img.height as f32 + 0.01 {
            errors.push(format!(
                "[{label}] {tex}: slice ({max_w}x{max_h}) exceeds TGA ({}x{})",
                img.width, img.height
            ));
        }
    }

    #[test]
    fn verify_all_ui_sprites_exist_and_fit_tga_bounds() {
        let root = std::env::var("WA2_ROOT")
            .map(PathBuf::from)
            .unwrap_or_else(|_| {
                PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../dist/WHITE ALBUM 2")
            });
        let embedded_main = root.join("WHITE ALBUM 2.app/Contents/Resources/Data");
        let base_data_dir = if embedded_main.join("main_gfx.w2p").exists() {
            embedded_main
        } else {
            root.join("Data")
        };
        if !base_data_dir.join("main_gfx.w2p").exists() {
            return;
        }
        let embedded_sc = root.join("WHITE ALBUM 2 Special Contents.app/Contents/Resources/Data");
        let sc_data_dir = if embedded_sc.join("sc_gfx.w2p").exists() {
            embedded_sc
        } else {
            base_data_dir.clone()
        };

        // 1. Pure `WHITE ALBUM 2.app` VFS (`ic_gfx` + `main_gfx`)
        let mut main_vfs = W2pVfs::new();
        main_vfs.mount(&base_data_dir.join("ic_gfx.w2p")).unwrap();
        main_vfs
            .mount_prefixed("ic:", &base_data_dir.join("ic_gfx.w2p"))
            .unwrap();
        main_vfs.mount(&base_data_dir.join("main_gfx.w2p")).unwrap();

        let mut errors = Vec::new();
        for sp in [
            Tex::new(TITLE_BG_IC_NIGHT, 1280.0, 720.0),
            Tex::new(TITLE_BG_SNOW_STREET, 1280.0, 720.0),
            TITLE_LOGO_IC,
            TITLE_LOGO_CC,
            TITLE_LOGO_MAIN,
            TITLE_COPYRIGHT_IC,
            TITLE_COPYRIGHT,
            HEADER_SAVE,
            HEADER_LOAD,
            HEADER_BACKLOG,
            HEADER_OPTIONS,
            HEADER_BGM_MODE,
            HEADER_CG_MODE,
            HEADER_SCENE_REPLAY,
            HEADER_VOICE_MSG,
            MODAL_WATERMARK_MAIN,
            MODAL_BOTTOM_BAR,
            CONFIRM_DIALOG_FRAME,
            TOAST_BANNER_FRAME,
            ADV_WINDOW_BG,
            ADV_WINDOW_FRAME,
            CALENDAR_BG_WINTER,
            CALENDAR_BG_SPRING,
            QUICKSAVE_HEADER_LABEL,
            QUICKSAVE_HOVER_FRAME,
            SAVE_SLOT_HOVER_FRAME,
            LOAD_SLOT_HOVER_FRAME,
            BGM_NOW_PLAYING_BANNER,
            BGM_FOOTER_CAPTION,
            GALLERY_TAB_BAR_LINE,
            GALLERY_CELL_FRAME,
            GALLERY_CELL_HOVER,
            GALLERY_LOCKED_IC,
            GALLERY_LOCKED_CC,
            GALLERY_LOCKED_CODA,
            CG_FOOTER_CAPTION,
            SCENE_TITLE_HEADER,
            SCENE_FOOTER_CAPTION,
            BACKLOG_PANEL_BG,
            VOICE_MSG_CAST_SHEET,
            VOICE_MSG_FOOTER_CAPTION,
        ] {
            check_exists_in(&main_vfs, "Main", sp.name);
        }
        for card in VOICE_MSG_CAST_CARDS {
            check_exists_in(&main_vfs, "Main", card.name);
        }
        for (base, hov, sel) in OPTIONS_PAGE_SHEETS {
            check_rect_in(&main_vfs, "Main", base.name, 1024.0, 464.0, &mut errors);
            check_rect_in(&main_vfs, "Main", hov, 966.0, 420.0, &mut errors);
            check_rect_in(&main_vfs, "Main", sel, 966.0, 420.0, &mut errors);
        }
        for b in [MODAL_EXIT_BTN, OPTIONS_DEFAULT_BTN, VOICE_CARD_BACK_BTN] {
            check_rect_in(
                &main_vfs,
                "Main",
                b.tex,
                b.size[0],
                b.size[1] * 2.0,
                &mut errors,
            );
        }
        for s in [
            TITLE_BTN_RIBBON,
            TITLE_HOVER_DESC_MAIN,
            TITLE_SECTION_DIVIDER_MAIN,
            BGM_MINI_TITLE_STRIP,
            ADV_QUICK_TOOLTIPS,
            ADV_CHOICE_BAR,
            SAVE_TAB_BAR,
            QUICKSAVE_SLOT_CARD,
            SAVE_CHAPTER_STRIP_MAIN,
            OPTIONS_HELP_P0,
            OPTIONS_HELP_P1,
            OPTIONS_HELP_P2,
            OPTIONS_TAB_BAR,
            BGM_TRACK_TITLES,
            BGM_COMPOSER_STRIP,
            SCENE_TITLE_STRIP,
            BACKLOG_VOICE_BTN,
        ] {
            check_rect_in(
                &main_vfs,
                "Main",
                s.tex,
                s.cell[0],
                s.cell[1] * s.rows as f32,
                &mut errors,
            );
        }
        check_rect_in(
            &main_vfs,
            "Main",
            TITLE_BTNS_MAIN.tex,
            TITLE_BTNS_MAIN.cell[0] * 2.0,
            TITLE_BTNS_MAIN.cell[1] * TITLE_BTNS_MAIN.rows as f32,
            &mut errors,
        );
        for t in [SAVE_PAGE_TABS, OPTIONS_PAGE_TABS, GALLERY_PAGE_TABS] {
            check_rect_in(
                &main_vfs,
                "Main",
                t.tex,
                t.cell[0] * t.cols as f32,
                t.cell[1] * 3.0,
                &mut errors,
            );
        }
        check_rect_in(
            &main_vfs,
            "Main",
            BGM_TRACK_BTN.tex,
            BGM_TRACK_BTN.size[0],
            BGM_TRACK_BTN.size[1] * 4.0,
            &mut errors,
        );
        for a in [STD_PAGE_ARROWS, GALLERY_PAGE_ARROWS, SAVE_FOOTER_ARROWS] {
            check_rect_in(
                &main_vfs,
                "Main",
                a.tex,
                a.size[0] * 2.0,
                a.next_y + a.size[1],
                &mut errors,
            );
        }
        for sl in [
            ADV_BADGE_READ,
            ADV_BADGE_AUTO,
            ADV_BADGE_SKIP,
            ADV_BADGE_SEEN_CHOICE,
            SAVE_NEW_DATA_BADGE,
            SAVE_FOOTER_CAPTION,
            LOAD_FOOTER_CAPTION,
            BACKLOG_SCROLL_TOP,
            BACKLOG_SCROLL_TRACK,
            BACKLOG_SCROLL_BOTTOM,
            BACKLOG_SCROLL_THUMB,
        ] {
            check_rect_in(
                &main_vfs,
                "Main",
                sl.tex,
                sl.src_px[0] + sl.src_px[2],
                sl.src_px[1] + sl.src_px[3],
                &mut errors,
            );
        }
        check_rect_in(
            &main_vfs,
            "Main",
            CALENDAR_WEEKDAY_STRIP.tex,
            CALENDAR_WEEKDAY_STRIP.cell[0] * CALENDAR_WEEKDAY_STRIP.cols as f32,
            CALENDAR_WEEKDAY_STRIP.cell[1],
            &mut errors,
        );
        check_rect_in(
            &main_vfs,
            "Main",
            BGM_LEVEL_METER_BAR,
            192.0,
            8.0,
            &mut errors,
        );
        check_rect_in(
            &main_vfs,
            "Main",
            CYAN_BITMAP_DIGITS,
            139.0,
            16.0,
            &mut errors,
        );
        check_rect_in(
            &main_vfs,
            "Main",
            CONFIRM_YES_NO_ATLAS,
            320.0,
            80.0,
            &mut errors,
        );
        check_rect_in(
            &main_vfs,
            "Main",
            ADV_QUICK_ICON_ATLAS,
            360.0,
            120.0,
            &mut errors,
        );
        check_rect_in(
            &main_vfs,
            "Main",
            PAGE_CURSOR_SEGMENT,
            240.0,
            450.0,
            &mut errors,
        );
        check_rect_in(
            &main_vfs,
            "Main",
            PAGE_CURSOR_PAGE_END,
            240.0,
            450.0,
            &mut errors,
        );
        check_rect_in(
            &main_vfs,
            "Main",
            CALENDAR_DATE_DIGITS,
            472.0,
            48.0,
            &mut errors,
        );
        check_rect_in(
            &main_vfs,
            "Main",
            SAVE_SLOT_CARD_ATLAS,
            1264.0,
            192.0,
            &mut errors,
        );
        check_rect_in(
            &main_vfs,
            "Main",
            SAVE_MONTH_ATLAS,
            120.0,
            96.0,
            &mut errors,
        );
        check_rect_in(
            &main_vfs,
            "Main",
            OPTIONS_SLIDER_FILL_ATLAS,
            879.0,
            139.0,
            &mut errors,
        );

        // 2. Pure `WHITE ALBUM 2 Special Contents.app` VFS (`ic_gfx` + `main_gfx` + `sc_gfx`, zero `"sc:"` prefixes)
        if sc_data_dir.join("sc_gfx.w2p").exists() {
            let mut sc_vfs = W2pVfs::new();
            sc_vfs.mount(&base_data_dir.join("ic_gfx.w2p")).unwrap();
            sc_vfs.mount(&base_data_dir.join("main_gfx.w2p")).unwrap();
            sc_vfs.mount(&sc_data_dir.join("sc_gfx.w2p")).unwrap();

            for sp in [
                Tex::new(TITLE_BG_SNOW_STREET, 1280.0, 720.0),
                VOICE_DRAMA_BG,
                TITLE_LOGO_SPECIAL,
                TITLE_COPYRIGHT,
                MODAL_WATERMARK_SC,
                MODAL_BOTTOM_BAR,
            ] {
                check_exists_in(&sc_vfs, "Special", sp.name);
            }
            check_rect_in(
                &sc_vfs,
                "Special",
                TITLE_BTNS_SC.tex,
                TITLE_BTNS_SC.cell[0] * 2.0,
                TITLE_BTNS_SC.cell[1] * TITLE_BTNS_SC.rows as f32,
                &mut errors,
            );
            for s in [
                TITLE_BTN_RIBBON,
                TITLE_HOVER_DESC_SC,
                TITLE_SECTION_DIVIDER_SC,
                SAVE_CHAPTER_STRIP_SC,
                VOICE_DRAMA_TRACK_TITLES,
            ] {
                check_rect_in(
                    &sc_vfs,
                    "Special",
                    s.tex,
                    s.cell[0],
                    s.cell[1] * s.rows as f32,
                    &mut errors,
                );
            }
        }

        assert!(
            errors.is_empty(),
            "UI sprite bounds mismatches:\n{}",
            errors.join("\n")
        );
    }
}
