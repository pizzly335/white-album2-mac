//! Asynchronous Hardware VideoToolbox (`AVAssetReader`) MP4 video decoder for macOS.
//!
//! Decodes H.264 frames into recycled native `BGRA8` buffers on a dedicated background
//! worker thread (`wa2-video-dec`, 10-frame bounded lookahead) so `step_to_time()` on the
//! main Metal render thread never blocks on `AVAssetReader` or disk I/O.

use anyhow::{bail, Context, Result};
use std::collections::VecDeque;
use std::ffi::CString;
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

#[repr(C)]
struct Wa2VideoReaderOpaque {
    _private: [u8; 0],
}

struct SendableReader(*mut Wa2VideoReaderOpaque);
// SAFETY: `Wa2VideoReaderOpaque` wraps a dedicated `AVAssetReader` accessed solely by `"wa2-video-dec"`
// after synchronous Frame-0 priming completes.
unsafe impl Send for SendableReader {}

impl Drop for SendableReader {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: `self.0` was allocated by `wa2_video_open` and is closed at most once on drop.
            unsafe { wa2_video_close(self.0) };
            self.0 = std::ptr::null_mut();
        }
    }
}

extern "C" {
    fn wa2_video_open(
        utf8_path: *const std::os::raw::c_char,
        out_width: *mut u32,
        out_height: *mut u32,
        out_fps: *mut f64,
        out_duration_sec: *mut f64,
    ) -> *mut Wa2VideoReaderOpaque;

    fn wa2_video_next_rgba_frame(
        ctx: *mut Wa2VideoReaderOpaque,
        dst_bgra: *mut u8,
        dst_cap: usize,
        out_pts_sec: *mut f64,
        out_w: *mut u32,
        out_h: *mut u32,
    ) -> i32;

    fn wa2_video_close(ctx: *mut Wa2VideoReaderOpaque);
}

const MAX_VIDEO_QUEUE: usize = 10;

struct DecodedFrame {
    pts: f64,
    width: u32,
    height: u32,
    bgra: Vec<u8>,
}

struct VideoQueueState {
    ready: VecDeque<DecodedFrame>,
    free_bufs: Vec<Vec<u8>>,
    eof: bool,
    cancel: bool,
}

struct SharedVideoQueue {
    state: Mutex<VideoQueueState>,
    cvar: Condvar,
}

impl SharedVideoQueue {
    #[inline]
    fn lock_state(&self) -> std::sync::MutexGuard<'_, VideoQueueState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

pub struct MacVideoPlayer {
    queue: Arc<SharedVideoQueue>,
    worker: Option<std::thread::JoinHandle<()>>,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub duration_sec: f64,
    pub elapsed_sec: f64,
    pub finished: bool,
    current_buf: Vec<u8>,
    last_pts: f64,
    pub has_frame: bool,
}

impl MacVideoPlayer {
    pub fn open(path: &Path) -> Result<Self> {
        let path_str = path
            .to_str()
            .with_context(|| format!("Invalid UTF-8 movie path: {path:?}"))?;
        let c_path = CString::new(path_str)?;
        let (mut w, mut h, mut fps, mut dur) = (0u32, 0u32, 0.0f64, 0.0f64);
        // SAFETY: `c_path` is NUL-terminated UTF-8 and output pointers reference valid stack locals.
        let raw_ctx =
            unsafe { wa2_video_open(c_path.as_ptr(), &mut w, &mut h, &mut fps, &mut dur) };
        if raw_ctx.is_null() {
            bail!("AVAssetReader failed to open movie {path:?}");
        }
        let reader = SendableReader(raw_ctx);
        let cap = (w.max(1920) as usize) * (h.max(1080) as usize) * 4;

        // Synchronous Frame-0 prime so the very first render has an immediate frame ready
        let mut first_buf = vec![0u8; cap];
        let (mut pts0, mut fw0, mut fh0) = (0.0f64, 0u32, 0u32);
        // SAFETY: `reader.0` is non-null and `first_buf` has `cap` writable bytes.
        let rc0 = unsafe {
            wa2_video_next_rgba_frame(
                reader.0,
                first_buf.as_mut_ptr(),
                first_buf.len(),
                &mut pts0,
                &mut fw0,
                &mut fh0,
            )
        };
        let has_first = rc0 == 1 && fw0 > 0 && fh0 > 0;
        if has_first {
            w = fw0;
            h = fh0;
        }

        let mut free_bufs = Vec::with_capacity(MAX_VIDEO_QUEUE + 2);
        for _ in 0..(MAX_VIDEO_QUEUE + 1) {
            free_bufs.push(vec![0u8; cap]);
        }

        let shared = Arc::new(SharedVideoQueue {
            state: Mutex::new(VideoQueueState {
                ready: VecDeque::with_capacity(MAX_VIDEO_QUEUE),
                free_bufs,
                eof: !has_first,
                cancel: false,
            }),
            cvar: Condvar::new(),
        });

        let worker = if has_first {
            let q_bg = Arc::clone(&shared);
            std::thread::Builder::new()
                .name("wa2-video-dec".into())
                .spawn(move || {
                    let reader = reader;
                    loop {
                        let mut buf = {
                            let mut st = q_bg.lock_state();
                            while !st.cancel && st.ready.len() >= MAX_VIDEO_QUEUE {
                                let (guard, _) = q_bg
                                    .cvar
                                    .wait_timeout(st, Duration::from_millis(10))
                                    .unwrap_or_else(|e| e.into_inner());
                                st = guard;
                            }
                            if st.cancel {
                                break;
                            }
                            st.free_bufs.pop().unwrap_or_else(|| vec![0u8; cap])
                        };

                        let (mut pts, mut fw, mut fh) = (0.0f64, 0u32, 0u32);
                        // SAFETY: `reader.0` is owned exclusively by this thread and `buf` holds `cap` writable bytes.
                        let rc = unsafe {
                            wa2_video_next_rgba_frame(
                                reader.0,
                                buf.as_mut_ptr(),
                                buf.len(),
                                &mut pts,
                                &mut fw,
                                &mut fh,
                            )
                        };
                        let mut st = q_bg.lock_state();
                        if st.cancel {
                            break;
                        }
                        if rc == 1 && fw > 0 && fh > 0 {
                            st.ready.push_back(DecodedFrame {
                                pts,
                                width: fw,
                                height: fh,
                                bgra: buf,
                            });
                        } else {
                            st.free_bufs.push(buf);
                            st.eof = true;
                            break;
                        }
                    }
                })
                .ok()
        } else {
            drop(reader);
            None
        };

        Ok(Self {
            queue: shared,
            worker,
            width: w,
            height: h,
            fps,
            duration_sec: dur,
            elapsed_sec: 0.0,
            finished: !has_first,
            current_buf: first_buf,
            last_pts: pts0,
            has_frame: has_first,
        })
    }

    /// Non-blocking advance synced to `target_time_sec` (CoreAudio hardware sample clock or wall clock).
    pub fn step_to_time(&mut self, target_time_sec: f64) -> bool {
        if self.finished {
            return false;
        }
        self.elapsed_sec = target_time_sec.max(self.elapsed_sec);
        let half_frame = 0.25 / self.fps.max(24.0);
        let mut updated = false;
        let mut popped_any = false;

        {
            let mut st = self.queue.lock_state();
            while st
                .ready
                .front()
                .is_some_and(|front| front.pts <= self.elapsed_sec + half_frame)
            {
                let Some(frame) = st.ready.pop_front() else {
                    break;
                };
                self.width = frame.width;
                self.height = frame.height;
                self.last_pts = frame.pts;
                self.has_frame = true;
                let old_buf = std::mem::replace(&mut self.current_buf, frame.bgra);
                st.free_bufs.push(old_buf);
                updated = true;
                popped_any = true;
            }
            if st.eof
                && st.ready.is_empty()
                && self.elapsed_sec >= self.last_pts + (1.0 / self.fps.max(24.0))
            {
                self.finished = true;
            }
        }

        if popped_any {
            self.queue.cvar.notify_one();
        }
        updated
    }

    pub fn current_bgra(&self) -> &[u8] {
        let len = (self.width as usize) * (self.height as usize) * 4;
        &self.current_buf[..len.min(self.current_buf.len())]
    }
}

impl Drop for MacVideoPlayer {
    fn drop(&mut self) {
        {
            let mut st = self.queue.lock_state();
            st.cancel = true;
        }
        self.queue.cvar.notify_all();
        if let Some(h) = self.worker.take() {
            let _ = h.join();
        }
    }
}
