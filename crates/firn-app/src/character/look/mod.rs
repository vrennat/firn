//! What a skier looks like, as data: a body, a skin tone, and for each part a
//! style, a pattern and up to three colours. The presence of poles also
//! travels with player input so the simulation can reproduce a run.
//!
//! A new helmet or jacket is a new entry in the style list of its part (see
//! `character::people`). Lists only ever grow at the end, because a [`code`] and
//! other players' machines name styles and colours by their place in them.

mod code;
mod dyes;
mod presets;

pub(super) use dyes::linear;
pub use dyes::{DYES, Dye, SKIN_TONES};
pub use presets::presets;

use serde::{Deserialize, Serialize};

/// Everything a skier wears or carries, in the order of the wardrobe and of
/// the text code.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[repr(usize)]
pub enum Part {
    Hair,
    Headwear,
    Eyewear,
    Face,
    Jacket,
    Trousers,
    Gloves,
    Boots,
    Pack,
    Scarf,
    Skis,
    Poles,
}

pub const PARTS: usize = 12;

/// The faces, each as a man and as a woman.
pub const FACES: [&str; 4] = ["Even", "Broad", "Long", "Round"];

impl Part {
    pub const ALL: [Self; PARTS] = [
        Self::Hair,
        Self::Headwear,
        Self::Eyewear,
        Self::Face,
        Self::Jacket,
        Self::Trousers,
        Self::Gloves,
        Self::Boots,
        Self::Pack,
        Self::Scarf,
        Self::Skis,
        Self::Poles,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Hair => "Hair",
            Self::Headwear => "Headwear",
            Self::Eyewear => "Eyewear",
            Self::Face => "Face",
            Self::Jacket => "Jacket",
            Self::Trousers => "Trousers",
            Self::Gloves => "Gloves",
            Self::Boots => "Boots",
            Self::Pack => "Backpack",
            Self::Scarf => "Scarf",
            Self::Skis => "Skis",
            Self::Poles => "Poles",
        }
    }

    /// What each colour of the part is for.
    pub fn dyes(self) -> &'static [&'static str] {
        match self {
            Self::Hair => &["Colour", "Ends"],
            Self::Headwear => &["Main", "Second", "Trim"],
            Self::Eyewear => &["Lens", "Frame", "Strap"],
            Self::Face => &["Main", "Second"],
            Self::Boots => &["Shell", "Cuff", "Buckles"],
            Self::Skis => &["Base", "Design", "Edge"],
            Self::Poles => &["Shaft", "Grip", "Basket"],
            _ => &["Main", "Second", "Trim"],
        }
    }

    pub fn patterns(self) -> &'static [Pattern] {
        match self {
            Self::Hair
            | Self::Eyewear
            | Self::Face
            | Self::Gloves
            | Self::Boots
            | Self::Pack
            | Self::Poles => &[Pattern::Plain],
            Self::Headwear => &[Pattern::Plain, Pattern::Blocks, Pattern::Stripes],
            Self::Trousers => &[Pattern::Plain, Pattern::Blocks],
            Self::Jacket => &[
                Pattern::Plain,
                Pattern::Blocks,
                Pattern::Fade,
                Pattern::Plaid,
            ],
            Self::Scarf => &[
                Pattern::Plain,
                Pattern::Stripes,
                Pattern::Plaid,
                Pattern::Flakes,
            ],
            Self::Skis => &[
                Pattern::Plain,
                Pattern::Blocks,
                Pattern::Stripes,
                Pattern::Fade,
                Pattern::Peaks,
            ],
        }
    }

    /// The styles, in code order.
    pub fn styles(self) -> &'static [super::people::Style] {
        super::people::styles(self)
    }
}

/// How the colours of a part are laid out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum Pattern {
    #[default]
    Plain,
    Blocks,
    Stripes,
    Camo,
    Fade,
    Plaid,
    Peaks,
    Flakes,
}

impl Pattern {
    pub const ALL: [Self; 8] = [
        Self::Plain,
        Self::Blocks,
        Self::Stripes,
        Self::Camo,
        Self::Fade,
        Self::Plaid,
        Self::Peaks,
        Self::Flakes,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Plain => "Plain",
            Self::Blocks => "Blocks",
            Self::Stripes => "Stripes",
            Self::Camo => "Camo",
            Self::Fade => "Fade",
            Self::Plaid => "Plaid",
            Self::Peaks => "Peaks",
            Self::Flakes => "Flakes",
        }
    }
}

/// One part as chosen: a place in the list of styles, a pattern and colours.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Choice {
    pub style: u8,
    pub pattern: Pattern,
    pub dyes: [Dye; 3],
}

/// Build of the skier. Each value has [`Body::STEPS`] steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Body {
    pub height: u8,
    /// From slight to heavy.
    pub build: u8,
    /// From broad hips to broad shoulders.
    pub shape: u8,
}

impl Default for Body {
    fn default() -> Self {
        Self {
            height: 8,
            build: 7,
            shape: 8,
        }
    }
}

impl Body {
    pub const STEPS: u8 = 16;

    /// Standing height without boots, m. The simulated skier is 1.80 m.
    pub fn metres(self) -> f32 {
        1.8 * self.scale()
    }

    /// Size against the simulated skier.
    pub fn scale(self) -> f32 {
        1. + (f32::from(self.height.min(Self::STEPS - 1)) - 8.) * 0.0195
    }

    /// Girth from -1 (slight) to 1 (heavy).
    pub fn girth(self) -> f32 {
        (f32::from(self.build.min(Self::STEPS - 1)) - 7.) / 8.
    }

    /// From -1 (hips) to 1 (shoulders).
    pub fn frame(self) -> f32 {
        (f32::from(self.shape.min(Self::STEPS - 1)) - 8.) / 8.
    }
}

/// Optional fine edits to the underlying face. The order is part of the
/// share format: jaw, chin, cheeks, eye spacing, eye opening, brows, nose
/// width, bridge, mouth, lips, age, freckles, iris and facial balance.
/// A zero in any slot keeps that feature exactly as it came from the preset.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Sculpt(pub [u8; 14]);

impl Sculpt {
    pub const STEPS: u8 = 8;

    /// Bipolar controls use the seven edited steps around a neutral midpoint.
    pub fn offset(self, i: usize) -> f32 {
        match self.0[i] {
            0 => 0.,
            n => (f32::from(n.min(Self::STEPS - 1)) - 4.) / 3.,
        }
    }
}

/// A complete skier.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "Text", into = "Text")]
pub struct Look {
    pub body: Body,
    /// One of [`FACES`], counted from the one that goes with the skin tone. So skiers
    /// from before there was a choice differ too.
    pub face: u8,
    pub sculpt: Sculpt,
    /// Place in [`SKIN_TONES`].
    pub skin: u8,
    pub parts: [Choice; PARTS],
}

impl Default for Look {
    fn default() -> Self {
        presets()[0].look
    }
}

impl Look {
    /// Which of the faces is drawn.
    pub fn features(&self) -> usize {
        usize::from(self.face + self.skin) % FACES.len()
    }

    pub fn set_features(&mut self, to: usize) {
        let first = usize::from(self.skin) % FACES.len();
        self.face = ((to + FACES.len() - first) % FACES.len()) as u8;
    }

    pub fn has_poles(&self) -> bool {
        self.part(Part::Poles).style != super::people::NO_POLES
    }

    pub fn part(&self, part: Part) -> Choice {
        self.parts[part as usize]
    }

    pub fn part_mut(&mut self, part: Part) -> &mut Choice {
        &mut self.parts[part as usize]
    }

    /// Brings every number into its range, so that a look from a newer build
    /// or a stranger can always be drawn.
    pub fn sanitized(mut self) -> Self {
        let last = Body::STEPS - 1;
        self.body.height = self.body.height.min(last);
        self.body.build = self.body.build.min(last);
        self.body.shape = self.body.shape.min(last);
        self.skin = self.skin.min(SKIN_TONES.len() as u8 - 1);
        self.face %= FACES.len() as u8;
        for step in &mut self.sculpt.0 {
            *step = (*step).min(Sculpt::STEPS - 1);
        }
        for part in Part::ALL {
            let choice = self.part_mut(part);
            if usize::from(choice.style) >= part.styles().len() {
                choice.style = 0;
            }
            if !part.patterns().contains(&choice.pattern) {
                choice.pattern = Pattern::Plain;
            }
            for (i, dye) in choice.dyes.iter_mut().enumerate() {
                if usize::from(dye.0) >= DYES.len() || i >= part.dyes().len() {
                    *dye = Dye(0);
                }
            }
        }
        self
    }

    /// The same look with every style replaced by the one that it is drawn as.
    pub fn drawn(mut self) -> Self {
        for part in Part::ALL {
            let choice = self.part_mut(part);
            choice.style = part.styles()[usize::from(choice.style)].like;
        }
        self
    }

    fn rolls(seed: u64) -> impl FnMut(usize) -> u8 {
        let mut state = seed ^ 0x9e37_79b9_7f4a_7c15;
        move |n: usize| {
            state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = state;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            ((z ^ (z >> 31)) % n as u64) as u8
        }
    }

    /// Try a different starting shape and softer variations of its features.
    /// Leave facial balance, skin tone, hair, build and the whole kit alone.
    pub fn random_face(mut self, seed: u64) -> Self {
        let mut roll = Self::rolls(seed);
        let next = self.features() + 1 + usize::from(roll(FACES.len() - 1));
        self.set_features(next % FACES.len());
        // Two small rolls favour the middle and avoid the exaggerated ends.
        for step in &mut self.sculpt.0[..10] {
            *step = match 2 + roll(3) + roll(3) {
                4 => 0, // inherit this landmark from the new base
                n => n,
            };
        }
        self.sculpt.0[10] = roll(5);
        self.sculpt.0[11] = roll(5);
        self.sculpt.0[12] = roll(usize::from(Sculpt::STEPS));
        self
    }

    /// A skier put together at random, with clothes that go together: the
    /// colours of all parts come from one small set.
    pub fn random(seed: u64) -> Self {
        let mut roll = Self::rolls(seed);
        // Choose the cut independently of the colourway. A hat, hair,
        // goggles and neckwear stay together, as do a jacket and its bib.
        // This keeps the wardrobe's fit decisions when a new kit is rolled.
        let choices = presets();
        let mut pick = || choices[usize::from(roll(choices.len()))].look;
        let mut out = pick();
        let layers = pick();
        let head = pick();
        for part in [Part::Jacket, Part::Trousers, Part::Pack] {
            out.part_mut(part).style = layers.part(part).style;
        }
        for part in [
            Part::Headwear,
            Part::Eyewear,
            Part::Face,
            Part::Hair,
            Part::Scarf,
        ] {
            out.part_mut(part).style = head.part(part).style;
        }
        // Keep one set of accents, including small details like baskets
        // and buckles. Put the strongest graphics on the topsheets.
        for part in [Part::Gloves, Part::Boots, Part::Skis, Part::Poles] {
            out.part_mut(part).style = roll(part.styles().len());
        }
        let topsheet = [
            Pattern::Plain,
            Pattern::Plain,
            Pattern::Peaks,
            Pattern::Fade,
            Pattern::Blocks,
            Pattern::Stripes,
        ];
        out.part_mut(Part::Skis).pattern = topsheet[usize::from(roll(topsheet.len()))];
        if roll(3) == 0 {
            out.part_mut(Part::Jacket).dyes.swap(0, 1);
        }
        let hair = Dye(56 + roll(8));
        out.part_mut(Part::Hair).dyes = [hair; 3];
        // Facial hair uses the hair colour of the wearer.
        if matches!(out.part(Part::Face).style, 1 | 4) {
            out.part_mut(Part::Face).dyes = [hair; 3];
        }
        out.skin = roll(SKIN_TONES.len());
        out.face = roll(FACES.len());
        out.body = Body {
            height: 3 + roll(10),
            build: 2 + roll(11),
            shape: 3 + roll(10),
        };
        out.sanitized()
    }
}

/// A look as people read and write it: names in place of numbers. Names that
/// this build does not know fall back to the first entry.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
struct Text {
    body: Body,
    features: u8,
    sculpt: Sculpt,
    skin: u8,
    hair: Named,
    headwear: Named,
    eyewear: Named,
    face: Named,
    jacket: Named,
    trousers: Named,
    gloves: Named,
    boots: Named,
    backpack: Named,
    scarf: Named,
    skis: Named,
    poles: Named,
}

/// `(style, pattern, colours)`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Named(String, String, Vec<String>);

impl Default for Text {
    fn default() -> Self {
        // Parts missing from an old or damaged file come from the first preset.
        presets::first().into()
    }
}

impl Text {
    fn named(&self) -> [&Named; PARTS] {
        [
            &self.hair,
            &self.headwear,
            &self.eyewear,
            &self.face,
            &self.jacket,
            &self.trousers,
            &self.gloves,
            &self.boots,
            &self.backpack,
            &self.scarf,
            &self.skis,
            &self.poles,
        ]
    }
}

fn place(name: &str, names: impl Iterator<Item = &'static str>) -> usize {
    let mut names = names;
    names.position(|n| n == name).unwrap_or(0)
}

impl From<Text> for Look {
    fn from(text: Text) -> Self {
        let mut parts = [Choice::default(); PARTS];
        for ((part, named), choice) in Part::ALL.iter().zip(text.named()).zip(&mut parts) {
            choice.style = place(&named.0, part.styles().iter().map(|s| s.name)) as u8;
            choice.pattern = Pattern::ALL[place(&named.1, Pattern::ALL.iter().map(|p| p.label()))];
            for (dye, name) in choice.dyes.iter_mut().zip(&named.2) {
                *dye = Dye(place(name, DYES.iter().map(|d| d.0)) as u8);
            }
        }
        Self {
            body: text.body,
            face: text.features,
            sculpt: text.sculpt,
            skin: text.skin,
            parts,
        }
        .sanitized()
    }
}

impl From<Look> for Text {
    fn from(look: Look) -> Self {
        let look = look.sanitized();
        let named = |part: Part| {
            let c = look.part(part);
            Named(
                part.styles()[usize::from(c.style)].name.into(),
                c.pattern.label().into(),
                (c.dyes.iter().take(part.dyes().len()))
                    .map(|d| d.name().into())
                    .collect(),
            )
        };
        Self {
            body: look.body,
            features: look.face,
            sculpt: look.sculpt,
            skin: look.skin,
            hair: named(Part::Hair),
            headwear: named(Part::Headwear),
            eyewear: named(Part::Eyewear),
            face: named(Part::Face),
            jacket: named(Part::Jacket),
            trousers: named(Part::Trousers),
            gloves: named(Part::Gloves),
            boots: named(Part::Boots),
            backpack: named(Part::Pack),
            scarf: named(Part::Scarf),
            skis: named(Part::Skis),
            poles: named(Part::Poles),
        }
    }
}

#[cfg(test)]
mod tests;
