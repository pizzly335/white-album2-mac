//! Clean UTF-8 `WA2P` archive format for the self-contained macOS bundle.
//!
//! Eliminates 100% of Shift-JIS filenames/headers while avoiding tens of thousands
//! of tiny loose files on exFAT/APFS. Supports instant `O(1)` memory-mapped reads.

use anyhow::{bail, Context, Result};
use memmap2::Mmap;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::Arc;

use crate::lzss;

pub const WA2P_MAGIC: &[u8; 8] = b"WA2PUTF8";
pub const WA2P_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum W2pCompression {
    Raw = 0,
    LeafLzss = 1,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct W2pEntry {
    /// Canonical lowercase UTF-8 key (e.g. `"b100100.tga"`, `"1001.bnr"`, `"1001.txt.json"`, `"bgm_001_a.ogg"`).
    pub name: String,
    pub offset: u64,
    pub stored_size: u64,
    pub orig_size: u64,
    pub compression: W2pCompression,
    /// Optional PCM loop point (from Leaf `.w` sound effects).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loop_pos: Option<u32>,
}

pub struct W2pWriter {
    writer: BufWriter<File>,
    entries: Vec<W2pEntry>,
    pos: u64,
}

impl W2pWriter {
    pub fn create(path: &Path) -> Result<Self> {
        let file = File::create(path).with_context(|| format!("Failed to create {path:?}"))?;
        let mut writer = BufWriter::with_capacity(8 * 1024 * 1024, file);
        // Reserve 32-byte header: magic[8], version u32, reserved u32, index_offset u64, index_len u64
        writer.write_all(&[0u8; 32])?;
        Ok(Self {
            writer,
            entries: Vec::new(),
            pos: 32,
        })
    }

    pub fn add_entry(
        &mut self,
        name: String,
        payload: &[u8],
        orig_size: u64,
        compression: W2pCompression,
        loop_pos: Option<u32>,
    ) -> Result<()> {
        let offset = self.pos;
        let stored_size = payload.len() as u64;
        self.writer.write_all(payload)?;
        self.pos += stored_size;
        self.entries.push(W2pEntry {
            name: name.to_lowercase(),
            offset,
            stored_size,
            orig_size,
            compression,
            loop_pos,
        });
        Ok(())
    }

    pub fn finish(mut self) -> Result<usize> {
        let index_offset = self.pos;
        let index_json = serde_json::to_vec(&self.entries)?;
        let index_len = index_json.len() as u64;
        self.writer.write_all(&index_json)?;
        self.writer.flush()?;

        let mut file = self.writer.into_inner()?;
        file.seek(SeekFrom::Start(0))?;
        let mut hdr = [0u8; 32];
        hdr[0..8].copy_from_slice(WA2P_MAGIC);
        hdr[8..12].copy_from_slice(&WA2P_VERSION.to_le_bytes());
        hdr[16..24].copy_from_slice(&index_offset.to_le_bytes());
        hdr[24..32].copy_from_slice(&index_len.to_le_bytes());
        file.write_all(&hdr)?;
        file.flush()?;
        Ok(self.entries.len())
    }
}

#[derive(Clone)]
pub struct W2pArchive {
    mmap: Arc<Mmap>,
    entries: Arc<HashMap<String, W2pEntry>>,
}

impl W2pArchive {
    pub fn open(path: &Path) -> Result<Self> {
        let file = File::open(path).with_context(|| format!("Failed to open {path:?}"))?;
        // SAFETY: `.w2p` archives are immutable read-only asset packs while mounted by the engine.
        let mmap = unsafe { Mmap::map(&file)? };
        if mmap.len() < 32 || &mmap[0..8] != WA2P_MAGIC {
            bail!("Invalid WA2P archive: {path:?}");
        }
        let version = u32::from_le_bytes([mmap[8], mmap[9], mmap[10], mmap[11]]);
        if version != WA2P_VERSION {
            bail!("Unsupported WA2P version {version} in {path:?}");
        }
        let index_offset = u64::from_le_bytes([
            mmap[16], mmap[17], mmap[18], mmap[19], mmap[20], mmap[21], mmap[22], mmap[23],
        ]) as usize;
        let index_len = u64::from_le_bytes([
            mmap[24], mmap[25], mmap[26], mmap[27], mmap[28], mmap[29], mmap[30], mmap[31],
        ]) as usize;
        if index_offset.saturating_add(index_len) > mmap.len() {
            bail!("Corrupt WA2P index bounds in {path:?}");
        }
        let list: Vec<W2pEntry> =
            serde_json::from_slice(&mmap[index_offset..index_offset + index_len])?;
        let mut entries = HashMap::with_capacity(list.len());
        for e in list {
            entries.insert(e.name.clone(), e);
        }
        Ok(Self {
            mmap: Arc::new(mmap),
            entries: Arc::new(entries),
        })
    }

    pub fn contains(&self, name: &str) -> bool {
        self.entries.contains_key(&name.to_lowercase())
    }

    pub fn get_meta(&self, name: &str) -> Option<&W2pEntry> {
        self.entries.get(&name.to_lowercase())
    }

    pub fn keys(&self) -> impl Iterator<Item = &String> {
        self.entries.keys()
    }

    pub fn read(&self, name: &str) -> Result<Option<Vec<u8>>> {
        let key = name.to_lowercase();
        let Some(entry) = self.entries.get(&key) else {
            return Ok(None);
        };
        let start = entry.offset as usize;
        let end = start
            .checked_add(entry.stored_size as usize)
            .filter(|&e| e <= self.mmap.len())
            .with_context(|| format!("Corrupt WA2P entry bounds for {key}"))?;
        let slice = &self.mmap[start..end];
        match entry.compression {
            W2pCompression::Raw => Ok(Some(slice.to_vec())),
            W2pCompression::LeafLzss => Ok(Some(lzss::decompress_with_header(slice)?)),
        }
    }
}

/// Multi-pack virtual filesystem with deterministic override priority (later mounted packs win)
/// and optional namespace prefixes (e.g. `"sc:"` for Extended Edition Disc 3 UI sheets).
#[derive(Default, Clone)]
pub struct W2pVfs {
    packs: Vec<(Option<String>, W2pArchive)>,
}

impl W2pVfs {
    pub fn new() -> Self {
        Self { packs: Vec::new() }
    }

    pub fn mount_archive(&mut self, prefix: Option<&str>, archive: W2pArchive) {
        self.packs.push((prefix.map(|s| s.to_lowercase()), archive));
    }

    pub fn mount(&mut self, path: &Path) -> Result<()> {
        if path.exists() {
            self.packs.push((None, W2pArchive::open(path)?));
        }
        Ok(())
    }

    pub fn mount_prefixed(&mut self, prefix: &str, path: &Path) -> Result<()> {
        if path.exists() {
            self.packs
                .push((Some(prefix.to_lowercase()), W2pArchive::open(path)?));
        }
        Ok(())
    }

    pub fn exists(&self, name: &str) -> bool {
        let key = name.to_lowercase();
        self.packs.iter().rev().any(|(pfx, p)| match pfx {
            Some(px) => key
                .strip_prefix(px.as_str())
                .map(|rest| p.contains(rest))
                .unwrap_or(false),
            None => p.contains(&key),
        })
    }

    pub fn read(&self, name: &str) -> Result<Option<Vec<u8>>> {
        let key = name.to_lowercase();
        for (pfx, p) in self.packs.iter().rev() {
            let sub = match pfx {
                Some(px) => {
                    let Some(rest) = key.strip_prefix(px.as_str()) else {
                        continue;
                    };
                    rest
                }
                None => key.as_str(),
            };
            if let Some(bytes) = p.read(sub)? {
                return Ok(Some(bytes));
            }
        }
        Ok(None)
    }

    pub fn loop_pos(&self, name: &str) -> Option<u32> {
        let key = name.to_lowercase();
        for (pfx, p) in self.packs.iter().rev() {
            let sub = match pfx {
                Some(px) => {
                    let Some(rest) = key.strip_prefix(px.as_str()) else {
                        continue;
                    };
                    rest
                }
                None => key.as_str(),
            };
            if let Some(meta) = p.get_meta(sub) {
                return meta.loop_pos;
            }
        }
        None
    }

    pub fn all_keys(&self) -> Vec<String> {
        let mut set = std::collections::BTreeSet::new();
        for (pfx, p) in &self.packs {
            for k in p.keys() {
                match pfx {
                    Some(px) => {
                        set.insert(format!("{px}{k}"));
                    }
                    None => {
                        set.insert(k.clone());
                    }
                }
            }
        }
        set.into_iter().collect()
    }
}
