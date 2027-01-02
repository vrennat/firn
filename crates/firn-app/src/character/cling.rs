//! Snow on the clothes: what a fall packs on, what spray leaves there, and how
//! both come off again.
use firn_sim::math::{G, smoothstep};
use firn_sim::snapshot::{RagdollBone, SimEvent, SkierMode, Snapshot};
use firn_sim::snow::SurfaceKind;
use glam::{DVec3, Vec4};

use super::CharacterTuning;
use super::dusted::soaked;
use crate::fall::normal;

/// All of it belongs to one run.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Cling {
    /// The loose top layer, never less than what is packed.
    pub loose: f64,
    /// Spray that got as high as the jacket.
    pub high: f64,
    pub packed: f64,
    /// Patches on the four sides of the hips and of the chest.
    pub contact: [Vec4; 2],
}

/// What a fall pushes into the clothes in one frame.
#[derive(Clone, Copy, Debug, Default)]
struct Pressed {
    snow: f64,
    patches: [Vec4; 2],
}

const ZONES: [RagdollBone; 2] = [RagdollBone::Pelvis, RagdollBone::Chest];

/// A roll can load opposite faces in succession. Keep them separate
/// in body space so the first patch stays put during recovery.
fn faces(v: DVec3) -> Vec4 {
    let v = v.as_vec3();
    Vec4::new(v.x, -v.x, v.z, -v.z).max(Vec4::ZERO)
}

impl Pressed {
    fn hits(s: &Snapshot, tune: &CharacterTuning) -> Self {
        let tune = tune.cling;
        let zones = ZONES.map(|b| s.ragdoll[b as usize]);
        let mut to = Self::default();
        for ev in &s.events {
            match ev {
                SimEvent::Crash { .. } => to.snow += tune.crash,
                SimEvent::BodyImpact { speed, position } => {
                    let amount = (speed / tune.blow[0]).clamp(tune.blow[1], tune.blow[2]);
                    to.snow += amount;
                    for (coat, pose) in to.patches.iter_mut().zip(zones) {
                        let hit = pose.q.conjugate() * (*position - pose.p);
                        let near = 1. - smoothstep(tune.near[0], tune.near[1], hit.length());
                        *coat += faces(hit.normalize_or_zero()) * (amount * near) as f32;
                    }
                }
                _ => {}
            }
        }
        to
    }

    /// A body sliding over the snow takes some of it along.
    fn slide(
        &mut self,
        s: &Snapshot,
        tune: &CharacterTuning,
        ground: &dyn Fn(f64, f64) -> f64,
        dt: f64,
    ) {
        let tune = tune.cling;
        let slide = tune.slide[0] * s.velocity.length().min(tune.slide[1]) * dt;
        self.snow += slide;
        if slide > 0. {
            let zones = ZONES.map(|b| s.ragdoll[b as usize]);
            for (coat, pose) in self.patches.iter_mut().zip(zones) {
                // A ski can strike long before the torso. Only rub
                // snow onto a region within reach of the slope.
                let p = pose.p;
                let n = normal(ground, p);
                let gap = (p.y - ground(p.x, p.z)) * n.y;
                let touch = 1. - smoothstep(tune.touch[0], tune.touch[1], gap);
                *coat += faces(pose.q.conjugate() * -n) * (slide * touch) as f32;
            }
        }
    }
}

impl Cling {
    pub fn step(
        &mut self,
        s: &Snapshot,
        tune: &CharacterTuning,
        ground: &dyn Fn(f64, f64) -> f64,
        dt: f64,
    ) {
        let previous = self.packed;
        // Spray hits the cuffs first. Only a tumble can renew the packed
        // layer on the jacket. Measure each in simulation time, even offscreen.
        let mut pressed = Pressed::hits(s, tune);
        if s.mode != SkierMode::Crashed {
            self.ride(s, tune, dt);
        } else if s.rise < 0.3 {
            pressed.slide(s, tune, ground, dt);
            // At rest the same slow thaw continues as when standing still.
            let thaw = dt * tune.cling.thaw / tune.snow_cling_fade_secs.max(1.);
            self.packed = (self.packed - thaw).max(0.);
            self.loose = (self.loose - thaw).max(0.);
        } else {
            // Shifting weight dislodges a little of the loose top layer.
            // Standing up never clears the clothes.
            let keep = (-tune.cling.rise * dt).exp();
            self.loose *= keep;
            self.packed *= keep;
        }
        if previous > self.packed {
            let wear = (previous - self.packed) as f32;
            for coat in &mut self.contact {
                *coat = (*coat - Vec4::splat(wear)).max(Vec4::ZERO);
            }
        }
        if pressed.snow > 0. {
            self.pack(pressed, s, tune);
        }
        self.loose = self.loose.max(self.packed);
        self.high = self.high.min(self.loose);
    }

    /// The body at hips and chest is `deep` m under water.
    pub fn wash(&mut self, deep: [f64; 2], dt: f64) {
        let keep = deep.map(|deep| soaked(deep, dt));
        for (coat, keep) in self.contact.iter_mut().zip(keep) {
            *coat *= keep as f32;
        }
        // Boots, skis and gloves have no measure of their own. They are in the water
        // when the hips are.
        self.loose *= keep[0];
        self.packed *= keep[0];
        self.high *= keep[0];
    }

    /// Wind and spray on the way down.
    fn ride(&mut self, s: &Snapshot, tuning: &CharacterTuning, dt: f64) {
        let tune = tuning.cling;
        let speed = s.velocity.length();
        // Packed patches survive the push-off. Air and motion work them
        // loose more quickly on a fast descent than at a standstill.
        let wear = tune.thaw + tune.wear[0] * (speed / tune.wear[1]).min(tune.wear[2]);
        let fade = dt * wear / tuning.snow_cling_fade_secs.max(1.);
        self.packed = (self.packed - fade).max(0.);
        let [l, r] = &s.skis;
        let sink = 0.5 * (l.sinkage + r.sinkage);
        let spray = 0.5 * (l.spray_rate + r.spray_rate);
        let powder = s.mode == SkierMode::Skiing
            && (l.surface == SurfaceKind::Powder || r.surface == SurfaceKind::Powder)
            && (sink > tune.powder[0] || spray > tune.powder[1]);
        let intensity = ((sink - tune.sink[0]) / tune.sink[1]).clamp(0., 1.)
            + (spray / tune.spray[0]).clamp(0., tune.spray[1]);
        let target = if powder {
            tune.coat[0] + tune.coat[1] * intensity.min(1.)
        } else {
            0.
        };
        self.loose += (target - self.loose).clamp(-fade, tune.gather * intensity * dt);

        // Sinking into powder coats the boots even at walking pace. Only
        // spray with enough lift to clear the knees reaches the jacket.
        let high = if powder { high_spray(s, tuning) } else { 0. };
        self.high += (high - self.high).clamp(-fade, tune.gather * high * dt);
        // Body heat melts loose snow on the jacket even as fresh
        // spray lands. At the default thaw this halves the dusting
        // in about two seconds. Packed patches and boots wear slower.
        self.high *= (-tune.thaw * dt).exp();
    }

    /// The skis retain the snow at the start of the fall. Limit both
    /// pickup and supply so repeated impacts cannot pack a full coat
    /// on ice. A harder patch must not strip a previous powder coat.
    fn pack(&mut self, pressed: Pressed, s: &Snapshot, tune: &CharacterTuning) {
        let available = supply(s, tune);
        let added = (pressed.snow * available).min((available - self.packed).max(0.));
        self.packed += added;
        self.loose = (self.loose + added).min(1.);
        for (coat, amount) in self.contact.iter_mut().zip(pressed.patches) {
            let limit = Vec4::splat(available as f32);
            *coat += (amount * limit).min((limit - *coat).max(Vec4::ZERO));
        }
    }
}

/// How much snow there is to pick up where the skis are, 0 to 1.
pub(super) fn supply(s: &Snapshot, tune: &CharacterTuning) -> f64 {
    let [powder, wet, groomed, crust, ice] = tune.cling.supply;
    let on = |surface| match surface {
        SurfaceKind::Powder | SurfaceKind::Hoar => powder,
        SurfaceKind::Wet => wet,
        SurfaceKind::Groomed | SurfaceKind::WindPack => groomed,
        SurfaceKind::Crust => crust,
        SurfaceKind::Ice => ice,
        SurfaceKind::Rock => 0.,
    };
    let [l, r] = &s.skis;
    0.5 * (on(l.surface) + on(r.surface))
}

/// How much of the spray gets up to the jacket, 0 to 1. Estimates its rise
/// with the ski's launch law in soft snow.
fn high_spray(s: &Snapshot, tune: &CharacterTuning) -> f64 {
    let mut high = 0_f64;
    for ski in &s.skis {
        if ski.surface != SurfaceKind::Powder || ski.spray_rate <= 0. {
            continue;
        }
        let lift = firn_sim::ski::launch(
            DVec3::Z,
            DVec3::X,
            DVec3::Y,
            s.velocity.dot(ski.pose.forward()),
            ski.slip_speed,
            (2.5 * ski.edge_angle).clamp(-1., 1.),
            100.,
        )
        .y;
        let reach = smoothstep(0.18, 0.95, lift * lift / (2. * G));
        high = high.max(reach * (ski.spray_rate / tune.cling.spray[0]).min(1.));
    }
    high
}
