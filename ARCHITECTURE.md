# Architecture Guide

This workspace implements a native Apple Silicon (`aarch64-apple-darwin`) visual novel engine for **WHITE ALBUM 2 Extended Edition** across six focused Rust crates with two small Objective-C bridges (`AVFoundation` / `CoreMedia` / `CoreVideo`) and one WGSL shader module.

```mermaid
flowchart TD
    App["wa2-app\n(winit EventLoop + UI Screens)"]
    Render["wa2-render\n(wgpu Metal + Bitmap Font + VideoToolbox)"]
    Audio["wa2-audio\n(cpal CoreAudio + SPSC Movie Ring)"]
    VM["wa2-vm\n(LSCR .bnr Stack VM + Snapshot)"]
    Formats["wa2-formats\n(KCAP / LAC / TGA / W2P / Windows .sav)"]
    Packer["wa2-packer\n(Offline BYOA Converter & .app Bundler)"]

    App --> Render
    App --> Audio
    App --> VM
    App --> Formats
    Render --> VM
    Render --> Formats
    Audio --> Formats
    VM --> Formats
    Packer --> Formats
```

---

## Workspace Crates

### 1. `crates/wa2-formats` — Archive, Asset & Save Formats
Pure-Rust parsers, decoders, and binary-compatible Windows save serializers:
- **`lzss.rs` & `kcap.rs`**: Leaf ring-buffer LZSS decompressor and `KCAP` (`.pak`) archive reader (`36`-byte Shift-JIS entry records with `u32` offset/length/compression flags).
- **`lac.rs`**: Leaf `LAC\0` archive reader (`XOR 0xFF` filename obfuscation, Ogg/W audio payload XOR-`0xFF` descrambling, multi-volume `.LAC` + `.L01` installer spanning for Extended Edition Disc 3, and Leaf `.w` compact PCM header -> RIFF `.wav` + loop byte converter).
- **`image.rs`**: Uncompressed & RLE `.tga` (`8`/`24`/`32`-bit top-left & bottom-left origin), `8`/`24`/`32`-bit `.bmp`, `.amp` (`256×3` time-of-day RGB color-grading LUT), and `.ani` sprite-frame animation script parsers.
- **`script.rs`**: Leaf `LSCR` (`.bnr`) script entry-point scanner and Shift-JIS -> UTF-8 `.txt` string-pool converter.
- **`tables.rs`**: Runtime `EngineTables` (`SCRIPT_LIST`, `SELECT_SCRIPTS`, `CG_SLOTS`, `SCENE_REPLAY_SLOTS`, `BGM_SLOT_IDS`) JSON schema and signature-based Windows PE `.data`/`.rdata` extractor (`extract_pe_engine_tables`) so the repository stores zero `WA2.exe` binary lookup tables.
- **`w2p.rs`**: Clean UTF-8 `WA2PUTF8` (`.w2p`) archive writer and `Arc<Mmap>` reader (`W2pArchive`, `W2pVfs`) with `O(1)` cloning, pre-IC `ic:` prefix support, and deterministic override priority (`ic` < `main` in `WHITE ALBUM 2.app`; `ic` < `main` < `sc` in `WHITE ALBUM 2 Special Contents.app`).
- **`save.rs`**: Exact byte-for-byte reader/writer for Windows `save_00.sav`–`save_99.sav` & `save_Q.sav` (`0x54FD0` = `348,112` bytes, `128×128` BGRA thumbnail + `SYSTEMTIME` + stage state + 5 VM call frames + `global.vrb`), `Sys.sav` (`0x269400` bytes: read-message bitmaps, CG flags, `992 × i32` system flags), and `SYSTEM.ini` (`Saves/` for `WHITE ALBUM 2.app` and `Saves Special/` for `WHITE ALBUM 2 Special Contents.app`).

---

### 2. `crates/wa2-packer` — Offline Asset Converter & `.app` Bundler
One-time CLI tool supporting both incremental single-drive DVD extraction (`wa2-packer --disc <MOUNT_DIR>`) and installed-directory conversion (`wa2-packer --win-dir <DIR>`):
- Stages physical `disc*Data*.LAC` installer volumes into `.disc_staging/{main,sc}/` (identifying Special Contents via `install.inf`) so users with a single optical drive can insert Disc 1, Disc 2, and Disc 3 sequentially without needing Windows.
- Converts Shift-JIS `.pak` and `.lac` archives into eight UTF-8 `.w2p` packs (`ic_gfx.w2p`, `main_gfx.w2p`, `sc_gfx.w2p`, `ic_audio.w2p`, `main_audio.w2p`, `sc_audio.w2p`, `main_scripts.w2p`, `sc_scripts.w2p`), filtering development scratch files (`.scc`, `.db`, `.psh`, `.map`, `*old.tga`).
- Extracts `Data/engine_tables.json` (`185` scripts from `WA2.exe`) and `Data/engine_tables_sc.json` (`224` scripts from `WA2_Special.exe`) directly from the user's PE `.data`/`.rdata` sections.
- Transcodes Windows `mv*.asf` (`WMV3`/`WMA2`) cutscenes into `Data/movies/mv*.mp4` (`H.264` via `h264_videotoolbox` + `AAC`).
- Extracts `AppIcon.icns` and `SpecialAppIcon.icns` in pure Rust (`ic04`/`ic05` planar `ARGB` RLE + `ic07`–`ic14` PNG chunks), embeds `ic_*`/`main_*`/`movies/` inside `WHITE ALBUM 2.app/Contents/Resources/Data/` and `sc_*` inside `WHITE ALBUM 2 Special Contents.app/Contents/Resources/Data/` (zero disk duplication), strips (`/usr/bin/strip -x`) `white-album-2`, and ad-hoc signs both drag-and-drop `.app` bundles.

---

### 3. `crates/wa2-vm` — `LSCR` Script Virtual Machine
Executes compiled Leaf `LSCR` `.bnr` bytecode at `60 Hz` delta-time parity:
- **`lib.rs`**: Bytecode fetch/decode loop (`PushInt`, `PushFloat`, `PushVar`, `Calc`, `FlagOn`, `JumpCond`, `Loop`, `SCall`/`SRet`, `SLoad`, `SysCall`), 5-deep script call stack, `26` local int/float registers per frame, `global.vrb` array, and `EngineCommand` queue for audio/video/UI side effects.
- **`syscalls.rs`**: Dispatch for `0x00`–`0xEE` engine syscalls — dialogue output & novel-mode pagination, choices (`AddSelect`/`Select`), backgrounds & rule-wipe transitions (`B` + `f0`..`f9` masks), `.amp` color grading, `11`-slot character staging (`CHAR_DRAW_ORDER`), `.bmp`/`.ani` sprite layers & linear/accel interpolators, camera pan/zoom/shake, snow/rain/sakura weather flags, calendar dates, and BGM/SE/Voice/Movie triggers.
- **`text.rs`**: Leaf markup parser (`\n`, `\k` key-wait, `<Rbase|ruby>` furigana, proportional ASCII & Japanese kinsoku line wrapping) emitting `PositionedGlyph` layouts with smooth per-character fade-in alpha.
- **`tables.rs`**: Character sprite filename prefixes and Special Contents UI row descriptors (`EngineTables` itself is loaded at startup from `Data/engine_tables.json`).
- **`snapshot.rs`**: Bidirectional conversion between live `Wa2Vm` state and `wa2_formats::save::PcSaveData`.

---

### 4. `crates/wa2-audio` — Real-Time CoreAudio & Lock-Free Movie Mixer
Low-latency `cpal` CoreAudio output stream mixing five concurrent audio sources with `VolRamp` anti-click envelopes and soft peak limiting:
1. **BGM (`BgmTrackState`)**: Sample-accurate `BGM_XXX_A.OGG` intro -> `BGM_XXX_B.OGG` infinite loop splicing, plus a 6 ms cross-fadeout tail when switching tracks.
2. **Voices (`10` channels)**: Per-character mute checks (`SYSTEM.ini`), `EroMode` heroine voice gate, and automatic ducking/resumption of background breath loops when foreground dialogue plays.
3. **Addressed SE (`16` channels)** + **One-shot UI SE pool**: `.wav`/`.ogg` playback honoring Leaf `.w` sample loop points and 4-point Catmull-Rom resampling (`44.1 kHz` -> device sample rate).
4. **Movie Audio (`LockFreeMovieRing` + `mac_movie_audio.m`)**: Wait-free Single-Producer Single-Consumer (`2^18` stereo frame) ring buffer fed by a background `AVAssetReaderTrackOutput` thread (`LinearPCM` float32 resampled natively by CoreAudio), with 5 ms startup/skip anti-pop ramps and atomic hardware sample-clock reporting (`movie_audio_time_secs()`) for A/V sync.

---

### 5. `crates/wa2-render` — Metal (`wgpu`) Stage & UI Compositor
Two-pass `1280×720` virtual-canvas renderer targeting Apple's Metal backend (`-fno-objc-arc` Objective-C video bridge):
- **Pass 1 — Offscreen `1280×720` Stage Target (`shader.wgsl` `vs_stage` / `fs_stage`)**:
  - Composites backgrounds, rule-wipe mask transitions (`f*.bmp`), `.amp` 256×1 RGB lookup tables, brightness/contrast `fb_color`, back/front `WeatherSimulator` particle batches (`weather.rs`), `z_layer`-ordered `BmpOverlay`/`.ani` overlays, and `11`-slot character crossfades.
  - Supports `128×128` GPU readback (`capture_128x128_thumbnail`) for Windows-compatible `.sav` thumbnails.
- **Pass 2 — Letterboxed Screen & UI Batcher (`vs_sprite` / `fs_sprite`)**:
  - Coalesces stage output, `UiDrawCmd` sprites, and typography into minimal instanced draw calls (`SpriteInstance`).
  - **`font.rs` & `font_map.rs`**: Loads the original `本体80.tga` + `袋影80.tga` (`40×40` cells, `28px` dialogue) and `14pt本体.tga` + `14pt袋.tga` (`24×24` cells, `14px` ruby) bitmap font pairs, drawn 1:1 at their native size and snapped to the `1280×720` grid like `WA2.exe`, with white-RGB transparent-edge normalization and 3 alpha-weighted `2×2` mip levels (`sampler_trilinear`) for other sizes, indexed in `O(1)` via a compact 26-run algorithmic CP932 table (`7,466` glyphs), falling back to a dynamic `fontdue` Hiragino Retina atlas (`RetinaFontAtlas`) only for unmapped characters.
  - **`video.rs` & `mac_video.m`**: Asynchronous `AVAssetReader` VideoToolbox `BGRA8` frame ring buffer synchronized to the CoreAudio movie sample clock.

---

### 6. `crates/wa2-app` — Application Loop & Authentic `grp.pak` UI
`winit` window/input loop (`main.rs`), `.app` bundle path discovery (`paths.rs`), game controller input (`gamepad.rs` + `mac_gamepad.m`, polling the native GameController framework each frame and steering menus by moving focus between UI hit zones), and modular UI screens (`ui/`):
- **`ui/sprites.rs`**: Zero-cost compile-time catalog (`Tex`, `AtlasSlice`, `VButton2`, `RowStrip`, `ColStrip`, `TwoColButtonStrip`, `TabStrip`, `TrackBtn4`, `PageArrows`) mapping descriptive Rust constants (with Japanese UI quotes in doc comments) to `sys_XXXXX.tga` / `tXXXX.tga` assets, backed by an automated `.w2p` TGA existence & pixel-bounds unit test (`verify_all_ui_sprites_exist_and_fit_tga_bounds`).
- **`ui/title.rs`**: Main Title, Chapter Select (`IC` / `CC` / `Coda`), and Extended Edition Special Content menus (`Mini After`, `Extra Episode`, `Digital Novel`, `Voice Drama`).
- **`ui/adv.rs`**: In-game ADV message window, novel-mode full-screen frame, animated page-wait cursor, 9-button quick bar, choice bars with read badges, and winter calendar HUD.
- **`ui/saveload.rs`**: 10-page (`100`-slot) Save/Load grid + QuickSave card, `NEW` badge detection, chapter category labels, and `128×128` scene thumbnails.
- **`ui/options.rs`**: 4-tab Options screen (`Display`, `Sound`, `Character Voice`, `Text & Skip`) writing directly to `SYSTEM.ini`.
- **`ui/extras.rs`**: CG Gallery (`14` tabs + full-screen variation viewer), BGM Mode (`2` pages + live peak meter), Scene Replay, Cast Voice Message cards, and voice-replayable Backlog.
