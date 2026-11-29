pub mod image;
pub mod kcap;
pub mod lac;
pub mod lzss;
pub mod save;
pub mod script;
pub mod tables;
pub mod w2p;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_real_windows_saves_roundtrip() {
        let root = std::env::var("WA2_ROOT")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|_| {
                std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                    .join("../../dist/WHITE ALBUM 2")
            });
        let save_dir = std::env::var("WA2_SAVES")
            .map(std::path::PathBuf::from)
            .or_else(|_| {
                std::env::var("HOME").map(|h| {
                    std::path::PathBuf::from(h)
                        .join("Library/Application Support/WHITE ALBUM 2/Saves")
                })
            })
            .ok()
            .filter(|d| std::fs::read_dir(d).is_ok())
            .unwrap_or_else(|| root.join("Saves"));
        let Ok(entries) = std::fs::read_dir(&save_dir) else {
            return;
        };
        for entry in entries {
            let entry = entry.unwrap();
            let path = entry.path();
            let name = path.file_name().unwrap().to_string_lossy();
            if name.starts_with("save_") && name.ends_with(".sav") {
                let raw = std::fs::read(&path).unwrap();
                assert_eq!(raw.len(), save::PC_SAVE_SIZE, "size check for {name}");
                let parsed = save::PcSaveData::from_pc_bytes(&raw)
                    .unwrap_or_else(|e| panic!("failed parsing {name}: {e}"));
                assert!(!parsed.vm_slots.is_empty(), "{name} has active VM slot");
                assert!(!parsed.vm_slots[0].script_name.is_empty());
                assert_eq!(parsed.global_vars.len(), 29);

                // Round-trip back to PC bytes and verify byte-exact length + re-parse identity!
                let reencoded = parsed.to_pc_bytes();
                assert_eq!(
                    reencoded.len(),
                    save::PC_SAVE_SIZE,
                    "reencoded size for {name}"
                );
                let reparsed = save::PcSaveData::from_pc_bytes(&reencoded).unwrap();
                assert_eq!(
                    parsed.vm_slots[0].script_name,
                    reparsed.vm_slots[0].script_name
                );
                assert_eq!(
                    parsed.vm_slots[0].script_pos,
                    reparsed.vm_slots[0].script_pos
                );
                assert_eq!(parsed.full_text, reparsed.full_text);
                assert_eq!(parsed.speaker_name, reparsed.speaker_name);
                assert_eq!(parsed.global_vars, reparsed.global_vars);
                assert_eq!(parsed.bgm_id, reparsed.bgm_id);
                assert_eq!(parsed.amp_slots, reparsed.amp_slots);
            }
        }

        let sys_path = save_dir.join("Sys.sav");
        if sys_path.exists() {
            let sys = save::PcSysSav::load_or_create(&sys_path).unwrap();
            assert_eq!(sys.raw_bytes().len(), save::PC_SYS_SAV_SIZE);
        }
    }
}
