// WHITE ALBUM 2 Native Metal (WGSL) Stage & UI Shaders

struct StageUniforms {
    // (sx, sy, ox, oy) mapping virtual 0..1280, 0..720 -> NDC (-1..1, 1..-1)
    viewport: vec4<f32>,
    // Destination rect in virtual canvas coordinates (x, y, w, h)
    dst_rect: vec4<f32>,
    // Direct UV rects when stage_uv_mode == 0 (u0, v0, uw, vh)
    tex_a_uv: vec4<f32>,
    tex_b_uv: vec4<f32>,
    // Stage pan/zoom transform (scale_x, scale_y, offset_x, offset_y) when stage_uv_mode != 0
    stage_a_xform: vec4<f32>,
    stage_b_xform: vec4<f32>,
    // Pixel dimensions (a_w, a_h, b_w, b_h)
    tex_sizes: vec4<f32>,
    // (fb.r, fb.g, fb.b, alpha)
    fb_alpha: vec4<f32>,
    // (blend, fead_weight, mode, flags)
    // mode: 0 = single tex_a, 1 = crossfade/rule-wipe tex_a -> tex_b, 3 = bmp_add, 4 = bmp_luma, 6 = bmp_inv_luma
    // flags bitmask (as u32(params.w + 0.5)):
    //   bit 0 (1): apply .AMP 256x1 LUT
    //   bit 1 (2): apply global `fb` bias
    //   bit 2 (4): use stage canvas UV transform (B/BC/V pan/zoom)
    //   bit 3 (8): bottom-center character sprite alignment
    params: vec4<f32>,
};

fn quad_corner(vid: u32) -> vec2<f32> {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
    );
    return corners[vid];
}

@group(0) @binding(0) var<uniform> u_stage: StageUniforms;
@group(0) @binding(1) var samp_stage: sampler;
@group(0) @binding(2) var tex_a: texture_2d<f32>;
@group(0) @binding(3) var tex_b: texture_2d<f32>;
@group(0) @binding(4) var tex_mask: texture_2d<f32>;
@group(0) @binding(5) var tex_amp: texture_2d<f32>;

struct StageVsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) local_uv: vec2<f32>,
};

@vertex
fn vs_stage(@builtin(vertex_index) vid: u32) -> StageVsOut {
    let c = quad_corner(vid);
    let vx = u_stage.dst_rect.x + c.x * u_stage.dst_rect.z;
    let vy = u_stage.dst_rect.y + c.y * u_stage.dst_rect.w;
    let ndc_x = vx * u_stage.viewport.x + u_stage.viewport.z;
    let ndc_y = vy * u_stage.viewport.y + u_stage.viewport.w;
    var out: StageVsOut;
    out.pos = vec4<f32>(ndc_x, ndc_y, 0.0, 1.0);
    out.local_uv = c;
    return out;
}

fn apply_amp(col: vec4<f32>, flags: u32) -> vec4<f32> {
    if ((flags & 1u) == 0u || col.a <= 0.0) {
        return col;
    }
    let luma = clamp(0.30078125 * col.r + 0.58984375 * col.g + 0.109375 * col.b, 0.0, 1.0);
    let u = (luma * 255.0 + 0.5) / 256.0;
    let mapped = textureSampleLevel(tex_amp, samp_stage, vec2<f32>(u, 0.5), 0.0);
    return vec4<f32>(mapped.rgb, col.a);
}

fn apply_fb(col: vec4<f32>, draw_flags: u32, strength_mul: f32) -> vec4<f32> {
    if ((draw_flags & 2u) == 0u) {
        return col;
    }
    let fb = u_stage.fb_alpha.xyz;
    let bias = length(fb - vec3<f32>(0.5)) * 2.0;
    let fb_target = step(vec3<f32>(0.5), fb);
    let tinted = mix(col.rgb, fb_target, clamp(bias * strength_mul, 0.0, 1.0));
    return vec4<f32>(tinted, col.a);
}

fn sample_stage_tex(
    is_b: bool,
    uv: vec2<f32>,
    tex_size: vec2<f32>,
    uv_rect: vec4<f32>,
    xform: vec4<f32>,
    flags: u32,
) -> vec4<f32> {
    if (tex_size.x <= 1.5 && tex_size.y <= 1.5 && (flags & 4u) != 0u) {
        return vec4<f32>(0.0);
    }
    var sample_uv: vec2<f32>;
    if ((flags & 4u) != 0u) {
        let canvas = vec2<f32>(1280.0, 720.0);
        let size = tex_size / canvas;
        let scale = max(xform.xy, vec2<f32>(0.0001));
        var offset = xform.zw;
        if ((flags & 8u) != 0u) {
            offset = offset - vec2<f32>((canvas.x - tex_size.x) * 0.5, canvas.y - tex_size.y);
        }
        let scaled_uv = uv / scale;
        let bg_offset = ((vec2<f32>(1.0) - scale) * 0.5 / scale) - (offset / canvas);
        let centered_uv = (scaled_uv - bg_offset) / size;
        if (centered_uv.x < 0.0 || centered_uv.x > 1.0 || centered_uv.y < 0.0 || centered_uv.y > 1.0) {
            return vec4<f32>(0.0);
        }
        sample_uv = centered_uv;
    } else {
        sample_uv = uv_rect.xy + uv * uv_rect.zw;
    }

    if (is_b) {
        return textureSampleLevel(tex_b, samp_stage, sample_uv, 0.0);
    } else {
        return textureSampleLevel(tex_a, samp_stage, sample_uv, 0.0);
    }
}

@fragment
fn fs_stage(in: StageVsOut) -> @location(0) vec4<f32> {
    let mode = i32(round(u_stage.params.z));
    let flags = u32(round(u_stage.params.w));
    let alpha = u_stage.fb_alpha.w;

    let raw_a = sample_stage_tex(
        false,
        in.local_uv,
        u_stage.tex_sizes.xy,
        u_stage.tex_a_uv,
        u_stage.stage_a_xform,
        flags,
    );
    let col_a = apply_amp(raw_a, flags);

    if (mode == 1) {
        let raw_b = sample_stage_tex(
            true,
            in.local_uv,
            u_stage.tex_sizes.zw,
            u_stage.tex_b_uv,
            u_stage.stage_b_xform,
            flags,
        );
        var col_b = apply_amp(raw_b, flags);
        if (col_b.a == 0.0) {
            col_b = vec4<f32>(0.0);
        }
        let mask_r = textureSampleLevel(tex_mask, samp_stage, in.local_uv, 0.0).r;
        let blend = u_stage.params.x;
        let fead_weight = u_stage.params.y;
        let final_t = clamp((blend * 2.0 - (1.0 - mask_r)) * fead_weight, 0.0, 1.0);

        var mixed: vec4<f32>;
        if (col_a.a == 0.0) {
            mixed = vec4<f32>(col_b.rgb, col_b.a * blend);
        } else if (col_b.a == 0.0) {
            mixed = vec4<f32>(col_a.rgb, col_a.a * (1.0 - blend));
        } else {
            mixed = mix(col_a, col_b, final_t);
        }
        let out_c = apply_fb(mixed, flags, 0.6);
        return vec4<f32>(out_c.rgb, out_c.a * alpha);
    } else if (mode == 3) {
        // Additive BMP overlay
        let out_c = apply_fb(col_a, flags, 0.6);
        return vec4<f32>(out_c.rgb, out_c.a * alpha);
    } else if (mode == 4) {
        // Luma-alpha mask
        return vec4<f32>(col_a.rgb, col_a.r * alpha);
    } else if (mode == 6) {
        // Inverse-luma silhouette
        return vec4<f32>(0.0, 0.0, 0.0, (1.0 - col_a.r) * alpha);
    } else {
        // Standard textured / backdrop / BMP mix (`mode == 0`)
        let out_c = apply_fb(col_a, flags, 0.6);
        return vec4<f32>(out_c.rgb, out_c.a * alpha);
    }
}

// ============================================================================
// Instanced Sprite / UI / Weather / Retina Glyph Batch Pipeline
// ============================================================================

struct ViewportUniform {
    scale_offset: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u_view: ViewportUniform;
@group(0) @binding(1) var samp_ui: sampler;
@group(0) @binding(2) var tex_ui: texture_2d<f32>;

struct SpriteVsIn {
    @builtin(vertex_index) vid: u32,
    @location(0) dst_rect: vec4<f32>,
    @location(1) uv_rect: vec4<f32>,
    @location(2) color: vec4<f32>,
};

struct SpriteVsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
};

@vertex
fn vs_sprite(in: SpriteVsIn) -> SpriteVsOut {
    let c = quad_corner(in.vid);
    let vx = in.dst_rect.x + c.x * in.dst_rect.z;
    let vy = in.dst_rect.y + c.y * in.dst_rect.w;
    let ndc_x = vx * u_view.scale_offset.x + u_view.scale_offset.z;
    let ndc_y = vy * u_view.scale_offset.y + u_view.scale_offset.w;
    var out: SpriteVsOut;
    out.pos = vec4<f32>(ndc_x, ndc_y, 0.0, 1.0);
    out.uv = in.uv_rect.xy + c * in.uv_rect.zw;
    out.color = in.color;
    return out;
}

@fragment
fn fs_sprite(in: SpriteVsOut) -> @location(0) vec4<f32> {
    // Implicit-LOD sample biased by -1: mipmapped `fnt.pak` sheets stay on the sharp base level
    // (plain bilinear, like `WA2.exe`'s `mip_map=0`) down to 2x minification and only blend in
    // pre-filtered levels beyond that. Every other UI texture has a single level (no-op).
    let t = textureSampleBias(tex_ui, samp_ui, in.uv, -1.0);
    return vec4<f32>(clamp(t.rgb * in.color.rgb, vec3<f32>(0.0), vec3<f32>(1.0)), t.a * in.color.a);
}
