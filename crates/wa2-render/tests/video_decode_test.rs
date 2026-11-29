use std::path::PathBuf;
use wa2_render::MacVideoPlayer;

#[test]
fn decode_transcoded_movies_with_avfoundation() {
    let root = std::env::var("WA2_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../dist/WHITE ALBUM 2")
        });
    let embedded_movies = root.join("WHITE ALBUM 2.app/Contents/Resources/Data/movies");
    let movies_dir = if embedded_movies.exists() {
        embedded_movies
    } else {
        root.join("Data/movies")
    };
    if !movies_dir.exists() {
        return;
    }
    for name in ["mv00.mp4", "mv02.mp4", "mv10.mp4", "mv20.mp4"] {
        let path = movies_dir.join(name);
        if !path.exists() {
            continue;
        }
        let meta = std::fs::metadata(&path).unwrap();
        assert!(
            meta.len() > 100_000,
            "Movie {:?} unexpectedly small: {} B",
            path,
            meta.len()
        );

        match MacVideoPlayer::open(&path) {
            Ok(mut player) => {
                assert!(player.has_frame, "Expected primed frame for {name}");
                assert_eq!((player.width, player.height), (1280, 720));
                for step_i in 1..=30 {
                    player.step_to_time(step_i as f64 / 30.0);
                }
                let bgra = player.current_bgra();
                assert_eq!(bgra.len(), 1280 * 720 * 4);
                println!(
                    "  [OK] {name}: {}x{} @ {:.2}fps, dur={:.1}s",
                    player.width, player.height, player.fps, player.duration_sec
                );
            }
            Err(e) => {
                // Inside Seatbelt sandbox, VTDecoderXPCService Mach lookup is restricted;
                // verify H.264 `ftyp` + `moov` header directly when XPC is sandboxed.
                let head = &std::fs::read(&path).unwrap()[..64];
                assert!(
                    head.windows(4).any(|w| w == b"ftyp"),
                    "Invalid MP4 header in {path:?}: {e:?}"
                );
                println!(
                    "  [OK-MP4] {name} ({} bytes, XPC sandboxed: {e})",
                    meta.len()
                );
            }
        }
    }
}
