//! A look as a short text for copying, pasting and sending:
//! An unchanged face keeps the 57 byte F1 code. F2 adds 14 three-bit
//! landmarks before the two check letters, fitting the same 64 byte wire limit.
//! F3 is F2 with [`Detail::LENGTH`] letters before the check, for a look that needs
//! them. It stays on this machine: online goes the close match, which is an F2.
//! Fractional edits use reserved bits inside F2. An earlier reader discards
//! those bits when sanitizing the outfit and sees the nearest landmarks.
//!
//! The letters are the base 64 set of web addresses. The first letter names
//! the format and the second its version. A new version may read old codes,
//! an old build refuses new ones. Data bits, first bit highest: height,
//! build, shape and skin (4 each), then for each part in the order of
//! [`Part::ALL`] the style (4), the pattern (3) and three colours (6 each), and at
//! the end the face (2).

use super::{Body, Choice, Detail, Dye, Look, PARTS, Part, Pattern, Sculpt};

pub(super) const LETTERS: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
const HEAD: &str = "F1";
const SCULPTED: &str = "F2";
const DETAILED: &str = "F3";
const DATA: usize = (16 + PARTS * 25 + 2) / 6;
/// Bytes in a code.
pub const LENGTH: usize = HEAD.len() + DATA + 2;

const EXTENDED: usize = LENGTH + 7;
const _: () = assert!(EXTENDED <= 64);
const LONGEST: usize = EXTENDED + Detail::LENGTH;

// Fixed F2 slots: two unused third dyes (6 bits each) and six plain-only
// patterns (3 bits each). Their order must not follow future wardrobe changes.
const FREE_DYES: [Part; 2] = [Part::Hair, Part::Face];
const FREE_PATTERNS: [Part; 6] = [
    Part::Hair,
    Part::Eyewear,
    Part::Face,
    Part::Gloves,
    Part::Boots,
    Part::Pack,
];
const FINE_MARK: u32 = 0b10 << 28;

fn put_fine(parts: &mut [Choice; PARTS], fine: u32) {
    if fine == 0 {
        return;
    }
    let mut bits = fine | FINE_MARK;
    for part in FREE_DYES {
        parts[part as usize].dyes[2] = Dye((bits & 63) as u8);
        bits >>= 6;
    }
    for part in FREE_PATTERNS {
        parts[part as usize].pattern = Pattern::ALL[(bits & 7) as usize];
        bits >>= 3;
    }
}

fn get_fine(parts: &[Choice; PARTS]) -> u32 {
    let mut bits = 0;
    for part in FREE_PATTERNS.into_iter().rev() {
        bits = bits << 3 | parts[part as usize].pattern as u32;
    }
    for part in FREE_DYES.into_iter().rev() {
        bits = bits << 6 | u32::from(parts[part as usize].dyes[2].0);
    }
    if bits >> 28 == FINE_MARK >> 28 {
        bits ^ FINE_MARK
    } else {
        0
    }
}

#[test]
fn fine_slots_are_reserved_and_ignored_by_legacy_outfits() {
    for part in FREE_DYES {
        assert_eq!(part.dyes().len(), 2);
    }
    for part in FREE_PATTERNS {
        assert_eq!(part.patterns(), &[Pattern::Plain]);
    }
    let original = Look::random(13);
    for bits in [0, 1, 2, 3, 0x0555_5555, 0x0fff_ffff] {
        let mut encoded = original;
        put_fine(&mut encoded.parts, bits);
        assert_eq!(get_fine(&encoded.parts), bits);
        assert_eq!(encoded.sanitized(), original);
    }
}

pub(super) fn value(letter: u8) -> Option<u8> {
    LETTERS.iter().position(|&l| l == letter).map(|at| at as u8)
}

/// Why a text is not a look.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodeError {
    /// Not a skier code at all, or cut short.
    Shape,
    /// From a newer build.
    Version,
    /// A letter is wrong.
    Check,
}

impl std::fmt::Display for CodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Shape => "That is not a skier code",
            Self::Version => "That code is from a newer version",
            Self::Check => "That code has a mistake in it",
        })
    }
}

pub(super) fn check(data: &[u8]) -> u32 {
    let sum = data.iter().fold(0x811c_9dc5_u32, |h, &b| {
        (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
    });
    (sum ^ (sum >> 12) ^ (sum >> 24)) & 0xfff
}

impl Look {
    pub fn code(&self) -> String {
        self.encode(self.sanitized().has_detail())
    }

    /// The F3 of anybody, for a list in which a close match could be mistaken for them.
    pub(crate) fn full_code(&self) -> String {
        self.encode(true)
    }

    pub(crate) fn is_full_code(text: &str) -> bool {
        text.trim().starts_with(DETAILED)
    }

    fn encode(&self, detailed: bool) -> String {
        let mut look = self.sanitized();
        let (sculpt, fine) = look.sculpt.split();
        let edited = detailed || sculpt != Sculpt::default();
        put_fine(&mut look.parts, fine);
        let mut out = match (detailed, edited) {
            (true, _) => DETAILED,
            (_, true) => SCULPTED,
            _ => HEAD,
        }
        .to_owned();
        let (mut bits, mut held) = (0_u32, 0);
        let mut put = |value: u8, count: u32| {
            for i in (0..count).rev() {
                bits = bits << 1 | u32::from(value >> i & 1);
                held += 1;
                if held == 6 {
                    out.push(char::from(LETTERS[bits as usize]));
                    (bits, held) = (0, 0);
                }
            }
        };
        put(look.body.height, 4);
        put(look.body.build, 4);
        put(look.body.shape, 4);
        put(look.skin, 4);
        for choice in look.parts {
            put(choice.style, 4);
            put(choice.pattern as u8, 3);
            for dye in choice.dyes {
                put(dye.0, 6);
            }
        }
        put(look.face, 2);
        if edited {
            for step in sculpt.0 {
                put(step, 3);
            }
        }
        if detailed {
            out += &look.detail_letters();
        }
        let sum = check(out.as_bytes());
        for part in [sum >> 6, sum & 63] {
            out.push(char::from(LETTERS[part as usize]));
        }
        out
    }

    /// Reads a code. Any text is safe: it gives a look that can be drawn or
    /// an error, and never more work than reading its first few letters.
    pub fn from_code(text: &str) -> Result<Self, CodeError> {
        let text = text.trim().as_bytes();
        if text.len() < 2 || text[0] != HEAD.as_bytes()[0] {
            return Err(CodeError::Shape);
        }
        let detailed = text[1] == DETAILED.as_bytes()[1];
        let edited = detailed || text[1] == SCULPTED.as_bytes()[1];
        let known = edited || text[1] == HEAD.as_bytes()[1];
        let length = match (detailed, edited) {
            (true, _) => LONGEST,
            (_, true) => EXTENDED,
            _ => LENGTH,
        };
        if text.len() != length {
            let later = !known && text.len() > 20 && text.len() < 128;
            return Err(if later {
                CodeError::Version
            } else {
                CodeError::Shape
            });
        }
        let mut values = [0_u8; LONGEST];
        for (to, &letter) in values.iter_mut().zip(text).skip(HEAD.len()) {
            *to = value(letter).ok_or(CodeError::Shape)?;
        }
        if !known {
            return Err(CodeError::Version);
        }
        let end = text.len() - 2;
        if check(&text[..end]) != u32::from(values[end]) << 6 | u32::from(values[end + 1]) {
            return Err(CodeError::Check);
        }
        let mut at = HEAD.len() * 6;
        let mut take = |count: usize| {
            (0..count).fold(0_u8, |v, _| {
                let bit = values[at / 6] >> (5 - at % 6) & 1;
                at += 1;
                v << 1 | bit
            })
        };
        let body = Body {
            height: take(4),
            build: take(4),
            shape: take(4),
            fine: [0; 3],
        };
        let skin = take(4);
        let mut parts = [Choice::default(); PARTS];
        for choice in &mut parts {
            choice.style = take(4);
            choice.pattern = Pattern::ALL[usize::from(take(3))];
            choice.dyes = std::array::from_fn(|_| Dye(take(6)));
        }
        debug_assert_eq!(parts.len(), Part::ALL.len());
        let face = take(2);
        let sculpt = if edited {
            Sculpt::of(std::array::from_fn(|_| take(3))).with_fine(get_fine(&parts))
        } else {
            Sculpt::default()
        };
        let look = Self {
            body,
            face,
            sculpt,
            detail: Detail::default(),
            skin,
            parts,
        };
        let look = if detailed {
            look.with_detail(&values[end - Detail::LENGTH..end])
        } else {
            look
        };
        Ok(look.sanitized())
    }
}
