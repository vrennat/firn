//! What a look says beyond the steps of F1 and F2: steps in between, steps past the
//! ends, further landmarks and the kind of person. Without it every look is a close
//! match of itself that any build can read, and that is what goes out online.
use super::{Look, code};

/// What belongs to neither the body nor the face.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Detail {
    /// 0 is a human. A build that does not know a kind draws a human and keeps the number.
    pub kind: u8,
    /// For builds to come. Kept as it was read.
    spare: u16,
}

impl Detail {
    /// Letters in a code.
    pub const LENGTH: usize = 33;

    pub(super) fn sanitized(self) -> Self {
        Self {
            kind: self.kind & 31,
            spare: self.spare & 0xfff,
        }
    }
}

impl Look {
    /// The same person on the steps that every build knows.
    pub fn close_match(mut self) -> Self {
        self.detail = Detail::default();
        self.body = self.body.coarse();
        self.sculpt = self.sculpt.coarse();
        self
    }

    /// Whether F1 and F2 cannot say all of it.
    pub fn has_detail(self) -> bool {
        self.close_match() != self
    }

    /// Everything that a close match leaves out, for a look in its range.
    pub(super) fn detail_letters(&self) -> String {
        let signed = |x: i8| ((x as u8 & 31).into(), 5);
        let (between, more) = self.sculpt.detail();
        let fields = std::iter::once((u32::from(self.detail.kind), 5))
            .chain(between.into_iter().map(signed))
            .chain(self.body.fine.into_iter().map(signed))
            .chain(more.into_iter().map(|x| (x.into(), 6)))
            .chain(std::iter::once((u32::from(self.detail.spare), 12)));
        let (mut bits, mut held) = (0_u32, 0);
        let mut out = String::with_capacity(Detail::LENGTH);
        for (value, count) in fields {
            bits = bits << count | value;
            held += count;
            while held >= 6 {
                held -= 6;
                out.push(char::from(code::LETTERS[(bits >> held & 63) as usize]));
            }
            bits &= (1 << held) - 1;
        }
        debug_assert!(held == 0 && out.len() == Detail::LENGTH);
        out
    }

    /// Adds the values of [`Detail::LENGTH`] letters to a close match.
    pub(super) fn with_detail(mut self, values: &[u8]) -> Self {
        let mut at = 0;
        let mut take = |count: usize| {
            (0..count).fold(0_u16, |v, _| {
                let bit = values[at / 6] >> (5 - at % 6) & 1;
                at += 1;
                v << 1 | u16::from(bit)
            })
        };
        let signed = |x: u16| ((x as u8) << 3) as i8 >> 3;
        self.detail.kind = take(5) as u8;
        let between = std::array::from_fn(|_| signed(take(5)));
        self.body.fine = std::array::from_fn(|_| signed(take(5)));
        let more = std::array::from_fn(|_| take(6) as u8);
        self.sculpt = self.sculpt.with_detail(between, more);
        self.detail.spare = take(12);
        self
    }

    pub(super) fn with_detail_letters(self, text: &str) -> Self {
        let values: Option<Vec<u8>> = text.bytes().map(code::value).collect();
        match values {
            Some(values) if values.len() == Detail::LENGTH => self.with_detail(&values),
            _ => self,
        }
    }
}
