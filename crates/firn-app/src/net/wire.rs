//! What two games say to each other, as bytes. How the bytes travel is the
//! business of a [`super::Link`].
//!
//! Everything here comes from somebody else's machine. Reading never panics,
//! never allocates by a number that was sent, and gives either values a skier
//! can have or an error. Whole numbers are sent, so nothing can be infinite.
//!
//! The first bytes of a greeting never change, so that any two versions can
//! tell each other apart.

use firn_sim::{
    math::Pose,
    ski::{SkiPreset, SkiShape},
    skier::{Grab, Landed, Trick, TrickSnap},
    snapshot::{SKI_NODES, SkierMode, Snapshot},
    snow::SurfaceKind,
};
use glam::{DQuat, DVec3};

use crate::{character::Look, cuts::Cut};

/// Goes up whenever the bytes of any message change.
pub const VERSION: u16 = 3;
/// Longest message, bytes. A fallen skier takes 457.
pub const LONGEST: usize = 512;
const MAGIC: [u8; 4] = *b"FIRN";
const GREETING: u8 = 1;
const PLACE: u8 = 2;
const AWAY: u8 = 3;
const CUTS: u8 = 4;
const HAVE: u8 = 5;

/// Farthest from the corner of a map that a skier can be, m.
const FAR: f64 = 20_000.;
/// Farthest a lost ski lies from its skier, or the end of a rail, m.
const LOST: f64 = 1_000.;
/// Farthest any part of a body is from its centre of mass, m, and a ski from the
/// boot in it. In runs with falls it is 1.1 and 0.14.
const REACH: f64 = 2.;
const BINDING: f64 = 0.6;
/// Farthest a ski bends, m, and twists, rad, and either of them from one point of it
/// to the next. In 27 minutes of robots with and without falls it was 0.58 and 0.49,
/// and 0.15 from point to point, at worst in moguls.
///
/// In the steps of [`BEND`] that a message counts in, so that nothing is rounded.
const BENT: [i32; 2] = [8_000, 7_000];
const STEP: i32 = 2_000;
const BEND: f64 = 1e-4;
/// Most half turns and flips in one jump.
const TURNS: u8 = 20;
/// Nobody goes faster, m/s. The edge of the map throws at 65.
const FAST: f64 = 150.;

/// Why bytes are not a message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bad {
    /// A greeting from another version of the game.
    Version,
    Nonsense,
}

/// Where somebody skis, under what snow, and what they look like. No names.
#[derive(Clone, Debug, PartialEq)]
pub struct Greeting {
    /// The same number on both sides means the same ground and the same snow.
    pub world: u64,
    /// The id of the mountain, only to tell the player where the other one is.
    pub place: String,
    pub weather: u8,
    pub skis: SkiPreset,
    pub look: Look,
}

/// What happened since the last pose that shows on a body.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Knocks {
    /// Speed into the snow at a landing, m/s.
    pub landing: f64,
    /// The fall began.
    pub crash: bool,
    /// Hardest hit of the body on the snow, m/s.
    pub body: f64,
    /// Got up again.
    pub up: bool,
    /// A trick is over.
    pub trick: Option<(Trick, Landed)>,
}

/// Some of what somebody's skis cut into the snow.
#[derive(Clone, Debug, PartialEq)]
pub struct Cuts {
    /// Which list of theirs, how many of it are forgotten, and which is the first here.
    pub log: u32,
    pub gone: u32,
    pub first: u32,
    pub skis: SkiPreset,
    pub cuts: Vec<Cut>,
}

impl Cuts {
    /// Most that fit into a message.
    pub const MOST: usize = (LONGEST - 15) / Cut::MOST;
}

/// How many cuts of the other side's list have come.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Have {
    pub log: u32,
    pub count: u32,
}

/// A skier at one moment.
#[derive(Clone, Debug, PartialEq)]
pub struct Moment {
    /// Changes when the skier is put somewhere else or time stood still.
    pub stretch: u16,
    /// Simulation milliseconds in this stretch. Its first tick may
    /// have a nonzero origin. Only differences determine playback.
    pub time: u32,
    pub knocks: Knocks,
    /// Only what drawing a skier takes. The rest is as by default.
    pub skier: Snapshot,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Message {
    Greeting(Box<Greeting>),
    Skier(Box<Moment>),
    /// In a menu or loading.
    Away,
    Cuts(Cuts),
    Have(Have),
}

/// What a message says about whoever sent it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Word {
    /// It is this game, and it runs: it greets every other second.
    Greeting,
    /// It is another version of it.
    Version,
    Other,
    Nonsense,
}

/// Enough of a greeting for a game of another version to say that it is one.
pub fn version() -> Vec<u8> {
    let mut out = Put(vec![GREETING]);
    out.0.extend(MAGIC);
    out.u16(VERSION);
    out.0
}

impl Word {
    pub fn of(bytes: &[u8]) -> Self {
        match Message::read(bytes) {
            Ok(Message::Greeting(_)) => Self::Greeting,
            Ok(_) => Self::Other,
            Err(Bad::Version) => Self::Version,
            Err(Bad::Nonsense) => Self::Nonsense,
        }
    }
}

struct Put(Vec<u8>);

impl Put {
    fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    fn u16(&mut self, v: u16) {
        self.0.extend(v.to_le_bytes());
    }
    /// `v` in steps of `step`, held in the range that fits.
    fn small(&mut self, v: f64, step: f64) {
        self.0.push((v / step).round() as i8 as u8);
    }
    fn fine(&mut self, v: f64, step: f64) {
        self.0.extend(((v / step).round() as i16).to_le_bytes());
    }
    fn share(&mut self, v: f64) {
        self.0.push((v * 255.).round() as u8);
    }
    fn near(&mut self, v: DVec3) {
        v.to_array().iter().for_each(|&v| self.fine(v, 1e-3));
    }
    fn far(&mut self, v: DVec3) {
        for v in v.to_array() {
            self.0.extend(((v / 1e-3).round() as i32).to_le_bytes());
        }
    }
    /// The three smaller parts of a rotation and which one was left out.
    fn turn(&mut self, q: DQuat) {
        let q = q.normalize().to_array();
        let big = (0..4)
            .max_by(|&a, &b| q[a].abs().total_cmp(&q[b].abs()))
            .unwrap_or(3);
        let sign = if q[big] < 0. { -1. } else { 1. };
        let mut bits = big as u64;
        for v in (0..4).filter(|&i| i != big).map(|i| q[i] * sign) {
            let v = (v * std::f64::consts::SQRT_2 * 16383.).round() + 16384.;
            bits = bits << 15 | v.clamp(0., 32767.) as u64;
        }
        self.0.extend(&bits.to_le_bytes()[..6]);
    }
}

struct Take<'a>(&'a [u8]);

impl Take<'_> {
    fn bytes<const N: usize>(&mut self) -> Result<[u8; N], Bad> {
        let (first, rest) = self.0.split_first_chunk().ok_or(Bad::Nonsense)?;
        self.0 = rest;
        Ok(*first)
    }
    fn u8(&mut self) -> Result<u8, Bad> {
        Ok(self.bytes::<1>()?[0])
    }
    fn u16(&mut self) -> Result<u16, Bad> {
        Ok(u16::from_le_bytes(self.bytes()?))
    }
    fn u32(&mut self) -> Result<u32, Bad> {
        Ok(u32::from_le_bytes(self.bytes()?))
    }
    fn trick(&mut self) -> Result<(Trick, Landed), Bad> {
        let [spins, flips, grab, landed] = self.bytes()?;
        let trick = Trick {
            spins: spins as i8,
            flips: flips as i8,
            grab: grabbed(grab)?,
        };
        let landed = match landed {
            0 => Landed::Clean,
            1 => Landed::Sketchy,
            2 => Landed::Bail,
            _ => return Err(Bad::Nonsense),
        };
        if trick.spins.unsigned_abs() > TURNS || trick.flips.unsigned_abs() > TURNS {
            return Err(Bad::Nonsense);
        }
        Ok((trick, landed))
    }
    fn skis(&mut self) -> Result<SkiPreset, Bad> {
        let which = SkiPreset::ALL.get(usize::from(self.u8()?));
        which.copied().ok_or(Bad::Nonsense)
    }
    fn small(&mut self, step: f64) -> Result<f64, Bad> {
        Ok(f64::from(self.u8()? as i8) * step)
    }
    fn whole(&mut self) -> Result<i32, Bad> {
        Ok(i16::from_le_bytes(self.bytes()?).into())
    }
    fn fine(&mut self, step: f64) -> Result<f64, Bad> {
        Ok(f64::from(self.whole()?) * step)
    }
    fn share(&mut self) -> Result<f64, Bad> {
        Ok(f64::from(self.u8()?) / 255.)
    }
    fn near(&mut self) -> Result<DVec3, Bad> {
        Ok(DVec3::new(
            self.fine(1e-3)?,
            self.fine(1e-3)?,
            self.fine(1e-3)?,
        ))
    }
    fn far(&mut self) -> Result<DVec3, Bad> {
        let mut one = || Ok(f64::from(i32::from_le_bytes(self.bytes()?)) * 1e-3);
        Ok(DVec3::new(one()?, one()?, one()?))
    }
    fn turn(&mut self) -> Result<DQuat, Bad> {
        let mut all = [0; 8];
        all[..6].copy_from_slice(&self.bytes::<6>()?);
        let bits = u64::from_le_bytes(all);
        let big = (bits >> 45 & 3) as usize;
        let mut q = [0.; 4];
        let mut left = 1.;
        for (k, i) in (0..4).filter(|&i| i != big).enumerate() {
            let v = (bits >> (30 - 15 * k) & 0x7fff) as f64 - 16384.;
            q[i] = v / 16383. / std::f64::consts::SQRT_2;
            left -= q[i] * q[i];
        }
        q[big] = f64::max(left, 0.).sqrt();
        // The three others are at most 0.71 each, so this cannot be zero.
        Ok(DQuat::from_array(q).normalize())
    }
    fn pose(&mut self, middle: DVec3) -> Result<Pose, Bad> {
        let by = self.near()?;
        if by.length() > REACH {
            return Err(Bad::Nonsense);
        }
        Ok(Pose::new(middle + by, self.turn()?))
    }
    fn text<const MOST: usize>(&mut self) -> Result<&str, Bad> {
        let length = usize::from(self.u8()?);
        if length > MOST || length > self.0.len() {
            return Err(Bad::Nonsense);
        }
        let (text, rest) = self.0.split_at(length);
        self.0 = rest;
        let plain = |b: &u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_');
        if !text.iter().all(plain) {
            return Err(Bad::Nonsense);
        }
        std::str::from_utf8(text).map_err(|_| Bad::Nonsense)
    }
}

const GRABS: [Grab; 4] = [Grab::Safety, Grab::Mute, Grab::Tail, Grab::TruckDriver];

/// 0 is none.
fn grab(which: Option<Grab>) -> u8 {
    which.map_or(0, |g| g as u8 + 1)
}

fn grabbed(which: u8) -> Result<Option<Grab>, Bad> {
    match which.checked_sub(1) {
        None => Ok(None),
        Some(i) => (GRABS.get(usize::from(i)).copied().map(Some)).ok_or(Bad::Nonsense),
    }
}

fn put_text(out: &mut Put, text: &str) {
    let text = &text.as_bytes()[..text.len().min(64)];
    out.u8(text.len() as u8);
    out.0.extend(text);
}

impl Message {
    pub fn bytes(&self) -> Vec<u8> {
        let mut out = Put(Vec::with_capacity(LONGEST));
        match self {
            Self::Greeting(g) => {
                out.u8(GREETING);
                out.0.extend(MAGIC);
                out.u16(VERSION);
                out.0.extend(g.world.to_le_bytes());
                out.u8(g.weather);
                out.u8(g.skis as u8);
                put_text(&mut out, &g.place);
                // The relay and every build of this version read a close match.
                put_text(&mut out, &g.look.close_match().code());
            }
            Self::Skier(m) => {
                out.u8(PLACE);
                m.put(&mut out);
            }
            Self::Away => out.u8(AWAY),
            Self::Cuts(c) => {
                out.u8(CUTS);
                for v in [c.log, c.gone, c.first] {
                    out.0.extend(v.to_le_bytes());
                }
                out.u8(c.skis as u8);
                out.u8(c.cuts.len() as u8);
                c.cuts.iter().for_each(|c| c.put(&mut out.0));
            }
            Self::Have(h) => {
                out.u8(HAVE);
                for v in [h.log, h.count] {
                    out.0.extend(v.to_le_bytes());
                }
            }
        }
        debug_assert!(out.0.len() <= LONGEST);
        out.0
    }

    pub fn read(bytes: &[u8]) -> Result<Self, Bad> {
        if bytes.len() > LONGEST {
            return Err(Bad::Nonsense);
        }
        let mut from = Take(bytes);
        let message = match from.u8()? {
            GREETING => {
                if from.bytes()? != MAGIC {
                    return Err(Bad::Nonsense);
                }
                if from.u16()? != VERSION {
                    return Err(Bad::Version);
                }
                Self::Greeting(Box::new(Greeting {
                    world: u64::from_le_bytes(from.bytes()?),
                    weather: from.u8()?,
                    skis: from.skis()?,
                    place: from.text::<64>()?.to_owned(),
                    look: Look::from_code(from.text::<64>()?).map_err(|_| Bad::Nonsense)?,
                }))
            }
            PLACE => Self::Skier(Box::new(Moment::take(&mut from)?)),
            AWAY => Self::Away,
            CUTS => {
                let [log, gone, first] = [from.u32()?, from.u32()?, from.u32()?];
                let skis = from.skis()?;
                let count = usize::from(from.u8()?);
                if count > Cuts::MOST || first < gone || first > u32::MAX / 2 {
                    return Err(Bad::Nonsense);
                }
                let mut cuts = Vec::with_capacity(Cuts::MOST);
                for _ in 0..count {
                    cuts.push(Cut::take(&mut from.0).ok_or(Bad::Nonsense)?);
                }
                Self::Cuts(Cuts {
                    log,
                    gone,
                    first,
                    skis,
                    cuts,
                })
            }
            HAVE => Self::Have(Have {
                log: from.u32()?,
                count: from.u32()?,
            }),
            _ => return Err(Bad::Nonsense),
        };
        if !from.0.is_empty() {
            return Err(Bad::Nonsense);
        }
        Ok(message)
    }
}

impl Moment {
    fn put(&self, out: &mut Put) {
        let s = &self.skier;
        let fallen = s.mode == SkierMode::Crashed;
        let rail = s.grind.stance > 0.;
        out.u16(self.stretch);
        out.0.extend(self.time.to_le_bytes());
        out.u8(s.mode as u8
            | u8::from(s.skis[0].attached) << 2
            | u8::from(s.skis[1].attached) << 3
            | u8::from(rail) << 4
            | u8::from(self.knocks.crash) << 5
            | u8::from(self.knocks.up) << 6
            | u8::from(self.knocks.trick.is_some()) << 7);
        if let Some((trick, landed)) = self.knocks.trick {
            let turns = [trick.spins as u8, trick.flips as u8];
            out.0.extend(turns);
            out.0.extend([grab(trick.grab), landed as u8]);
        }
        out.u8((self.knocks.landing * 10.).round() as u8);
        out.u8((self.knocks.body * 10.).round() as u8);
        out.far(s.com);
        let speed = s.velocity.to_array();
        speed.iter().for_each(|&v| out.fine(v, 0.01));
        let body = [&s.pelvis, &s.upper, &s.boots[0], &s.boots[1]];
        let bones = s.ragdoll.iter().filter(|_| fallen);
        for pose in body.into_iter().chain(bones) {
            out.near(pose.p - s.com);
            out.turn(pose.q);
        }
        for ski in &s.skis {
            out.far(ski.pose.p);
            out.turn(ski.pose.q);
            // Every point: a curve through fewer is 1 cm off near the ends.
            for node in &ski.nodes {
                out.fine(node.height, BEND);
                out.fine(node.twist, BEND);
            }
            out.fine(ski.edge_angle, 1e-4);
            out.u16((ski.load / 0.5).round() as u16);
            out.u8((ski.sinkage / 5e-3).round() as u8);
            out.u8((ski.spray_rate / 0.25).round() as u8);
            out.share(ski.hardness);
            out.u8(ski.surface as u8);
        }
        let c = &s.control;
        out.fine(c.edge_target, 1e-4);
        out.small(c.pole, 4.);
        out.share(c.stroke * 0.5);
        for v in [c.stance, c.stick, c.draw, c.side] {
            out.small(v, 1. / 127.);
        }
        for v in [c.leg_extension[0], c.leg_extension[1], c.effort, c.tuck] {
            out.share(v);
        }
        out.share(s.rise);
        let t = &s.trick;
        let tricks = t.on || t.grab.is_some() || t.tuck > 0.;
        out.u8(grab(t.grab) | u8::from(t.on) << 3 | u8::from(tricks) << 4);
        if tricks {
            out.share(t.tuck);
            t.rate.iter().for_each(|&v| out.fine(v, 1e-3));
            t.turned.iter().for_each(|&v| out.fine(v, 2e-3));
        }
        if rail {
            out.share(s.grind.stance);
            out.fine(s.grind.yaw, 1e-3);
            out.small(s.grind.sway, 1. / 100.);
            out.far(s.grind.end);
        }
    }

    fn take(from: &mut Take) -> Result<Self, Bad> {
        let stretch = from.u16()?;
        let time = u32::from_le_bytes(from.bytes()?);
        let bits = from.u8()?;
        let trick = match bits >> 7 & 1 {
            0 => None,
            _ => Some(from.trick()?),
        };
        let knocks = Knocks {
            landing: f64::from(from.u8()?) * 0.1,
            body: f64::from(from.u8()?) * 0.1,
            crash: bits >> 5 & 1 == 1,
            up: bits >> 6 & 1 == 1,
            trick,
        };
        let mut s = Snapshot {
            tick: u64::from(time),
            time: f64::from(time) * 1e-3,
            mode: match bits & 3 {
                0 => SkierMode::Skiing,
                1 => SkierMode::Airborne,
                2 => SkierMode::Crashed,
                _ => return Err(Bad::Nonsense),
            },
            com: from.far()?,
            ..Default::default()
        };
        if s.com.abs().max_element() > FAR {
            return Err(Bad::Nonsense);
        }
        s.velocity = DVec3::new(from.fine(0.01)?, from.fine(0.01)?, from.fine(0.01)?);
        if s.velocity.length() > FAST {
            return Err(Bad::Nonsense);
        }
        s.pelvis = from.pose(s.com)?;
        s.upper = from.pose(s.com)?;
        s.boots = [from.pose(s.com)?, from.pose(s.com)?];
        if s.mode == SkierMode::Crashed {
            for bone in &mut s.ragdoll {
                *bone = from.pose(s.com)?;
            }
        }
        for (i, ski) in s.skis.iter_mut().enumerate() {
            ski.attached = bits >> (2 + i) & 1 == 1;
            ski.pose = Pose::new(from.far()?, from.turn()?);
            let (root, most) = if ski.attached {
                (s.boots[i].p, BINDING)
            } else {
                (s.com, LOST)
            };
            if ski.pose.p.distance(root) > most {
                return Err(Bad::Nonsense);
            }
            let mut last = None;
            for (j, node) in ski.nodes.iter_mut().enumerate() {
                node.s = j as f64 / (SKI_NODES - 1) as f64;
                let bend = [from.whole()?, from.whole()?];
                [node.height, node.twist] = bend.map(|v| f64::from(v) * BEND);
                let from = last.replace(bend).unwrap_or(bend);
                if (0..2).any(|i| bend[i].abs() > BENT[i] || (bend[i] - from[i]).abs() > STEP) {
                    return Err(Bad::Nonsense);
                }
            }
            ski.edge_angle = from.fine(1e-4)?;
            ski.load = f64::from(from.u16()?) * 0.5;
            ski.sinkage = f64::from(from.u8()?) * 5e-3;
            ski.spray_rate = f64::from(from.u8()?) * 0.25;
            ski.hardness = from.share()?;
            let surface = SurfaceKind::ALL.get(usize::from(from.u8()?));
            ski.surface = *surface.ok_or(Bad::Nonsense)?;
        }
        let c = &mut s.control;
        c.edge_target = from.fine(1e-4)?;
        c.pole = from.small(4.)?;
        c.stroke = from.share()? * 2.;
        for v in [&mut c.stance, &mut c.stick, &mut c.draw, &mut c.side] {
            *v = from.small(1. / 127.)?.max(-1.);
        }
        c.leg_extension = [from.share()?, from.share()?];
        c.effort = from.share()?;
        c.tuck = from.share()?;
        s.rise = from.share()?;
        let tricks = from.u8()?;
        if tricks > 31 {
            return Err(Bad::Nonsense);
        }
        if tricks >> 4 == 1 {
            s.trick = TrickSnap {
                hand: None,
                on: tricks >> 3 & 1 == 1,
                grab: grabbed(tricks & 7)?,
                tuck: from.share()?,
                rate: [from.fine(1e-3)?, from.fine(1e-3)?],
                turned: [from.fine(2e-3)?, from.fine(2e-3)?],
                due: false,
            };
        }
        if bits >> 4 & 1 == 1 {
            s.grind.stance = from.share()?;
            s.grind.yaw = from.fine(1e-3)?;
            s.grind.sway = from.small(1. / 100.)?;
            s.grind.end = from.far()?;
            if s.grind.end.distance(s.com) > LOST {
                return Err(Bad::Nonsense);
            }
        }
        Ok(Self {
            stretch,
            time,
            knocks,
            skier: s,
        })
    }

    /// The greeting identifies the ski. A moment carries the bend at
    /// each station as a fraction of its length, never a second ID.
    pub fn fit(&mut self, skis: SkiPreset) {
        let shape = SkiShape::preset(skis);
        for ski in &mut self.skier.skis {
            ski.preset = Some(skis);
            for node in &mut ski.nodes {
                node.s = shape.tail() + shape.length * node.s;
            }
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use firn_sim::math::Pcg32;

    pub fn greeting() -> Greeting {
        Greeting {
            world: 0x1234_5678_9abc_def0,
            place: firn_world::HOME.into(),
            weather: 2,
            skis: SkiPreset::Powder,
            look: Look::random(5),
        }
    }

    #[test]
    fn a_skier_with_finer_steps_goes_out_as_a_close_match() {
        let mut look = Look::random(5);
        look.body.set_place(0, 75);
        look.sculpt.set_place(7, 36);
        assert!(look.has_detail());
        let sent = Message::Greeting(Box::new(Greeting { look, ..greeting() })).bytes();
        let close = Greeting {
            look: look.close_match(),
            ..greeting()
        };
        assert_eq!(sent, Message::Greeting(Box::new(close)).bytes());
        assert!(!sent.windows(2).any(|w| w == b"F3"));
    }

    /// A skier in every state, from a real run.
    fn moments() -> &'static [Moment] {
        use std::sync::LazyLock;
        static MOMENTS: LazyLock<Vec<Moment>> = LazyLock::new(|| {
            let (spins, flips) = (-3, 1);
            let grab = Some(Grab::TruckDriver);
            let trick = Trick { spins, flips, grab };
            let mut out = vec![];
            crate::net::tests::ski(12., true, |s| {
                if s.tick % 50 == 0 {
                    out.push(Moment {
                        stretch: 7,
                        time: s.tick as u32,
                        knocks: Knocks {
                            landing: 4.2,
                            crash: s.tick % 100 == 0,
                            body: 0.,
                            up: s.tick % 150 == 0,
                            trick: (s.tick % 200 == 0).then_some((trick, Landed::Sketchy)),
                        },
                        skier: Snapshot {
                            trick: TrickSnap {
                                hand: None,
                                on: s.tick % 100 == 0,
                                turned: [-9.4, 6.2],
                                rate: [4.5, -8.1],
                                grab: GRABS.get((s.tick / 50 % 5) as usize).copied(),
                                tuck: 0.6,
                                due: false,
                            },
                            ..s.clone()
                        },
                    });
                }
            });
            assert!(out.iter().any(|m| m.skier.mode == SkierMode::Skiing));
            assert!(out.iter().any(|m| m.skier.mode == SkierMode::Crashed));
            out
        });
        &MOMENTS
    }

    #[test]
    fn a_shared_ski_length_cannot_change_the_other_players_tail() {
        let packet = Message::Skier(Box::new(moments()[0].clone())).bytes();
        for skis in SkiPreset::ALL {
            let mut hello = greeting();
            hello.skis = skis;
            let bytes = Message::Greeting(Box::new(hello)).bytes();
            let Ok(Message::Greeting(other)) = Message::read(&bytes) else {
                panic!("unreadable greeting for {skis:?}");
            };
            let Ok(Message::Skier(mut moment)) = Message::read(&packet) else {
                panic!("unreadable skier");
            };
            moment.fit(other.skis);
            let shape = SkiShape::preset(skis);
            for foot in moment.skier.skis {
                assert_eq!(foot.preset, Some(skis));
                assert!((foot.nodes[0].s - shape.tail()).abs() < 1e-9);
                assert!((foot.nodes.last().unwrap().s - shape.tip()).abs() < 1e-9);
            }
        }
    }

    #[test]
    fn a_message_comes_out_as_it_went_in() {
        let sent = Message::Greeting(Box::new(greeting()));
        assert_eq!(Message::read(&sent.bytes()), Ok(sent));
        assert_eq!(Message::read(&Message::Away.bytes()), Ok(Message::Away));
        let mut longest = 0;
        for sent in moments() {
            let bytes = Message::Skier(Box::new(sent.clone())).bytes();
            longest = longest.max(bytes.len());
            let Ok(Message::Skier(mut got)) = Message::read(&bytes) else {
                panic!("not read")
            };
            got.fit(SkiPreset::AllMountain);
            let (a, b) = (&sent.skier, &got.skier);
            assert_eq!((got.stretch, got.time), (sent.stretch, sent.time));
            assert_eq!(got.knocks.up, sent.knocks.up);
            assert_eq!(got.knocks.trick, sent.knocks.trick);
            assert_eq!(a.mode, b.mode);
            let near = |a: &Pose, b: &Pose| {
                assert!(a.p.distance(b.p) < 2e-3, "{} {}", a.p, b.p);
                assert!(a.q.angle_between(b.q) < 2e-3);
            };
            near(&a.pelvis, &b.pelvis);
            near(&a.upper, &b.upper);
            for i in 0..2 {
                near(&a.boots[i], &b.boots[i]);
                near(&a.skis[i].pose, &b.skis[i].pose);
                assert_eq!(a.skis[i].attached, b.skis[i].attached);
                assert_eq!(a.skis[i].surface, b.skis[i].surface);
                for (a, b) in a.skis[i].nodes.iter().zip(&b.skis[i].nodes) {
                    // The original five crash bodies use a common ski span.
                    // The receiving end always draws the selected length.
                    if sent.skier.mode != SkierMode::Crashed {
                        assert!((a.s - b.s).abs() < 1e-9, "{a:?} {b:?}");
                    }
                    assert!((a.height - b.height).abs() < 1e-4, "{a:?} {b:?}");
                    assert!((a.twist - b.twist).abs() < 1e-4, "{a:?} {b:?}");
                }
            }
            if a.mode == SkierMode::Crashed {
                for (a, b) in a.ragdoll.iter().zip(&b.ragdoll) {
                    near(a, b);
                }
            }
            assert!((a.control.edge_target - b.control.edge_target).abs() < 1e-3);
            assert!((a.rise - b.rise).abs() < 0.01);
            assert_eq!((a.trick.on, a.trick.grab), (b.trick.on, b.trick.grab));
            assert!((a.trick.tuck - b.trick.tuck).abs() < 0.01);
            for i in 0..2 {
                assert!((a.trick.rate[i] - b.trick.rate[i]).abs() < 2e-3);
                assert!((a.trick.turned[i] - b.trick.turned[i]).abs() < 4e-3);
            }
        }
        println!("longest message {longest} bytes");
        assert!(longest <= LONGEST);
    }

    #[test]
    fn every_place_has_a_name_that_can_be_sent() {
        for place in [firn_world::HOME, crate::settings::TEST_HILL] {
            let sent = Message::Greeting(Box::new(Greeting {
                place: place.into(),
                ..greeting()
            }));
            assert_eq!(Message::read(&sent.bytes()), Ok(sent));
        }
    }

    #[test]
    fn a_body_stays_together() {
        let good = &moments()[0];
        let read = |change: &dyn Fn(&mut Snapshot)| {
            let mut m = good.clone();
            change(&mut m.skier);
            Message::read(&Message::Skier(Box::new(m)).bytes()).is_ok()
        };
        assert!(good.skier.skis[0].attached && read(&|_| {}));
        assert!(!read(&|s| s.pelvis.p.x += 3.));
        assert!(!read(&|s| s.upper.p.y += 5.));
        assert!(!read(&|s| s.boots[1].p.z -= 3.));
        assert!(!read(&|s| s.skis[0].pose.p.x += 2.));
        assert!(!read(&|s| s.skis[1].nodes[3].height = 2.));
        // One that came off may lie far behind, but not anywhere.
        let lost = |far: f64| {
            read(&|s| {
                s.skis[0].attached = false;
                s.skis[0].pose.p.x += far;
            })
        };
        assert!(lost(300.) && !lost(3_000.));
    }

    #[test]
    fn another_version_is_told_from_nonsense() {
        let mut bytes = Message::Greeting(Box::new(greeting())).bytes();
        bytes[5] ^= 0xff;
        assert_eq!(Message::read(&bytes), Err(Bad::Version));
        // Also if all that follows has changed.
        assert_eq!(Message::read(&bytes[..7]), Err(Bad::Version));
        bytes[1] = b'X';
        assert_eq!(Message::read(&bytes), Err(Bad::Nonsense));
    }

    /// What is drawn from whatever was sent has to be finite and near.
    fn sane(bytes: &[u8]) -> bool {
        match Message::read(bytes) {
            Ok(Message::Skier(mut m)) => {
                m.fit(SkiPreset::Carver);
                let s = &m.skier;
                assert!(s.com.abs().max_element() <= FAR && s.velocity.length() <= FAST);
                let all = [s.pelvis, s.upper, s.boots[0], s.boots[1]];
                for p in all
                    .iter()
                    .chain(&s.ragdoll)
                    .chain(s.skis.iter().map(|k| &k.pose))
                {
                    assert!(p.p.is_finite() && p.q.is_normalized());
                }
                true
            }
            Ok(_) => true,
            Err(_) => false,
        }
    }

    #[test]
    fn nonsense_cut_off_and_too_long_messages_do_no_harm() {
        let mut rng = Pcg32::new(7, 11);
        let mut good: Vec<_> = moments()
            .iter()
            .step_by(9)
            .map(|m| Message::Skier(Box::new(m.clone())).bytes())
            .collect();
        good.push(Message::Greeting(Box::new(greeting())).bytes());
        for bytes in &good {
            assert!(sane(bytes));
            // Cut off anywhere, or with something behind it.
            for end in 0..bytes.len() {
                assert!(Message::read(&bytes[..end]).is_err());
            }
            let mut long = bytes.clone();
            long.push(0);
            assert_eq!(Message::read(&long), Err(Bad::Nonsense));
            long.resize(1 << 20, 0);
            assert_eq!(Message::read(&long), Err(Bad::Nonsense));
        }
        let (mut read, mut refused) = (0, 0);
        for i in 0..200_000 {
            let mut bytes = good[i % good.len()].clone();
            if i % 4 == 0 {
                bytes.truncate(rng.next_u32() as usize % (bytes.len() + 1));
                for b in bytes.iter_mut().skip(1) {
                    *b = rng.next_u32() as u8;
                }
            } else {
                for _ in 0..1 + i % 6 {
                    let at = rng.next_u32() as usize % bytes.len();
                    bytes[at] = rng.next_u32() as u8;
                }
            }
            if sane(&bytes) {
                read += 1
            } else {
                refused += 1
            }
        }
        // Both have to happen, or this test tries nothing.
        assert!(
            read > 1000 && refused > 1000,
            "{read} read, {refused} refused"
        );
    }
}
