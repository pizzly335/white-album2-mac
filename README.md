# WHITE ALBUM 2 — Native Apple Silicon (`aarch64-apple-darwin`) Engine

A clean-room, native macOS (`aarch64-apple-darwin`) visual novel engine for **WHITE ALBUM 2 Extended Edition**, built in Rust with **Metal** (`wgpu`), **CoreAudio** (`cpal` + `AVAssetReader`), and **VideoToolbox** (`AVAssetReader` hardware H.264/AAC decoding).

<img width="1392" height="860" alt="Screenshot 2026-12-01 at 11 31 54" src="https://github.com/user-attachments/assets/4bfc44b1-6b7b-42d7-8e11-6d3ce38277db" />

---

## Clean-Room & Copyright Policy (Bring Your Own Assets)

**This repository contains engine source code only.** It distributes **zero** copyrighted game assets:
- No `.pak`, `.lac`, or `.w2p` archives
- No `.bnr` scripts, `.txt` dialogue strings, `.tga`/`.bmp` graphics, `.ogg`/`.w` audio, `.asf`/`.mp4` videos, or `.icns` icons
- No `Sys.sav` or `save_XX.sav` save files

To run the game, you **must** supply your own legally purchased Windows copy of **WHITE ALBUM 2** (Set Edition or Extended Edition, AQUAPLUS / Leaf). Matching the original Windows release (`WA2.exe` + `WA2_Special.exe`), `wa2-packer` packs game data directly inside `Contents/Resources/Data/` of **two drag-and-drop macOS `.app` bundles** with zero asset duplication:
- **`WHITE ALBUM 2.app`** (`~/Library/Application Support/WHITE ALBUM 2/Saves`): Embeds `ic_*`, `main_*`, `movies/`, and `engine_tables.json` (`~7.5 GB`).
- **`WHITE ALBUM 2 Special Contents.app`** (`~/Library/Application Support/WHITE ALBUM 2 Special Contents/Saves`, built when Extended Edition Disc 3 is packed): Embeds only `sc_*` and `engine_tables_sc.json` (`~3.3 GB`) and automatically links to `WHITE ALBUM 2.app` (in `/Applications`, `~/Applications`, the same folder, or via Spotlight) for shared base assets.

---

## Requirements

- **macOS 13+** on Apple Silicon (`aarch64-apple-darwin`)
- **Xcode Command Line Tools** (`xcode-select --install`) for `clang` and `codesign`
- **Rust stable toolchain** (`rustup`)
- **`ffmpeg`** (`brew install ffmpeg`) — used once during `wa2-packer` asset conversion to transcode Windows `.asf` (WMV3/WMA2) videos to `.mp4` (H.264/AAC)

---

## Quick Start

### 1. Build the Engine & Packer

```sh
cargo build --release -p wa2-app -p wa2-packer
```

### 2. Convert Your Game Media & Assemble `WHITE ALBUM 2.app`

You can build the macOS bundle **either** directly from physical DVDs / mounted ISOs using a single optical drive (no Windows PC or Wine required) **or** from an already-installed Windows folder.

#### Option A — Directly from Physical DVDs / Mounted ISOs (Single Optical Drive)
Insert one disc at a time and run the same `--disc` command for each disc (`wa2-packer` stages each disc into `.disc_staging/`, prompts you to swap discs until the base game is complete, and cleans up staging automatically once all discs are packed):

```sh
# 1. Insert Disc 1:
cargo run --release -p wa2-packer -- --disc "/Volumes/WA2_EE_1" --out "dist/WHITE ALBUM 2"

# 2. Eject Disc 1, insert Disc 2:
cargo run --release -p wa2-packer -- --disc "/Volumes/WA2_EE_2" --out "dist/WHITE ALBUM 2"

# 3. (Extended Edition) Eject Disc 2, insert Disc 3 (Special Contents):
cargo run --release -p wa2-packer -- --disc "/Volumes/WA2_EE_SC" --out "dist/WHITE ALBUM 2"
```

#### Option B — From an Already-Installed Windows Folder
If you already installed the game on Windows (or via CrossOver/Wine), pack everything in one command:

```sh
cargo run --release -p wa2-packer -- \
  --win-dir "/path/to/WHITE ALBUM2" \
  --sp-dir "/path/to/WHITE ALBUM2 Special Contents" \
  --saves "/path/to/Leaf/WHITE ALBUM2" \
  --saves-sc "/path/to/Leaf/WHITE ALBUM2 Special Contents" \
  --out "dist/WHITE ALBUM 2"
```

`wa2-packer` performs the entire offline setup automatically:
1. Unpacks `KCAP` (`.pak`) and `LAC\0` (`.lac` + multi-volume disc installer `.LAC`) archives, converting Shift-JIS filenames and `.bnr`/`.txt` string tables to clean UTF-8 inside memory-mapped `WA2PUTF8` (`.w2p`) archives.
2. Extracts runtime lookup tables (`SCRIPT_LIST`, `SELECT_SCRIPTS`, `CG_SLOTS`, `SCENE_REPLAY_SLOTS`, `BGM_SLOT_IDS`) directly from your `WA2.exe` (`Data/engine_tables.json`) and `WA2_Special.exe` (`Data/engine_tables_sc.json`) so zero `.exe` `.rdata`/`.data` tables are stored in this repository.
3. Transcodes `mv*.asf` movies to `Data/movies/mv*.mp4` via Apple Silicon `h264_videotoolbox` + AAC.
4. Extracts icons (`AppIcon.icns` and `SpecialAppIcon.icns`), embeds `Data/` directly inside `Contents/Resources/Data/` of each `.app`, and ad-hoc signs both `WHITE ALBUM 2.app` and `WHITE ALBUM 2 Special Contents.app` so you can drag them straight into `/Applications`.
5. Copies any existing Windows `Sys.sav`, `save_00.sav`–`save_99.sav`, `save_Q.sav`, and `SYSTEM.ini` into `~/Library/Application Support/WHITE ALBUM 2/Saves` (and `.../WHITE ALBUM 2 Special Contents/Saves`) with 100% bidirectional binary compatibility.

### 3. Install & Launch

Drag **both** `WHITE ALBUM 2.app` and `WHITE ALBUM 2 Special Contents.app` into `/Applications` (or launch them directly from `dist/WHITE ALBUM 2/`):

> **Important:** Keep **`WHITE ALBUM 2.app`** and **`WHITE ALBUM 2 Special Contents.app` in the same folder** (e.g. both inside `/Applications`, or both side-by-side in the same directory). To avoid duplicating `~5.3 GB` of base-game graphics, audio, and movies on disk, `WHITE ALBUM 2 Special Contents.app` mounts the shared base archives directly from `WHITE ALBUM 2.app/Contents/Resources/Data/`.

```sh
open "/Applications/WHITE ALBUM 2.app"
open "/Applications/WHITE ALBUM 2 Special Contents.app"
```

<img width="245" height="175" alt="Screenshot 2026-11-29 at 11 08 07" src="https://github.com/user-attachments/assets/109d9744-d9d3-4ea2-a826-e64f2447b84f" />

---

## Save Data & Settings Locations

Saves (`Sys.sav`, `save_00.sav`–`save_99.sav`, `save_Q.sav`) and settings (`SYSTEM.ini`) are stored outside the `.app` bundles so saving never invalidates macOS code signatures, and are **100% binary-compatible** with the Windows release in both directions:

| Application | macOS Save Directory | Windows Equivalent |
| :--- | :--- | :--- |
| **`WHITE ALBUM 2.app`** | `~/Library/Application Support/WHITE ALBUM 2/Saves/` | `Documents\Leaf\WHITE ALBUM2\` |
| **`WHITE ALBUM 2 Special Contents.app`** | `~/Library/Application Support/WHITE ALBUM 2 Special Contents/Saves/` | `Documents\Leaf\WHITE ALBUM2 Special Contents\` |

---

## Controls

| Input | Action |
| :--- | :--- |
| **Left Click / Space / Enter** | Advance text, confirm selection, skip opening movie |
| **Right Click** | Hide / restore ADV message window, or close active modal / submenu |
| **Trackpad / Mouse Wheel Up** (`B`, `↑`, `PageUp`) | Open voice-replayable Backlog |
| **Trackpad / Mouse Wheel Down** | Scroll Backlog forward or advance dialogue |
| **Hold `Ctrl`** | Fast-forward skip |
| **`A` / `F`** | Toggle Auto Mode / Toggle Skip Mode |
| **`S` (`F2`) / `L` (`F3`)** | Open Save / Load screen (`100` slots + QuickSave) |
| **`Q` (`F5`) / `W` (`F9`)** | Quick Save / Quick Load |
| **`O` (`F4` / `F10`)** | Open Options (`4` tabs) |
| **`Cmd+F` / `F11`** | Toggle borderless fullscreen |
| **`Esc`** | Close modal / return to Title screen |
| **`Cmd+Q`** | Save persistent state (`Sys.sav` + `SYSTEM.ini`) and quit |

### Game Controller

Any controller macOS recognizes works out of the box over Bluetooth or USB, with no driver: **DualSense (PS5)**, **DualShock 4 (PS4)**, **Xbox**, MFi, **Switch Pro Controller**, and **Joy-Con** (as a pair, or a single Joy-Con held sideways). Buttons follow the **PS3 edition's** layout and are read by physical position, so the right face button confirms, as on Japanese consoles.

| DualSense / DualShock | Switch Pro / Joy-Con | Action |
| :--- | :--- | :--- |
| **○** | **A** | Advance text, confirm selection / choice |
| **×** | **B** | Hide / restore message window, or go back / close screen |
| **△** | **X** | System menu (Options) |
| **Hold □** | **Hold Y** | Fast-forward skip |
| **L1 / R1** | **L / R** | Open Backlog (in menus: switch pages; in the Backlog: scroll a page) |
| **L2 / R2** | **ZL / ZR** | Quick Save / Quick Load |
| **OPTIONS** (PS3 `START`) | **+** | Toggle Auto Mode |
| **D-pad / Left Stick** | **D-pad / Left Stick** | Move the cursor between menu items and choices (`↑` in-game opens the Backlog) |

> Switch 2 controllers (Pro Controller 2, Joy-Con 2) are not supported yet: macOS has no native driver for them.

---

## Architecture & Code Style

- See [ARCHITECTURE.md](./ARCHITECTURE.md) for a detailed guide to the 6-crate workspace (`wa2-formats`, `wa2-packer`, `wa2-vm`, `wa2-audio`, `wa2-render`, `wa2-app`), archive formats, bytecode VM, Metal shader pipeline, lock-free CoreAudio SPSC ring buffer, and compile-time UI sprite catalog.
- Code style and workspace lints follow **[BeautifulRust](https://github.com/morganlinton/BeautifulRust)** (`[workspace.lints]` in `Cargo.toml` + [`clippy.toml`](./clippy.toml): documented `// SAFETY:` invariants on every `unsafe` block, `unwrap_used` denied in production code, flat control flow, and zero Clippy warnings):

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

---

## Publishing to GitHub Safely

Before initializing or pushing a Git repository from a workspace where you have tested with local game data, verify that `git status --ignored` lists only source files:

```sh
git init
git status
# Verify zero .w2p, .pak, .sav, .mp4, .icns, or dist/ files appear in untracked files:
git add .
git status
```

All runtime data (`dist/`, `Data/`, `Saves/`, `*.w2p`, `*.pak`, `*.lac`, `*.sav`, `*.mp4`, `*.icns`, and local `.cargo/` overrides) are excluded by [`.gitignore`](./.gitignore).

---

## License & Disclaimer

Original engine, packer, and shader source code in this repository is dual-licensed under either **[MIT](./LICENSE-MIT)** or **[Apache-2.0](./LICENSE-APACHE)** at your option. These licenses apply **solely** to the original source code in this repository and grant no rights to any third-party game assets or trademarks.

*WHITE ALBUM 2* is a registered trademark and copyrighted work of **AQUAPLUS Co., Ltd. / Leaf**. This project is an independent, non-commercial engine interoperability implementation and is neither affiliated with nor endorsed by AQUAPLUS.
