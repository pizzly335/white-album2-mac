//! Authentic Leaf weather particle simulator (Modes 0 Rain, 1 Sakura, 3 Snow, 4 Tunnel, 6 Blizzard)
//! with continuous sub-frame `dt * 60.0` integration for 60Hz/120Hz ProMotion displays.

#[inline]
fn leaf_rand(mut seed: u32) -> f32 {
    seed = (seed << 13) ^ seed;
    let n = seed
        .wrapping_mul(
            seed.wrapping_mul(seed)
                .wrapping_mul(15731)
                .wrapping_add(789221),
        )
        .wrapping_add(1376312589)
        & 0x7fffffff;
    (n as f32) / 2147483647.0
}

#[inline]
fn sample_drift(phase: f32) -> f32 {
    4096.0 * (phase * (std::f32::consts::TAU / 256.0)).sin()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WeatherParamsKey {
    None,
    Active { flag: i32, count: i32 },
}

#[derive(Debug, Clone, Copy)]
pub struct WeatherQuad {
    pub tex_name: &'static str,
    pub src_px: Option<[f32; 4]>,
    pub dst_rect: [f32; 4],
    pub alpha: f32,
    pub front_layer: bool,
}

#[derive(Clone, Copy, Default)]
struct Particle {
    x: f32,
    y: f32,
    ssx: f32,
    ssy: f32,
    start_x: f32,
    t: f32,
    alpha: f32,
    scale: f32,
    phase: f32,
    front: bool,
    sub_kind: u8,
}

pub struct WeatherSimulator {
    key: WeatherParamsKey,
    flag: i32,
    speed_x: f32,
    speed_y: f32,
    turbulence: f32,
    count: usize,
    elapsed_ticks: f64,
    rng_counter: u32,
    particles: Vec<Particle>,
}

impl Default for WeatherSimulator {
    fn default() -> Self {
        Self::new()
    }
}

impl WeatherSimulator {
    pub fn new() -> Self {
        Self {
            key: WeatherParamsKey::None,
            flag: 0,
            speed_x: 0.0,
            speed_y: 0.0,
            turbulence: 0.0,
            count: 0,
            elapsed_ticks: 0.0,
            rng_counter: 1,
            particles: Vec::new(),
        }
    }

    pub fn clear(&mut self) {
        self.key = WeatherParamsKey::None;
        self.particles.clear();
    }

    pub fn sync_and_step(
        &mut self,
        flag: i32,
        speed_x: i32,
        speed_y: i32,
        turbulence: i32,
        count: i32,
        dt: f32,
    ) {
        let count_clamped = count.clamp(0, 1200) as usize;
        let next_key = WeatherParamsKey::Active {
            flag,
            count: count_clamped as i32,
        };
        self.speed_x = speed_x as f32;
        self.speed_y = speed_y as f32;
        self.turbulence = turbulence as f32;

        if self.key != next_key {
            self.key = next_key;
            self.flag = flag;
            self.count = count_clamped;
            self.elapsed_ticks = 0.0;
            self.init_particles();
        }

        // Advance continuously in 60Hz tick units so both 60Hz and 120Hz ProMotion glide smoothly!
        let step_ticks = (dt.clamp(0.0, 0.1) * 60.0).max(0.0);
        if step_ticks > 0.0 {
            self.step_continuous(step_ticks);
        }
    }

    fn init_particles(&mut self) {
        self.particles.clear();
        let mode = self.flag & 0xff;
        let pre_fill = (self.flag & 0x100) != 0;
        let mask = self.flag & 0xe00;

        match mode {
            1 => {
                let large_n = if self.count >= 20 {
                    (self.count / 20).max(1)
                } else {
                    0
                };
                let med_n = (self.count.saturating_sub(large_n)) / 2;
                for i in 0..self.count {
                    let seed = (i as u32).wrapping_mul(977).wrapping_add(13);
                    let sub_kind = if i < large_n {
                        0
                    } else if i < large_n + med_n {
                        1
                    } else {
                        2
                    };
                    let mut p = Particle::default();
                    Self::spawn_sakura(&mut p, seed, sub_kind, true);
                    if !pre_fill {
                        // Stagger above top of screen so petals enter smoothly instead of in a single wave
                        p.y = -32.0 - (i as f32 / self.count.max(1) as f32) * 760.0;
                    }
                    self.particles.push(p);
                }
            }
            3 => {
                let front_n = (self.count / 32).max(usize::from(self.count > 0));
                for i in 0..self.count {
                    let front = i < front_n;
                    let seed = (i as u32).wrapping_mul(1337).wrapping_add(29);
                    let mut p = Particle::default();
                    Self::spawn_snow(&mut p, seed, front, false, mask);
                    self.particles.push(p);
                }
                if pre_fill {
                    // Pre-warm 15 seconds (900 ticks) of snowfall so every depth layer has natural velocity & spread!
                    for _ in 0..300 {
                        self.step_continuous(3.0);
                    }
                } else {
                    // Stagger initial y above screen (`-760..-16`) so flakes stream in continuously
                    for (i, p) in self.particles.iter_mut().enumerate() {
                        let frac = (i as f32 + 0.5) / (self.count.max(1) as f32);
                        p.y = -16.0 - frac * 740.0;
                    }
                }
            }
            4 | 6 => {
                let front_n = self.count / 4;
                for i in 0..self.count {
                    let front = i < front_n;
                    let seed = (i as u32).wrapping_mul(7919).wrapping_add(5);
                    let mut p = Particle::default();
                    Self::spawn_blizzard(&mut p, seed, front, true, self.speed_y);
                    self.particles.push(p);
                }
            }
            _ => {}
        }
    }

    fn spawn_sakura(p: &mut Particle, seed: u32, sub_kind: u8, scatter_y: bool) {
        p.sub_kind = sub_kind;
        p.front = sub_kind == 0;
        p.x = leaf_rand(seed + 1) * 1280.0;
        p.y = if scatter_y {
            leaf_rand(seed + 2) * 720.0
        } else {
            -40.0 - leaf_rand(seed + 2) * 100.0
        };
        if sub_kind == 0 {
            p.ssx = 6.5;
            p.ssy = 6.5;
            p.scale = 1.0;
        } else {
            let speed_limit = 100.0 * (3.0 - sub_kind as f32);
            p.ssx = ((leaf_rand(seed + 3) * speed_limit).floor() / 100.0 + 1.0) * 0.5;
            p.ssy = ((leaf_rand(seed + 4) * speed_limit).floor() / 100.0 + 1.0) * 0.5;
            p.scale = if sub_kind == 1 { 1.0 } else { 0.75 };
        }
        p.phase = leaf_rand(seed + 5) * 256.0;
        p.alpha = 0.92;
    }

    fn spawn_snow(p: &mut Particle, seed: u32, front: bool, scatter_y: bool, mask: i32) {
        p.front = front;
        let t;
        let ssx;
        let ssy;
        if front {
            // Soft foreground bokeh snowflakes
            t = leaf_rand(seed + 77) * 16.0;
            ssx = leaf_rand(seed + 4) * 6.0 + 8.0;
            ssy = leaf_rand(seed + 5) * 6.0 + 8.0;
        } else if (mask & 0x200) != 0 && (mask & 0x400) == 0 {
            t = leaf_rand(seed + 77) * 48.0 + 192.0;
            ssx = leaf_rand(seed + 4) * 4.0 + 5.0;
            ssy = leaf_rand(seed + 5) * 4.0 + 5.0;
        } else {
            t = leaf_rand(seed + 77) * 8.0 + 248.0;
            if (mask & 0x800) != 0 {
                ssx = leaf_rand(seed + 4) * 3.0 + 1.5;
                // Ensure every flake has positive, steady downward fall speed (`2.2 .. 9.5`)
                ssy = ((leaf_rand(seed + 5) * 3.0 - 2.0 * t + 513.0) * 0.5).max(2.2);
            } else {
                ssx = ((leaf_rand(seed + 4) * (256.0 - t) + 1.0) * 0.5).max(1.5);
                ssy = ((leaf_rand(seed + 5) * (256.0 - t) + 1.0) * 0.5).max(2.2);
            }
        }
        let start_x = leaf_rand(seed + 2) * 1560.0 - 140.0;
        let start_y = if scatter_y {
            leaf_rand(seed + 3) * 760.0 - 40.0
        } else {
            -24.0 - leaf_rand(seed + 3) * 96.0
        };
        p.x = start_x;
        p.y = start_y;
        p.start_x = start_x;
        p.t = t;
        p.ssx = ssx;
        p.ssy = ssy;
        p.phase = leaf_rand(seed + 6) * 256.0;

        if front {
            p.alpha = 0.16;
            p.scale = (2.2 + leaf_rand(seed + 19) * 1.4).clamp(2.0, 3.6);
        } else if (mask & 0x800) != 0 {
            p.alpha = 0.72;
            p.scale = (((257.0 - t) * 2.0) / 32.0).clamp(0.22, 1.35);
        } else if t <= 240.0 {
            p.alpha = 0.52;
            p.scale = (((257.0 - t) * 2.0) / 32.0).clamp(0.28, 2.2);
        } else {
            p.alpha = (((256.0 - t) * 8.0 + 48.0) / 256.0).clamp(0.25, 0.85);
            p.scale = (((257.0 - t) * 4.0) / 32.0).clamp(0.22, 1.45);
        }
    }

    fn spawn_blizzard(p: &mut Particle, seed: u32, front: bool, initial_fill: bool, speed_y: f32) {
        p.front = front;
        let ptype = if front {
            0.0
        } else {
            (leaf_rand(seed) * 3.0).floor() + 1.0
        };
        p.sub_kind = ptype as u8;
        p.start_x = leaf_rand(seed + 4) * 360.0;
        p.t = 1.0;
        p.ssy = 0.0;
        let scale_limit = 100.0 * (4.0 - ptype);
        p.ssx = ((leaf_rand(seed + 5) * scale_limit).floor() / 100.0 + 1.0) * 0.5;
        if initial_fill {
            let age = (leaf_rand(seed + 2) * 240.0).floor();
            let accel = speed_y.max(1.0) * (ptype + 2.0) / 10000.0;
            p.ssy = accel * age;
            p.t += accel * age * (age + 1.0) * 0.5;
            p.phase = age;
        } else {
            p.phase = 0.0;
        }
        p.scale = ((5.0 - ptype) * p.t.max(1.0) * 0.25 / 32.0).clamp(0.18, 3.2);
        p.alpha = 0.65;
    }

    fn step_continuous(&mut self, step: f32) {
        self.elapsed_ticks += step as f64;
        let mode = self.flag & 0xff;
        let mask = self.flag & 0xe00;
        let sx = self.speed_x;
        let sy = self.speed_y.max(1.0);
        let turb = self.turbulence;

        for (idx, p) in self.particles.iter_mut().enumerate() {
            match mode {
                1 => {
                    let drift = sample_drift(p.phase + 64.0) * p.ssx * (1.0 / 4096.0);
                    p.x += (drift + p.ssx * sx / 10.0) * step;
                    p.y += (p.ssy * sy / 10.0) * step;
                    p.phase = (p.phase + step).rem_euclid(256.0);
                    if p.y > 744.0 {
                        self.rng_counter = self.rng_counter.wrapping_add(1);
                        let seed = self
                            .rng_counter
                            .wrapping_mul(2654435761)
                            .wrapping_add(idx as u32 * 31);
                        Self::spawn_sakura(p, seed, p.sub_kind, false);
                    } else if p.x >= 1296.0 {
                        p.x -= 1328.0;
                    } else if p.x < -32.0 {
                        p.x += 1328.0;
                    }
                }
                3 => {
                    p.phase = (p.phase + step).rem_euclid(256.0);
                    let osc = sample_drift(p.phase + 64.0) * (1.0 / 4096.0) * sy * p.ssx / 40.0;
                    let vx = if (mask & 0x800) != 0 {
                        (p.start_x - 640.0) / (5120.0 / (257.0 - p.t).max(1.0))
                            + osc
                            + (sx * p.ssx) / 10.0
                    } else {
                        osc + (sx * p.ssx) / 10.0
                    };
                    let vy = (sy * p.ssy) / 10.0;
                    p.x += vx * step;
                    p.y += vy * step;

                    if p.y > 756.0 || ((mask & 0x800) != 0 && (p.x < -220.0 || p.x > 1500.0)) {
                        self.rng_counter = self.rng_counter.wrapping_add(1);
                        let seed = self
                            .rng_counter
                            .wrapping_mul(2654435761)
                            .wrapping_add(idx as u32 * 97);
                        Self::spawn_snow(p, seed, p.front, false, mask);
                    } else if p.x > 1460.0 {
                        p.x -= 1640.0;
                    } else if p.x < -180.0 {
                        p.x += 1640.0;
                    }
                }
                4 | 6 => {
                    p.phase += step;
                    let ptype = p.sub_kind as f32;
                    let accel = sy * (ptype + 2.0) / 10000.0;
                    p.ssy += accel * step;
                    p.t += p.ssy * step;
                    let angle = (p.start_x + p.ssx * p.phase * sx / 50.0).to_radians();
                    let dx = p.phase * sample_drift(p.phase) * (1.0 / 4096.0) * turb / 100.0;
                    let dy = p.phase * sample_drift(p.phase + 64.0) * (1.0 / 4096.0) * turb / 100.0;
                    p.x = 640.0 - angle.cos() * p.t * sy * 0.5 + dx;
                    p.y = 360.0 + angle.sin() * p.t * sy * 0.5 + dy;
                    let dist = p.t * sy;
                    let a = if dist >= 450.0 {
                        200.0 - (dist - 450.0) / 5.0
                    } else {
                        dist - 30.0
                    };
                    p.alpha = a.clamp(0.0, 200.0) / 255.0;
                    p.scale = ((5.0 - ptype) * p.t.max(1.0) * 0.25 / 32.0).clamp(0.18, 3.2);
                    if p.x < -300.0 || p.x > 1580.0 || p.y < -300.0 || p.y > 1020.0 {
                        self.rng_counter = self.rng_counter.wrapping_add(1);
                        let seed = self
                            .rng_counter
                            .wrapping_mul(2246822519)
                            .wrapping_add(idx as u32 * 53);
                        Self::spawn_blizzard(p, seed, p.front, false, sy);
                    }
                }
                _ => {}
            }
        }
    }

    pub fn emit_quads(&self, out: &mut Vec<WeatherQuad>) {
        if self.key == WeatherParamsKey::None {
            return;
        }
        let mode = self.flag & 0xff;
        match mode {
            0 => {
                // Rain overlay (`雨640x360.tga` 30-frame sprite sheet at 15fps)
                let frame = (((self.elapsed_ticks / 4.0) as u64) % 30) as usize;
                let col = (frame % 4) as f32;
                let row = (frame / 4) as f32;
                out.push(WeatherQuad {
                    tex_name: "雨640x360.tga",
                    src_px: Some([col * 640.0 + 0.5, row * 360.0 + 0.5, 639.0, 359.0]),
                    dst_rect: [0.0, 0.0, 1280.0, 720.0],
                    alpha: 0.72,
                    front_layer: true,
                });
            }
            1 => {
                let anim_frame = ((self.elapsed_ticks / 5.0) as u32) % 24;
                for p in &self.particles {
                    let cell = ((anim_frame + p.phase as u32) % 24) as usize;
                    let col = (cell % 12) as f32;
                    let row = (cell / 12) as f32;
                    let (tex_name, cw, ch) = match p.sub_kind {
                        0 => ("sakura1_2.tga", 64.0, 64.0),
                        1 => ("sakura2.tga", 32.0, 32.0),
                        _ => ("sakura3.tga", 16.0, 16.0),
                    };
                    let w = cw * p.scale;
                    let h = ch * p.scale;
                    out.push(WeatherQuad {
                        tex_name,
                        src_px: Some([col * cw + 0.5, row * ch + 0.5, cw - 1.0, ch - 1.0]),
                        dst_rect: [p.x - w * 0.5, p.y - h * 0.5, w, h],
                        alpha: p.alpha,
                        front_layer: p.front,
                    });
                }
            }
            3 | 4 | 6 => {
                for p in &self.particles {
                    let sz = 32.0 * p.scale;
                    out.push(WeatherQuad {
                        tex_name: "weather.tga",
                        // Half-texel inset inside cell `(0, 32, 32, 32)` prevents bilinear edge bleeding!
                        src_px: Some([0.5, 32.5, 31.0, 31.0]),
                        dst_rect: [p.x - sz * 0.5, p.y - sz * 0.5, sz, sz],
                        alpha: p.alpha,
                        front_layer: p.front,
                    });
                }
            }
            _ => {}
        }
    }
}
