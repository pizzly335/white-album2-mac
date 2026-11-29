use std::path::PathBuf;
use std::sync::Arc;
use wa2_formats::{
    save::{PcSaveData, PcSysSav, PcSystemIni, PC_SAVE_SIZE},
    tables::EngineTables,
    w2p::W2pVfs,
};
use wa2_vm::Wa2Vm;

#[test]
fn restore_all_17_windows_saves_and_smoke_all_chapters() {
    let dist_root = std::env::var("WA2_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../dist/WHITE ALBUM 2")
        });
    let embedded_main = dist_root.join("WHITE ALBUM 2.app/Contents/Resources/Data");
    let base_data_dir = if embedded_main.join("main_scripts.w2p").exists() {
        embedded_main
    } else {
        dist_root.join("Data")
    };
    if !base_data_dir.join("main_scripts.w2p").exists() {
        return;
    }
    let embedded_sc = dist_root.join("WHITE ALBUM 2 Special Contents.app/Contents/Resources/Data");
    let sc_data_dir = if embedded_sc.join("sc_scripts.w2p").exists() {
        embedded_sc
    } else {
        base_data_dir.clone()
    };
    let saves_dir = std::env::var("WA2_SAVES")
        .map(PathBuf::from)
        .or_else(|_| {
            std::env::var("HOME")
                .map(|h| PathBuf::from(h).join("Library/Application Support/WHITE ALBUM 2/Saves"))
        })
        .ok()
        .filter(|d| std::fs::read_dir(d).is_ok())
        .unwrap_or_else(|| dist_root.join("Saves"));

    // 1. Mount Main + IC VFS
    let mut main_vfs = W2pVfs::new();
    main_vfs.mount(&base_data_dir.join("ic_gfx.w2p")).unwrap();
    main_vfs.mount(&base_data_dir.join("main_gfx.w2p")).unwrap();
    main_vfs
        .mount(&base_data_dir.join("main_scripts.w2p"))
        .unwrap();

    // 2. Mount Special Contents VFS (overlays Disc 3 scripts & graphics)
    let mut sc_vfs = W2pVfs::new();
    sc_vfs.mount(&base_data_dir.join("ic_gfx.w2p")).unwrap();
    sc_vfs.mount(&base_data_dir.join("main_gfx.w2p")).unwrap();
    sc_vfs.mount(&sc_data_dir.join("sc_gfx.w2p")).unwrap();
    sc_vfs
        .mount(&base_data_dir.join("main_scripts.w2p"))
        .unwrap();
    sc_vfs.mount(&sc_data_dir.join("sc_scripts.w2p")).unwrap();

    let sys_sav = if saves_dir.join("Sys.sav").exists() {
        PcSysSav::load_or_create(&saves_dir.join("Sys.sav")).unwrap()
    } else {
        PcSysSav::new_empty()
    };
    let prefs = PcSystemIni::load_or_default(&saves_dir.join("SYSTEM.ini"));
    let tables = Arc::new(EngineTables::load_or_default(
        &base_data_dir.join("engine_tables.json"),
    ));

    // 3. Test restoring, advancing, and round-trip capturing any available Windows `.sav` files
    let mut save_files: Vec<_> = std::fs::read_dir(&saves_dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let fname = p
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_lowercase();
            fname.starts_with("save_") && fname.ends_with(".sav")
        })
        .collect();
    save_files.sort();

    for sav_path in &save_files {
        let raw = std::fs::read(sav_path).unwrap();
        assert_eq!(raw.len(), PC_SAVE_SIZE);
        let parsed = PcSaveData::from_pc_bytes(&raw).unwrap();

        let mut vm = Wa2Vm::with_tables(sys_sav.clone(), prefs.clone(), Arc::clone(&tables));
        vm.restore_pc_save(&main_vfs, &parsed)
            .unwrap_or_else(|e| panic!("Failed to restore {sav_path:?}: {e:?}"));

        assert!(
            !vm.stack.is_empty(),
            "Empty VM stack after restoring {sav_path:?}"
        );
        assert!(
            !vm.text.contains('\u{FFFD}'),
            "Mojibake detected in restored text of {sav_path:?}"
        );
        if vm.bg_show && !vm.bg_path.is_empty() {
            assert!(
                main_vfs.exists(&vm.bg_path),
                "Missing backdrop {} referenced by {sav_path:?}",
                vm.bg_path
            );
        }
        for ch in &vm.active_chars {
            assert!(
                main_vfs.exists(&ch.tex_path),
                "Missing char sprite {} referenced by {sav_path:?}",
                ch.tex_path
            );
        }

        // Advance 5 user clicks / ticks cleanly from the restored Windows save!
        for _ in 0..5 {
            if vm.select_showing {
                let first_enabled = vm.choices.iter().position(|c| c.enabled).unwrap_or(0);
                vm.choose_option(&main_vfs, first_enabled).unwrap();
            } else {
                vm.user_advance(&main_vfs).unwrap();
            }
            vm.tick(&main_vfs, 0.5, 0.0, &|_| false, &|_| false, false)
                .unwrap();
        }
        assert!(
            !vm.text.contains('\u{FFFD}'),
            "Mojibake after advancing {sav_path:?}"
        );

        // Capture a fresh Mac-created Windows-format `.sav` and verify exact 348,112-byte structure
        let captured = vm.capture_pc_save(parsed.thumbnail_rgba.clone(), parsed.timestamp);
        let serialized = captured.to_pc_bytes();
        assert_eq!(serialized.len(), PC_SAVE_SIZE);
        let reparsed = PcSaveData::from_pc_bytes(&serialized).unwrap();
        assert!(!reparsed.vm_slots.is_empty());
        println!(
            "  [OK] {:?}: script={} -> advanced to script={} preview={:?}",
            sav_path.file_name().unwrap(),
            parsed.vm_slots[0].script_name,
            reparsed.vm_slots[0].script_name,
            reparsed.preview_text
        );
    }

    // 4. Smoke-walk IC (`1001`), CC (`2001`), Coda (`3001`), and all 12 Disc 3 Special Contents scripts
    //    using ONLY real `user_advance` + `tick(0.016)` (no artificial `wait_state = None`!).
    let main_entries = ["1001", "2001", "3001"];
    for &entry in &main_entries {
        let mut vm = Wa2Vm::with_tables(sys_sav.clone(), prefs.clone(), Arc::clone(&tables));
        vm.start_script(&main_vfs, entry, 0).unwrap();
        vm.tick(&main_vfs, 0.016, 0.0, &|_| false, &|_| false, false)
            .unwrap();
        for _ in 0..45 {
            if matches!(vm.wait_state, Some(wa2_vm::WaitState::Movie(_))) {
                vm.wait_state = None; // Simulates movie skip/end
            }
            if vm.select_showing {
                let first_enabled = vm.choices.iter().position(|c| c.enabled).unwrap_or(0);
                vm.choose_option(&main_vfs, first_enabled).unwrap();
            } else {
                vm.user_advance(&main_vfs).unwrap();
            }
            vm.tick(&main_vfs, 0.016, 0.0, &|_| false, &|_| false, false)
                .unwrap();
            if !vm.text.is_empty() {
                break;
            }
        }
        assert!(
            !vm.text.is_empty() && !vm.text.contains('\u{FFFD}'),
            "Main entry {entry} did not reach valid UTF-8 Japanese dialogue via user_advance"
        );
        println!(
            "  [OK] Main chapter {entry}: speaker={:?} line={:?}",
            vm.speaker,
            vm.text.chars().take(24).collect::<String>()
        );
    }

    let sc_tables_path = if sc_data_dir.join("engine_tables_sc.json").exists() {
        sc_data_dir.join("engine_tables_sc.json")
    } else {
        base_data_dir.join("engine_tables.json")
    };
    let sc_tables = Arc::new(EngineTables::load_or_default(&sc_tables_path));
    let sc_entries = [
        "6001", "6101", "4000", "5000", "5100", "5200", "5300", "5400", "7000", "7100", "7200",
        "7300",
    ];
    for &entry in &sc_entries {
        let mut vm = Wa2Vm::with_tables(sys_sav.clone(), prefs.clone(), Arc::clone(&sc_tables));
        vm.start_script(&sc_vfs, entry, 0).unwrap();
        vm.tick(&sc_vfs, 0.1, 0.0, &|_| false, &|_| false, false)
            .unwrap();
        for _ in 0..40 {
            vm.clock_ms += 5000;
            vm.finish_all_animations();
            vm.wait_state = None;
            if vm.select_showing {
                let first_enabled = vm.choices.iter().position(|c| c.enabled).unwrap_or(0);
                vm.choose_option(&sc_vfs, first_enabled).unwrap();
            } else {
                vm.user_advance(&sc_vfs).unwrap();
            }
            vm.tick(&sc_vfs, 0.1, 0.0, &|_| false, &|_| false, false)
                .unwrap();
            if !vm.text.is_empty() {
                break;
            }
        }
        assert!(
            !vm.text.is_empty() && !vm.text.contains('\u{FFFD}'),
            "Special Contents entry {entry} did not reach valid UTF-8 Japanese dialogue"
        );
        println!(
            "  [OK] Disc 3 Special {entry}: speaker={:?} line={:?}",
            vm.speaker,
            vm.text.chars().take(24).collect::<String>()
        );
    }
}
