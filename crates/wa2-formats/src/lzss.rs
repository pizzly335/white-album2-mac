//! Leaf LZSS decompressor for KCAP flag=1 payloads (`.bnr`, `.tga`, `.bmp`, etc.).

use anyhow::{bail, Result};

pub const DICT_SIZE: usize = 0x1000;
pub const WRITE_START: usize = 0xFEE;

/// Split an 8-byte Leaf KCAP compressed header `(stored_len, orig_len)` and decompress.
pub fn decompress_with_header(payload: &[u8]) -> Result<Vec<u8>> {
    if payload.len() < 8 {
        bail!(
            "LZSS payload too short for 8-byte header: {}",
            payload.len()
        );
    }
    let stored_len = u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]) as usize;
    let orig_len = u32::from_le_bytes([payload[4], payload[5], payload[6], payload[7]]) as usize;
    // Note: in WA2 KCAP, stored_len is either payload.len() or payload.len() - 8 depending on tool;
    // in practice WA2.exe uses `stored_len == payload.len()` and reads `payload[8..stored_len]`,
    // or if `stored_len + 8 <= payload.len()` uses `8 + stored_len`. Handle both safely:
    let end = if stored_len == payload.len() {
        payload.len()
    } else if 8 + stored_len <= payload.len() {
        8 + stored_len
    } else {
        payload.len()
    };
    decompress_raw(&payload[8..end], orig_len)
}

pub fn decompress_raw(data: &[u8], expected_len: usize) -> Result<Vec<u8>> {
    if expected_len > 128 * 1024 * 1024 {
        bail!("Unreasonable LZSS decompressed size: {expected_len}");
    }
    let mut dict = [0u8; DICT_SIZE];
    dict[..WRITE_START].fill(0x20);
    let mut w = WRITE_START;
    let mut out = Vec::with_capacity(expected_len);
    let mut pos = 0;
    let n = data.len();

    while pos < n && out.len() < expected_len {
        let mut flags = data[pos];
        pos += 1;
        for _ in 0..8 {
            if pos >= n || out.len() >= expected_len {
                break;
            }
            if (flags & 1) != 0 {
                let b = data[pos];
                pos += 1;
                dict[w] = b;
                w = (w + 1) & 0xFFF;
                out.push(b);
            } else {
                if pos + 1 >= n {
                    break;
                }
                let b1 = data[pos] as usize;
                let b2 = data[pos + 1] as usize;
                pos += 2;
                let base_r = b1 | ((b2 & 0xF0) << 4);
                let count = (b2 & 0x0F) + 3;
                for dict_pos in (base_r..).take(count) {
                    if out.len() >= expected_len {
                        break;
                    }
                    let b = dict[dict_pos & 0xFFF];
                    dict[w] = b;
                    w = (w + 1) & 0xFFF;
                    out.push(b);
                }
            }
            flags >>= 1;
        }
    }

    if out.len() != expected_len {
        bail!(
            "LZSS decompressed size mismatch: got {}, expected {}",
            out.len(),
            expected_len
        );
    }
    Ok(out)
}
