//! The parts of the body that hands and poles go round.
use firn_sim::snapshot::SkierMode;
use glam::DVec3;

use crate::character::{
    clear::Thick,
    reading::Frame,
    skeleton::{BONE_COUNT, Bone, RigidTransform},
    trunk::Trunk,
};

/// The grip and the shaft need different allowances. The skier
/// can hold a hand against the chest while the pole goes outside.
pub(super) struct Room {
    /// Lower and upper trunk, left and right thigh, for a hand.
    pub body: [Thick; 4],
    /// The same and both shins, for a pole.
    pub shaft: [Thick; 6],
    pub cuffs: [Thick; 2],
    pub ankles: [DVec3; 2],
    /// Size of this skier with clothes on.
    pub size: f64,
    obstacles: [Thick; 8],
    count: usize,
}

impl Room {
    pub fn new(f: &Frame, trunk: &Trunk, world: &[RigidTransform; BONE_COUNT]) -> Self {
        let (tune, skel) = (f.tune, f.skel);
        let bases = &trunk.bases;
        let [trunk, thigh] = (tune.flight.clear).map(|v| v * skel.scale);
        let at = |bone: Bone| world[bone.idx()].p;
        let body = [
            (Bone::Pelvis, Bone::Spine2, trunk),
            (Bone::Spine2, Bone::Neck, trunk),
            (Bone::ThighL, Bone::ShankL, thigh),
            (Bone::ThighR, Bone::ShankR, thigh),
        ]
        .map(|(from, to, thick)| Thick {
            from: at(from),
            to: at(to),
            thick,
        });
        let room = skel.scale * (1. + 0.2 * skel.girth);
        let mut shaft = [
            body[0],
            body[1],
            body[2],
            body[3],
            Thick {
                from: at(Bone::ShankL),
                to: at(Bone::BootL),
                thick: tune.thick.shin * room,
            },
            Thick {
                from: at(Bone::ShankR),
                to: at(Bone::BootR),
                thick: tune.thick.shin * room,
            },
        ];
        for trunk in &mut shaft[..2] {
            trunk.thick = tune.thick.trunk * room;
        }

        // In a spin the tucked legs sweep across the shaft faster than
        // the wrist can follow. Leave a little lead at the knee and cuff.
        for part in &mut shaft[2..] {
            part.thick += tune.thick.air * room * f.flight.aloft;
        }

        // Only visible, attached skis reach into the path of a swinging
        // pole. A released ski has its own path back to the binding.
        let mut obstacles = [shaft[0]; 8];
        let mut count = 0;
        if f.s.mode == SkierMode::Crashed {
            count = shaft.len();
            obstacles[..count].copy_from_slice(&shaft);
            for ski in bases.iter().flatten() {
                obstacles[count] = *ski;
                count += 1;
            }
        }

        let cuffs = [shaft[4], shaft[5]].map(|part| Thick {
            thick: part.thick + tune.thick.cuff * room,
            ..part
        });
        Self {
            body,
            shaft,
            cuffs,
            ankles: [at(Bone::BootL), at(Bone::BootR)],
            size: room,
            obstacles,
            count,
        }
    }

    /// What a loose pole can hit in a fall. Nothing at any other time.
    pub fn in_fall(&self) -> &[Thick] {
        &self.obstacles[..self.count]
    }
}
