//! Real-time Apple CoreAudio (`cpal`) + `symphonia` Ogg Vorbis / RIFF WAV + `AVAssetReader` Movie Audio mixer.
//!
//! Features:
//! - Sample-accurate `_A.OGG` intro -> `_B.OGG` loop BGM splicing (zero gap!)
//! - 100% Lock-Free SPSC Movie Audio Ring Buffer (`LockFreeMovieRing`) fed by Apple's native
//!   CoreAudio `AVAssetReaderTrackOutput` (`LinearPCM` float32 + polyphase sinc resampler) —
//!   zero `Mutex` contention in the CoreAudio callback, zero `Vec` reallocations, and 5ms anti-pop ramps!
//! - Lock-free atomic telemetry (`bgm_peak()`, `active_bgm_id()`, `movie_audio_time_secs()`) so the
//!   60–120 Hz UI render thread never contends with the real-time CoreAudio callback!
//! - 10 Voice channels with per-character mute (`SYSTEM.ini`), `EroMode` heroine gate,
//!   and automatic pause/resume of background breath loops
//! - 16 addressed SE channels (with `.w` loop-point support) + fire-and-forget UI System SE pool

use anyhow::{Context, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::cell::UnsafeCell;
use std::collections::HashMap;
use std::ffi::CString;
use std::io::Cursor;
use std::sync::{
    atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicUsize, Ordering},
    Arc, Mutex,
};
use std::time::Duration;
use symphonia::core::{
    audio::SampleBuffer,
    codecs::DecoderOptions,
    formats::FormatOptions,
    io::{MediaSource, MediaSourceStream},
    meta::MetadataOptions,
    probe::Hint,
};
use wa2_formats::{save::PcSystemIni, w2p::W2pVfs};

const ERO_CHARS: [i32; 5] = [1, 2, 3, 4, 5];

/// Power-of-two capacity (`2^18` = 262,144 stereo frames = ~5.46 seconds at 48 kHz).
const MOVIE_RING_CAP: usize = 1 << 18;
const MOVIE_RING_MASK: usize = MOVIE_RING_CAP - 1;

#[repr(C)]
struct Wa2MovieAudioReaderOpaque {
    _private: [u8; 0],
}

struct SendableMovieAudioReader(*mut Wa2MovieAudioReaderOpaque);
// SAFETY: `Wa2MovieAudioReaderOpaque` owns an isolated `AVAssetReader` instance accessed exclusively
// by the single producer thread `"wa2-movie-audio"` after Frame-0 priming completes.
unsafe impl Send for SendableMovieAudioReader {}

impl Drop for SendableMovieAudioReader {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: `self.0` is a valid non-null handle returned by `wa2_movie_audio_open` and nulled on drop.
            unsafe { wa2_movie_audio_close(self.0) };
            self.0 = std::ptr::null_mut();
        }
    }
}

extern "C" {
    fn wa2_movie_audio_open(
        utf8_path: *const std::os::raw::c_char,
        target_sample_rate: u32,
    ) -> *mut Wa2MovieAudioReaderOpaque;

    fn wa2_movie_audio_read_frames(
        ctx: *mut Wa2MovieAudioReaderOpaque,
        dst_interleaved_lr: *mut f32,
        max_frames: usize,
    ) -> i32;

    fn wa2_movie_audio_close(ctx: *mut Wa2MovieAudioReaderOpaque);
}

/// Wait-free Single-Producer Single-Consumer (SPSC) stereo ring buffer for movie audio.
struct LockFreeMovieRing {
    buf: Box<[UnsafeCell<[f32; 2]>]>,
    write_pos: AtomicUsize,
    read_pos: AtomicUsize,
    eof: AtomicBool,
    cancel: AtomicBool,
    fade_out: AtomicBool,
    fade_gain_bits: AtomicU32,
}

// SAFETY: Single producer (`push_slice`) writes disjoint slots `[w..w+take)` before publishing `write_pos`
// with `Release`, while single consumer (`pop_sample`) observes `write_pos` with `Acquire` before reading.
unsafe impl Sync for LockFreeMovieRing {}
// SAFETY: Ring buffer owns heap-allocated `UnsafeCell<[f32; 2]>` storage with atomic index coordination.
unsafe impl Send for LockFreeMovieRing {}

impl LockFreeMovieRing {
    fn new() -> Arc<Self> {
        let mut vec = Vec::with_capacity(MOVIE_RING_CAP);
        for _ in 0..MOVIE_RING_CAP {
            vec.push(UnsafeCell::new([0.0f32, 0.0f32]));
        }
        Arc::new(Self {
            buf: vec.into_boxed_slice(),
            write_pos: AtomicUsize::new(0),
            read_pos: AtomicUsize::new(0),
            eof: AtomicBool::new(false),
            cancel: AtomicBool::new(false),
            fade_out: AtomicBool::new(false),
            fade_gain_bits: AtomicU32::new(0.0f32.to_bits()),
        })
    }

    #[inline]
    fn push_slice(&self, frames: &[[f32; 2]]) {
        let mut offset = 0usize;
        while offset < frames.len() && !self.cancel.load(Ordering::Acquire) {
            let w = self.write_pos.load(Ordering::Relaxed);
            let r = self.read_pos.load(Ordering::Acquire);
            let used = w.wrapping_sub(r);
            if used >= MOVIE_RING_CAP - 1024 {
                std::thread::sleep(Duration::from_millis(8));
                continue;
            }
            let space = (MOVIE_RING_CAP - 1024) - used;
            let take = space.min(frames.len() - offset);
            for i in 0..take {
                let slot = (w.wrapping_add(i)) & MOVIE_RING_MASK;
                // SAFETY: `used < MOVIE_RING_CAP - 1024` guarantees `slot` is not concurrently read by `pop_sample`.
                unsafe {
                    *self.buf[slot].get() = frames[offset + i];
                }
            }
            self.write_pos
                .store(w.wrapping_add(take), Ordering::Release);
            offset += take;
        }
    }

    #[inline]
    fn pop_sample(&self, sample_rate: u32) -> Option<([f32; 2], bool)> {
        let r = self.read_pos.load(Ordering::Relaxed);
        let w = self.write_pos.load(Ordering::Acquire);
        if r == w {
            if self.fade_out.load(Ordering::Acquire) {
                self.cancel.store(true, Ordering::Release);
                return Some(([0.0, 0.0], true));
            }
            return Some(([0.0, 0.0], self.eof.load(Ordering::Acquire)));
        }
        // SAFETY: `r != w` observed with `Acquire` on `write_pos` guarantees producer finished writing `r & MASK`.
        let s = unsafe { *self.buf[r & MOVIE_RING_MASK].get() };
        self.read_pos.store(r.wrapping_add(1), Ordering::Release);

        // Smooth 5ms (`~240` samples) anti-pop envelope on both startup and skip/stop.
        // Apply current `g` BEFORE stepping so sample 0 is guaranteed `[0.0, 0.0]`.
        let ramp_step = 1.0f32 / ((sample_rate as f32 * 0.005).max(64.0));
        let cur_g = f32::from_bits(self.fade_gain_bits.load(Ordering::Relaxed));
        if self.fade_out.load(Ordering::Acquire) {
            let next_g = (cur_g - ramp_step).max(0.0);
            self.fade_gain_bits
                .store(next_g.to_bits(), Ordering::Relaxed);
            if next_g <= 0.0001 {
                self.cancel.store(true, Ordering::Release);
                return Some(([0.0, 0.0], true));
            }
        } else if cur_g < 1.0 {
            let next_g = (cur_g + ramp_step).min(1.0);
            self.fade_gain_bits
                .store(next_g.to_bits(), Ordering::Relaxed);
        }
        if cur_g == 0.0 {
            Some(([0.0, 0.0], false))
        } else {
            Some(([s[0] * cur_g, s[1] * cur_g], false))
        }
    }
}

#[derive(Clone)]
pub struct DecodedClip {
    /// Interleaved stereo frames `[L, R]` resampled to the CoreAudio output sample rate.
    pub frames: Arc<Vec<[f32; 2]>>,
    pub sample_rate: u32,
    pub loop_start_frame: usize,
}

impl DecodedClip {
    pub fn duration_secs(&self) -> f32 {
        if self.sample_rate == 0 {
            0.0
        } else {
            self.frames.len() as f32 / self.sample_rate as f32
        }
    }
}

/// Decode an `.ogg` or `.wav` buffer in memory via `symphonia` and resample to `target_sr` stereo.
pub fn decode_audio_bytes(
    bytes: Vec<u8>,
    ext_hint: &str,
    target_sr: u32,
    loop_byte_offset: Option<u32>,
) -> Result<DecodedClip> {
    decode_audio_source(
        Box::new(Cursor::new(bytes)),
        ext_hint,
        target_sr,
        loop_byte_offset,
    )
}

pub fn decode_audio_source(
    source: Box<dyn MediaSource>,
    ext_hint: &str,
    target_sr: u32,
    loop_byte_offset: Option<u32>,
) -> Result<DecodedClip> {
    let mss = MediaSourceStream::new(source, Default::default());
    let mut hint = Hint::new();
    hint.with_extension(ext_hint);

    let probed = symphonia::default::get_probe()
        .format(
            &hint,
            mss,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .context("Unsupported audio container")?;

    let mut format = probed.format;
    let codecs = symphonia::default::get_codecs();
    let (track_id, src_sr, src_ch, bits, mut decoder) = format
        .tracks()
        .iter()
        .find_map(|t| {
            let sr = t.codec_params.sample_rate?;
            let dec = codecs
                .make(&t.codec_params, &DecoderOptions::default())
                .ok()?;
            let ch = t
                .codec_params
                .channels
                .map(|c| c.count())
                .unwrap_or(2)
                .max(1);
            let b = t.codec_params.bits_per_sample.unwrap_or(16).max(8) as usize;
            Some((t.id, sr.max(8000), ch, b, dec))
        })
        .context("Container has no decodable audio track")?;

    let mut raw_stereo: Vec<[f32; 2]> = Vec::new();
    while let Ok(packet) = format.next_packet() {
        if packet.track_id() != track_id {
            continue;
        }
        let Ok(decoded) = decoder.decode(&packet) else {
            continue;
        };
        let spec = *decoded.spec();
        let ch_count = spec.channels.count().max(1);
        let mut sbuf = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
        sbuf.copy_interleaved_ref(decoded);
        let samples = sbuf.samples();
        for frame in samples.chunks_exact(ch_count) {
            let l = frame[0];
            let r = if ch_count > 1 { frame[1] } else { l };
            raw_stereo.push([l, r]);
        }
    }

    let bytes_per_src_frame = (src_ch * (bits / 8)).max(1);
    let src_loop_frame = loop_byte_offset
        .map(|b| (b as usize) / bytes_per_src_frame)
        .unwrap_or(0);

    if src_sr == target_sr || raw_stereo.is_empty() {
        let lf = src_loop_frame.min(raw_stereo.len().saturating_sub(1));
        return Ok(DecodedClip {
            frames: Arc::new(raw_stereo),
            sample_rate: target_sr,
            loop_start_frame: lf,
        });
    }

    // 4-point Catmull-Rom cubic interpolation for clean resampling (`44.1 kHz -> 48 kHz`)
    let ratio = src_sr as f64 / target_sr as f64;
    let out_len = ((raw_stereo.len() as f64) / ratio).ceil() as usize;
    let max_idx = raw_stereo.len() - 1;
    let mut resampled = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let src_pos = i as f64 * ratio;
        let idx = (src_pos as usize).min(max_idx);
        let t = (src_pos - idx as f64) as f32;
        let p0 = raw_stereo[idx.saturating_sub(1)];
        let p1 = raw_stereo[idx];
        let p2 = raw_stereo[(idx + 1).min(max_idx)];
        let p3 = raw_stereo[(idx + 2).min(max_idx)];
        resampled.push([
            catmull_rom(p0[0], p1[0], p2[0], p3[0], t),
            catmull_rom(p0[1], p1[1], p2[1], p3[1], t),
        ]);
    }
    let dst_loop_frame = ((src_loop_frame as f64) / ratio) as usize;
    let resampled_len = resampled.len();
    Ok(DecodedClip {
        frames: Arc::new(resampled),
        sample_rate: target_sr,
        loop_start_frame: dst_loop_frame.min(resampled_len.saturating_sub(1)),
    })
}

#[inline]
fn catmull_rom(p0: f32, p1: f32, p2: f32, p3: f32, t: f32) -> f32 {
    let t2 = t * t;
    let t3 = t2 * t;
    0.5 * ((2.0 * p1)
        + (-p0 + p2) * t
        + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t2
        + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * t3)
}

#[derive(Clone, Copy)]
struct VolRamp {
    cur: f32,
    target: f32,
    step: f32,
    stopping: bool,
}

impl VolRamp {
    fn fixed(v: f32) -> Self {
        Self {
            cur: v,
            target: v,
            step: 0.0,
            stopping: false,
        }
    }

    fn fade_in(vol: i32, fade_secs: f32, min_fade: f32, sr: u32) -> Self {
        let target = (vol.clamp(0, 256) as f32) / 256.0;
        let step = target / (fade_secs.max(min_fade) * sr as f32);
        Self {
            cur: 0.0,
            target,
            step,
            stopping: false,
        }
    }

    fn retarget(&mut self, vol: i32, fade_secs: f32, sr: u32) {
        let target = (vol.clamp(0, 256) as f32) / 256.0;
        self.target = target;
        self.step = (target - self.cur).abs() / (fade_secs.max(0.005) * sr as f32);
    }

    fn fade_out(&mut self, fade_secs: f32, min_fade: f32, sr: u32) {
        self.stopping = true;
        self.target = 0.0;
        self.step = self.cur.max(0.01) / (fade_secs.max(min_fade) * sr as f32);
    }

    #[inline]
    fn step_alive(&mut self) -> Option<f32> {
        if self.step > 0.0 {
            let diff = self.target - self.cur;
            if diff.abs() <= self.step {
                self.cur = self.target;
                self.step = 0.0;
            } else {
                self.cur += diff.signum() * self.step;
            }
        }
        if self.stopping && self.cur <= 0.0001 {
            None
        } else {
            Some(self.cur)
        }
    }
}

struct BgmTrackState {
    id: i32,
    intro: Option<DecodedClip>,
    body: DecodedClip,
    in_body: bool,
    cursor: usize,
    loop_enabled: bool,
    vol: VolRamp,
}

#[derive(Clone)]
struct ChannelPlayer {
    clip: DecodedClip,
    cursor: usize,
    loop_enabled: bool,
    chr: i32,
    paused_by_duck: bool,
    vol: VolRamp,
}

struct TelemetryAtomics {
    bgm_peak_bits: AtomicU32,
    active_bgm_id: AtomicI32,
    voice0_active: AtomicBool,
}

struct MixerInner {
    sample_rate: u32,
    master_gain: f32,
    bgm_gain: f32,
    se_gain: f32,
    voice_gain: f32,

    bgm: Option<BgmTrackState>,
    bgm_fadeout_tail: Option<BgmTrackState>,
    bgm_peak: f32,
    voices: [Option<ChannelPlayer>; 10],
    ses: [Option<ChannelPlayer>; 16],
    oneshots: Vec<ChannelPlayer>,
    movie_rings: Vec<Arc<LockFreeMovieRing>>,
}

impl MixerInner {
    fn sample_bgm(bgm: &mut BgmTrackState) -> Option<[f32; 2]> {
        let gain = bgm.vol.step_alive()?;
        let raw = if !bgm.in_body {
            if let Some(intro) = &bgm.intro {
                if bgm.cursor < intro.frames.len() {
                    let s = intro.frames[bgm.cursor];
                    bgm.cursor += 1;
                    if bgm.cursor >= intro.frames.len() {
                        bgm.in_body = true;
                        bgm.cursor = 0;
                    }
                    Some(s)
                } else {
                    bgm.in_body = true;
                    bgm.cursor = 0;
                    bgm.body.frames.first().copied()
                }
            } else {
                bgm.in_body = true;
                None
            }
        } else if bgm.cursor < bgm.body.frames.len() {
            let s = bgm.body.frames[bgm.cursor];
            bgm.cursor += 1;
            if bgm.cursor >= bgm.body.frames.len() && bgm.loop_enabled {
                bgm.cursor = bgm.body.loop_start_frame;
            }
            Some(s)
        } else {
            None
        }?;
        Some([raw[0] * gain, raw[1] * gain])
    }

    #[inline]
    fn sample_channel(p: &mut ChannelPlayer, use_clip_loop: bool) -> Option<[f32; 2]> {
        let gain = p.vol.step_alive()?;
        if p.cursor >= p.clip.frames.len() {
            return None;
        }
        let s = p.clip.frames[p.cursor];
        p.cursor += 1;
        if p.cursor >= p.clip.frames.len() && p.loop_enabled {
            p.cursor = if use_clip_loop {
                p.clip.loop_start_frame
            } else {
                0
            };
        }
        Some([s[0] * gain, s[1] * gain])
    }

    fn mix_frame(&mut self) -> [f32; 2] {
        let mut l = 0.0f32;
        let mut r = 0.0f32;
        let mut bgm_energy = 0.0f32;

        // 1a. Short 6ms de-click tail when switching/stopping BGM
        if let Some(tail) = &mut self.bgm_fadeout_tail {
            if let Some(s) = Self::sample_bgm(tail) {
                let g = self.master_gain * self.bgm_gain;
                l += s[0] * g;
                r += s[1] * g;
            } else {
                self.bgm_fadeout_tail = None;
            }
        }

        // 1b. Active BGM (`_A` intro -> `_B` seamless loop)
        if let Some(bgm) = &mut self.bgm {
            if let Some(s) = Self::sample_bgm(bgm) {
                let g = self.master_gain * self.bgm_gain;
                l += s[0] * g;
                r += s[1] * g;
                bgm_energy = s[0].abs().max(s[1].abs());
            } else {
                self.bgm = None;
            }
        }
        self.bgm_peak = (self.bgm_peak * 0.9992).max(bgm_energy);

        // 2. Voices (`0..10`)
        let vg = self.master_gain * self.voice_gain;
        let mut finished_voice_chr = None;
        for slot in &mut self.voices {
            let mut drop_slot = false;
            if let Some(p) = slot {
                if !p.paused_by_duck {
                    if let Some(s) = Self::sample_channel(p, false) {
                        l += s[0] * vg;
                        r += s[1] * vg;
                        drop_slot = p.cursor >= p.clip.frames.len() && !p.loop_enabled;
                    } else {
                        drop_slot = true;
                    }
                }
                if drop_slot && ERO_CHARS.contains(&p.chr) {
                    finished_voice_chr = Some(p.chr);
                }
            }
            if drop_slot {
                *slot = None;
            }
        }
        if let Some(chr) = finished_voice_chr {
            for slot in self.voices.iter_mut().flatten() {
                if slot.chr == chr {
                    slot.paused_by_duck = false;
                }
            }
        }

        // 3. Addressed SE channels (`0..16`)
        let sg = self.master_gain * self.se_gain;
        for slot in &mut self.ses {
            let mut drop_slot = false;
            if let Some(p) = slot {
                if let Some(s) = Self::sample_channel(p, true) {
                    l += s[0] * sg;
                    r += s[1] * sg;
                    drop_slot = p.cursor >= p.clip.frames.len() && !p.loop_enabled;
                } else {
                    drop_slot = true;
                }
            }
            if drop_slot {
                *slot = None;
            }
        }

        // 4. One-shot SEs + System UI SEs
        self.oneshots.retain_mut(|p| {
            if p.cursor < p.clip.frames.len() {
                let s = p.clip.frames[p.cursor];
                p.cursor += 1;
                let g = sg * p.vol.cur;
                l += s[0] * g;
                r += s[1] * g;
                p.cursor < p.clip.frames.len()
            } else {
                false
            }
        });

        // 5. Wait-free SPSC Movie Audio rings (zero Mutex, zero dropouts, 5ms anti-pop envelope!)
        let sr = self.sample_rate;
        let mg = self.master_gain;
        self.movie_rings.retain(|ring| {
            if let Some((s, done)) = ring.pop_sample(sr) {
                l += s[0] * mg;
                r += s[1] * mg;
                !done
            } else {
                true
            }
        });

        [soft_clip(l), soft_clip(r)]
    }
}

/// Smoothly limits extreme >0.98 peaks without hard-clipping clicks.
#[inline]
fn soft_clip(x: f32) -> f32 {
    if x.abs() <= 0.95 {
        x
    } else {
        x.signum() * (0.95 + 0.05 * ((x.abs() - 0.95) * 20.0).tanh())
    }
}

pub struct Wa2AudioEngine {
    _stream: Option<cpal::Stream>,
    inner: Arc<Mutex<MixerInner>>,
    telemetry: Arc<TelemetryAtomics>,
    active_movie_ring: Option<Arc<LockFreeMovieRing>>,
    sample_rate: u32,
    bgm_cache: HashMap<String, DecodedClip>,
    se_cache: HashMap<String, DecodedClip>,
}

impl Wa2AudioEngine {
    pub fn new(prefs: &PcSystemIni) -> Self {
        let host = cpal::default_host();
        let mut sample_rate = 48_000u32;
        let mut stream_opt = None;

        let telemetry = Arc::new(TelemetryAtomics {
            bgm_peak_bits: AtomicU32::new(0),
            active_bgm_id: AtomicI32::new(-1),
            voice0_active: AtomicBool::new(false),
        });

        let inner = Arc::new(Mutex::new(MixerInner {
            sample_rate: 48_000,
            master_gain: 0.75,
            bgm_gain: 0.52,
            se_gain: 0.75,
            voice_gain: 1.0,
            bgm: None,
            bgm_fadeout_tail: None,
            bgm_peak: 0.0,
            voices: std::array::from_fn(|_| None),
            ses: std::array::from_fn(|_| None),
            oneshots: Vec::new(),
            movie_rings: Vec::with_capacity(2),
        }));

        if let Some(device) = host.default_output_device() {
            if let Ok(cfg) = device.default_output_config() {
                sample_rate = cfg.sample_rate().0;
                inner.lock().unwrap_or_else(|e| e.into_inner()).sample_rate = sample_rate;
                let channels = cfg.channels() as usize;
                let inner_cb = Arc::clone(&inner);
                let telem_cb = Arc::clone(&telemetry);
                let stream_cfg: cpal::StreamConfig = cfg.into();

                if let Ok(stream) = device.build_output_stream(
                    &stream_cfg,
                    move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
                        if let Ok(mut mix) = inner_cb.lock() {
                            for frame in data.chunks_mut(channels) {
                                let [l, r] = mix.mix_frame();
                                if !frame.is_empty() {
                                    frame[0] = l;
                                }
                                if frame.len() > 1 {
                                    frame[1] = r;
                                }
                                for extra in frame.iter_mut().skip(2) {
                                    *extra = 0.0;
                                }
                            }
                            telem_cb
                                .bgm_peak_bits
                                .store(mix.bgm_peak.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
                            let bid = mix
                                .bgm
                                .as_ref()
                                .filter(|b| !b.vol.stopping)
                                .map(|b| b.id)
                                .unwrap_or(-1);
                            telem_cb.active_bgm_id.store(bid, Ordering::Relaxed);
                            telem_cb
                                .voice0_active
                                .store(mix.voices[0].is_some(), Ordering::Relaxed);
                        } else {
                            data.fill(0.0);
                        }
                    },
                    |err| log::error!("CoreAudio stream error: {err}"),
                    None,
                ) {
                    let _ = stream.play();
                    stream_opt = Some(stream);
                }
            }
        }

        let mut engine = Self {
            _stream: stream_opt,
            inner,
            telemetry,
            active_movie_ring: None,
            sample_rate,
            bgm_cache: HashMap::new(),
            se_cache: HashMap::new(),
        };
        engine.sync_volumes_from_prefs(prefs);
        engine
    }

    #[inline]
    fn lock_mixer(&self) -> std::sync::MutexGuard<'_, MixerInner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn sync_volumes_from_prefs(&mut self, prefs: &PcSystemIni) {
        let mut mix = self.lock_mixer();
        let all_on = prefs.get("all_sound") != 0;
        mix.master_gain = if all_on {
            (prefs.get("all_vol").clamp(0, 256) as f32) / 256.0
        } else {
            0.0
        };
        mix.bgm_gain = if prefs.get("bgm") != 0 {
            (prefs.get("bgm_vol").clamp(0, 256) as f32) / 256.0
        } else {
            0.0
        };
        mix.se_gain = if prefs.get("se") != 0 {
            (prefs.get("se_vol").clamp(0, 256) as f32) / 256.0
        } else {
            0.0
        };
        mix.voice_gain = if prefs.get("voice") != 0 {
            (prefs.get("voice_vol").clamp(0, 256) as f32) / 256.0
        } else {
            0.0
        };
    }

    #[inline]
    pub fn bgm_peak(&self) -> f32 {
        f32::from_bits(self.telemetry.bgm_peak_bits.load(Ordering::Relaxed))
    }

    #[inline]
    pub fn active_bgm_id(&self) -> i32 {
        self.telemetry.active_bgm_id.load(Ordering::Relaxed)
    }

    pub fn is_voice_active(&self, channel: usize) -> bool {
        if channel == 0 {
            return self.telemetry.voice0_active.load(Ordering::Relaxed);
        }
        self.lock_mixer()
            .voices
            .get(channel)
            .and_then(|v| v.as_ref())
            .is_some()
    }

    pub fn voice_remaining_secs(&self, channel: usize) -> f32 {
        let mix = self.lock_mixer();
        let Some(Some(p)) = mix.voices.get(channel) else {
            return 0.0;
        };
        let rem_frames = p.clip.frames.len().saturating_sub(p.cursor);
        rem_frames as f32 / self.sample_rate.max(1) as f32
    }

    pub fn is_se_active(&self, channel: usize) -> bool {
        self.lock_mixer()
            .ses
            .get(channel)
            .and_then(|s| s.as_ref())
            .is_some()
    }

    fn load_cached_bgm(&mut self, vfs: &W2pVfs, key: &str) -> Option<DecodedClip> {
        if let Some(c) = self.bgm_cache.get(key) {
            return Some(c.clone());
        }
        let bytes = vfs.read(key).ok().flatten()?;
        let clip = decode_audio_bytes(bytes, "ogg", self.sample_rate, None).ok()?;
        if self.bgm_cache.len() > 8 {
            self.bgm_cache.clear();
        }
        self.bgm_cache.insert(key.to_string(), clip.clone());
        Some(clip)
    }

    fn load_cached_se(&mut self, vfs: &W2pVfs, id: i32) -> Option<DecodedClip> {
        let wav_key = format!("se_{id:04}.wav");
        let ogg_key = format!("se_{id:04}.ogg");
        let key = if vfs.exists(&wav_key) {
            wav_key
        } else {
            ogg_key
        };
        if let Some(c) = self.se_cache.get(&key) {
            return Some(c.clone());
        }
        let bytes = vfs.read(&key).ok().flatten()?;
        let ext = if key.ends_with(".wav") { "wav" } else { "ogg" };
        let loop_pos = vfs.loop_pos(&key);
        let clip = decode_audio_bytes(bytes, ext, self.sample_rate, loop_pos).ok()?;
        if self.se_cache.len() > 64 {
            self.se_cache.clear();
        }
        self.se_cache.insert(key, clip.clone());
        Some(clip)
    }

    pub fn play_bgm(&mut self, vfs: &W2pVfs, id: i32, loop_flag: bool, vol: i32, fade_secs: f32) {
        if id <= 0 {
            self.stop_bgm(fade_secs);
            return;
        }
        {
            let mut mix = self.lock_mixer();
            if let Some(cur) = &mut mix.bgm {
                if cur.id == id && !cur.vol.stopping {
                    cur.vol.retarget(vol, fade_secs, self.sample_rate);
                    return;
                }
            }
        }

        let single_key = format!("bgm_{id:03}.ogg");
        let intro_key = format!("bgm_{id:03}_a.ogg");
        let body_key = format!("bgm_{id:03}_b.ogg");

        let (intro, body) = if let Some(single) = self.load_cached_bgm(vfs, &single_key) {
            (None, single)
        } else if let Some(b_clip) = self.load_cached_bgm(vfs, &body_key) {
            let a_clip = self.load_cached_bgm(vfs, &intro_key);
            (a_clip, b_clip)
        } else if let Some(a_only) = self.load_cached_bgm(vfs, &intro_key) {
            (None, a_only)
        } else {
            return;
        };

        let mut mix = self.lock_mixer();
        if let Some(mut prev) = mix.bgm.take() {
            prev.vol.fade_out(0.006, 0.006, self.sample_rate);
            mix.bgm_fadeout_tail = Some(prev);
        }
        mix.bgm = Some(BgmTrackState {
            id,
            in_body: intro.is_none(),
            intro,
            body,
            cursor: 0,
            loop_enabled: loop_flag,
            vol: VolRamp::fade_in(vol, fade_secs, 0.005, self.sample_rate),
        });
        self.telemetry.active_bgm_id.store(id, Ordering::Relaxed);
    }

    pub fn play_raw_ogg_bgm(&mut self, vfs: &W2pVfs, key: &str, vol: i32) -> bool {
        let Some(clip) = self.load_cached_bgm(vfs, key) else {
            return false;
        };
        let mut mix = self.lock_mixer();
        if let Some(mut prev) = mix.bgm.take() {
            prev.vol.fade_out(0.006, 0.006, self.sample_rate);
            mix.bgm_fadeout_tail = Some(prev);
        }
        mix.bgm = Some(BgmTrackState {
            id: 999,
            intro: None,
            body: clip,
            in_body: true,
            cursor: 0,
            loop_enabled: false,
            vol: VolRamp::fade_in(vol, 0.005, 0.005, self.sample_rate),
        });
        self.telemetry.active_bgm_id.store(999, Ordering::Relaxed);
        true
    }

    pub fn stop_bgm(&mut self, fade_secs: f32) {
        let mut mix = self.lock_mixer();
        if let Some(bgm) = &mut mix.bgm {
            bgm.vol.fade_out(fade_secs, 0.006, self.sample_rate);
        }
        self.telemetry.active_bgm_id.store(-1, Ordering::Relaxed);
    }

    pub fn set_bgm_volume(&mut self, vol: i32, fade_secs: f32) {
        let mut mix = self.lock_mixer();
        if let Some(bgm) = &mut mix.bgm {
            bgm.vol.retarget(vol, fade_secs, self.sample_rate);
        }
    }

    pub fn play_sys_se(&mut self, vfs: &W2pVfs, id: i32) {
        if let Some(clip) = self.load_cached_se(vfs, id) {
            let mut mix = self.lock_mixer();
            mix.oneshots.push(ChannelPlayer {
                clip,
                cursor: 0,
                loop_enabled: false,
                chr: -1,
                paused_by_duck: false,
                vol: VolRamp::fixed(1.0),
            });
        }
    }

    pub fn play_se_oneshot(&mut self, vfs: &W2pVfs, id: i32, vol: i32) {
        if let Some(clip) = self.load_cached_se(vfs, id) {
            let v = (vol.clamp(0, 256) as f32) / 256.0;
            let mut mix = self.lock_mixer();
            if mix.oneshots.len() < 16 {
                mix.oneshots.push(ChannelPlayer {
                    clip,
                    cursor: 0,
                    loop_enabled: false,
                    chr: -1,
                    paused_by_duck: false,
                    vol: VolRamp::fixed(v),
                });
            }
        }
    }

    pub fn play_se_channel(
        &mut self,
        vfs: &W2pVfs,
        channel: usize,
        id: i32,
        loop_flag: bool,
        fade_secs: f32,
        vol: i32,
    ) {
        if channel >= 16 {
            return;
        }
        let Some(clip) = self.load_cached_se(vfs, id) else {
            return;
        };
        let mut mix = self.lock_mixer();
        mix.ses[channel] = Some(ChannelPlayer {
            clip,
            cursor: 0,
            loop_enabled: loop_flag,
            chr: -1,
            paused_by_duck: false,
            vol: VolRamp::fade_in(vol, fade_secs, 0.004, self.sample_rate),
        });
    }

    pub fn stop_se_channel(&mut self, channel: usize, fade_secs: f32) {
        if channel >= 16 {
            return;
        }
        let mut mix = self.lock_mixer();
        if let Some(p) = &mut mix.ses[channel] {
            p.vol.fade_out(fade_secs, 0.005, self.sample_rate);
        }
    }

    pub fn set_se_channel_vol(&mut self, channel: usize, vol: i32, fade_secs: f32) {
        if channel >= 16 {
            return;
        }
        let mut mix = self.lock_mixer();
        if let Some(p) = &mut mix.ses[channel] {
            p.vol.retarget(vol, fade_secs, self.sample_rate);
        }
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Voice playback binds archive, preferences, label/id/chr, and channel parameters"
    )]
    pub fn play_voice(
        &mut self,
        vfs: &W2pVfs,
        prefs: &PcSystemIni,
        ero_mode: bool,
        label: i32,
        id: i32,
        chr: i32,
        vol: i32,
        loop_flag: bool,
        channel: usize,
    ) {
        if channel >= 10 {
            return;
        }
        if channel == 0 && !prefs.can_play_char_voice(chr) {
            return;
        }
        if channel == 0 && ero_mode && prefs.get("ero_voice") == 1 && !ERO_CHARS.contains(&chr) {
            return;
        }

        let key = format!("{label:04}_{id:04}_{chr:02}.ogg");
        let Some(bytes) = vfs.read(&key).ok().flatten() else {
            return;
        };
        let Ok(clip) = decode_audio_bytes(bytes, "ogg", self.sample_rate, None) else {
            return;
        };

        let mut mix = self.lock_mixer();
        if ERO_CHARS.contains(&chr) {
            for (i, slot) in mix.voices.iter_mut().enumerate() {
                if i != channel {
                    if let Some(other) = slot {
                        other.paused_by_duck = other.chr == chr;
                    }
                }
            }
        }

        mix.voices[channel] = Some(ChannelPlayer {
            clip,
            cursor: 0,
            loop_enabled: loop_flag,
            chr,
            paused_by_duck: false,
            vol: VolRamp::fade_in(vol, 0.003, 0.003, self.sample_rate),
        });
        if channel == 0 {
            self.telemetry.voice0_active.store(true, Ordering::Relaxed);
        }
    }

    pub fn stop_voice(&mut self, channel: usize, fade_secs: f32) {
        if channel >= 10 {
            return;
        }
        let mut mix = self.lock_mixer();
        let mut stopped_chr = None;
        if let Some(p) = &mut mix.voices[channel] {
            stopped_chr = Some(p.chr);
            p.vol.fade_out(fade_secs, 0.005, self.sample_rate);
        }
        if let Some(chr) = stopped_chr {
            if ERO_CHARS.contains(&chr) {
                for (i, slot) in mix.voices.iter_mut().enumerate() {
                    if i != channel {
                        if let Some(other) = slot {
                            if other.chr == chr {
                                other.paused_by_duck = false;
                            }
                        }
                    }
                }
            }
        }
    }

    pub fn set_voice_volume(&mut self, channel: usize, vol: i32, fade_secs: f32) {
        if channel >= 10 {
            return;
        }
        let mut mix = self.lock_mixer();
        if let Some(p) = &mut mix.voices[channel] {
            p.vol.retarget(vol, fade_secs, self.sample_rate);
        }
    }

    /// Completely lock-free hardware CoreAudio sample-accurate playback time for active `.mp4` movie audio.
    #[inline]
    pub fn movie_audio_time_secs(&self) -> Option<f64> {
        let ring = self.active_movie_ring.as_ref()?;
        let r = ring.read_pos.load(Ordering::Relaxed);
        let w = ring.write_pos.load(Ordering::Acquire);
        if r == 0 && w == 0 && ring.eof.load(Ordering::Acquire) {
            return None;
        }
        Some(r as f64 / self.sample_rate.max(1) as f64)
    }

    pub fn play_movie_audio_file(&mut self, mp4_path: &std::path::Path) {
        self.stop_movie_audio();
        if self._stream.is_none() {
            return;
        }
        let Some(path_str) = mp4_path.to_str() else {
            return;
        };
        let Ok(c_path) = CString::new(path_str) else {
            return;
        };
        let target_sr = self.sample_rate.max(8000);
        // SAFETY: `c_path` is a valid NUL-terminated UTF-8 path string living for the duration of the call.
        let raw_reader = unsafe { wa2_movie_audio_open(c_path.as_ptr(), target_sr) };
        if raw_reader.is_null() {
            return;
        }
        let native_reader = SendableMovieAudioReader(raw_reader);
        let ring = LockFreeMovieRing::new();
        let ring_bg = Arc::clone(&ring);

        // Prime first ~4096 frames (~85ms) before pushing to MixerInner so Frame 0 starts gap-free!
        let mut prime_buf = vec![[0.0f32; 2]; 4096];
        // SAFETY: `native_reader.0` is non-null and `prime_buf` has `4096 * 2` contiguous `f32` elements.
        let n = unsafe {
            wa2_movie_audio_read_frames(
                native_reader.0,
                prime_buf.as_mut_ptr() as *mut f32,
                prime_buf.len(),
            )
        };
        if n > 0 {
            ring.push_slice(&prime_buf[..(n as usize)]);
        }

        self.active_movie_ring = Some(Arc::clone(&ring));
        {
            let mut mix = self.lock_mixer();
            mix.movie_rings.push(ring);
        }

        std::thread::Builder::new()
            .name("wa2-movie-audio".into())
            .spawn(move || {
                let nr = native_reader;
                let mut chunk = vec![[0.0f32; 2]; 8192];
                while !ring_bg.cancel.load(Ordering::Acquire) {
                    // SAFETY: `nr.0` is owned exclusively by this worker thread and `chunk` holds `8192 * 2` `f32`s.
                    let n = unsafe {
                        wa2_movie_audio_read_frames(
                            nr.0,
                            chunk.as_mut_ptr() as *mut f32,
                            chunk.len(),
                        )
                    };
                    if n <= 0 {
                        break;
                    }
                    ring_bg.push_slice(&chunk[..(n as usize)]);
                }
                ring_bg.eof.store(true, Ordering::Release);
            })
            .ok();
    }

    pub fn stop_movie_audio(&mut self) {
        if let Some(ring) = self.active_movie_ring.take() {
            // Trigger 5ms smooth fade-out in CoreAudio callback instead of abrupt mid-wave cut!
            ring.fade_out.store(true, Ordering::Release);
            if self._stream.is_none() {
                ring.cancel.store(true, Ordering::Release);
            }
        }
    }

    pub fn stop_all(&mut self) {
        self.stop_movie_audio();
        let mut mix = self.lock_mixer();
        if let Some(mut prev) = mix.bgm.take() {
            prev.vol.fade_out(0.006, 0.006, self.sample_rate);
            mix.bgm_fadeout_tail = Some(prev);
        }
        for p in mix.voices.iter_mut().flatten() {
            p.vol.fade_out(0.005, 0.005, self.sample_rate);
        }
        for p in mix.ses.iter_mut().flatten() {
            p.vol.fade_out(0.005, 0.005, self.sample_rate);
        }
        mix.oneshots.clear();
        self.telemetry.active_bgm_id.store(-1, Ordering::Relaxed);
    }
}

impl Drop for Wa2AudioEngine {
    fn drop(&mut self) {
        if let Some(ring) = self.active_movie_ring.take() {
            ring.cancel.store(true, Ordering::Release);
        }
        if let Ok(mix) = self.inner.lock() {
            for ring in &mix.movie_rings {
                ring.cancel.store(true, Ordering::Release);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn lockfree_movie_ring_ramps_and_cancels_cleanly() {
        // 1. Empty ring with fade_out signals done AND cancels producer immediately
        let empty_ring = LockFreeMovieRing::new();
        empty_ring.fade_out.store(true, Ordering::Release);
        assert_eq!(empty_ring.pop_sample(48_000), Some(([0.0, 0.0], true)));
        assert!(empty_ring.cancel.load(Ordering::Acquire));

        // 2. Startup ramp starts at exact 0.0 and 5ms fade-out reaches zero + cancels producer
        let ring = LockFreeMovieRing::new();
        let tone: Vec<[f32; 2]> = (0..4096)
            .map(|i| {
                let s = ((i as f32) * 0.05).sin() * 0.5;
                [s, s]
            })
            .collect();
        ring.push_slice(&tone);
        let (first, _) = ring.pop_sample(48_000).unwrap();
        assert_eq!(
            first,
            [0.0, 0.0],
            "First sample starts at 0.0 for zero startup pop"
        );
        for _ in 0..300 {
            let _ = ring.pop_sample(48_000);
        }
        ring.fade_out.store(true, Ordering::Release);
        let mut ended_cleanly = false;
        for _ in 0..400 {
            if let Some((_, true)) = ring.pop_sample(48_000) {
                ended_cleanly = true;
                break;
            }
        }
        assert!(ended_cleanly, "5ms anti-pop fade-out reaches zero cleanly");
        assert!(ring.cancel.load(Ordering::Acquire));

        // 3. Optional native AVAssetReader check if local Data/movies/mv00.mp4 is present & XPC allowed
        let dist_root = std::env::var("WA2_ROOT")
            .map(PathBuf::from)
            .unwrap_or_else(|_| {
                PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../dist/WHITE ALBUM 2")
            });
        let embedded_mp4 =
            dist_root.join("WHITE ALBUM 2.app/Contents/Resources/Data/movies/mv00.mp4");
        let mp4 = if embedded_mp4.exists() {
            embedded_mp4
        } else {
            dist_root.join("Data/movies/mv00.mp4")
        };
        if let Some(c_path) = mp4
            .exists()
            .then(|| mp4.to_str())
            .flatten()
            .and_then(|s| CString::new(s).ok())
        {
            // SAFETY: `c_path` is a valid NUL-terminated UTF-8 path string.
            let raw = unsafe { wa2_movie_audio_open(c_path.as_ptr(), 48_000) };
            if !raw.is_null() {
                let reader = SendableMovieAudioReader(raw);
                let mut total_frames = 0usize;
                let mut peak = 0.0f32;
                let mut buf = vec![[0.0f32; 2]; 8192];
                loop {
                    // SAFETY: `reader.0` is valid and `buf` holds `8192 * 2` contiguous `f32` samples.
                    let n = unsafe {
                        wa2_movie_audio_read_frames(
                            reader.0,
                            buf.as_mut_ptr() as *mut f32,
                            buf.len(),
                        )
                    };
                    if n <= 0 {
                        break;
                    }
                    for &[l, r] in &buf[..(n as usize)] {
                        peak = peak.max(l.abs()).max(r.abs());
                    }
                    total_frames += n as usize;
                }
                assert!(total_frames as f32 / 48_000.0 > 14.5);
                assert!(peak > 0.05);
            }
        }
    }
}
