//! Self-contained macOS `.app` bundle path discovery (`Contents/Resources/Data`),
//! linked `WHITE ALBUM 2 Special Contents.app` -> `WHITE ALBUM 2.app` lookup,
//! `~/Library/Application Support/` save routing, and local `SYSTEMTIME`.

use anyhow::Result;
use std::path::{Path, PathBuf};
use std::process::Command;
use wa2_formats::save::SaveSystemTime;

/// Selects between the base game (`WHITE ALBUM 2.app` / `WA2.exe`) and the standalone
/// Extended Edition bonus disc (`WHITE ALBUM 2 Special Contents.app` / `WA2_Special.exe`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppEdition {
    Main,
    Special,
}

impl AppEdition {
    #[inline]
    pub const fn is_special(self) -> bool {
        matches!(self, Self::Special)
    }

    #[inline]
    pub const fn window_title(self) -> &'static str {
        match self {
            Self::Main => "WHITE ALBUM 2",
            Self::Special => "WHITE ALBUM 2 Special Contents",
        }
    }

    #[inline]
    pub const fn app_support_subpath(self) -> &'static str {
        match self {
            Self::Main => "Library/Application Support/WHITE ALBUM 2/Saves",
            Self::Special => "Library/Application Support/WHITE ALBUM 2 Special Contents/Saves",
        }
    }

    #[inline]
    pub const fn portable_saves_name(self) -> &'static str {
        match self {
            Self::Main => "Saves",
            Self::Special => "Saves Special",
        }
    }
}

fn detect_edition(args: &[String]) -> AppEdition {
    if args.iter().any(|a| a == "--special") {
        return AppEdition::Special;
    }
    if args.iter().any(|a| a == "--main") {
        return AppEdition::Main;
    }
    if let Ok(ed) = std::env::var("WA2_EDITION") {
        if ed.eq_ignore_ascii_case("special") || ed.eq_ignore_ascii_case("sc") {
            return AppEdition::Special;
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        for ancestor in exe.ancestors().take(4) {
            if let Some(name) = ancestor.file_name().and_then(|n| n.to_str()) {
                if name.to_ascii_lowercase().contains("special") {
                    return AppEdition::Special;
                }
            }
        }
    }
    AppEdition::Main
}

fn resolve_saves_dir(edition: AppEdition, args: &[String], fallback_parent: &Path) -> PathBuf {
    for w in args.windows(2) {
        if w[0] == "--saves" {
            let p = PathBuf::from(&w[1]);
            let _ = std::fs::create_dir_all(&p);
            return p;
        }
    }
    if let Ok(env_saves) = std::env::var("WA2_SAVES") {
        let p = PathBuf::from(env_saves);
        let _ = std::fs::create_dir_all(&p);
        return p;
    }
    if let Ok(home) = std::env::var("HOME") {
        let app_sup = PathBuf::from(home).join(edition.app_support_subpath());
        if std::fs::create_dir_all(&app_sup).is_ok() {
            return app_sup;
        }
    }
    let portable = fallback_parent.join(edition.portable_saves_name());
    if std::fs::create_dir_all(&portable).is_ok() {
        return portable;
    }
    let tmp = std::env::temp_dir().join(edition.portable_saves_name());
    let _ = std::fs::create_dir_all(&tmp);
    tmp
}

fn push_base_candidates_for_root(out: &mut Vec<PathBuf>, root: &Path) {
    out.push(
        root.join("WHITE ALBUM 2.app")
            .join("Contents/Resources/Data"),
    );
    out.push(root.join("Contents/Resources/Data"));
    out.push(root.join("Data"));
}

fn push_sc_candidates_for_root(out: &mut Vec<PathBuf>, root: &Path) {
    out.push(
        root.join("WHITE ALBUM 2 Special Contents.app")
            .join("Contents/Resources/Data"),
    );
    out.push(root.join("Contents/Resources/Data"));
    out.push(root.join("Data"));
}

fn locate_base_app_via_spotlight() -> Option<PathBuf> {
    let out = Command::new("/usr/bin/mdfind")
        .arg("kMDItemCFBundleIdentifier == \"io.github.wa2mac.player\"")
        .output()
        .ok()?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    stdout
        .lines()
        .map(|l| PathBuf::from(l.trim()).join("Contents/Resources/Data"))
        .find(|d| d.join("main_scripts.w2p").exists())
}

#[derive(Debug, Clone)]
pub struct BundlePaths {
    pub edition: AppEdition,
    pub base_data_dir: PathBuf,
    pub sc_data_dir: PathBuf,
    pub saves_dir: PathBuf,
}

impl BundlePaths {
    pub fn discover() -> Result<Self> {
        let args: Vec<String> = std::env::args().collect();
        let edition = detect_edition(&args);

        let mut base_candidates: Vec<PathBuf> = Vec::new();
        let mut sc_candidates: Vec<PathBuf> = Vec::new();
        let mut fallback_parent = PathBuf::from(".");

        // 1. CLI `--root <dir>` or `WA2_ROOT` override
        for w in args.windows(2) {
            if w[0] == "--root" {
                let r = PathBuf::from(&w[1]);
                push_base_candidates_for_root(&mut base_candidates, &r);
                push_sc_candidates_for_root(&mut sc_candidates, &r);
                fallback_parent.clone_from(&r);
            }
        }
        if let Ok(env_root) = std::env::var("WA2_ROOT") {
            let r = PathBuf::from(env_root);
            push_base_candidates_for_root(&mut base_candidates, &r);
            push_sc_candidates_for_root(&mut sc_candidates, &r);
            fallback_parent.clone_from(&r);
        }

        // 2. Embedded `<CurrentApp>.app/Contents/Resources/Data` & sibling `WHITE ALBUM 2.app`
        if let Ok(exe) = std::env::current_exe() {
            if let Some(macos_dir) = exe.parent() {
                if let Some(contents_dir) = macos_dir.parent() {
                    let embedded_data = contents_dir.join("Resources/Data");
                    if edition.is_special() {
                        sc_candidates.push(embedded_data.clone());
                    }
                    base_candidates.push(embedded_data);

                    if let Some(bundle_parent) = contents_dir.parent().and_then(|app| app.parent())
                    {
                        fallback_parent = bundle_parent.to_path_buf();
                        push_base_candidates_for_root(&mut base_candidates, bundle_parent);
                        push_sc_candidates_for_root(&mut sc_candidates, bundle_parent);
                    }
                }
                base_candidates.push(macos_dir.join("Data"));
                sc_candidates.push(macos_dir.join("Data"));
            }
        }

        // 3. Standard `/Applications` and `~/Applications` locations (so `Special Contents.app`
        //    finds `WHITE ALBUM 2.app` automatically after dragging both into `/Applications`)
        base_candidates.push(PathBuf::from(
            "/Applications/WHITE ALBUM 2.app/Contents/Resources/Data",
        ));
        if let Ok(home) = std::env::var("HOME") {
            base_candidates.push(
                PathBuf::from(home).join("Applications/WHITE ALBUM 2.app/Contents/Resources/Data"),
            );
        }

        // 4. Developer workspace fallback (`./dist/WHITE ALBUM 2/...`)
        if let Ok(cwd) = std::env::current_dir() {
            let dist = cwd.join("dist").join("WHITE ALBUM 2");
            push_base_candidates_for_root(&mut base_candidates, &dist);
            push_sc_candidates_for_root(&mut sc_candidates, &dist);
            push_base_candidates_for_root(&mut base_candidates, &cwd);
            push_sc_candidates_for_root(&mut sc_candidates, &cwd);
        }

        let base_data_dir = base_candidates
            .into_iter()
            .find(|d| d.join("main_scripts.w2p").exists())
            .or_else(locate_base_app_via_spotlight)
            .ok_or_else(|| {
                anyhow::anyhow!(
                    "Could not locate base WHITE ALBUM 2 assets (`main_scripts.w2p`). \
                     Keep `WHITE ALBUM 2.app` installed in `/Applications` or alongside `{}.app`.",
                    edition.window_title()
                )
            })?;

        let sc_data_dir = if edition.is_special() {
            sc_candidates
                .into_iter()
                .find(|d| d.join("sc_scripts.w2p").exists())
                .ok_or_else(|| {
                    anyhow::anyhow!(
                        "Could not locate Special Contents assets (`sc_scripts.w2p`) inside \
                         `WHITE ALBUM 2 Special Contents.app/Contents/Resources/Data`."
                    )
                })?
        } else {
            base_data_dir.clone()
        };

        let saves_dir = resolve_saves_dir(edition, &args, &fallback_parent);
        Ok(Self {
            edition,
            base_data_dir,
            sc_data_dir,
            saves_dir,
        })
    }

    pub fn movie_path(&self, name: &str) -> PathBuf {
        let lower = name.trim().to_lowercase();
        let stem = lower.strip_suffix(".mp4").unwrap_or(&lower);
        let rel = format!("movies/{stem}.mp4");
        let sc_candidate = self.sc_data_dir.join(&rel);
        if sc_candidate.exists() {
            sc_candidate
        } else {
            self.base_data_dir.join(rel)
        }
    }

    pub fn slot_save_path(&self, slot: usize) -> PathBuf {
        self.saves_dir.join(format!("save_{slot:02}.sav"))
    }

    pub fn quick_save_path(&self) -> PathBuf {
        self.saves_dir.join("save_Q.sav")
    }

    pub fn sys_sav_path(&self) -> PathBuf {
        self.saves_dir.join("Sys.sav")
    }

    pub fn system_ini_path(&self) -> PathBuf {
        self.saves_dir.join("SYSTEM.ini")
    }

    pub fn engine_tables_path(&self) -> PathBuf {
        if self.edition.is_special() {
            let sc_path = self.sc_data_dir.join("engine_tables_sc.json");
            if sc_path.exists() {
                return sc_path;
            }
        }
        self.base_data_dir.join("engine_tables.json")
    }
}

/// Query exact local wall-clock time via `libc::gettimeofday` + `libc::localtime_r`
/// for Windows `SYSTEMTIME` compatibility inside `save_XX.sav`.
pub fn current_local_system_time() -> SaveSystemTime {
    // SAFETY: `tv` and zeroed `tm` are valid stack structs passed to thread-safe POSIX `gettimeofday` and `localtime_r`.
    unsafe {
        let mut tv = libc::timeval {
            tv_sec: 0,
            tv_usec: 0,
        };
        libc::gettimeofday(&mut tv, std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&tv.tv_sec, &mut tm);
        SaveSystemTime {
            year: (tm.tm_year + 1900) as u16,
            month: (tm.tm_mon + 1) as u16,
            day_of_week: tm.tm_wday as u16,
            day: tm.tm_mday as u16,
            hour: tm.tm_hour as u16,
            minute: tm.tm_min as u16,
            second: tm.tm_sec as u16,
            milliseconds: (tv.tv_usec / 1000).clamp(0, 999) as u16,
        }
    }
}

pub fn file_exists_nonempty(p: &Path, min_len: u64) -> bool {
    std::fs::metadata(p)
        .map(|m| m.len() >= min_len)
        .unwrap_or(false)
}
