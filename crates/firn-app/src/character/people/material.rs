//! What the pieces are made of. A piece names a [`Slot`]; the skier's table of
//! materials says what is in it. Changing a colour changes only the table.

use super::traits::Traits;
use crate::character::look::{Choice, Pattern};
use bytemuck::{Pod, Zeroable};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Slot {
    Skin,
    Eye,
    Hair,
    /// Shell of a helmet or cloth of a hat.
    Head,
    /// Brims, pads, pompoms, vents and linings.
    HeadTrim,
    Lens,
    Frame,
    Strap,
    Face,
    Jacket,
    Hood,
    /// Inside of the jacket, and the layer under it.
    Lining,
    Zip,
    Trousers,
    Gloves,
    /// Leather of the palm, the thumb and the fingertips.
    Palm,
    BootShell,
    BootCuff,
    Buckle,
    Pack,
    PackTrim,
    Scarf,
    SkiTop,
    SkiSide,
    SkiBase,
    Steel,
    Binding,
    PoleShaft,
    PoleGrip,
    Basket,
    /// Snow under the skier in the wardrobe.
    Plinth,
}

pub const SLOTS: usize = 31;

/// How the surface looks up close.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Weave {
    /// Paint, plastic and metal.
    #[default]
    Smooth,
    /// Woven shell cloth.
    Shell,
    /// Thin shiny cloth over down. Its puckers are for flat cloth: on a puffer that
    /// swells they look like fur.
    #[expect(dead_code, reason = "the shader still counts it")]
    Nylon,
    /// Ribs along the piece.
    Knit,
    /// Soft pile.
    Fleece,
    Leather,
    /// A face is drawn on it from the edges of its corners.
    Skin,
    /// Strands along the second cloth coordinate.
    Hair,
    /// Mirrored glass.
    Mirror,
    /// White, iris and pupil around the middle of its cloth.
    Eye,
}

/// One entry of the table as the graphics card reads it.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct Material {
    main: [f32; 3],
    gloss: f32,
    second: [f32; 3],
    metal: f32,
    trim: [f32; 3],
    pattern: f32,
    weave: f32,
    /// Depth of the small folds, m.
    folds: f32,
    /// Light that scatters off the pile at grazing angles.
    sheen: f32,
    /// Width of seams and zips, m.
    seam: f32,
    /// Lowest and highest point of the piece, size of its pattern, spare.
    span: [f32; 4],
}

impl Material {
    pub fn new(colours: [[f32; 3]; 3], weave: Weave) -> Self {
        let [main, second, trim] = colours;
        let (gloss, folds, sheen, seam) = match weave {
            Weave::Smooth => (0.38, 0., 0., 0.0012),
            Weave::Shell => (0.09, 0.0075, 0.06, 0.0016),
            Weave::Nylon => (0.12, 0.0065, 0.07, 0.0018),
            Weave::Knit => (0.02, 0.0035, 0.24, 0.),
            Weave::Fleece => (0.012, 0.005, 0.30, 0.0016),
            Weave::Leather => (0.16, 0.0045, 0.06, 0.0015),
            Weave::Skin => (0.16, 0., 0.025, 0.),
            Weave::Hair => (0.18, 0., 0.14, 0.),
            Weave::Mirror => (1., 0., 0., 0.),
            Weave::Eye => (0.8, 0., 0., 0.),
        };
        Self {
            main,
            gloss,
            second,
            metal: 0.,
            trim,
            pattern: 0.,
            weave: f32::from(weave as u8),
            folds,
            sheen,
            seam,
            span: [0., 1., 1., -1.],
        }
    }

    /// Fits the pattern to a piece that reaches from `low` to `high`: smaller
    /// on smaller things.
    pub fn fit(mut self, low: f32, high: f32) -> Self {
        let size = ((high - low) / 0.62).clamp(0.45, 1.);
        self.span = [low, high, size, self.span[3]];
        self
    }

    /// The same for a piece that lies flat: a fade runs along it, from `back`
    /// to `front`. The sign of the size tells the shader.
    pub fn fit_flat(&mut self, back: f32, front: f32) {
        self.span = [back, front, -0.65, self.span[3]];
    }

    /// The three colours of a choice, laid out in its pattern.
    pub fn of(choice: Choice, weave: Weave) -> Self {
        Self::new(choice.dyes.map(|d| d.linear()), weave).pattern(choice.pattern)
    }

    /// Black cloth is a dark grey, or nobody would see a fold in it.
    pub fn cloth(mut self) -> Self {
        for c in [&mut self.main, &mut self.second, &mut self.trim] {
            let light = c[0] * 0.3 + c[1] * 0.6 + c[2] * 0.1;
            let dark = (-light / 0.10).exp();
            *c = c.map(|v| v * (1. + 0.3 * dark) + 0.013 * dark);
        }
        self
    }

    /// One plain colour.
    pub fn plain(colour: [f32; 3], weave: Weave) -> Self {
        Self::new([colour; 3], weave)
    }

    pub fn pattern(mut self, pattern: Pattern) -> Self {
        self.pattern = f32::from(pattern as u8);
        self
    }
    /// A pattern as it is painted on a helmet, which has a dark rubber edge.
    pub fn hard(mut self, pattern: Pattern) -> Self {
        self.pattern = 8. + f32::from(pattern as u8);
        self
    }
    /// The second edge of the cloth is the distance to a line of the third
    /// colour, `half` as wide on each side.
    pub fn piping(mut self, half: f32) -> Self {
        self.span[3] = half;
        self
    }
    /// A drawing for a piece that lies flat, in place of piping.
    pub fn drawn(self, design: u8) -> Self {
        self.piping(f32::from(design))
    }
    /// How much a beard darkens skin, 0 to 1, in the third colour.
    pub fn stubble(mut self, much: f32) -> Self {
        self.pattern = much;
        self
    }
    pub fn gloss(mut self, gloss: f32) -> Self {
        self.gloss = gloss;
        self
    }
    /// What is drawn on a face: the brows, how thick, high and arched they are, mm, and
    /// lines of age. Skin has no pattern that would need the span. Freckles count below 0
    /// where a beard counts above.
    pub fn face(mut self, face: &Traits) -> Self {
        let [thick, high, arch] = face.brows;
        self.span = [thick * 0.001, high * 0.001, arch * 0.001, face.age];
        self.pattern = -face.freckles;
        self
    }
    pub fn metal(mut self, metal: f32) -> Self {
        self.metal = metal;
        self
    }
    pub fn folds(mut self, depth: f32) -> Self {
        self.folds = depth;
        self
    }
}

/// A darker or lighter shade of a colour.
pub fn shade(c: [f32; 3], by: f32) -> [f32; 3] {
    c.map(|v| (v * by).min(1.))
}

pub const RUBBER: [f32; 3] = [0.018, 0.019, 0.022];
pub const STEEL: [f32; 3] = [0.62, 0.65, 0.7];
