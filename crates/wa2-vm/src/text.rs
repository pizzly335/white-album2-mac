//! Leaf Japanese text layout & inline markup parser:
//! Supports `<R漢字|ふりがな>` Ruby, `<Fn>` font size, `<Sn>` speed, `<Wn>` inline wait,
//! `\k` intra-line click-wait segment breaks, `\n` line breaks, kinsoku wrapping,
//! and soft typewriter alpha fade (`2^(v - 16)`).

#[derive(Debug, Clone, Copy)]
pub struct PositionedGlyph {
    pub ch: char,
    pub x: f32,
    pub y: f32,
    pub size: f32,
    pub alpha: f32,
    pub is_ruby: bool,
}

#[derive(Debug, Clone, Default)]
pub struct TextLayoutResult {
    pub glyphs: Vec<PositionedGlyph>,
    pub end_x: f32,
    pub end_y: f32,
    pub parse_end: bool,
    pub wait_key: bool,
}

#[derive(Clone, Copy)]
struct TagEntry {
    kind: u8, // 4 = FontSize, 5 = Ruby, 7 = Speed, 8 = Wait, other = generic
    val: i32,
}

const SPEED_TABLE: [i32; 11] = [100, 80, 60, 40, 20, 10, 6, 4, 2, 1, 0];

fn parse_digits(chars: &[char], idx: &mut usize) -> i32 {
    let mut res = 0i32;
    while *idx < chars.len() && chars[*idx].is_ascii_digit() {
        res = res * 10 + (chars[*idx] as i32 - '0' as i32);
        *idx += 1;
    }
    if *idx >= chars.len() || chars[*idx] != ':' {
        *idx = idx.saturating_sub(1);
    }
    res
}

/// Strip Leaf inline markup for plain-text previews (`save_XX.sav` header & backlog summary).
pub fn strip_leaf_markup(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    let mut in_ruby_reading = false;
    while i < chars.len() {
        match chars[i] {
            '<' => {
                i += 1;
                if i < chars.len() {
                    let t = chars[i].to_ascii_uppercase();
                    if matches!(t, 'F' | 'S' | 'W') {
                        i += 1;
                        let _ = parse_digits(&chars, &mut i);
                    }
                }
            }
            '|' => {
                in_ruby_reading = true;
            }
            '>' => {
                in_ruby_reading = false;
            }
            '\\' => {
                i += 1;
                if i < chars.len() {
                    match chars[i] {
                        'n' => out.push(' '),
                        'k' => {}
                        c @ ('<' | '>' | '\\' | '^' | '|' | '~') => out.push(c),
                        _ => {}
                    }
                }
            }
            '\0' | '\n' | '\r' | '^' | '`' | '~' => {}
            c => {
                if !in_ruby_reading {
                    out.push(c);
                }
            }
        }
        i += 1;
    }
    out
}

/// Parse and lay out Leaf Japanese dialogue/NovelMode text at typewriter `progress` (`-1` = instant full reveal).
pub fn layout_leaf_text(
    text: &str,
    progress: i32,
    segment: usize,
    base_font_size: f32,
    max_chars_per_line: usize,
    paragraph_spacing: f32,
) -> TextLayoutResult {
    let chars: Vec<char> = text.chars().collect();
    let mut glyphs = Vec::with_capacity(chars.len());
    let mut speed = 10i32;
    let mut cur_progress = 0i32;
    let mut wait_progress = 0i32;
    let mut cur_segment = 0usize;
    let mut mod_font_size = base_font_size;
    let mut tags: Vec<TagEntry> = Vec::with_capacity(16);

    let mut draw_x = 0.0f32;
    let mut draw_y = 0.0f32;
    let mut last_draw_x = 0.0f32;
    let mut wait_key = false;

    let mut i = 0;
    while i < chars.len() {
        if wait_key {
            break;
        }
        if progress >= 0 && cur_progress >= progress && cur_segment >= segment {
            break;
        }
        if wait_progress > 0 {
            cur_progress += wait_progress;
            wait_progress = 0;
        }

        match chars[i] {
            '\0' | '\n' | '\r' | '^' | '`' | '~' => {}
            '<' => {
                if i + 1 < chars.len() && tags.len() < 15 {
                    i += 1;
                    match chars[i] {
                        'F' | 'f' => {
                            let prev = mod_font_size as i32;
                            i += 1;
                            let sz = parse_digits(&chars, &mut i).max(10);
                            mod_font_size = sz as f32;
                            tags.push(TagEntry { kind: 4, val: prev });
                        }
                        'R' | 'r' => {
                            tags.push(TagEntry {
                                kind: 5,
                                val: draw_x as i32,
                            });
                        }
                        'S' | 's' => {
                            let prev = speed;
                            i += 1;
                            let idx = parse_digits(&chars, &mut i).clamp(0, 10) as usize;
                            speed = SPEED_TABLE[idx];
                            tags.push(TagEntry { kind: 7, val: prev });
                        }
                        'W' | 'w' => {
                            i += 1;
                            wait_progress = parse_digits(&chars, &mut i).max(0);
                            tags.push(TagEntry { kind: 8, val: 0 });
                        }
                        _ => {
                            tags.push(TagEntry { kind: 0, val: 0 });
                        }
                    }
                }
            }
            '>' => {
                if let Some(tag) = tags.pop() {
                    match tag.kind {
                        4 => mod_font_size = tag.val as f32,
                        7 => speed = tag.val,
                        _ => {}
                    }
                }
            }
            '|' => {
                if let Some(top) = tags.last().copied() {
                    if top.kind == 5 {
                        let ruby_start_x = top.val as f32;
                        let span_w = (draw_x - ruby_start_x).max(base_font_size);
                        let ruby_y = draw_y - 13.0;
                        let ruby_size = base_font_size * 0.5;
                        i += 1;
                        let mut ruby_chars = Vec::new();
                        while i < chars.len() && chars[i] != '>' {
                            ruby_chars.push(chars[i]);
                            i += 1;
                        }
                        if !ruby_chars.is_empty() {
                            let total_ruby_w = ruby_chars.len() as f32 * ruby_size;
                            let step = if ruby_chars.len() > 1 && total_ruby_w < span_w {
                                span_w / ruby_chars.len() as f32
                            } else {
                                ruby_size
                            };
                            let start_offset = if ruby_chars.len() == 1 {
                                (span_w - ruby_size) * 0.5
                            } else {
                                (step - ruby_size).max(0.0) * 0.5
                            };
                            let alpha = if progress < 0 || cur_segment < segment {
                                1.0
                            } else {
                                let v = progress - cur_progress;
                                if v < 0 {
                                    0.0
                                } else if v < 16 {
                                    2.0f32.powi(v - 16)
                                } else {
                                    1.0
                                }
                            };
                            for (ri, rch) in ruby_chars.into_iter().enumerate() {
                                glyphs.push(PositionedGlyph {
                                    ch: rch,
                                    x: ruby_start_x + start_offset + ri as f32 * step,
                                    y: ruby_y,
                                    size: ruby_size,
                                    alpha,
                                    is_ruby: true,
                                });
                            }
                        }
                        // Pop the `<R` tag since we consumed up to `>`
                        let _ = tags.pop();
                    }
                }
            }
            '\\' => {
                if i + 1 < chars.len() {
                    i += 1;
                    match chars[i] {
                        'k' => {
                            if cur_segment >= segment {
                                wait_key = true;
                            }
                            cur_segment += 1;
                        }
                        'n' => {
                            last_draw_x = draw_x;
                            if draw_x > 0.0 {
                                draw_y += base_font_size + paragraph_spacing;
                                draw_x = 0.0;
                            }
                        }
                        ch @ ('<' | '>' | '\\' | '^' | '|' | '~') => {
                            emit_char(
                                ch,
                                &mut glyphs,
                                &mut cur_progress,
                                progress,
                                cur_segment,
                                segment,
                                speed,
                                mod_font_size,
                                base_font_size,
                                paragraph_spacing,
                                max_chars_per_line,
                                &mut draw_x,
                                &mut draw_y,
                                &mut last_draw_x,
                            );
                        }
                        _ => {}
                    }
                }
            }
            ch => {
                emit_char(
                    ch,
                    &mut glyphs,
                    &mut cur_progress,
                    progress,
                    cur_segment,
                    segment,
                    speed,
                    mod_font_size,
                    base_font_size,
                    paragraph_spacing,
                    max_chars_per_line,
                    &mut draw_x,
                    &mut draw_y,
                    &mut last_draw_x,
                );
            }
        }
        i += 1;
    }

    let (end_x, end_y) = if draw_x != 0.0 || draw_y == 0.0 {
        (draw_x, draw_y)
    } else {
        (
            last_draw_x + base_font_size,
            draw_y - base_font_size - paragraph_spacing,
        )
    };

    let parse_end = progress < 0 || cur_progress <= (progress - 16);
    TextLayoutResult {
        glyphs,
        end_x,
        end_y,
        parse_end,
        wait_key,
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "Internal typewriter layout helper passes mutable cursor and glyph state"
)]
fn emit_char(
    ch: char,
    glyphs: &mut Vec<PositionedGlyph>,
    cur_progress: &mut i32,
    progress: i32,
    cur_segment: usize,
    segment: usize,
    speed: i32,
    mod_font_size: f32,
    base_font_size: f32,
    paragraph_spacing: f32,
    max_chars_per_line: usize,
    draw_x: &mut f32,
    draw_y: &mut f32,
    last_draw_x: &mut f32,
) {
    let alpha = if cur_segment >= segment {
        *cur_progress += (speed / 10).max(1);
        if progress < 0 {
            1.0
        } else {
            let v = progress - *cur_progress;
            if v < 0 {
                0.0
            } else if v < 16 {
                2.0f32.powi(v - 16)
            } else {
                1.0
            }
        }
    } else {
        1.0
    };

    let adv = if ch.is_ascii() {
        mod_font_size * 0.55
    } else {
        mod_font_size
    };

    // Kinsoku shori: avoid breaking immediately before Japanese closing punctuation
    let is_kinsoku_follower = matches!(
        ch,
        '。' | '、'
            | '」'
            | '』'
            | '）'
            | '】'
            | '…'
            | '‥'
            | '！'
            | '？'
            | 'ー'
            | 'ぁ'
            | 'ぃ'
            | 'ぅ'
            | 'ぇ'
            | 'ぉ'
            | 'っ'
            | 'ゃ'
            | 'ゅ'
            | 'ょ'
    );

    glyphs.push(PositionedGlyph {
        ch,
        x: *draw_x,
        y: *draw_y,
        size: mod_font_size,
        alpha,
        is_ruby: false,
    });

    *last_draw_x = *draw_x;
    let max_line_w = (max_chars_per_line.saturating_sub(1)) as f32 * base_font_size;
    if *draw_x >= max_line_w && !is_kinsoku_follower {
        *draw_y += base_font_size + paragraph_spacing;
        *draw_x = 0.0;
    } else {
        *draw_x += adv;
    }
}
