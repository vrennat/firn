//! The colours of the wardrobe. The order is part of the text code: add at the
//! end, never move or remove one.

/// Place in [`DYES`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Dye(pub u8);

impl Dye {
    pub fn name(self) -> &'static str {
        DYES[usize::from(self.0).min(DYES.len() - 1)].0
    }

    /// sRGB, 0 to 255, as painted in the menu.
    pub fn srgb(self) -> [u8; 3] {
        let v = DYES[usize::from(self.0).min(DYES.len() - 1)].1;
        [(v >> 16) as u8, (v >> 8) as u8, v as u8]
    }

    pub fn linear(self) -> [f32; 3] {
        linear(self.srgb())
    }
}

pub(crate) fn linear(srgb: [u8; 3]) -> [f32; 3] {
    srgb.map(|v| {
        let v = f32::from(v) / 255.;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    })
}

/// Eight rows of eight: greys, reds, oranges and yellows, greens, sea colours,
/// blues, purples and pinks, earth and hair.
pub const DYES: [(&str, u32); 64] = [
    ("Snow", 0xf4f6f8),
    ("Bone", 0xe6dfcf),
    ("Silver", 0xb9c1ca),
    ("Pewter", 0x7e8894),
    ("Slate", 0x4c5663),
    ("Graphite", 0x2e353f),
    ("Ink", 0x1a2029),
    ("Coal", 0x111318),
    ("Oxblood", 0x5a1420),
    ("Garnet", 0x8c1a2b),
    ("Crimson", 0xc01f33),
    ("Signal", 0xe2262b),
    ("Vermilion", 0xef4326),
    ("Coral", 0xf46f5c),
    ("Salmon", 0xf7a08f),
    ("Blush", 0xf3cbc2),
    ("Rust", 0x9c4116),
    ("Ember", 0xe35a12),
    ("Tangerine", 0xf77f1b),
    ("Apricot", 0xfbad5e),
    ("Marigold", 0xf7a30c),
    ("Sun", 0xfcc81c),
    ("Lemon", 0xf6e34b),
    ("Butter", 0xf6ebb0),
    ("Spruce", 0x14382f),
    ("Forest", 0x1f5a3a),
    ("Clover", 0x2a8a45),
    ("Kelly", 0x3fb045),
    ("Lime", 0x9ad023),
    ("Acid", 0xcbe834),
    ("Sage", 0x93ad8b),
    ("Olive", 0x646b32),
    ("Abyss", 0x0d3c48),
    ("Lagoon", 0x0f6b72),
    ("Teal", 0x12968f),
    ("Jade", 0x23b99a),
    ("Mint", 0x8ee0c4),
    ("Glacier", 0x9fdcec),
    ("Cyan", 0x1fbfe0),
    ("Tide", 0x1583b3),
    ("Midnight", 0x101f45),
    ("Navy", 0x1a3160),
    ("Cobalt", 0x1e4fb0),
    ("Azure", 0x2478e6),
    ("Sky", 0x5fa9f2),
    ("Powder", 0xaecdf0),
    ("Steel", 0x5b7694),
    ("Dusk", 0x3a4a78),
    ("Aubergine", 0x35194a),
    ("Grape", 0x5b2a8a),
    ("Violet", 0x8244cf),
    ("Lilac", 0xb69be8),
    ("Magenta", 0xc92a93),
    ("Neon", 0xf23d8f),
    ("Rose", 0xf08db4),
    ("Plum", 0x7c2255),
    ("Raven", 0x171514),
    ("Espresso", 0x2c211b),
    ("Walnut", 0x4b382a),
    ("Chestnut", 0x664632),
    ("Copper", 0x875438),
    ("Honey", 0x9b7e58),
    ("Straw", 0xbda988),
    ("Ash", 0x87837d),
];

/// sRGB, light to dark.
pub const SKIN_TONES: [u32; 12] = [
    0xf6d9c6, 0xf0c8ae, 0xe6b594, 0xd9a27d, 0xcb8f68, 0xb87a53, 0xa26843, 0x8a5535, 0x73442a,
    0x5c3521, 0x47281a, 0x341d14,
];
