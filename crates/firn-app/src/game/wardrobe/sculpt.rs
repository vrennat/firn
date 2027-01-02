//! The order of controls on a page is independent of the order in a look code.
use super::Row;
use crate::character::{
    Bone,
    draw::Shown,
    look::{Body, Look, Sculpt},
    people::face_defaults,
    skeleton::Skeleton,
};
use glam::{DVec3, Vec3};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FacePage {
    Shape,
    Jaw,
    Brows,
    Eyes,
    Nose,
    Mouth,
    Skin,
}

impl FacePage {
    #[cfg(not(target_arch = "wasm32"))]
    pub const ALL: [Self; 7] = [
        Self::Shape,
        Self::Jaw,
        Self::Brows,
        Self::Eyes,
        Self::Nose,
        Self::Mouth,
        Self::Skin,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Shape => "Shape",
            Self::Jaw => "Jaw",
            Self::Brows => "Brows",
            Self::Eyes => "Eyes",
            Self::Nose => "Nose",
            Self::Mouth => "Mouth",
            Self::Skin => "Skin",
        }
    }

    pub fn rows(self) -> &'static [Row] {
        use Feature::*;
        use Row::{Face, Piece, Sculpt, Skin};
        match self {
            Self::Shape => &[
                Piece,
                Face,
                Sculpt(Balance),
                Sculpt(FaceLength),
                Sculpt(Cheeks),
                Sculpt(CheekFullness),
            ],
            Self::Jaw => &[
                Piece,
                Sculpt(Jaw),
                Sculpt(ChinWidth),
                Sculpt(Chin),
                Sculpt(JawEdge),
            ],
            Self::Brows => &[
                Piece,
                Sculpt(Brows),
                Sculpt(BrowArch),
                Sculpt(BrowThickness),
                Sculpt(BrowRidge),
            ],
            Self::Eyes => &[Piece, Sculpt(Spacing), Sculpt(Opening), Sculpt(Iris)],
            Self::Nose => &[
                Piece,
                Sculpt(Nose),
                Sculpt(Bridge),
                Sculpt(NoseLength),
                Sculpt(NoseTip),
            ],
            Self::Mouth => &[Piece, Sculpt(Mouth), Sculpt(Lips)],
            Self::Skin => &[Piece, Skin, Sculpt(Lines), Sculpt(Freckles)],
        }
    }
}

/// Indices in the shared Sculpt format.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Feature {
    Jaw = 0,
    Chin = 1,
    Cheeks = 2,
    Spacing = 3,
    Opening = 4,
    Brows = 5,
    Nose = 6,
    Bridge = 7,
    Mouth = 8,
    Lips = 9,
    Lines = 10,
    Freckles = 11,
    Iris = 12,
    Balance = 13,
    NoseLength = 14,
    NoseTip = 15,
    ChinWidth = 16,
    FaceLength = 17,
    CheekFullness = 18,
    JawEdge = 19,
    BrowRidge = 20,
    BrowThickness = 21,
    BrowArch = 22,
}

impl Feature {
    pub fn label(self) -> &'static str {
        match self {
            Self::Jaw => "Jaw width",
            Self::Chin => "Chin projection",
            Self::Cheeks => "Cheekbones",
            Self::Spacing => "Eye spacing",
            Self::Opening => "Eye opening",
            Self::Brows => "Brow height",
            Self::Nose => "Nose width",
            Self::Bridge => "Nose bridge",
            Self::Mouth => "Mouth width",
            Self::Lips => "Lip fullness",
            Self::Lines => "Age lines",
            Self::Freckles => "Freckles",
            Self::Iris => "Eye colour",
            Self::Balance => "Face balance",
            Self::NoseLength => "Nose length",
            Self::NoseTip => "Nose tip",
            Self::ChinWidth => "Chin width",
            Self::FaceLength => "Face length",
            Self::CheekFullness => "Cheek fullness",
            Self::JawEdge => "Jaw edge",
            Self::BrowRidge => "Brow ridge",
            Self::BrowThickness => "Brow thickness",
            Self::BrowArch => "Brow arch",
        }
    }

    pub fn bipolar(self) -> bool {
        !matches!(self, Self::Lines | Self::Freckles | Self::Iris)
    }

    pub fn last(self) -> usize {
        if self == Self::Iris {
            usize::from(Sculpt::STEPS - 1)
        } else {
            usize::from(2 * Sculpt::most(self as usize) as u8) + 1
        }
    }

    /// Where the middle of the rail is.
    pub fn centre(self) -> usize {
        self.last().div_ceil(2)
    }

    /// 0 is inherited, 1 the left end.
    pub fn value(self, look: &Look) -> usize {
        let i = self as usize;
        match look.sculpt.place(i) {
            None => 0,
            Some(_) if self == Self::Iris => look.sculpt.level(i).into(),
            Some(at) => 1 + usize::from(at.abs_diff(-Sculpt::most(i))),
        }
    }

    pub fn set(self, look: &mut Look, value: usize) {
        let (i, value) = (self as usize, value.min(self.last()) as u8);
        if value == 0 {
            look.sculpt.inherit(i);
        } else if self == Self::Iris {
            look.sculpt.set_level(i, value);
        } else {
            look.sculpt.set_place(i, value as i8 - 1 - Sculpt::most(i));
        }
    }

    /// An inherited value keeps its own position until the player edits it.
    /// Start from the preview, including the base face's lines and freckles.
    pub fn position(self, look: &Look) -> usize {
        let saved = self.value(look);
        if saved != 0 || self == Self::Iris {
            return saved;
        }
        let amount = match self {
            Self::Balance => face_defaults(look).0,
            Self::Lines => face_defaults(look).1,
            Self::Freckles => face_defaults(look).2,
            _ => return self.centre(),
        };
        // Balance goes past both of its original ends.
        let most = Sculpt::most(self as usize);
        let at = (2. * amount - 1.) * f32::from(Sculpt::END);
        1 + (at.round() as i8).clamp(-most, most).abs_diff(-most) as usize
    }

    #[cfg(test)]
    pub fn step(self, look: &Look, right: bool) -> usize {
        self.steps(look, right, false)
    }

    /// A held arrow goes by the steps of F2, which are twice as far apart.
    pub fn steps(self, look: &Look, right: bool, held: bool) -> usize {
        let start = self.position(look);
        let by = if held && self != Self::Iris { 2 } else { 1 };
        if right {
            (start + by).min(self.last())
        } else if start == 0 {
            self.last()
        } else {
            start.saturating_sub(by).max(1)
        }
    }
}

/// A tall skier, a small skier and a skier turned to the side all need the
/// same framing. Aim at the head in the last pose that was actually drawn.
#[derive(Default)]
pub(super) struct Portrait {
    bind: Option<(Body, Vec3)>,
    head: Option<(DVec3, DVec3)>,
    aim: Option<DVec3>,
}

impl Portrait {
    pub(super) fn observe(&mut self, shown: &Shown) {
        let body = shown.look.body;
        let bone = Bone::Head.idx();
        let bind = match self.bind {
            Some((old, p)) if old == body => p,
            _ => {
                let ski = firn_sim::ski::SkiShape::preset(shown.skis);
                let skeleton = Skeleton::fitted([ski.tail(), ski.tip()], body);
                let p = skeleton.bind[bone].p.as_vec3();
                self.bind = Some((body, p));
                p
            }
        };
        let posed = shown.pose.bones[bone];
        let joint = shown.pose.origin + posed.transform_point3(bind).as_dvec3();
        let forward = posed.transform_vector3(Vec3::Z).as_dvec3();
        self.head = Some((joint, forward));
    }

    pub(super) fn target(&self, place: DVec3, ahead: DVec3, size: f64, height: f64) -> DVec3 {
        let (joint, forward) = self.head.unwrap_or((place + DVec3::Y * 1.6 * size, -ahead));
        joint + (DVec3::Y * height + forward * 0.064) * size
    }

    pub(super) fn follow(&mut self, aim: DVec3, ease: f64) -> DVec3 {
        let at = self.aim.get_or_insert(aim);
        *at = at.lerp(aim, ease);
        *at
    }
}
