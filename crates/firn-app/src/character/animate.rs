//! Turns a [`Snapshot`] into the bones of the drawn skier, a frame at a time.
//!
//! [`Animator::animate`] is one frame and [`Animator::pose`] the body in it, from
//! the hips outwards. Every part of the body is a module with its own memory:
//!
//! | Module | Settles |
//! | --- | --- |
//! | `reading` | What the snapshot says about the way a skier stands |
//! | `motion`, `landing`, `tumble`, `cling` | Push and edges, landings, falls, snow on the clothes |
//! | `flight`, `slide`, `contact` | The stances in the air and on a rail, and ducking a branch |
//! | `hips`, `legs`, `back`, `head`, `arms` | One part each, in this order |
//! | `trunk`, `clear` | Room between the body, a tree, the snow and the skis |
//! | `cloth`, `hair`, `ski` | What hangs on the finished body |
//!
//! In each of them the name of a field says how long it lasts. `body` starts again
//! with another body and with another run, and `run` with another run only. A part
//! without such fields is replaced whole for a run.

use firn_sim::air::Air;
use firn_sim::crash::Ragdoll;
use firn_sim::grind::Rail;
use firn_sim::math::{G, smoothstep};
use firn_sim::ski::{SkiPreset, SkiShape};
use firn_sim::snapshot::{RagdollBone, SkierMode, Snapshot};
use glam::DVec3;

use crate::fall::normal;
use crate::mesh::SkinPose;

use super::CharacterTuning;
use super::arms::{Arms, Cues};
use super::back::Back;
use super::cling::{self, Cling};
use super::cloth::{Blown, Cloth};
use super::contact::Guard;
use super::draw::{Fitting, Shown};
use super::dusted::Dusted;
use super::flight::Flight;
use super::hair::{self, Hair};
use super::head::Head;
use super::hips::{Hips, Legroom};
use super::landing::{Landing, Shaken};
use super::legs::{self, Legs};
use super::look::{Look, Part};
use super::mood::Mood;
use super::motion::Motion;
use super::people;
use super::reading::{Frame, Reading};
use super::skeleton::{BONE_COUNT, Bone, RigidTransform, SKI_BONES, Skeleton};
use super::ski::{self, Skis};
use super::slide;
use super::trunk::{Dimensions, Trunk};
use super::tumble::Tumble;
use super::wet::Wet;

/// External frame context passed into [`Animator::update`].
pub struct AnimView<'a> {
    /// Optional explicit world-space look target; when `None`, the head looks
    /// about one second ahead along velocity.
    pub look_ahead: Option<DVec3>,
    /// Ground snow height query `(x, z) -> y` for pole plants and hand clearance.
    pub ground: &'a dyn Fn(f64, f64) -> f64,
    /// Frame delta time in seconds.
    pub dt: f64,
}

/// Diagnostic readout from the most recent `Animator::update` call.
#[cfg(test)]
#[derive(Clone, Copy, Debug, Default)]
pub struct AnimDiagnostics {
    pub ragdoll_weight: f64,
    pub pole_planted: [bool; 2],
    pub pole_tip_world: [DVec3; 2],
    pub snow_cling: f32,
    pub glance_yaw: f64,
    pub shakeoff_active: bool,
}

/// Stateful per-frame character animator.
#[derive(Clone, Debug)]
pub struct Animator {
    pub(crate) tuning: CharacterTuning,
    /// The wind of the run.
    pub air: Air,
    /// How far the view is from a camera on the skier, 0 to 1. The hands are then
    /// carried where it sees them.
    pub worn: f64,
    /// No time to think about a fall: in a race, to a song, or somebody else's skier,
    /// of whom too little is known.
    pub busy: bool,

    // The skier and what they wear. The requested look can be ahead of the drawn one.
    pub(crate) requested: Look,
    pub(crate) fitting: Fitting,
    requested_skis: SkiPreset,
    look: Look,
    skis: SkiPreset,
    skeleton: Skeleton,

    // The parts of the body. `begin` starts them again.
    initialized: bool,
    motion: Motion,
    landing: Landing,
    cling: Cling,
    dusted: Dusted,
    wet: Wet,
    /// Height of the lake where the skier is.
    lake: Option<f64>,
    flight: Flight,
    guard: Guard,
    hips: Hips,
    legs: Legs,
    back: Back,
    head: Head,
    arms: Arms,
    hair: Hair,
    skis_drawn: Skis,

    // These outlast a run.
    tumble: Tumble,
    mood: Mood,
    cloth: Cloth,
    /// Without a hill there is no tree to clear, and it starts again every frame.
    trunk: Trunk,
}

impl Animator {
    pub fn new(tuning: &CharacterTuning) -> Self {
        let skeleton = Self::fitted(&Look::default(), SkiPreset::AllMountain);
        // A run begins with the boots where its first frame has them.
        let legroom = Legroom::default();
        Self {
            tuning: *tuning,
            cloth: Cloth::new(&Look::default().drawn()),
            skeleton,
            look: Look::default(),
            requested: Look::default(),
            fitting: Fitting::default(),
            requested_skis: SkiPreset::AllMountain,
            air: Air::default(),
            worn: 0.,
            busy: true,
            skis: SkiPreset::AllMountain,
            initialized: false,
            motion: Motion::default(),
            landing: Landing::default(),
            tumble: Tumble::new(tuning),
            mood: Mood::default(),
            cling: Cling::default(),
            dusted: Dusted::default(),
            wet: Wet::default(),
            lake: None,
            skis_drawn: Skis::default(),
            hips: Hips::new(legroom),
            legs: Legs::default(),
            back: Back::default(),
            head: Head::default(),
            arms: Arms::new(tuning),
            guard: Guard::default(),
            trunk: Trunk::default(),
            hair: Hair::default(),
            flight: Flight::default(),
        }
    }

    /// How far a camera on the helmet turns with the head in a gesture, down and to the
    /// left, rad.
    pub fn nod(&self) -> [f64; 2] {
        let head = self.mood.gesture().head * self.tuning.mood.view * self.worn;
        [head.x, head.y]
    }

    pub fn skeleton(&self) -> &Skeleton {
        &self.skeleton
    }

    /// The look fitted to the pose can trail a pending wardrobe preview.
    pub fn has_poles(&self) -> bool {
        self.look.has_poles()
    }

    /// The trees the skier is working free of, through the turn away.
    pub(crate) fn nearby_trees(&self) -> [Option<firn_sim::terrain::Obstacle>; 2] {
        self.trunk.nearby()
    }

    /// Skis that the last snapshot stood on.
    pub fn skis(&self) -> SkiPreset {
        self.skis
    }

    pub(crate) fn shown(&self, pose: SkinPose, fade: f32, on_plinth: bool) -> Shown {
        Shown {
            pose,
            look: self.requested,
            skis: self.requested_skis,
            posed: super::people::Shape::new(&self.look, self.skis),
            fade,
            on_plinth,
        }
    }

    fn wear(&mut self, look: Look, skis: SkiPreset) {
        self.wear_fitted(look, skis, None);
    }

    fn wear_fitted(&mut self, look: Look, skis: SkiPreset, fitted: Option<&Self>) {
        let before = std::mem::replace(&mut self.look, look);
        let resized = before.body != look.body;
        let changed_poles = before.part(Part::Poles).style != look.part(Part::Poles).style;
        if changed_poles {
            self.arms.new_poles(&self.tuning);
        }
        if resized {
            self.initialized = false;
        }
        if resized || before.part(Part::Hair).style != look.part(Part::Hair).style {
            self.hair.cut();
        }
        let before_skis = self.skis;
        if resized || before_skis != skis {
            self.skis = skis;
            self.skis_drawn.new_body();
        }
        if resized || changed_poles || before_skis != skis {
            self.skeleton = Self::fitted(&look, skis);
        }
        let another = |&p: &Part| before.part(p).style != look.part(p).style;
        // Fit the skirt once, even if both body and jacket changed. A new
        // pair of gloves changes the sleeves but not what hangs in the wind.
        let cut = [Part::Jacket, Part::Trousers, Part::Pack];
        if resized || cut.iter().any(another) {
            if let Some(a) = fitted {
                self.cloth.clone_from(&a.cloth);
            } else {
                self.cloth.fit(&look.sanitized().drawn());
            }
        } else if another(&Part::Scarf) {
            self.cloth.tie(&look.sanitized().drawn());
        }
        if resized || people::HANGING.iter().any(another) {
            if let Some(a) = fitted {
                let budget = self.hair.budget;
                self.hair.clone_from(&a.hair);
                self.hair.budget = budget;
            } else {
                self.hair.fit(&self.skeleton, people::locks(&look).as_ref());
            }
        }
    }

    /// Leaves out what of the clothes is not seen from afar.
    pub fn stay_far(&mut self, far: bool) {
        self.cloth.stay_far(far);
    }

    /// Fit the recurring outfits once, while loading the first mountain.
    pub(crate) fn traffic_outfits() -> &'static [Self] {
        static OUTFITS: std::sync::OnceLock<Vec<Animator>> = std::sync::OnceLock::new();
        OUTFITS.get_or_init(|| {
            let plain = Self::new(&Default::default());
            super::look::presets()
                .iter()
                .map(|preset| {
                    let mut a = plain.clone();
                    a.requested = preset.look;
                    a.wear(preset.look, a.skis);
                    a.hair.budget = Some(24);
                    a
                })
                .collect()
        })
    }

    /// The renderer can still be making a new outfit for this slot. Use
    /// the matching body until the replacement mesh is ready.
    pub(crate) fn dress_in_traffic(&mut self, fitting: Fitting, skis: SkiPreset) {
        let (look, skis) = fitting.choose(self.requested, skis);
        if look != self.look {
            // Keep the turn, pole plants and other run history when the mesh arrives.
            let fitted = Self::traffic_outfits().iter().find(|a| a.look == look);
            self.wear_fitted(look, skis, fitted);
        }
        self.fitting = fitting;
    }

    pub(crate) fn settle_budget(&mut self) -> &mut usize {
        self.hair.budget.get_or_insert(0)
    }

    /// Gives the skier another body.
    #[cfg(test)]
    pub fn fit(&mut self, body: super::look::Body) {
        self.requested.body = body;
        self.wear(self.requested, self.skis);
    }

    /// The bones that the mesh is made on.
    fn fitted(look: &Look, skis: SkiPreset) -> Skeleton {
        let ski = SkiShape::preset(skis);
        let mut bones = Skeleton::fitted([ski.tail(), ski.tip()], look.body);
        bones.pole_len = people::pole_length(look.part(Part::Poles).style, bones.pole_len);
        bones
    }

    fn notice_skis(&mut self, snapshot: &Snapshot) {
        if let Some(preset) = snapshot.skis[0].preset {
            self.requested_skis = preset;
        }
        let (look, skis) = self.fitting.choose(self.requested, self.requested_skis);
        self.wear(look, skis);
    }

    #[cfg(test)]
    pub fn diagnostics(&self) -> AnimDiagnostics {
        AnimDiagnostics {
            ragdoll_weight: self.tumble.blend(),
            pole_planted: self.arms.planted().map(|tip| tip.is_some()),
            pole_tip_world: self.arms.planted().map(Option::unwrap_or_default),
            snow_cling: self.cling.loose as f32,
            glance_yaw: self.head.glance(),
            shakeoff_active: self.landing.shake.active,
        }
    }

    /// The skier on a run, including the terrain beside the boots.
    pub fn on_hill(
        &mut self,
        s: &Snapshot,
        hill: &dyn firn_sim::terrain::Terrain,
        dt: f64,
    ) -> SkinPose {
        if self.motion.restarted(s) {
            self.trunk = Trunk::default();
        }
        self.notice_skis(s);
        self.lake = hill.water(s.com.x, s.com.z).map(|w| w.level);
        self.trunk.prepare(s, hill, self.skis, dt.clamp(1e-4, 0.1));
        self.fitted_pose(
            s,
            &AnimView {
                ground: &|x, z| hill.height(x, z),
                look_ahead: None,
                dt,
            },
            hill.rails(),
        )
    }

    pub fn update(&mut self, snapshot: &Snapshot, view: &AnimView<'_>) -> SkinPose {
        self.trunk = Trunk::default();
        self.notice_skis(snapshot);
        self.fitted_pose(snapshot, view, &[])
    }

    fn fitted_pose(
        &mut self,
        snapshot: &Snapshot,
        view: &AnimView<'_>,
        rails: &[Rail],
    ) -> SkinPose {
        let scale = self.skeleton.scale;
        if scale == 1. {
            return self.animate(snapshot, view, rails);
        }
        // Another size of body keeps the angles of its joints: the hips move
        // up or down over the boots, which stay where the simulation has them.
        let mut own = snapshot.clone();
        let boots = (own.boots[0].p + own.boots[1].p) * 0.5;
        // When lying down, scale about the snow under the body. Scaling
        // about raised boots instead would bury a tall skier's shoulders.
        let mut support = boots;
        if own.mode == SkierMode::Crashed && own.rise < Ragdoll::ON_FEET[1] {
            let on_feet = Ragdoll::ON_FEET;
            let n = normal(view.ground, own.pelvis.p);
            let low = [
                RagdollBone::Pelvis,
                RagdollBone::Chest,
                RagdollBone::HandL,
                RagdollBone::HandR,
            ]
            .map(|b| (own.ragdoll[b as usize].p - boots).dot(n))
            .into_iter()
            .fold(0., f64::min);
            support += n * low * (1. - smoothstep(on_feet[0], on_feet[1], own.rise));
        }
        let up = (own.pelvis.p - support) * (scale - 1.);
        own.pelvis.p += up;
        own.upper.p += up + (own.upper.p - snapshot.pelvis.p) * (scale - 1.);
        self.animate(&own, view, rails)
    }

    fn animate(&mut self, snapshot: &Snapshot, view: &AnimView<'_>, rails: &[Rail]) -> SkinPose {
        let dt = view.dt.clamp(1e-4, 0.1);
        let legroom = Legroom::new(&self.skeleton, snapshot);
        let first = self.begin(snapshot, legroom, dt);
        self.guard.step(snapshot, dt);
        let last = self.motion.step(snapshot, &self.tuning, dt);
        self.landing
            .step(snapshot, &last, &self.tuning, view.ground, dt);
        self.tumble.step(snapshot, &self.tuning, dt);
        (self.mood).step(snapshot, &self.tuning.mood, self.busy, dt);
        self.cling.step(snapshot, &self.tuning, view.ground, dt);

        // From here on the legs may hang a little beside where they are.
        let carried = self.fly(snapshot, view.ground, rails, dt);
        let source = snapshot;
        let snapshot = carried.as_ref().unwrap_or(snapshot);

        let mut world = [RigidTransform::IDENTITY; BONE_COUNT];
        self.pose(snapshot, view, rails, dt, legroom, first, &mut world);
        slide::beside(snapshot, rails, &mut world);
        let cloth = (self.cloth).step(&self.skeleton, &mut world, snapshot, &self.air, view.ground);
        let wind = self.cloth.over_head();
        self.hair
            .step(&self.skeleton, &world, snapshot, wind, view.ground, dt);
        let on = ski::Fitted {
            skis: self.skis,
            same: self.requested_skis == self.skis,
        };
        let skel = &self.skeleton;
        (self.skis_drawn).follow(snapshot, skel, on, &mut self.trunk, &mut world, dt);
        let edges = self.motion.edges();
        (self.skis_drawn).settle_splay(source, skel, on, edges, view.ground, &mut world, dt);
        let supply = cling::supply(source, &self.tuning);
        (self.dusted).step(source, &self.tuning, skel, &world, view.ground, supply, dt);
        let deep = (self.lake)
            .map(|level| [Bone::Pelvis, Bone::Spine3].map(|b| level - world[b.idx()].p.y));
        if let (Some(level), Some(deep)) = (self.lake, deep) {
            self.dusted.wash(&world, level, dt);
            self.cling.wash(deep, dt);
        }
        let fallen = source.mode == SkierMode::Crashed;
        self.wet.step(deep, fallen, dt);
        self.skin(snapshot, &world, cloth)
    }

    /// Resets the parts that another body or another run begins with, and says
    /// whether one does. What lasts through either is a matter of each part.
    fn begin(&mut self, s: &Snapshot, legroom: Legroom, dt: f64) -> bool {
        let restarted = self.motion.restarted(s);
        if self.motion.mode() == SkierMode::Crashed && s.mode != SkierMode::Crashed {
            self.tumble.leave(s, restarted);
        }
        let new_body = !std::mem::replace(&mut self.initialized, true);
        if new_body {
            self.tumble.rag = s.ragdoll;
        }
        if restarted {
            self.motion.new_run(s, &self.tuning);
            self.landing = Landing::default();
            self.mood.new_run();
            self.cling = Cling::default();
            self.dusted = Dusted::default();
            self.wet.new_run();
            self.flight = Flight::default();
            self.guard = Guard::default();
            self.hips.new_run(legroom);
            self.legs = Legs::default();
            self.back = Back::default();
            self.head = Head::default();
            self.arms = Arms::new(&self.tuning);
            self.hair.cut();
            self.skis_drawn = Skis::default();
        } else if new_body {
            self.motion.new_body(s, &self.tuning);
            self.guard = Guard::default();
            self.hips.new_body(legroom);
            self.legs.new_body();
            self.back.new_body();
            self.arms.new_body();
            self.skis_drawn.new_body();
        } else {
            self.motion.breathe(s, &self.tuning, dt);
        }
        restarted || new_body
    }

    /// Goes on with the flight and gives back the snapshot with the legs where they
    /// hang in it.
    fn fly(
        &mut self,
        s: &Snapshot,
        ground: &dyn Fn(f64, f64) -> f64,
        rails: &[Rail],
        dt: f64,
    ) -> Option<Snapshot> {
        let tune = &self.tuning.flight;
        // Gravity and the wind bend the path. Right after the lip its push is
        // still in the smoothed acceleration.
        let free = smoothstep(0.15, 0.40, self.flight.time);
        let pull = (DVec3::NEG_Y * G).lerp(self.motion.push(), free);
        self.flight.step(tune, s, pull, ground, dt);
        let mut carried = self.flight.carry(tune, &self.skeleton, s);
        if let Some(drawn) = &mut carried
            && !rails.is_empty()
            // Keep the hand and boot together through the release of a grab.
            && ![-1., 1.].into_iter().any(|sign| self.flight.holds(tune, sign).is_some())
        {
            slide::clear_tubes(s, drawn, rails);
        }
        carried
    }

    /// Poses the body from the hips outwards. Each step takes what the ones before
    /// it have settled, and none of them reaches into the memory of another.
    fn pose(
        &mut self,
        s: &Snapshot,
        view: &AnimView<'_>,
        rails: &[Rail],
        dt: f64,
        legroom: Legroom,
        first: bool,
        world: &mut [RigidTransform; BONE_COUNT],
    ) {
        let f = &Frame {
            s,
            tune: &self.tuning,
            skel: &self.skeleton,
            look: &self.look,
            flight: &self.flight,
            ground: view.ground,
            rails,
            look_ahead: view.look_ahead,
            worn: self.worn,
            equipped: self.look.has_poles(),
            dt,
        };
        let now = &Reading::new(f, &self.motion, &self.tumble);
        let (tumble, pack) = (&self.tumble, self.cloth.pack);

        let stand = self.hips.stand(f, now, legroom, &self.landing, first);
        let feet = self.legs.feet(f, &self.trunk, self.skis);
        let seat = (self.hips).fit(f, now, &stand, feet, tumble, &self.trunk, pack);
        world[Bone::Pelvis.idx()] = seat.pelvis;
        let edges = self.motion.edges();
        (self.legs).bend(f, now, &seat, edges, tumble, &mut self.trunk, world);
        legs::clear(f, now, self.skis, world);

        let (offset, looking) = (&stand.offset, self.head.looking());
        let turned = &(self.back).bend(f, now, &seat, offset, &self.guard, tumble, looking, world);
        let gesture = self.mood.gesture();
        // One thing at a time.
        let shaken = if self.mood.playing() {
            Shaken::default()
        } else {
            self.landing.shake.now(&self.tuning)
        };
        let edge_rate = self.motion.edge_rate();
        (self.head).look(
            f,
            now,
            &seat,
            offset,
            turned,
            &shaken,
            gesture.head,
            edge_rate,
            tumble,
            world,
        );

        // With the head and feet fitted, turn through the gap and then
        // let the hands reach from the new shoulder positions.
        let size = Dimensions {
            scale: self.skeleton.scale,
            pack,
        };
        (self.trunk).settle(s, world, self.skis, size, view.ground, dt);

        let cues = Cues {
            turned,
            offset,
            guard: &self.guard,
            rag: &tumble.rag,
            hips: seat.pelvis.q,
            glance: self.head.glance(),
            shaken: shaken.hands,
            gesture: &gesture.hands,
            landing: self.landing.chest(),
            push: self.motion.push(),
            edge_rate,
        };
        let shortfall = (self.arms).swing(f, now, &cues, self.skis, &mut self.trunk, world);
        self.flight.reaches(shortfall, dt);
    }

    /// The pose relative to its origin, which keeps the `f32` matrices free of jitter.
    fn skin(&self, s: &Snapshot, world: &[RigidTransform; BONE_COUNT], cloth: Blown) -> SkinPose {
        let origin = if s.pelvis.p.is_finite() {
            s.pelvis.p + self.trunk.slide
        } else {
            DVec3::ZERO
        };
        let mut bones = Vec::with_capacity(hair::END);
        bones.extend(Bone::ALL.map(|b| self.skeleton.skin_matrix(b, world[b.idx()], origin)));
        bones.extend(self.hair.places(s.com, origin));
        let [away, here] = Ragdoll::SKI_RETURN;
        let fetching = smoothstep(0., away, s.rise) * (1. - smoothstep(here, here + 0.07, s.rise));
        SkinPose {
            origin,
            bones,
            retrieving: s
                .skis
                .each_ref()
                .map(|ski| if ski.attached { 0. } else { fetching as f32 }),
            packed_snow: self.cling.packed as f32,
            contact_snow: self.cling.contact,
            limb_snow: self.dusted.coat,
            wet: self.wet.shown(),
            snow_cling: self.cling.loose as f32,
            high_spray: self.cling.high as f32,
            cloth,
        }
    }

    /// Where every part of a skier in `pose` is: lines along the body and the skis,
    /// from bone to bone. In poses that skiers take, no part of the mesh is farther
    /// than [`THICK`] from one of them.
    pub fn parts(&self, pose: &SkinPose) -> impl Iterator<Item = (Bone, [DVec3; 2])> {
        let at = move |bone: Bone, up: f64| {
            let p = self.skeleton.bind[bone.idx()].p + DVec3::Y * up;
            let m = pose.bones.get(bone.idx()).copied().unwrap_or_default();
            pose.origin + m.transform_point3(p.as_vec3()).as_dvec3()
        };
        let along = move |bone: Bone| {
            let from = match bone.parent() {
                Some(parent) => parent,
                // The skis hang on nothing, but their pieces on each other.
                None => (0..2)
                    .flat_map(|side| (1..SKI_BONES).map(move |j| (side, j)))
                    .find(|&(side, j)| Bone::ski_bone(side, j) == bone)
                    .map_or(bone, |(side, j)| Bone::ski_bone(side, j - 1)),
            };
            (bone, [at(from, 0.), at(bone, 0.)])
        };
        let end = move |(bone, up)| (bone, [at(bone, 0.), at(bone, up)]);
        let ends = [(Bone::Head, 0.2), (Bone::PoleL, -1.2), (Bone::PoleR, -1.2)];
        (Bone::ALL.into_iter().map(along)).chain(ends.into_iter().map(end))
    }
}

/// See [`Animator::parts`], m.
pub const THICK: f64 = 0.35;

#[test]
fn a_delayed_traffic_outfit_preserves_motion_and_the_shared_budget() {
    let looks = Animator::traffic_outfits();
    let mut a = looks[3].clone();
    let s = Snapshot {
        tick: 80,
        velocity: DVec3::Z * 13.,
        ..Snapshot::default()
    };
    a.motion.step(&s, &a.tuning, 0.008);
    let momentum = a.motion.push();
    assert!(momentum.length_squared() > 0.);
    *a.settle_budget() = 7;
    a.requested = looks[8].look;
    a.dress_in_traffic(Fitting::default(), SkiPreset::AllMountain);
    assert_eq!(a.look, a.requested);
    assert_eq!(*a.settle_budget(), 7);
    assert_eq!(a.motion.push(), momentum);
}
