//! The order of controls on a page is independent of the order in a look code.
use super::Row;
use crate::character::{
    Bone,
    draw::Shown,
    look::{Body, Sculpt},
    skeleton::Skeleton,
};
use glam::{DVec3, Vec3};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FacePage {
    Shape,
    Eyes,
    NoseLips,
    Skin,
}

impl FacePage {
    #[cfg(not(target_arch = "wasm32"))]
    pub const ALL: [Self; 4] = [Self::Shape, Self::Eyes, Self::NoseLips, Self::Skin];

    pub fn label(self) -> &'static str {
        match self {
            Self::Shape => "Shape",
            Self::Eyes => "Eyes",
            Self::NoseLips => "Nose & lips",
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
                Sculpt(Jaw),
                Sculpt(Chin),
                Sculpt(Cheeks),
            ],
            Self::Eyes => &[
                Piece,
                Sculpt(Spacing),
                Sculpt(Opening),
                Sculpt(Brows),
                Sculpt(Iris),
            ],
            Self::NoseLips => &[
                Piece,
                Sculpt(Nose),
                Sculpt(Bridge),
                Sculpt(Mouth),
                Sculpt(Lips),
            ],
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
        }
    }

    pub fn bipolar(self) -> bool {
        !matches!(self, Self::Lines | Self::Freckles | Self::Iris)
    }

    /// Inherited widths have no offset. Both directions start from the centre,
    /// without a jump to the narrowest setting on the first right press.
    pub fn step(self, current: usize, right: bool) -> usize {
        let last = usize::from(Sculpt::STEPS - 1);
        let start = if current == 0 && self.bipolar() {
            4
        } else {
            current
        };
        if right {
            (start + 1).min(last)
        } else if self == Self::Iris && current == 0 {
            last
        } else {
            start.saturating_sub(1).max(1)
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
