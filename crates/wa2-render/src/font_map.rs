//! Algorithmic CP932 -> `本体80.tga` / `袋影80.tga` (`80` cols × `40×40` px) cell index mapper.
//!
//! Leaf's bitmap font sheet lays out all `7,466` glyphs in contiguous Shift-JIS / CP932
//! `189`-trail-slot blocks (`b2 - 0x40`). Computing the table once via `encoding_rs::SHIFT_JIS`
//! from 26 `(linear_start, len, base_cell)` runs gives `O(1)` lookup in ~80 lines instead of
//! 940+ lines of hardcoded codepoint tuples.

use encoding_rs::SHIFT_JIS;
use std::sync::OnceLock;

/// `(linear_sjis189_start, count, base_cell_idx)` covering ASCII, Halfwidth Katakana,
/// JIS X 0208 rows 1–8, NEC row 13 (`0x87xx`), JIS Level 1 & 2 Kanji, and IBM extensions.
const CP932_CELL_RUNS: [(u16, u16, u16); 26] = [
    (32, 94, 0),
    (177, 45, 94),
    (256, 109, 139),
    (376, 8, 248),
    (392, 7, 256),
    (410, 35, 263),
    (460, 10, 298),
    (477, 26, 308),
    (510, 26, 334),
    (540, 83, 360),
    (634, 87, 443),
    (729, 24, 530),
    (761, 24, 554),
    (823, 33, 578),
    (871, 34, 611),
    (918, 32, 645),
    (1390, 30, 677),
    (1421, 23, 707),
    (1452, 18, 730),
    (1674, 2980, 748),
    (4698, 3408, 3728),
    (11029, 10, 7265),
    (11050, 3, 7286),
    (11057, 35, 7293),
    (11093, 188, 7329),
    (11282, 137, 7518),
];

#[inline]
fn lin189_to_cell(lc: u16) -> Option<u16> {
    for &(start, count, base) in &CP932_CELL_RUNS {
        if lc >= start && lc < start + count {
            return Some(base + (lc - start));
        }
    }
    None
}

fn build_bmp_table() -> Box<[u16; 65536]> {
    let mut tbl = vec![u16::MAX; 65536].into_boxed_slice();
    for b in (0x20u8..=0x7D).chain(0xA1u8..=0xDF) {
        if let Some(cell) = lin189_to_cell(b as u16) {
            let buf = [b];
            let (s, _) = SHIFT_JIS.decode_without_bom_handling(&buf);
            let mut chars = s.chars();
            if let (Some(ch), None) = (chars.next(), chars.next()) {
                if (ch as u32) < 65536 && tbl[ch as usize] == u16::MAX {
                    tbl[ch as usize] = cell;
                }
            }
        }
    }
    for b1 in (0x81u8..=0x9F).chain(0xE0u8..=0xFC) {
        let b1_dense = if b1 >= 0xE0 { b1 - 0x40 } else { b1 } as u16;
        for b2 in 0x40u8..=0xFC {
            if b2 == 0x7F {
                continue;
            }
            let lc = 0x100 + (b1_dense - 0x81) * 189 + (b2 - 0x40) as u16;
            if let Some(cell) = lin189_to_cell(lc) {
                let buf = [b1, b2];
                let (s, _) = SHIFT_JIS.decode_without_bom_handling(&buf);
                let mut chars = s.chars();
                if let (Some(ch), None) = (chars.next(), chars.next()) {
                    if (ch as u32) < 65536 && tbl[ch as usize] == u16::MAX {
                        tbl[ch as usize] = cell;
                    }
                }
            }
        }
    }
    // Standard Unicode -> CP932 visual glyph compatibility aliases
    tbl[0x007E] = 171; // '~' -> '～'
    tbl[0x00A5] = 60; // '¥' -> '\'
    tbl[0x2014] = 167; // '—' -> '―'
    tbl[0x301C] = 171; // '〜' -> '～'
    tbl[0x2212] = 199; // '−' -> '－'
    tbl.try_into().unwrap_or_else(|_| unreachable!())
}

#[inline]
pub fn lookup_wa2_glyph(ch: char) -> Option<u16> {
    static TABLE: OnceLock<Box<[u16; 65536]>> = OnceLock::new();
    let cp = ch as u32;
    if cp >= 65536 {
        return None;
    }
    let v = TABLE.get_or_init(build_bmp_table)[cp as usize];
    (v != u16::MAX).then_some(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cp932_glyph_table_spot_checks() {
        assert_eq!(lookup_wa2_glyph('!'), Some(1));
        assert_eq!(lookup_wa2_glyph('A'), Some(33));
        assert_eq!(lookup_wa2_glyph('ぁ'), Some(360));
        assert_eq!(lookup_wa2_glyph('ァ'), Some(443));
        assert_eq!(lookup_wa2_glyph('亜'), Some(748));
        assert_eq!(lookup_wa2_glyph('雪'), Some(2326));
        assert_eq!(lookup_wa2_glyph('菜'), Some(1750));
        assert_eq!(lookup_wa2_glyph('冬'), Some(2794));
        assert_eq!(lookup_wa2_glyph('馬'), Some(2967));
        assert_eq!(lookup_wa2_glyph('和'), Some(3710));
        assert_eq!(lookup_wa2_glyph('紗'), Some(1932));
        assert_eq!(lookup_wa2_glyph('春'), Some(2028));
        assert_eq!(lookup_wa2_glyph('希'), Some(1210));
        assert_eq!(lookup_wa2_glyph('～'), Some(171));
        assert_eq!(lookup_wa2_glyph('〜'), Some(171));
        assert_eq!(lookup_wa2_glyph('―'), Some(167));
    }
}
