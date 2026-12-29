//! A look as a short text for copying, pasting and sending:
//! An unchanged face keeps the 57 byte F1 code. F2 adds 14 three-bit
//! edits before the two check letters, fitting the same 64 byte wire limit.
//!
//! The letters are the base 64 set of web addresses. The first letter names
//! the format and the second its version. A new version may read old codes,
//! an old build refuses new ones. Data bits, first bit highest: height,
//! build, shape and skin (4 each), then for each part in the order of
//! [`Part::ALL`] the style (4), the pattern (3) and three colours (6 each), and at
//! the end the face (2), which was 0 before there was a choice.

use super::{Body, Choice, Dye, Look, PARTS, Part, Pattern, Sculpt};

const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
const HEAD: &str = "F1";
const SCULPTED: &str = "F2";
const DATA: usize = (16 + PARTS * 25 + 2) / 6;
/// Bytes in a code.
pub const LENGTH: usize = HEAD.len() + DATA + 2;

const EXTENDED: usize = LENGTH + 7;
const _: () = assert!(EXTENDED <= 64);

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

fn check(data: &[u8]) -> u32 {
    let sum = data.iter().fold(0x811c_9dc5_u32, |h, &b| {
        (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
    });
    (sum ^ (sum >> 12) ^ (sum >> 24)) & 0xfff
}

impl Look {
    pub fn code(&self) -> String {
        let look = self.sanitized();
        let edited = look.sculpt != Sculpt::default();
        let mut out = if edited { SCULPTED } else { HEAD }.to_owned();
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
            for step in look.sculpt.0 {
                put(step, 3);
            }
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
        let edited = text[1] == SCULPTED.as_bytes()[1];
        let known = edited || text[1] == HEAD.as_bytes()[1];
        if text.len() != if edited { EXTENDED } else { LENGTH } {
            let later = !known && text.len() > 20 && text.len() < 128;
            return Err(if later {
                CodeError::Version
            } else {
                CodeError::Shape
            });
        }
        let mut values = [0_u8; EXTENDED];
        for (value, letter) in values.iter_mut().zip(text).skip(HEAD.len()) {
            let at = LETTERS.iter().position(|l| l == letter);
            *value = at.ok_or(CodeError::Shape)? as u8;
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
            Sculpt(std::array::from_fn(|_| take(3)))
        } else {
            Sculpt::default()
        };
        let look = Self {
            body,
            face,
            sculpt,
            skin,
            parts,
        };
        Ok(look.sanitized())
    }
}
