//! Asset filename prefixes, title menu story descriptors, and runtime-loaded `EngineTables`.

pub use wa2_formats::tables::{EngineTables, SceneReplaySlot};

pub fn char_prefix(id: i32) -> Option<&'static str> {
    match id {
        0 => Some("har"),
        1 => Some("kaz"),
        2 => Some("set"),
        3 => Some("koh"),
        4 => Some("izu"),
        5 => Some("mar"),
        10 => Some("tak"),
        11 => Some("ioo"),
        12 => Some("chi"),
        13 => Some("pap"),
        14 => Some("mam"),
        15 => Some("oto"),
        16 => Some("you"),
        17 => Some("tan"),
        18 => Some("shi"),
        19 => Some("tom"),
        20 => Some("sat"),
        21 => Some("hon"),
        22 => Some("nak"),
        23 => Some("say"),
        24 => Some("aco"),
        25 => Some("mih"),
        26 => Some("mhh"),
        27 => Some("ueh"),
        28 => Some("yos"),
        29 => Some("tan"),
        30 => Some("ham"),
        31 => Some("mat"),
        32 => Some("kiz"),
        33 => Some("suz"),
        34 => Some("saw"),
        35 => Some("miy"),
        36 => Some("yan"),
        37 => Some("mas"),
        _ => None,
    }
}

/// Story menu entry mapped to `t0100.tga` & `t0200.tga` row indices.
#[derive(Debug, Clone, Copy)]
pub struct SpecialContentEntry {
    pub script: &'static str,
    pub t0100_row: u32,
}

/// Base `WA2.exe` Digital Novel entries (`main_gfx.w2p` `t0100.tga` rows `14..=15`).
pub const BASE_DIGITAL_NOVEL_ENTRIES: &[SpecialContentEntry] = &[
    SpecialContentEntry {
        script: "5000",
        t0100_row: 14,
    },
    SpecialContentEntry {
        script: "5100",
        t0100_row: 15,
    },
];

/// `WA2_Special.exe` Mini After Story entries (`sc_gfx.w2p` `t0100.tga` rows `4..=5`).
pub const MINI_AFTER_ENTRIES: &[SpecialContentEntry] = &[
    SpecialContentEntry {
        script: "6001",
        t0100_row: 4,
    },
    SpecialContentEntry {
        script: "6101",
        t0100_row: 5,
    },
];

/// `WA2_Special.exe` Extra Episode entry (`sc_gfx.w2p` `t0100.tga` row `20`).
pub const EXTRA_EPISODE_ENTRIES: &[SpecialContentEntry] = &[SpecialContentEntry {
    script: "4000",
    t0100_row: 20,
}];

/// `WA2_Special.exe` 2-column 9-story Digital Novel entries (`0..6` left column, `6..9` right column).
pub const DIGITAL_NOVEL_ENTRIES: &[SpecialContentEntry] = &[
    SpecialContentEntry {
        script: "5400",
        t0100_row: 6,
    },
    SpecialContentEntry {
        script: "5000",
        t0100_row: 7,
    },
    SpecialContentEntry {
        script: "5300",
        t0100_row: 8,
    },
    SpecialContentEntry {
        script: "5200",
        t0100_row: 9,
    },
    SpecialContentEntry {
        script: "5100",
        t0100_row: 10,
    },
    SpecialContentEntry {
        script: "7300",
        t0100_row: 25,
    },
    SpecialContentEntry {
        script: "7000",
        t0100_row: 11,
    },
    SpecialContentEntry {
        script: "7100",
        t0100_row: 12,
    },
    SpecialContentEntry {
        script: "7200",
        t0100_row: 13,
    },
];
