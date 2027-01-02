//! Clothes in the wind. What hangs loose, the skirt of the jacket, the hood and a
//! scarf, are points with weight that hang from the body and swing by themselves.
//! What is sewn tight, sleeves, trouser legs and the back of the jacket, ripples in
//! the vertex shader (`cloth.wgsl`), which gets the wind over each part from here.
//!
//! There is one wind for all of it: the air of the run less the way that very part
//! of the body moves, so that the far arm of a spinning skier feels more of it.
//!
//! Points are kept from the centre of mass, in world axes. A skier who is put down
//! elsewhere takes the clothes along at rest, and only a change of speed swings them.

mod ribbon;

use super::look::{Look, Part};
use super::people;
use super::skeleton::{BONE_COUNT, Bone, RigidTransform, Skeleton};
use bytemuck::{Pod, Zeroable};
use firn_sim::air::Air;
use firn_sim::snapshot::{SimEvent, SkierMode, Snapshot};
use glam::{DQuat, DVec3, Quat, Vec3, Vec4};
use ribbon::{Cut, FRONT, Gale, Ribbon, TAIL};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::f32::consts::TAU;
use std::sync::LazyLock;

/// Points around the skirt of a jacket, from the front to the left.
pub const COLUMNS: usize = 16;
/// Rings of them that swing. One more above holds still.
pub const ROWS: usize = 3;
const POINTS: usize = COLUMNS * ROWS;
/// Bones with a wind of their own: the body and its limbs.
const PARTS: usize = Bone::BootR as usize + 1;

/// The motion of cloth goes on in steps of this length whatever the frame rate, s.
const STEP: f64 = 1. / 240.;
/// A longer gap between two pictures is a cut, s.
const CUT: f64 = 0.25;
/// Steps in which cloth finds its place after a cut.
const SETTLE: usize = 90;
/// Half the density of the air at height, kg/m³, against the weight of a shell with
/// all that is sewn to it, kg/m².
const PUSH: f32 = 0.5 / 1.6;
const GRAVITY: f32 = 9.81;
/// How far the wind presses the skirt in, m. Trousers lie close under it.
const PRESS: f32 = 0.002;

/// How one kind of cloth moves. What the numbers mean is in `data/cloth.ron`.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
struct Fabric {
    loose: f32,
    weight: f32,
    stiff: f32,
    flutter: f32,
}

#[derive(Debug, Deserialize)]
struct Fabrics {
    jackets: BTreeMap<String, Fabric>,
    trousers: BTreeMap<String, Fabric>,
    hood: Fabric,
    scarf: Fabric,
}

static FABRICS: LazyLock<Fabrics> = LazyLock::new(|| {
    ron::from_str(include_str!("../../../../data/cloth.ron")).expect("data/cloth.ron is valid")
});

/// What moves the clothes on the graphics card. Directions are in the frame of the
/// hips, so that whoever turns the pose turns them as well.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct Blown {
    /// The wind that meets each part of the body, m/s.
    wind: [Vec4; PARTS],
    /// How far the skirt hangs from where the hips and thighs hold it, m.
    skirt: [[Vec4; COLUMNS]; ROWS],
    /// Back, left and right sleeves, left and right trousers. Two broad folds
    /// and a quick, narrow one for each. See `folds`.
    folds: [[Vec4; 3]; 5],
    /// How far air fills jacket and trousers, m. Bend of left and right knee, 0 to 1.
    fill: Vec4,
    /// The loose ends of a scarf or the front of a bandana. See `ribbon.rs`.
    ribbon: ribbon::Shown,
    /// The second component still drives the hair in `skier.wgsl`. The third is 1 if the
    /// ribbon is the front of a bandana.
    passed: Vec4,
    /// Top and lower edge of the skirt on the 1.80 m skier, size of the body
    /// against that one, and whether a pack lies on the jacket. A size of 0 leaves
    /// all cloth as the bones hold it.
    span: Vec4,
    /// The body as plain shapes that keep light off each other: places and how thick it
    /// is there, m, as if the hips had not moved. Chest, seat and head, one spare, then
    /// shoulder, elbow and wrist of both arms, hip, knee and ankle of both legs.
    limbs: [Vec4; 16],
}

/// Points that swing: where they are and how fast, from the centre of mass.
#[derive(Clone, Copy, Debug)]
struct Swing<const N: usize> {
    at: [Vec3; N],
    speed: [Vec3; N],
    /// How far they were from where the body holds them after each of the last two
    /// steps. Pictures fall between steps and show a mix of these.
    off: [[Vec3; N]; 2],
}

impl<const N: usize> Swing<N> {
    fn still(at: [Vec3; N]) -> Self {
        Self {
            at,
            speed: [Vec3::ZERO; N],
            off: [[Vec3::ZERO; N]; 2],
        }
    }

    fn keep(&mut self, home: impl Fn(usize) -> Vec3) {
        self.off = [self.off[1], std::array::from_fn(|i| self.at[i] - home(i))];
    }

    /// `t` from the last step but one to the last.
    fn shown(&self, i: usize, t: f32) -> Vec3 {
        self.off[0][i].lerp(self.off[1][i], t)
    }
}

/// How the body holds the clothes at one moment, from the centre of mass.
#[derive(Clone, Copy, Debug)]
struct Body {
    /// The still ring above the skirt, then the skirt as the body holds it.
    rings: [[Vec3; COLUMNS]; ROWS + 1],
    out: [[Vec3; COLUMNS]; ROWS],
    hips: Vec3,
    neck: Vec3,
    head: Vec3,
    /// Where a scarf and a hood are sewn on, and the way they lie at rest.
    scarf: [Vec3; SCARF],
    /// The chain down the front of a bandana.
    front: [Vec3; SCARF],
    shoulders: [Vec3; 2],
    back: Vec3,
    chest: Quat,
    size: f32,
    hood: [Vec3; 2],
    /// Lower and upper end of a pack.
    pack: [Vec3; 2],
    parts: [Vec3; PARTS],
}

/// Points of a scarf: the knot, and the end of each of its bones.
const SCARF: usize = 5;
const SCARF_BONES: [Bone; SCARF - 1] = [Bone::Scarf0, Bone::Scarf1, Bone::Scarf2, Bone::Scarf3];

/// The clothes of one skier.
#[derive(Clone, Debug)]
pub(super) struct Cloth {
    /// Jacket and trousers.
    fabrics: [Fabric; 2],
    /// The rings of the skirt from the top down. `None` if tucked into a bib.
    skirt: Option<[[people::Held; COLUMNS]; ROWS + 1]>,
    /// Top and lower edge of it on the 1.80 m skier.
    span: [f32; 2],
    has_scarf: bool,
    has_bandana: bool,
    scarf_clearance: [f32; SCARF - 1],
    scarf_exit: f32,
    pub(super) pack: bool,
    /// So far off that nobody sees the skirt swing or a sleeve ripple.
    far: bool,
    last: Option<Last>,
    ring: Swing<POINTS>,
    scarf: Swing<SCARF>,
    hood: Swing<2>,
    ribbon: Ribbon,
    /// How many eddies have passed the skirt, hood and scarf.
    eddies: f64,
    hair: f64,
    flow: [Vec3; PARTS],
    /// How much of the air that meets the skier is wind and not their own speed, 0 to
    /// 1. A storm is rough, still air is not, however fast one skis through it.
    rough: f32,
}

impl Body {
    /// The same body from an origin that lies `by` further on.
    fn seen_from(mut self, by: Vec3) -> Self {
        let rings = self.rings.iter_mut().flatten();
        let trunk = [&mut self.hips, &mut self.neck, &mut self.head];
        let more = (self.scarf.iter_mut())
            .chain(&mut self.front)
            .chain(&mut self.shoulders)
            .chain(&mut self.hood)
            .chain(&mut self.pack)
            .chain(&mut self.parts);
        rings.chain(trunk).chain(more).for_each(|p| *p -= by);
        self
    }

    fn upper_sleeves(&self) -> [[Vec3; 2]; 2] {
        let [left, right] = self.shoulders;
        [
            [left, self.parts[Bone::UpperArmL.idx()]],
            [right, self.parts[Bone::UpperArmR.idx()]],
        ]
    }
}

/// The moment before.
#[derive(Clone, Copy, Debug)]
struct Last {
    time: f64,
    com: DVec3,
    velocity: DVec3,
    wind: Vec3,
    body: Body,
}

impl Cloth {
    pub fn new(look: &Look) -> Self {
        let name = |part: Part| part.styles()[usize::from(look.part(part).style)].name;
        let of =
            |all: &BTreeMap<String, Fabric>, part| *all.get(name(part)).unwrap_or(&all["Shell"]);
        let (skirt, span) = people::skirt(look).unzip();
        let size = look.body.scale();
        // Upper sleeve radius, with the same girth and extra loft as the coat.
        let sleeve = 0.071 * (1. + 0.17 * look.body.girth())
            + people::sleeve_room(look.part(Part::Jacket).style) as f32
            + 0.006;
        Self {
            fabrics: [
                of(&FABRICS.jackets, Part::Jacket),
                of(&FABRICS.trousers, Part::Trousers),
            ],
            span: span.unwrap_or([1., 0.99]),
            skirt,
            has_scarf: wears(look, "Long"),
            has_bandana: wears(look, "Bandana"),
            // The two tails widen as they leave the knot.
            scarf_clearance: [0.034, 0.055, 0.067, 0.067].map(|tail| (sleeve + tail) * size),
            // The first link leaves the collar before the tails widen.
            scarf_exit: 0.055 * size,
            pack: people::has_pack(look),
            far: false,
            last: None,
            ring: Swing::still([Vec3::ZERO; POINTS]),
            scarf: Swing::still([Vec3::ZERO; SCARF]),
            hood: Swing::still([Vec3::ZERO; 2]),
            ribbon: Ribbon::new(cut(look)),
            eddies: 0.,
            hair: 0.,
            flow: [Vec3::ZERO; PARTS],
            rough: 0.,
        }
    }

    /// Puts other clothes on, at rest. The skier is as far off as before.
    pub fn fit(&mut self, look: &Look) {
        let far = self.far;
        *self = Self {
            far,
            ..Self::new(look)
        };
    }

    /// The same with another scarf only: what else hangs is measured already.
    pub fn tie(&mut self, look: &Look) {
        self.has_scarf = wears(look, "Long");
        self.has_bandana = wears(look, "Bandana");
        self.last = None;
    }

    /// The wind over the head, m/s, for the hair.
    pub fn over_head(&self) -> DVec3 {
        self.flow[Bone::Head.idx()].as_dvec3()
    }

    /// Leaves out what is not seen from afar. Coming near, the cloth hangs in the
    /// wind at once.
    pub fn stay_far(&mut self, far: bool) {
        if self.far && !far {
            self.last = None;
        }
        self.far = far;
    }

    fn body(&self, skel: &Skeleton, world: &[RigidTransform; BONE_COUNT], com: DVec3) -> Body {
        let place = |p: DVec3| (p - com).as_vec3();
        // From the bind pose to now.
        let skin = |bone: usize| {
            let m = world[bone].compose(skel.inv_bind_rigid[bone]);
            (m.q.as_quat(), place(m.p))
        };
        let mut rings = [[Vec3::ZERO; COLUMNS]; ROWS + 1];
        let mut out = [[Vec3::ZERO; COLUMNS]; ROWS];
        let holds = [Bone::Pelvis, Bone::Spine1, Bone::ThighL, Bone::ThighR];
        let holds = holds.map(|b| (b.idx(), skin(b.idx())));
        for (r, ring) in self.skirt.iter().flatten().enumerate() {
            for (c, held) in ring.iter().enumerate() {
                let mut way = Vec3::ZERO;
                for (bone, share) in held.hold.shares() {
                    // Only these four reach so low.
                    let Some((_, (q, p))) = holds.iter().find(|h| h.0 == bone) else {
                        continue;
                    };
                    rings[r][c] += (*q * held.p + *p) * share;
                    way += *q * held.out * share;
                }
                if r > 0 {
                    out[r - 1][c] = way.normalize_or(Vec3::Y);
                }
            }
        }
        let chest = world[Bone::Spine3.idx()];
        let at = |bone: Bone| chest.point(skel.local_offset(Bone::Spine3, bone));
        let tail = SCARF_BONES.map(at);
        let end = tail[3] + (tail[3] - tail[2]);
        let hood = at(Bone::Hood);
        let pack = at(Bone::Pack);
        let mut parts: [Vec3; PARTS] = std::array::from_fn(|i| place(world[i].p));
        // Of limbs the middle.
        for (bone, next) in [
            (Bone::UpperArmL, Bone::ForearmL),
            (Bone::ForearmL, Bone::HandL),
            (Bone::UpperArmR, Bone::ForearmR),
            (Bone::ForearmR, Bone::HandR),
            (Bone::ThighL, Bone::ShankL),
            (Bone::ShankL, Bone::BootL),
            (Bone::ThighR, Bone::ShankR),
            (Bone::ShankR, Bone::BootR),
        ] {
            parts[bone.idx()] = (parts[bone.idx()] + parts[next.idx()]) * 0.5;
        }
        Body {
            rings,
            out,
            hips: place(world[Bone::Pelvis.idx()].p),
            neck: place(world[Bone::Neck.idx()].p),
            head: place(world[Bone::Head.idx()].point(DVec3::Y * 0.09)),
            scarf: [tail[0], tail[1], tail[2], tail[3], end].map(place),
            front: {
                let (q, p) = skin(Bone::Spine3.idx());
                let foot = Vec3::Y * 0.14;
                ribbon::front().map(|at| q * ((at - foot) * skel.scale as f32 + foot) + p)
            },
            shoulders: [Bone::UpperArmL, Bone::UpperArmR].map(|arm| place(world[arm.idx()].p)),
            back: (chest.q * DVec3::NEG_Z).as_vec3(),
            chest: chest.q.as_quat(),
            size: skel.scale as f32,
            hood: [
                hood,
                hood + chest.q * DVec3::new(0., -0.08, -0.08) * skel.scale,
            ]
            .map(place),
            pack: [-0.11, 0.09].map(|y| place(pack + chest.q * DVec3::Y * y)),
            parts,
        }
    }

    /// Moves the clothes on to the moment of `s`, hangs the bones of scarf and hood
    /// on them and tells the shader about the rest.
    pub fn step(
        &mut self,
        skel: &Skeleton,
        world: &mut [RigidTransform; BONE_COUNT],
        s: &Snapshot,
        air: &Air,
        ground: &dyn Fn(f64, f64) -> f64,
    ) -> Blown {
        let body = self.body(skel, world, s.com);
        let wind = air.at(s.com, s.time).as_vec3();
        let now = Last {
            time: s.time,
            com: s.com,
            velocity: s.velocity,
            wind,
            body,
        };
        let restarted = s.events.contains(&SimEvent::Restart);
        let mut before = self.last;
        if let Some(last) = &mut before {
            // When a fallen skier is up again, the centre of mass is from then on that of
            // the skiing body, up to 9 cm from the one before. The body itself has not
            // moved, and neither do its clothes.
            let went = (s.velocity + last.velocity) * (0.5 * (s.time - last.time));
            let slip = (s.com - last.com - went).as_vec3();
            if slip.length() < 0.6 {
                last.body = last.body.seen_from(slip);
                let points = self.ring.at.iter_mut().chain(&mut self.scarf.at);
                points.chain(&mut self.hood.at).for_each(|p| *p -= slip);
                self.ribbon.seen_from(slip);
            }
        }
        let rough = wind.length() / (wind - s.velocity.as_vec3()).length().max(1.);
        let rough = rough.min(1.);
        let before = before.filter(|last| {
            !restarted && (0. ..CUT).contains(&(s.time - last.time))
                // The body itself is somewhere else, as when a run starts at a pin.
                && (last.body.neck - body.neck).length() < 0.6
        });
        // Lying in the snow, nothing hangs through it.
        let floor = |p: Vec3| {
            let at = s.com + p.as_dvec3();
            (ground(at.x, at.z) - s.com.y) as f32 + 0.012
        };
        let low = s.mode == SkierMode::Crashed || s.rise > 0.;
        let floors = Floors {
            ring: std::array::from_fn(|i| {
                if low && self.skirt.is_some() {
                    floor(body.rings[ROWS][i])
                } else {
                    f32::MIN
                }
            }),
            scarf: if low && self.has_scarf {
                self.scarf.at.map(floor)
            } else {
                [f32::MIN; SCARF]
            },
        };
        match before {
            Some(last) if s.time > last.time => {
                let gone = s.time - last.time;
                // Steps begin at whole multiples of their length, so that they are
                // the same ones at any frame rate.
                let from = (last.time / STEP).floor();
                let steps = ((s.time / STEP).floor() - from) as usize;
                let jolt = (s.velocity - last.velocity).as_vec3() / gone as f32;
                let jolt = jolt.clamp_length_max(400.);
                for k in 1..=steps {
                    let t = ((from + k as f64) * STEP - last.time) / gone;
                    self.swing(&last, &now, t as f32, gone as f32, jolt, &floors);
                }
                let share = 1. - (-gone as f32 / 0.05).exp();
                for (i, flow) in self.flow.iter_mut().enumerate() {
                    let moved = (body.parts[i] - last.body.parts[i]) / gone as f32;
                    let to = wind - s.velocity.as_vec3() - moved.clamp_length_max(20.);
                    *flow += (to - *flow) * share;
                }
                self.rough += (rough - self.rough) * share;
            }
            Some(_) => {}
            None => {
                self.ring = Swing::still(std::array::from_fn(|i| {
                    body.rings[1 + i / COLUMNS][i % COLUMNS]
                }));
                self.scarf = Swing::still(body.scarf);
                self.hood = Swing::still(body.hood);
                let cut = if self.has_bandana { &FRONT } else { &TAIL };
                self.ribbon = Ribbon::new(cut);
                self.flow = [wind - s.velocity.as_vec3(); PARTS];
                self.rough = rough;
                // From the time alone, so that a moment of a replay always looks the same.
                self.hair = s.time * f64::from(self.fabrics[1].flutter) * 0.5;
                self.eddies = s.time * 9.;
                for _ in 0..SETTLE {
                    self.swing(&now, &now, 1., 1., Vec3::ZERO, &floors);
                }
            }
        }
        self.last = Some(now);
        let t = (s.time / STEP).fract() as f32;
        self.hang(skel, world, &body, s.com, t);
        let mut blown = self.blown(
            world[Bone::Pelvis.idx()].q.as_quat(),
            skel.scale as f32,
            t,
            s.time,
        );
        blown.limbs = limbs(skel, world);
        if !self.far {
            blown.fill.z = bend(&blown.limbs[10..13]);
            blown.fill.w = bend(&blown.limbs[13..16]);
        }
        blown
    }

    /// One step of [`STEP`] at the share `t` of the way from one moment to the next,
    /// which is `gone` later. `jolt` is how the body speeds up, m/s².
    fn swing(&mut self, a: &Last, b: &Last, t: f32, gone: f32, jolt: Vec3, floors: &Floors) {
        const H: f32 = STEP as f32;
        let mix = |a: Vec3, b: Vec3| a + (b - a) * t;
        // What the body feels: the wind, and the pull of the ground less its own way.
        let flow = mix(a.wind - a.velocity.as_vec3(), b.wind - b.velocity.as_vec3());
        let pull = Vec3::NEG_Y * GRAVITY - jolt;
        let speed = flow.length();
        let way = flow / speed.max(0.1);
        self.hair += f64::from(self.fabrics[1].flutter * speed / (speed + 9.) * H);
        self.eddies += f64::from(speed * H) / 1.1;
        let [hips, neck] = [mix(a.body.hips, b.body.hips), mix(a.body.neck, b.body.neck)];
        let up = (neck - hips).normalize_or(Vec3::Y);

        if self.skirt.is_some() && !self.far && self.fabrics[0].loose > 0. {
            let fabric = self.fabrics[0];
            // Air that comes from below fills the jacket.
            let rising = way.dot(up);
            let inside = -0.42 + 0.9 * rising.max(0.) + 0.3 * rising.min(0.);
            // The cut has the pull of the ground on a standing skier in it.
            let pull = pull + up * GRAVITY;
            let eddies = self.eddies * f64::from(fabric.flutter / 8.);
            let held = |r: usize, c: usize| mix(a.body.rings[r][c], b.body.rings[r][c]);
            for r in 0..ROWS {
                // Hardly any under the belt, most at the hem.
                let share = ((r + 1) as f32 / ROWS as f32).powf(1.5);
                // One or two long waves run round the hem, not a flag at each place.
                let time = eddies - f64::from(r as f32 * 0.35);
                let lanes: [f32; 5] = std::array::from_fn(|k| eddy(time, 5 * k as i32));
                for c in 0..COLUMNS {
                    let (side, front) = (c as f32 / COLUMNS as f32 * TAU).sin_cos();
                    // The sides draw the outline of the skier and hang from the hips: there
                    // the cloth goes along with what blows in front and behind.
                    let freed = 1. - 0.62 * smooth((side.abs() - 0.45) / 0.45);
                    let loose = fabric.loose * share * freed;
                    let i = r * COLUMNS + c;
                    let home = held(r + 1, c);
                    let out = b.body.out[r][c];
                    let carried = (b.body.rings[r + 1][c] - a.body.rings[r + 1][c]) / gone;
                    let v = self.ring.speed[i];
                    let wind = flow - v;
                    let blows = wind.length();
                    let facing = -out.dot(wind) / blows.max(0.1);
                    let shake = 0.5 * lanes[0]
                        + 0.9 * (lanes[1] * side + lanes[2] * front)
                        + 0.7
                            * (lanes[3] * 2. * side * front
                                + lanes[4] * (front * front - side * side));
                    // Little of it where the wind holds the cloth against the body.
                    let shake = 1. + (1.1 + 1.2 * self.rough) * shake * (1. - facing.max(0.));
                    let press = inside - outside(facing);
                    // Swelling that a gale cannot tear off.
                    let push = PUSH / fabric.weight * blows * blows / (1. + blows / 14.) * freed;
                    let off = self.ring.at[i] - home;
                    let taut = 1. + 3. * (off.length() / loose).powi(2);
                    let back = fabric.stiff * fabric.stiff;
                    let mut force = out * (push * press * shake) + pull;
                    force += (wind - out * out.dot(wind)) * (0.012 * blows / fabric.weight);
                    force -= off * (back * taut);
                    force -= (v - carried) * (2. * 0.24 * fabric.stiff * taut.sqrt());
                    let v = v + force * H;
                    let off = self.ring.at[i] + v * H - home;
                    self.ring.speed[i] = v;
                    self.ring.at[i] = home + off.clamp_length_max(loose * 1.5);
                }
            }
            // Cloth folds but does not stretch: down from the belt, and around.
            let old = self.ring.at;
            for c in 0..COLUMNS {
                let (mut above, mut from) = (held(0, c), held(0, c));
                for r in 0..ROWS {
                    let to = held(r + 1, c);
                    let most = (to - from).length() * 1.01;
                    let at = &mut self.ring.at[r * COLUMNS + c];
                    *at = above + (*at - above).clamp_length_max(most);
                    (above, from) = (*at, to);
                }
            }
            for r in 0..ROWS {
                for c in (0..COLUMNS).step_by(2).chain((1..COLUMNS).step_by(2)) {
                    let d = (c + 1) % COLUMNS;
                    let most = (held(r + 1, c) - held(r + 1, d)).length() * 1.10;
                    let [i, j] = [c, d].map(|c| r * COLUMNS + c);
                    let between = self.ring.at[j] - self.ring.at[i];
                    let long = between.length();
                    if long > most {
                        let by = between * (0.5 * (1. - most / long));
                        self.ring.at[i] += by;
                        self.ring.at[j] -= by;
                    }
                }
            }
            for i in 0..POINTS {
                // Never through what is under it.
                let (r, c) = (i / COLUMNS, i % COLUMNS);
                let out = b.body.out[r][c];
                let at = &mut self.ring.at[i];
                let home = held(r + 1, c);
                *at += out * (-PRESS - (*at - home).dot(out)).max(0.);
                // Nor through the snow, but a body that has sunk in takes it along.
                at.y = at.y.max(floors.ring[c].min(home.y));
                self.ring.speed[i] += (self.ring.at[i] - old[i]) / H;
                self.ring.speed[i] = self.ring.speed[i].clamp_length_max(25.);
            }
            self.ring.keep(|i| held(1 + i / COLUMNS, i % COLUMNS));
        }

        // The hood: a bag on a hinge, half in the lee of head and shoulders.
        let fabric = FABRICS.hood;
        let [from, home] = [0, 1].map(|i| mix(a.body.hood[i], b.body.hood[i]));
        let carried = (b.body.hood[1] - a.body.hood[1]) / gone;
        let v = self.hood.speed[1];
        let shake = 0.35 * eddy(self.eddies * 0.8, 91);
        let wind = flow * (0.55 + shake) - v;
        let blows = wind.length();
        let force =
            pull + up * GRAVITY + wind * (PUSH / fabric.weight * blows / (1. + blows / 14.))
                - (self.hood.at[1] - home) * fabric.stiff.powi(2)
                - (v - carried) * (2. * 0.35 * fabric.stiff);
        let v = v + force * H;
        let reach = home - from;
        let link = self.hood.at[1] + v * H - from;
        let back = mix(a.body.back, b.body.back).normalize_or(b.body.back);
        let link = hood_direction(within(link, reach, fabric.loose), reach, back) * reach.length();
        self.hood.speed[1] = ((from + link) - self.hood.at[1]) / H;
        self.hood.at = [from, from + link];
        self.hood.keep(|_| from);

        if self.has_scarf {
            self.stream(a, b, t, flow, pull);
            for (at, floor) in self.scarf.at.iter_mut().zip(floors.scarf) {
                at.y = at.y.max(floor);
            }
            let knot = self.scarf.at[0];
            self.scarf.keep(|_| knot);
            if !self.far {
                let gale = Gale {
                    flow,
                    rough: self.rough,
                    eddies: self.eddies,
                    back: [hips, neck],
                    off: None,
                };
                let chest = a.body.chest.slerp(b.body.chest, t);
                let size = b.body.size;
                (self.ribbon).step(&self.scarf.at, chest, size, H, FABRICS.scarf, &gale);
            }
        } else if self.has_bandana && !self.far {
            let chain: [Vec3; SCARF] =
                std::array::from_fn(|i| mix(a.body.front[i], b.body.front[i]));
            let chest = a.body.chest.slerp(b.body.chest, t);
            let down = (chain[1] - chain[0]).normalize_or(Vec3::NEG_Y);
            let out = (down.cross(chest * Vec3::X)).normalize_or(chest * Vec3::Z);
            // Air cannot blow into the chest. What meets it turns and runs down over the cloth.
            let into = (-flow.dot(out)).max(0.);
            let gale = Gale {
                flow: flow + out * into + down * (0.8 * into),
                rough: self.rough,
                eddies: self.eddies,
                back: [hips, neck],
                off: Some(out),
            };
            (self.ribbon).step(&chain, chest, b.body.size, H, FABRICS.scarf, &gale);
        }
    }

    /// One step of the scarf: a chain that the wind pulls along.
    fn stream(&mut self, a: &Last, b: &Last, t: f32, flow: Vec3, pull: Vec3) {
        const H: f32 = STEP as f32;
        let mix = |a: Vec3, b: Vec3| a + (b - a) * t;
        let fabric = FABRICS.scarf;
        let home: [Vec3; SCARF] = std::array::from_fn(|i| mix(a.body.scarf[i], b.body.scarf[i]));
        let [hips, neck, head] = [
            mix(a.body.hips, b.body.hips),
            mix(a.body.neck, b.body.neck),
            mix(a.body.head, b.body.head),
        ];
        let speed = flow.length();
        let way = flow / speed.max(0.1);
        let old = self.scarf.at;
        self.scarf.at[0] = home[0];
        for i in 1..SCARF {
            let along = (old[i] - old[i - 1]).normalize_or(way);
            // Slower and unsteady air behind the body.
            let behind = old[i] - (hips + neck) * 0.5;
            let beside = (behind - way * behind.dot(way)).length();
            let lee = smooth((0.42 - beside) / 0.25) * smooth(behind.dot(way) / 0.2);
            let k = self.eddies * f64::from(fabric.flutter / 5.) - f64::from(i as f32) * 0.30;
            let shake = Vec3::new(eddy(k, 61), 0.8 * eddy(k, 67), eddy(k, 73));
            let wind = flow * (1. - 0.45 * lee) + shake * (speed * (0.16 + 0.18 * lee))
                - self.scarf.speed[i];
            let blows = wind.length();
            // It gives way across, and slips along itself.
            let across = wind - along * wind.dot(along);
            let drag = (across + (wind - across) * 0.22) * (0.30 * blows / fabric.weight);
            // Wind takes hold at once, but cannot throw the cloth faster than it blows.
            let slow = 1. + 0.30 * blows / fabric.weight * H;
            // The first link is folded over the collar.
            let sewn = if i == 1 {
                (home[1] - old[1]) * 60.
            } else {
                Vec3::ZERO
            };
            let v = self.scarf.speed[i] * (1. - fabric.stiff * H) + (pull + drag + sewn) * H / slow;
            self.scarf.at[i] = old[i] + v * H;
        }
        let links: [f32; SCARF] =
            std::array::from_fn(|i| home[i].distance(home[i.saturating_sub(1)]));
        for _ in 0..3 {
            for i in 1..SCARF {
                // Around the body, with what is on it, and the head.
                let at = &mut self.scarf.at[i];
                let axis = neck - hips;
                let k = ((*at - hips).dot(axis) / axis.length_squared()).clamp(0., 1.);
                *at = beyond(*at, hips + axis * k, 0.205);
                *at = beyond(*at, head, 0.165);
                for arm in [Bone::UpperArmL, Bone::UpperArmR] {
                    *at = beyond(*at, b.body.parts[arm.idx()], 0.10);
                }
                if self.pack {
                    let [low, high] = b.body.pack;
                    let axis = high - low;
                    let k = ((*at - low).dot(axis) / axis.length_squared()).clamp(0., 1.);
                    *at = beyond(*at, low + axis * k, 0.17);
                }
            }
            for i in 1..SCARF {
                let from = self.scarf.at[i - 1];
                let link = (self.scarf.at[i] - from).normalize_or(way) * links[i];
                if i == 1 {
                    self.scarf.at[i] = from + link;
                    continue;
                }
                let off = from + link - self.scarf.at[i];
                self.scarf.at[i] += off * 0.65;
                self.scarf.at[i - 1] -= off * 0.35 * f32::from(u8::from(i > 2));
            }
        }
        let old_sleeves = a.body.upper_sleeves();
        let sleeves = b.body.upper_sleeves();
        let sleeves = std::array::from_fn(|side| {
            std::array::from_fn(|end| mix(old_sleeves[side][end], sleeves[side][end]))
        });
        let back = mix(a.body.back, b.body.back).normalize_or(b.body.back);
        for i in 1..SCARF {
            // Exact in the end, from the knot on. Test the whole link against
            // the upper sleeve before committing its length.
            let from = self.scarf.at[i - 1];
            let rest = home[i] - home[i - 1];
            let link = (self.scarf.at[i] - from).normalize_or(rest.normalize()) * links[i];
            self.scarf.at[i] = from + self.clear_scarf_link(i - 1, from, link, sleeves, back);
            let v = (self.scarf.at[i] - old[i]) / H;
            self.scarf.speed[i] = v.clamp_length_max(30.);
        }
    }

    fn clear_scarf_link(
        &self,
        i: usize,
        from: Vec3,
        link: Vec3,
        sleeves: [[Vec3; 2]; 2],
        back: Vec3,
    ) -> Vec3 {
        let long = link.length();
        let mut way = link / long;
        if i == 0 {
            // Peel away from the back of the collar before the wind can turn
            // the tails across the jacket's shoulder panel.
            way = outside_plane(way, back, self.scarf_exit / long, Vec3::Y);
        }
        let radius = self.scarf_clearance[i];
        for sleeve in sleeves {
            let off = from - on_segment(from, sleeve);
            let gap = off.length();
            if gap < radius + long {
                // A plane tangent to the capsule keeps the length solve from
                // driving the middle of the link through the shoulder. At the
                // knot the padding can overlap, so bring the free end out first.
                let normal = off.normalize_or(back);
                way = outside_plane(way, normal, (radius - gap) / long, back);
            }
        }
        way * long
    }

    /// Turns the bones of scarf and hood the way their cloth lies.
    fn hang(
        &self,
        skel: &Skeleton,
        world: &mut [RigidTransform; BONE_COUNT],
        body: &Body,
        com: DVec3,
        t: f32,
    ) {
        let chest = world[Bone::Spine3.idx()].q;
        let turned = |frame: DQuat, rest: Vec3, now: Vec3| {
            // Both in world axes. The rest has turned along with the bone before.
            DQuat::from_rotation_arc(
                rest.as_dvec3().normalize_or(DVec3::NEG_Y),
                now.as_dvec3().normalize_or(DVec3::NEG_Y),
            ) * frame
        };
        let mut at = com + body.scarf[0].as_dvec3();
        let mut frame = chest;
        let sleeves = body.upper_sleeves();
        for (i, &bone) in SCARF_BONES.iter().enumerate() {
            let rest = body.scarf[i + 1] - body.scarf[i];
            let rest = ((frame * chest.conjugate()) * rest.as_dvec3()).as_vec3();
            let now = self.scarf.shown(i + 1, t) - self.scarf.shown(i, t);
            if self.has_scarf {
                // Two clear cloth steps can interpolate into the sleeve, and
                // the shoulder itself can move between them.
                let link = now.normalize_or(rest.normalize()) * rest.length();
                let now = self.clear_scarf_link(i, (at - com).as_vec3(), link, sleeves, body.back);
                frame = turned(frame, rest, now);
            }
            world[bone.idx()] = RigidTransform::new(at, frame);
            at += frame * (chest.conjugate() * (body.scarf[i + 1] - body.scarf[i]).as_dvec3());
        }
        let [from, to] = body.hood;
        // The shoulders can turn between cloth steps.
        let direction = hood_direction(self.hood.shown(1, t), to - from, body.back);
        let q = turned(chest, to - from, direction);
        let place = world[Bone::Spine3.idx()].point(skel.local_offset(Bone::Spine3, Bone::Hood));
        world[Bone::Hood.idx()] = RigidTransform::new(place, q);
    }

    fn blown(&self, hips: Quat, size: f32, t: f32, time: f64) -> Blown {
        if self.far {
            return Blown::default();
        }
        let own = hips.conjugate();
        let mut skirt = [[Vec4::ZERO; COLUMNS]; ROWS];
        if self.skirt.is_some() {
            for i in 0..POINTS {
                skirt[i / COLUMNS][i % COLUMNS] = (own * self.ring.shown(i, t)).extend(0.);
            }
        }
        let [top, hem] = self.span;
        Blown {
            wind: self.flow.map(|v| (own * v).extend(0.)),
            skirt,
            folds: [
                Bone::Spine3,
                Bone::UpperArmL,
                Bone::UpperArmR,
                Bone::ShankL,
                Bone::ShankR,
            ]
            .map(|bone| {
                let speed = self.flow[bone.idx()].length();
                folds(
                    bone,
                    self.fabrics[usize::from(bone.idx() >= Bone::ThighL.idx())],
                    time,
                    speed,
                    self.rough,
                )
            }),
            fill: Vec4::new(
                self.fabrics[0].loose * 0.30,
                self.fabrics[1].loose * 0.30,
                0.,
                0.,
            ),
            ribbon: if self.has_scarf || self.has_bandana {
                self.ribbon.shown(own, t)
            } else {
                Default::default()
            },
            passed: Vec4::new(
                0.,
                (self.hair % 1024.) as f32,
                f32::from(u8::from(self.has_bandana)),
                0.,
            ),
            span: Vec4::new(top, hem, size, f32::from(u8::from(self.pack))),
            ..Default::default()
        }
    }
}

fn cut(look: &Look) -> &'static Cut {
    if wears(look, "Bandana") {
        &FRONT
    } else {
        &TAIL
    }
}

fn wears(look: &Look, scarf: &str) -> bool {
    Part::Scarf.styles()[usize::from(look.part(Part::Scarf).style)].name == scarf
}

/// Little slack behind a straight knee, all of it by a right angle.
fn bend(leg: &[Vec4]) -> f32 {
    let thigh = (leg[1] - leg[0]).truncate().normalize_or_zero();
    let shin = (leg[2] - leg[1]).truncate().normalize_or_zero();
    smooth(1. - thigh.dot(shin))
}

/// Centre along the cloth, slant across it, inverse half-width and height in metres.
/// A fold has one short life. A faster wind shortens that life and pulls it flatter.
/// Only the age within it changes with speed, never the time of the whole run.
fn folds(bone: Bone, fabric: Fabric, time: f64, speed: f32, rough: f32) -> [Vec4; 3] {
    if speed < 0.5 {
        return [Vec4::ZERO; 3];
    }
    let tight = smooth((speed - 6.) / 24.);
    let depth = fabric.loose * (0.51 + 0.16 * rough) * (1. - 0.62 * tight) / fabric.weight.sqrt();
    let (low, high) = match bone {
        Bone::Spine3 => (1.08, 1.29),
        Bone::ShankL | Bone::ShankR => (0.42, 0.59),
        _ => (0.18, 0.32),
    };
    let mut shapes: [Vec4; 3] = std::array::from_fn(|i| {
        let lane = bone.idx() as i32 * 3 + i as i32;
        let beat =
            time * f64::from(fabric.flutter) * [0.31, 0.417, 0.239][i] + f64::from(lane) * 0.618;
        // The time between folds can stretch or shrink, independently even
        // on the same leg. The slope of the offset stays below one.
        let beat = beat + 0.72 * f64::from(eddy(beat * 0.36, lane + 801));
        let random = |k| sample(beat.floor() as i64, lane * 5 + k);
        let quick = i == 2;
        let span = if quick {
            0.15
        } else {
            0.36 + 0.085 * random(0)
        };
        let mut age =
            (beat.fract() as f32 - 0.5 - (0.48 - span) * random(1)) / span * (1. + 0.65 * tight);
        // Air fills a fold more slowly than the cloth snaps back.
        if !quick {
            age *= if age > 0. { 1.47 } else { 1.0 };
        }
        if age.abs() >= 1. {
            return Vec4::ZERO;
        }
        let (crest, width, lift) = if quick {
            // A shiver starts near the cuff or behind the joint.
            let centre = if random(4) < 0. {
                low - 0.08
            } else {
                high - 0.02
            };
            (centre + 0.047 * random(3) - age * 0.115, 0.069, 0.39)
        } else {
            let centre = if i == 0 { low } else { high };
            (
                centre + 0.126 * random(3) - age * 0.065 * random(0),
                0.146 + 0.034 * random(2),
                0.64 + 0.36 * random(4),
            )
        };
        let envelope = 1. - age * age;
        Vec4::new(
            crest,
            0.55 * random(1),
            (1. + 0.25 * tight) / width,
            depth * lift * envelope * envelope,
        )
    });
    // Two crests can meet. There is still only so much slack in the cut.
    let total = shapes[0].w + shapes[1].w + shapes[2].w;
    if total > depth {
        for shape in &mut shapes {
            shape.w *= depth / total;
        }
    }
    shapes
}

/// [`Blown::limbs`] of a pose.
fn limbs(skel: &Skeleton, world: &[RigidTransform; BONE_COUNT]) -> [Vec4; 16] {
    let moved = |bone: Bone| world[bone.idx()].compose(skel.inv_bind_rigid[bone.idx()]);
    let hips = moved(Bone::Pelvis).inverse();
    let place = |p: DVec3, thick: f64| hips.point(p).as_vec3().extend((thick * skel.scale) as f32);
    // On the 1.80 m skier.
    let on = |bone: Bone, y: f64, z: f64, thick: f64| {
        let foot = DVec3::Y * 0.14;
        let p = (DVec3::new(0., y, z) - foot) * skel.scale + foot;
        place(moved(bone).point(p), thick)
    };
    let joint = |bone: Bone, thick: f64| place(world[bone.idx()].p, thick);
    let spare = Vec4::ZERO;
    use Bone::*;
    #[rustfmt::skip]
    let all = [
        on(Spine3, 1.42, -0.02, 0.155), on(Pelvis, 0.98, -0.03, 0.150), on(Head, 1.73, 0., 0.115), spare,
        joint(UpperArmL, 0.070), joint(ForearmL, 0.057), joint(HandL, 0.045),
        joint(UpperArmR, 0.070), joint(ForearmR, 0.057), joint(HandR, 0.045),
        joint(ThighL, 0.100), joint(ShankL, 0.092), joint(BootL, 0.085),
        joint(ThighR, 0.100), joint(ShankR, 0.092), joint(BootR, 0.085),
    ];
    all
}

/// Height of the snow under the hem and under the scarf.
struct Floors {
    ring: [f32; COLUMNS],
    scarf: [f32; SCARF],
}

/// Pressure on the outside of a round body, as a share of that of the wind, where
/// the surface faces into it by `facing`, from 1 to -1. It pulls at the sides,
/// where the air has to hurry around, and in the lee.
fn outside(facing: f32) -> f32 {
    if facing > 0.25 {
        -0.9 + 1.9 * smooth((facing - 0.25) / 0.75)
    } else {
        -0.6 - 0.3 * smooth((facing + 0.3) / 0.55)
    }
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn on_segment(p: Vec3, [from, to]: [Vec3; 2]) -> Vec3 {
    let line = to - from;
    let t = (p - from).dot(line) / line.length_squared().max(1e-8);
    from + line * t.clamp(0., 1.)
}

/// The folded hood rests against the coat. Keep its resting depth behind
/// the shoulders while letting it swing sideways and lift in the wind.
fn hood_direction(link: Vec3, rest: Vec3, back: Vec3) -> Vec3 {
    let home = rest.normalize_or(back);
    outside_plane(link.normalize_or(home), back, home.dot(back), home)
}

/// Rotate a unit direction until the link's free end clears a plane.
fn outside_plane(way: Vec3, normal: Vec3, minimum: f32, fallback: Vec3) -> Vec3 {
    let along = way.dot(normal);
    if along >= minimum {
        return way;
    }
    let minimum = minimum.min(1.);
    let tangent = (way - normal * along).try_normalize().unwrap_or_else(|| {
        (fallback - normal * fallback.dot(normal)).normalize_or(normal.any_orthonormal_vector())
    });
    normal * minimum + tangent * (1. - minimum * minimum).sqrt()
}

/// `p`, or the nearest place at a distance `r` from `from`.
fn beyond(p: Vec3, from: Vec3, r: f32) -> Vec3 {
    let off = p - from;
    let far = off.length();
    if far >= r || far < 1e-5 {
        p
    } else {
        from + off * (r / far)
    }
}

/// `link` as long as `rest` and at most `angle` away from its direction.
fn within(link: Vec3, rest: Vec3, angle: f32) -> Vec3 {
    let long = rest.length();
    let (rest, way) = (rest / long, link.normalize_or(rest / long));
    let near = rest.dot(way);
    if near >= angle.cos() {
        return way * long;
    }
    let side = (way - rest * near).normalize_or(rest.any_orthonormal_vector());
    (rest * angle.cos() + side * angle.sin()) * long
}

/// Unsteady air, from -1 to 1, as it passes by. Every `lane` has its own.
fn eddy(x: f64, lane: i32) -> f32 {
    let i = x.floor();
    let t = (x - i) as f32;
    let (a, b) = (sample(i as i64, lane), sample(i as i64 + 1, lane));
    a + (b - a) * smooth(t)
}

fn sample(i: i64, lane: i32) -> f32 {
    let mut h = (i as u32)
        .wrapping_mul(0x8da6_b343)
        .wrapping_add((lane as u32).wrapping_mul(0xd816_3841));
    h = (h ^ (h >> 13)).wrapping_mul(0x5bd1_e995);
    (h ^ (h >> 15)) as f32 / (u32::MAX / 2) as f32 - 1.
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A skier who stands as in the bind pose while the world blows past.
    struct Doll {
        skel: Skeleton,
        cloth: Cloth,
        s: Snapshot,
        air: Air,
    }

    impl Doll {
        fn new(jacket: &str) -> Self {
            let mut look = Look::default();
            for (part, name) in [(Part::Jacket, jacket), (Part::Scarf, "Long")] {
                let style = part.styles().iter().position(|s| s.name == name);
                look.part_mut(part).style = style.unwrap() as u8;
            }
            let skel = Skeleton::default();
            Self {
                cloth: Cloth::new(&look),
                skel,
                s: Snapshot {
                    com: DVec3::new(900., 1.1, -40.),
                    ..Default::default()
                },
                air: Air::default(),
            }
        }

        fn step(&mut self, dt: f64) -> Blown {
            self.turned(dt, DQuat::IDENTITY)
        }

        fn turned(&mut self, dt: f64, q: DQuat) -> Blown {
            self.s.time += dt;
            self.s.com += self.s.velocity * dt;
            let foot = self.s.com.with_y(self.s.com.y - 1.1);
            let mut world = self
                .skel
                .bind
                .map(|b| RigidTransform::new(foot + q * b.p, q * b.q));
            let floor = |_: f64, _: f64| -99.;
            (self.cloth).step(&self.skel, &mut world, &self.s, &self.air, &floor)
        }

        /// The first picture at the same moment, however long a picture takes: the
        /// eddies in the wind begin with it.
        fn begin(&mut self, dt: f64) {
            self.s.time = 1. - dt;
            self.step(dt);
        }

        fn run(&mut self, secs: f64, dt: f64) -> Blown {
            let mut last = Blown::default();
            for _ in 0..(secs / dt).round() as usize {
                last = self.step(dt);
            }
            last
        }
    }

    #[test]
    fn folds_leave_quiet_moments_and_do_not_keep_time_together() {
        let shell = FABRICS.trousers["Shell"];
        let mut quiet = 0;
        let mut alone = 0;
        let mut most = 0_f32;
        for i in 0..1440 {
            let time = f64::from(i) / 120.;
            let [left, right] = [Bone::ShankL, Bone::ShankR].map(|leg| {
                folds(leg, shell, time, 10., 0.)
                    .iter()
                    .map(|f| f.w)
                    .sum::<f32>()
            });
            quiet += i32::from(left == 0.);
            alone += i32::from(left == 0. && right > 0.005);
            most = most.max(left);
        }
        assert!(
            quiet > 60 && alone > 15,
            "{quiet} still, {alone} with the other moving"
        );
        assert!(most > 0.014 && most <= shell.loose * 0.51 + 1e-6, "{most}");
    }

    #[test]
    fn a_faster_wind_tightens_and_shortens_a_fold() {
        let shell = FABRICS.trousers["Shell"];
        let mut shorter = 0;
        for i in 0..720 {
            let at = |speed| folds(Bone::ShankL, shell, f64::from(i) / 120., speed, 0.);
            assert_eq!(at(0.), [Vec4::ZERO; 3]);
            for (easy, taut) in at(10.).into_iter().zip(at(30.)) {
                if taut.w > 0. {
                    assert!(taut.z > easy.z && taut.w < easy.w);
                } else if easy.w > 0. {
                    shorter += 1;
                }
            }
        }
        assert!(shorter > 100);
    }

    #[test]
    fn folds_repeat_after_a_seek_in_steady_air() {
        let mut doll = Doll::new("Shell");
        doll.s.velocity = DVec3::Z * 10.;
        let before = doll.run(1., 1. / 64.);
        assert_ne!(before.folds[3], before.folds[4]);
        doll.step(0.5);
        let again = doll.step(-0.5);
        assert_eq!(before.folds, again.folds);
    }

    #[test]
    fn flexing_the_knee_gives_slack() {
        let leg = |angle: f32| {
            [
                Vec4::Y,
                Vec4::ZERO,
                Vec4::new(0., -angle.cos(), -angle.sin(), 0.),
            ]
        };
        assert_eq!(bend(&leg(0.)), 0.);
        assert!(bend(&leg(0.7)) < bend(&leg(1.2)));
        assert_eq!(bend(&leg(TAU * 0.25)), 1.);
    }

    /// The shade on the clothes goes by where arms and legs are now. When it went by the
    /// skier at rest, a thigh that was lifted had a burnt mark.
    #[test]
    fn what_keeps_light_off_moves_with_the_limbs() {
        let skel = Skeleton::default();
        let rest = limbs(&skel, &skel.bind);
        let turn = DQuat::from_rotation_y(0.7);
        let mut lifted = skel
            .bind
            .map(|b| RigidTransform::new(turn * b.p + DVec3::X * 30., turn * b.q));
        let whole = limbs(&skel, &lifted);
        for (a, b) in rest.iter().zip(&whole) {
            assert!(a.distance(*b) < 1e-3, "{a} moved to {b} with the hips");
        }
        let knee = Bone::ShankL.idx();
        lifted[knee].p += turn * DVec3::new(0., 0.3, 0.3);
        let after = limbs(&skel, &lifted);
        let by = (after[11] - rest[11]).truncate();
        assert!(by.distance(Vec3::new(0., 0.3, 0.3)) < 1e-3, "{by}");
        assert_eq!(after[14], whole[14]);
    }

    fn hem(b: &Blown) -> [Vec3; COLUMNS] {
        b.skirt[ROWS - 1].map(|v| v.truncate())
    }

    fn farthest(a: &Blown, b: &Blown) -> f32 {
        let pairs = a.skirt.iter().flatten().zip(b.skirt.iter().flatten());
        pairs.map(|(a, b)| a.distance(*b)).fold(0., f32::max)
    }

    #[test]
    fn everything_in_the_wardrobe_has_a_fabric() {
        for (part, all) in [
            (Part::Jacket, &FABRICS.jackets),
            (Part::Trousers, &FABRICS.trousers),
        ] {
            for style in part.styles() {
                let f = all
                    .get(style.name)
                    .unwrap_or_else(|| panic!("{}", style.name));
                assert!(f.loose > 0. && f.weight > 0. && f.stiff > 0. && f.flutter > 0.);
            }
            assert_eq!(all.len(), part.styles().len());
        }
    }

    #[test]
    fn cloth_hangs_still_on_a_skier_who_stands_in_still_air() {
        let mut doll = Doll::new("Shell");
        let mut last = doll.run(2., 1. / 60.);
        assert!(hem(&last).iter().all(|v| v.length() < 0.004), "{last:?}");
        for _ in 0..120 {
            let next = doll.step(1. / 60.);
            assert!(farthest(&last, &next) < 1e-4, "{}", farthest(&last, &next));
            last = next;
        }
    }

    /// At the sides the skirt hangs down. When it stood out there, a long jacket was a bell.
    #[test]
    fn a_long_jacket_does_not_swing_out_at_the_sides() {
        let mut doll = Doll::new("Anorak");
        doll.s.velocity = DVec3::Z * 25.;
        doll.run(1., 1. / 60.);
        for _ in 0..120 {
            let hem = hem(&doll.step(1. / 60.));
            for side in [COLUMNS / 4, COLUMNS * 3 / 4] {
                assert!(hem[side].x.abs() < 0.03, "{side}: {}", hem[side]);
            }
        }
    }

    /// The front of the skirt is pressed on, the lee swells, and more so the faster.
    /// Shells give more than quilts, and a race suit does not move.
    #[test]
    fn the_wind_swells_a_loose_jacket_in_the_lee() {
        let lee = |jacket: &str, speed: f64| {
            let mut doll = Doll::new(jacket);
            doll.s.velocity = DVec3::Z * speed;
            let (mut front, mut back) = (0., 0.);
            doll.run(1., 1. / 60.);
            for _ in 0..120 {
                let hem = hem(&doll.step(1. / 60.));
                front += hem[0].z / 120.;
                back -= hem[COLUMNS / 2].z / 120.;
            }
            assert!(front < 0.004, "{jacket} {front} at {speed}");
            back
        };
        let [slow, fast] = [8., 25.].map(|v| lee("Shell", v));
        assert!(slow > 0.006 && fast > slow * 1.4, "{slow} {fast}");
        assert!(fast < 0.08, "{fast}");
        assert!(lee("Puffer", 25.) < fast * 0.6);
        assert!(lee("Racer", 25.) < 0.012);
    }

    #[test]
    fn a_standing_skier_moves_in_a_gust() {
        let mut doll = Doll::new("Shell");
        doll.air = Air {
            mean: DVec3::new(9., 0., -9.),
            gusts: 0.6,
            change: 0.,
            seed: 3,
        };
        let first = doll.run(1., 1. / 60.);
        let mut most = 0_f32;
        for _ in 0..180 {
            most = most.max(farthest(&first, &doll.step(1. / 60.)));
        }
        assert!(most > 0.015, "{most}");
    }

    #[test]
    fn from_afar_the_jacket_stays_as_the_bones_hold_it() {
        let mut doll = Doll::new("Shell");
        doll.s.velocity = DVec3::Z * 15.;
        let near = doll.run(1., 1. / 60.);
        doll.cloth.stay_far(true);
        let still = Blown {
            limbs: near.limbs,
            ..Default::default()
        };
        assert_eq!(doll.run(1., 1. / 60.), still);
        // Near again it has the wind in it from the first picture on.
        doll.cloth.stay_far(false);
        let first = doll.step(1. / 60.);
        assert!(farthest(&near, &first) < 0.03);
        assert!(farthest(&first, &doll.step(1. / 60.)) < 0.02);
    }

    #[test]
    fn another_jacket_from_afar_stays_far() {
        use crate::character::{AnimView, Animator, CharacterTuning};
        let mut anim = Animator::new(&CharacterTuning::default());
        let view = AnimView {
            look_ahead: None,
            ground: &|_, _| 0.,
            dt: 1. / 60.,
        };
        anim.stay_far(true);
        anim.requested.part_mut(Part::Jacket).style = 2;
        let pose = anim.update(&Snapshot::default(), &view);
        assert_eq!(pose.cloth.span, Vec4::ZERO);
        anim.requested.body.height = 3;
        let pose = anim.update(&Snapshot::default(), &view);
        assert_eq!(pose.cloth.span, Vec4::ZERO);
    }

    #[test]
    fn a_drop_lifts_the_hem_and_the_landing_slams_it_down() {
        let mut doll = Doll::new("Shell");
        let up = |b: &Blown| hem(b).iter().map(|v| v.y).sum::<f32>() / COLUMNS as f32;
        let rest = up(&doll.run(1., 1. / 60.));
        let mut last = Blown::default();
        for _ in 0..60 {
            doll.s.velocity.y -= 9.81 / 60.;
            last = doll.step(1. / 60.);
        }
        assert!(up(&last) > rest + 0.006, "{} from {rest}", up(&last));
        doll.s.velocity.y = 0.;
        let lowest = (0..20).map(|_| up(&doll.step(1. / 60.)));
        assert!(lowest.fold(f32::MAX, f32::min) < rest + 0.002);
    }

    #[test]
    fn a_teleport_or_a_cut_gives_the_cloth_no_energy() {
        let mut doll = Doll::new("Anorak");
        doll.s.velocity = DVec3::Z * 12.;
        let before = doll.run(1., 1. / 60.);
        doll.s.com += DVec3::new(400., -60., 900.);
        let after = doll.step(1. / 60.);
        assert!(farthest(&before, &after) < 0.03);
        // Back in time, as in a replay: at rest in the wind of that moment.
        doll.s.time -= 0.7;
        let again = doll.step(1. / 60.);
        assert!(hem(&again).iter().all(|v| v.length() < 0.12));
        assert!(farthest(&again, &doll.step(1. / 60.)) < 0.03);
    }

    /// The body stays, only the point from which it is measured is another.
    #[test]
    fn another_centre_of_mass_moves_no_cloth() {
        let mut doll = Doll::new("Shell");
        doll.s.velocity = DVec3::Z * 3.;
        let before = doll.run(1., 1. / 60.);
        let mut other = doll;
        other.s.time += 1. / 60.;
        other.s.com += other.s.velocity / 60. - DVec3::Y * 0.09;
        let foot = other.s.com - DVec3::Y * 1.01;
        let mut world = (other.skel.bind).map(|b| RigidTransform::new(foot + b.p, b.q));
        let floor = |_: f64, _: f64| -99.;
        let after = (other.cloth).step(&other.skel, &mut world, &other.s, &other.air, &floor);
        let far = farthest(&before, &after);
        assert!(far < 0.004, "{far}");
    }

    /// Lying in deep snow, the surface is above the jacket. That must not press it
    /// into the back.
    #[test]
    fn snow_over_a_sunken_body_leaves_its_clothes_in_place() {
        let mut doll = Doll::new("Shell");
        doll.s.mode = SkierMode::Crashed;
        let lying = |doll: &mut Doll| {
            doll.s.time += 1. / 60.;
            let q = DQuat::from_rotation_x(-std::f64::consts::FRAC_PI_2);
            let com = doll.s.com;
            let world = doll.skel.bind;
            let mut world = world.map(|b| RigidTransform::new(com + q * b.p, q * b.q));
            // The back is lowest and lies 30 cm down.
            let floor = |_: f64, _: f64| com.y + 0.1;
            (doll.cloth).step(&doll.skel, &mut world, &doll.s, &doll.air, &floor)
        };
        for _ in 0..60 {
            let b = lying(&mut doll);
            for (r, ring) in b.skirt.iter().enumerate() {
                for (c, v) in ring.iter().enumerate() {
                    let out = doll.cloth.skirt.unwrap()[r + 1][c].out;
                    let v = v.truncate();
                    assert!(v.dot(out) > -0.008, "{} in at {r} {c}", v.dot(out));
                }
            }
        }
    }

    #[test]
    fn the_motion_is_the_same_at_any_frame_rate() {
        let at = |dt: f64| {
            let mut doll = Doll::new("Shell");
            doll.s.velocity = DVec3::Z * 9.;
            let mut last = doll.run(0.5, dt);
            // Once around, in 1 s.
            for i in 1..=(1. / dt).round() as usize {
                last = doll.turned(dt, DQuat::from_rotation_y(i as f64 * dt * f64::from(TAU)));
            }
            last
        };
        let best = at(1. / 240.);
        for fps in [30., 60., 120., 480.] {
            let far = farthest(&best, &at(1. / fps));
            assert!(far < 0.012, "{far} at {fps}");
        }
    }

    #[test]
    fn the_hood_can_lift_but_cannot_swing_through_the_coat() {
        let mut doll = Doll::new("Puffer");
        let mut span = (f32::MAX, f32::MIN);
        for speed in [-20., 31.55] {
            doll.s.velocity = DVec3::Z * speed;
            for _ in 0..60 {
                doll.step(1. / 120.);
                let off = doll.cloth.hood.shown(1, 0.5);
                span.0 = span.0.min(-off.z);
                span.1 = span.1.max(-off.z);
            }
        }
        assert!(span.0 >= 0.079 && span.1 > 0.09, "{span:?}");
    }

    #[test]
    fn a_crosswind_cannot_thread_the_scarf_through_a_shoulder() {
        use crate::character::look::Body as Fit;

        for (height, build, shape) in [(0, 0, 0), (8, 7, 8), (15, 15, 15)] {
            let mut look = Look {
                body: Fit {
                    height,
                    build,
                    shape,
                    fine: [0; 3],
                },
                ..Look::default()
            };
            for (part, name) in [
                (Part::Jacket, "Puffer"),
                (Part::Scarf, "Long"),
                (Part::Pack, "None"),
            ] {
                look.part_mut(part).style =
                    part.styles().iter().position(|s| s.name == name).unwrap() as u8;
            }
            let size = look.body.scale();
            let skel = Skeleton::fitted([-0.88, 0.88], look.body);
            let mut cloth = Cloth::new(&look);
            let mut snapshot = Snapshot::default();
            let (mut nearest, mut exit, mut stretch) = (f32::MAX, f32::MAX, 0_f32);
            let mut tips = [0.; 2];
            // Between cloth steps, with the shoulders turning through changing wind.
            for frame in 0_usize..180 {
                let phase = frame / 90;
                let t = (frame as f64 + 0.1) / 60.;
                let turn = DQuat::from_rotation_y(0.3 * t.sin());
                let mut world = skel
                    .bind
                    .map(|b| RigidTransform::new(turn * b.p, turn * b.q));
                let body = cloth.body(&skel, &world, snapshot.com);
                let sleeves = [
                    (Bone::UpperArmL, Bone::ForearmL),
                    (Bone::UpperArmR, Bone::ForearmR),
                ]
                .map(|(shoulder, elbow)| {
                    let axis = world[elbow.idx()].p - world[shoulder.idx()].p;
                    let start = world[shoulder.idx()].p - snapshot.com;
                    (start.as_vec3(), (0.5 * axis).as_vec3())
                });
                let air = Air {
                    mean: turn * DVec3::new([25., -25.][phase], 0., 6.),
                    ..Air::default()
                };
                snapshot.time = t;
                cloth.step(&skel, &mut world, &snapshot, &air, &|_, _| -99.);

                let mut drawn = body.scarf;
                for (i, bone) in SCARF_BONES.into_iter().enumerate() {
                    drawn[i] = (world[bone.idx()].p - snapshot.com).as_vec3();
                }
                let tip = world[Bone::Scarf3.idx()];
                let end = skel.local_offset(Bone::Scarf2, Bone::Scarf3);
                drawn[4] = (tip.point(end) - snapshot.com).as_vec3();
                tips[phase] = (turn.conjugate() * (drawn[4] - drawn[0]).as_dvec3()).x;

                for chain in [cloth.scarf.at, drawn] {
                    assert!(chain.iter().all(|point| point.is_finite()));
                    exit = exit.min((chain[1] - chain[0]).dot(body.back));
                    for i in 1..SCARF {
                        let length = chain[i].distance(chain[i - 1]);
                        let rest = body.scarf[i].distance(body.scarf[i - 1]);
                        stretch = stretch.max((length - rest).abs());
                        for sample in 0..=8 {
                            let p = chain[i - 1].lerp(chain[i], sample as f32 / 8.);
                            for (start, axis) in sleeves {
                                let f = (p - start).dot(axis) / axis.length_squared();
                                let axis_point = start + axis * f.clamp(0., 1.);
                                nearest = nearest.min(p.distance(axis_point));
                            }
                        }
                    }
                }
            }
            eprintln!("{height}/{build}/{shape}: {nearest:.4} m from the sleeve, {exit:.4} m back");
            assert!(nearest >= 0.080 * size, "{nearest} m for height {height}");
            assert!(exit >= 0.050 * size, "first link only went {exit} m back");
            assert!(stretch < 1e-5, "stretched {stretch} m");
            assert!(
                tips[0] > 0.15 && tips[1] < -0.15,
                "wind left tips at {tips:?}"
            );
        }
    }

    /// The shader knows what it moves by number only.
    #[test]
    fn the_shader_moves_the_ends_of_a_scarf() {
        use crate::character::people::DrawnSlot as Slot;
        let shader = include_str!("../cloth.wgsl");
        assert!(shader.contains(&format!(
            "slot == {}u && j.x >= {}u && j.x <= {}u",
            Slot::Scarf as u32,
            Bone::Scarf0.idx(),
            Bone::Scarf3.idx()
        )));
    }

    /// The front of a bandana lifts off the chest, m, at its point: the farthest in two
    /// seconds and the average.
    fn lifts(speed: f64, lean: f64) -> (f32, f32) {
        let mut doll = Doll::new("Shell");
        let mut look = Look::default();
        look.part_mut(Part::Scarf).style = 3;
        doll.cloth.fit(&look);
        doll.s.velocity = DVec3::Z * speed;
        let q = DQuat::from_rotation_x(lean);
        // Away from the chest, straight off the cloth.
        let [top, .., tip] = ribbon::front();
        let out = (tip - top).cross(Vec3::X).normalize();
        let off: Vec<f32> = (0..480)
            .map(|_| {
                let b = doll.turned(1. / 120., q);
                assert_eq!(b.passed.z, 1.);
                (b.ribbon[0][7] + b.ribbon[1][7]).truncate().dot(out) * 0.5
            })
            .skip(240)
            .collect();
        let most = off.iter().fold(0_f32, |m, z| m.max(*z));
        let least = off.iter().fold(0_f32, |m, z| m.min(*z));
        assert!(least > -0.004, "{least} m into the chest");
        (most, off.iter().sum::<f32>() / 240.)
    }

    #[test]
    fn a_bandana_flaps_on_the_chest_and_lies_still_without_wind() {
        assert!(lifts(0., 0.3).0 < 0.002);
        for lean in [0., 0.4, 0.8] {
            let (most, mean) = lifts(20., lean);
            eprintln!("lean {lean}: {most:.4} m at most, {mean:.4} m on average");
            assert!(
                (0.008..0.06).contains(&most),
                "{most} m at a lean of {lean}"
            );
        }
    }

    /// Nothing of a bandana hangs from the bones that stream behind a skier.
    #[test]
    fn a_bandana_ends_in_a_short_knot() {
        let mut look = Look::default();
        look.part_mut(Part::Scarf).style = 3;
        let mut doll = Doll::new("Shell");
        doll.cloth.fit(&look);
        doll.s.velocity = DVec3::Z * 25.;
        for _ in 0..60 {
            doll.s.time += 1. / 120.;
            let mut world = doll.skel.bind;
            (doll.cloth).step(&doll.skel, &mut world, &doll.s, &doll.air, &|_, _| -99.);
            for bone in SCARF_BONES {
                let rest = doll.skel.bind[bone.idx()];
                assert!(world[bone.idx()].p.distance(rest.p) < 1e-4, "{bone:?}");
            }
        }
    }

    /// Side to side at the end of a scarf, m, and how often a second it goes across.
    fn flaps(speed: f64) -> (f32, f32) {
        let mut doll = Doll::new("Shell");
        doll.s.velocity = DVec3::Z * speed;
        doll.run(2., 1. / 120.);
        let end: Vec<f32> = (0..480)
            .map(|_| {
                let b = doll.step(1. / 120.);
                (b.ribbon[0][6] + b.ribbon[1][6]).y * 0.5
            })
            .collect();
        let mean = end.iter().sum::<f32>() / 480.;
        let wide = end.iter().map(|y| (y - mean).abs()).sum::<f32>() / 480.;
        let times = end.windows(2).filter(|w| (w[0] > mean) != (w[1] > mean));
        (wide, times.count() as f32 / 4.)
    }

    #[test]
    fn a_scarf_flaps_in_the_wind_and_hangs_still_without() {
        let still = flaps(0.);
        let [slow, fast] = [7., 22.].map(flaps);
        assert!(still.0 < 0.002, "{still:?}");
        assert!(fast.0 > 0.008 && fast.0 > slow.0, "{slow:?} {fast:?}");
        assert!((3. ..30.).contains(&fast.1), "{fast:?}");
    }

    #[test]
    fn a_ribbon_stays_whole_in_a_tumble() {
        for fps in [60., 240.] {
            let mut doll = Doll::new("Anorak");
            doll.s.velocity = DVec3::new(4., -3., 14.);
            doll.run(0.5, 1. / fps);
            for i in 1..=(4. * fps) as usize {
                let t = i as f64 / fps;
                let q = DQuat::from_rotation_x(7. * t) * DQuat::from_rotation_z(4. * t.sin());
                let b = doll.turned(1. / fps, q);
                for (l, r) in b.ribbon[0].iter().zip(&b.ribbon[1]) {
                    assert!(l.is_finite() && r.is_finite());
                    assert!(l.length() < 0.2 && r.length() < 0.2, "{l} {r}");
                }
            }
        }
    }

    /// Small differences grow in a flag, so this is about a ride and not a tumble.
    #[test]
    fn a_ribbon_flaps_alike_at_any_frame_rate() {
        let at = |fps: f64| {
            let mut doll = Doll::new("Shell");
            doll.s.velocity = DVec3::Z * 18.;
            doll.begin(1. / fps);
            doll.run(2., 1. / fps)
        };
        let best = at(240.);
        for fps in [60., 120., 480.] {
            let other = at(fps);
            let pairs = (best.ribbon[..2].iter().flatten()).zip(other.ribbon[..2].iter().flatten());
            let far = pairs.map(|(a, b)| a.distance(*b)).fold(0., f32::max);
            assert!(far < 0.01, "{far} at {fps}");
        }
    }

    /// Also when thrown about: cloth stays on the body, whole and finite.
    #[test]
    fn a_tumble_neither_tears_nor_turns_the_skirt_inside_out() {
        let mut doll = Doll::new("Anorak");
        doll.s.velocity = DVec3::new(4., -3., 14.);
        for i in 0..600 {
            let t = f64::from(i) / 60.;
            if i % 37 == 0 {
                doll.s.velocity = DVec3::new(6. * t.sin(), -4. + 9. * (3. * t).cos(), 9.);
            }
            let q = DQuat::from_rotation_x(7. * t) * DQuat::from_rotation_z(4. * t.sin());
            let b = doll.turned(1. / 60., q);
            for (r, ring) in b.skirt.iter().enumerate() {
                for (c, v) in ring.iter().enumerate() {
                    let out = doll.cloth.skirt.unwrap()[r + 1][c].out;
                    let v = v.truncate();
                    assert!(v.is_finite() && v.length() < 0.15, "{v}");
                    assert!(v.dot(out) > -0.008, "{} in at {r} {c}", v.dot(out));
                }
            }
            for i in 1..SCARF {
                let link = doll.cloth.scarf.at[i] - doll.cloth.scarf.at[i - 1];
                assert!((0.05..0.25).contains(&link.length()), "{link}");
            }
        }
    }

    /// `cargo test --release what_the_clothes_cost -- --ignored --nocapture`.
    #[test]
    #[ignore = "release timing benchmark for 4,000 cloth updates at each frame rate"]
    fn what_the_clothes_cost() {
        for fps in [60., 120.] {
            let mut doll = Doll::new("Shell");
            doll.s.velocity = DVec3::Z * 18.;
            doll.run(1., 1. / fps);
            let mut spent: Vec<f64> = (0..4000)
                .map(|_| {
                    let began = std::time::Instant::now();
                    std::hint::black_box(doll.step(1. / fps));
                    began.elapsed().as_secs_f64() * 1e6
                })
                .collect();
            spent.sort_by(f64::total_cmp);
            let [half, most] = [0.5, 0.99].map(|k| spent[(4000. * k) as usize]);
            println!("{fps} fps: {half:.1} us a frame, 99 % under {most:.1}");
        }
    }
}
