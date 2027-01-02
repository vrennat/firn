//! Getting up: the skis come under the body, the hips over the boots, and then
//! the legs push. It ends in the very stance that skiing goes on from.
mod runout;
use super::blocks::Blocks;
use super::muscles::{Stance, Whole};
use super::*;
use crate::math::{PI, acos, clamp, cos, fmax, fmin, look_rotation, sin, smoothstep};
use crate::sim::Spawn;
use crate::snow::SurfaceKind;
use crate::terrain::{ContactKind, Obstacle, ObstacleKind, Terrain};
use crate::way::lodged;

/// Seconds, m/s, metres and radians.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct RiseTuning {
    /// Getting up from a slip, from a hard fall, and more for each lost ski.
    pub time: [f64; 3],
    /// Stays down at least this long: after a slip, and after a hard blow.
    pub wait: [f64; 2],
    /// Gets up while still sliding this slowly, and when asked.
    pub gliding: [f64; 2],
    /// How much of its speed a skier keeps who does so.
    pub keep: f64,
    /// How hard somebody digs in who wants to get up, m/s² for a m/s.
    pub dig: f64,
    /// How far from the fall line the skis point.
    pub across: f64,
    /// How low the hips are when the skis are under them, and how far behind.
    pub low: [f64; 2],
    /// How fast a leg turns at the most, rad/s.
    pub nimble: f64,
    /// Catches a stumble when the body still stands this high over the skis,
    /// and is no faster than this.
    pub save: [f64; 2],
}

impl Default for RiseTuning {
    fn default() -> Self {
        Self {
            time: [0.65, 0.95, 0.15],
            wait: [0.35, 0.8],
            gliding: [3.5, 7.],
            keep: 0.8,
            dig: 1.6,
            across: 0.2,
            low: [0.405, 0.244],
            nimble: 13.,
            save: [0.55, 14.],
        }
    }
}

/// Fractions of the rise when a free boot starts aiming for its binding,
/// the first toe bears weight and the last heel locks.
const LINE_UP: f64 = 0.26;
const TOE_IN: f64 = 0.51;
const BACK: f64 = 0.72;

/// Between two trees closer than about the length of a ski, m, nobody gets up
/// with one ski on.
const OPENING: f64 = 1.6;
/// The farthest place to stand is 4 m away.
const NEAR_TREES: f64 = 5.;

/// Fraction of a rise spent braking when coming to a stop.
const BRAKE: f64 = 0.36;
/// A push through both boots at the end of a player-requested rise, m/s.
const PUSH_OFF: f64 = 2.5;

/// A skier on the way up. The two ends are kept from the ground under them.
#[derive(Clone, Debug)]
pub(super) struct Rise {
    /// Where every part was when it began, and will be at the end.
    from: [Pose; N],
    to: [Pose; N],
    /// Accumulated split contact corrections along each chain at rest.
    slack: [DVec3; N],
    joints: [[DQuat; N]; 2],
    /// The ground under both, and how far it moves meanwhile.
    start: DVec3,
    end: DVec3,
    way: DVec3,
    yaw: f64,
    /// Offset of the pushing palm from the moving patch of snow.
    brace: DVec3,
    /// How strongly the attached low ski will sweep across the arms.
    crossing: f64,
    speed: [f64; 2],
    /// Velocity along the chosen runout once both boots are in.
    roll: DVec3,
    /// Hip motion relative to the gliding patch of snow at the handoff.
    drift: DVec3,
    spin: DVec3,
    support: f64,
    support_speed: f64,
    /// Body weight distributed over a pair of ski bases, Pa on level snow.
    pressure: f64,
    /// Vertical settling under load. Carry this through the handoff to skiing.
    sink: f64,
    time: f64,
    done: f64,
    /// How far under the untouched snow the body lay, m.
    deep: f64,
    /// Skis that have to come back first.
    lost: [bool; 2],
    /// Caught the fall on both bases without going to ground.
    standing: bool,
    /// The hand that pushes: on the side where the body lies.
    low: usize,
    pub spawn: Spawn,
}

/// A two-bone leg from the hip to the ankle: both turns, with the knee toward
/// `ahead`.
pub(super) fn leg(hip: DVec3, ankle: DVec3, ahead: DVec3) -> [DQuat; 2] {
    let d = hip - ankle;
    let up = d.normalize_or(DVec3::Y);
    let ahead = (ahead - up * up.dot(ahead)).normalize_or(up.any_orthonormal_vector());
    let line = look_rotation(ahead, up);
    let bend = acos(clamp(d.length() / 0.86, 0., 1.));
    [
        line * DQuat::from_rotation_x(-bend),
        line * DQuat::from_rotation_x(bend),
    ]
}

impl Ragdoll {
    /// Fraction of a get-up spent fetching lost skis. The view can dissolve
    /// them during this short skip instead of showing them fly uphill.
    pub const SKI_RETURN: [f64; 2] = [0.18, 0.42];

    /// Part of a get-up in which the weight goes from the hands to the feet.
    pub const ON_FEET: [f64; 2] = [0.49, BACK];

    /// How far a free leg has come from its folded pose to the binding.
    pub fn lining_up(rise: f64) -> f64 {
        smoothstep(LINE_UP, 0.48, rise)
    }

    /// Weight coming onto the feet as the heels press down.
    pub fn seating(rise: f64) -> f64 {
        smoothstep(TOE_IN, BACK, rise)
    }

    pub(super) fn boot_rotation(&self, side: usize, free: DQuat) -> DQuat {
        let ski = self.bodies[SKI + side].pose.q;
        let seat = self
            .rise
            .as_ref()
            .map_or(0., |r| r.seating(side, self.rising()));
        if seat == 0. {
            free
        } else {
            free.slerp(ski, seat)
        }
    }

    /// How far the skier is on the way up, 0 to 1.
    pub fn rising(&self) -> f64 {
        self.rise.as_ref().map_or(0., |r| fmin(r.done / r.time, 1.))
    }

    /// Back on the skis: where, and how fast.
    pub fn up(&self) -> Option<Spawn> {
        let r = self.rise.as_ref()?;
        (r.done >= r.time).then_some(r.spawn)
    }

    pub(crate) fn settling(&self) -> f64 {
        self.rise.as_ref().map_or(0., |r| r.sink)
    }

    /// The player wants to get up. A press that came with the fall does not count.
    pub fn ask(&mut self) {
        self.asked |= self.elapsed > 0.3;
    }

    /// Whether the skier can get up now, and how fast they will be then. `alone` is
    /// for one who needs no asking.
    pub fn ready(&self, alone: bool) -> Option<f64> {
        if self.rise.is_some() || !self.grown_calm() {
            return None;
        }
        let t = &self.tune.rise;
        let w = self.whole();
        // The body still sinks while it goes down. That is no speed to keep.
        let n = self.mind.normal;
        let speed = (w.velocity - n * w.velocity.dot(n)).length();
        if self.saved(&w) {
            return Some(speed * t.keep);
        }
        if !alone && !self.asked {
            return None;
        }
        let hard = smoothstep(4., 14., self.worst);
        let wait = if self.asked {
            0.
        } else {
            t.wait[0] + (t.wait[1] - t.wait[0]) * hard
        };
        if self.elapsed < wait || self.mind.tone < 0.6 && !self.asked {
            return None;
        }
        let gliding = t.gliding[usize::from(self.asked)];
        if self.attached == [true; 2] && speed < gliding && self.rested > 0.1 {
            return Some(speed * t.keep);
        }
        let calm = speed < if self.asked { 2.5 } else { 0.8 };
        let lies = self.rested > if self.asked { 0. } else { 0.25 } || self.perched > 0.25;
        (calm && lies || self.late(2.5)).then_some(0.)
    }

    /// On the snow without rolling, and not flying.
    fn grown_calm(&self) -> bool {
        self.late(2.5)
            || self.perched > 0.25
            || (self.grip > 0.5 && self.whole().spin.length() < if self.asked { 5. } else { 2.5 })
    }

    /// Thrown about, but still over the skis: no need to go down.
    fn saved(&self, w: &Whole) -> bool {
        let [high, fast] = self.tune.rise.save;
        let feet = (self.bodies[SKI].pose.p + self.bodies[SKI + 1].pose.p) * 0.5;
        let up = w.com - feet;
        let way = w.velocity.normalize_or_zero();
        let straight = |i: usize| {
            let ski = self.bodies[SKI + i].pose;
            ski.forward().dot(way) > 0.75 && ski.up().dot(self.mind.normal) > 0.8
        };
        self.elapsed > 0.2
            && self.attached == [true; 2]
            && self.hits == 0
            && self.mind.reflex.standing()
            && self.worst < self.tune.limp_speed
            && w.velocity.length() < fast
            && up.dot(self.mind.normal) > high
            && up.normalize_or_zero().dot(self.mind.normal) > 0.8
            && self.trunk_up().dot(self.mind.normal) > 0.6
            && straight(0)
            && straight(1)
    }

    /// A free place to stand near the body, for a skier who will have `speed`.
    /// None if something is in the way of that glide.
    pub fn place(&self, terrain: &dyn Terrain, speed: f64) -> Option<Spawn> {
        self.place_at(terrain, speed, self.elapsed)
    }

    pub(crate) fn place_at(&self, terrain: &dyn Terrain, speed: f64, time: f64) -> Option<Spawn> {
        let t = &self.tune.rise;
        let w = self.whole();
        let ground = terrain.surface(w.com.x, w.com.z);
        let n = ground.normal();
        let flat = |v: DVec3| DVec3::new(v.x, 0., v.z);
        let down =
            flat(n).normalize_or(flat(self.bodies[SKI].pose.forward()).normalize_or(DVec3::Z));
        let glide = flat(w.velocity);
        // At rest set the edges across the slope. Somebody already moving
        // needs to come up into that slide, without a sideways shove.
        let across = down.cross(DVec3::Y);
        let toward = if glide.length() > 1.5 {
            glide
        } else {
            flat(self.mind.way) + flat(self.bodies[SKI].pose.forward()) * 0.5
        };
        let side = if toward.dot(across) < 0. { -1. } else { 1. };
        let turn = crate::math::atan2(toward.dot(across), toward.dot(down)).abs();
        let steep = smoothstep(0.999, 0.99, n.y);
        let glide_share = smoothstep(0., 3., speed);
        let across_slope = smoothstep(0.99, 0.91, n.y) * (1. - glide_share);
        let least = (t.across * steep + (1.12 - t.across) * across_slope) * (1. - glide_share);
        let most = PI + (t.across * 2. + (1.38 - t.across * 2.) * across_slope - PI) * steep;
        let turn = clamp(turn, least, most);
        let course = |turn: f64| down * cos(turn) + across * (side * sin(turn));
        // Estimate the incoming half of the slide. The rest turns onto
        // the chosen line. A stopping skier brakes before loading the glove.
        let drift = glide * (0.5 * self.rise_time(0.)) * if speed == 0. { BRAKE } else { 1. };
        // As the edges take hold a slow skier can still sideslip downhill.
        // On ice the tails can keep drifting down the fall line for a
        // full second before they have enough purchase to turn away.
        let ice = f64::from(
            terrain
                .appearance(w.com.x, w.com.z)
                .weight(SurfaceKind::Ice),
        );
        let seconds = 0.5 + 0.5 * ice;
        let slip = flat(n) * (0.5 * n.y * G * seconds * seconds);
        // The search goes out 8 m at most, and the line of somebody who rolls on 12 m.
        let mut rock = Blocks::default();
        rock.near(terrain, w.com, 17.);
        let over = |p: DVec3, up: f64| p.with_y(terrain.height(p.x, p.z) + up);
        // Somebody lying on top of a rock has to come down from it on some side.
        let high = w.com.y - terrain.height(w.com.x, w.com.z) > 1.2;
        let on_top =
            rock.len() > 0 && (high || rock.gap([over(w.com, 0.2), over(w.com, 0.6)]) < 0.);
        let clear = |at: DVec3, way: DVec3, room: f64, rolling: bool| {
            let mut free = f64::MAX;
            let mut seen = |o: &crate::terrain::Obstacle| {
                if o.has_blocks() {
                    return;
                }
                let to = flat(o.position) - flat(at);
                let along = clamp(to.dot(way), 0., 12.);
                // The torso can meet the full face of an exposed rock even when its base is narrow.
                free = fmin(free, (to - way * along).length() - o.radius - room);
                // A boulder can be built from several overlapping spheres.
                // Each piece can catch a tail just as a trunk can.
                if o.is_whole() || o.kind == ObstacleKind::Rock {
                    // Stay on this side even if the body already touches
                    // the obstacle. Only penalise moving closer in that case.
                    let from = flat(o.position - w.com);
                    let step = flat(at - w.com) + drift;
                    let part = clamp(from.dot(step) / fmax(step.length_squared(), 1e-8), 0., 1.);
                    let gap = (from - step * part).length() - o.radius;
                    free = fmin(free, gap - fmin(room, from.length() - o.radius));
                    // The boots clear an obstacle before the tails do.
                    // Include the longest tail and the first turn after
                    // the skier takes control. On ice, look past the near
                    // face of a wide rock so we don't stand directly
                    // uphill of it and slide straight back in.
                    let slip = slip + down * (ice * fmax(0., o.radius - room));
                    for start in [drift, drift + 0.5 * slip, drift + slip] {
                        let to = to - start;
                        let along = clamp(to.dot(way), -0.9, 3.);
                        free = fmin(free, (to - way * along).length() - o.radius - room);
                    }
                }
            };
            terrain.obstacles(at.x, at.z, 15., &mut seen);
            // A clear patch at the feet can still lead straight off a lip.
            // Sample the runout once when choosing where to stand.
            let mut y = terrain.height(at.x, at.z);
            for step in 1..=6 {
                let p = at + way * (2. * f64::from(step));
                let next = terrain.height(p.x, p.z);
                if !terrain.bounds().contains(p.x, p.z) || y - next > if rolling { 3. } else { 2.4 }
                {
                    free = fmin(free, -0.045);
                    break;
                }
                y = next;
            }
            // Nor up a bank, as every way leads out of a pit in a gully.
            let ahead = [0., 1., 2., 3.].map(|s| at + way * s);
            let ahead = ahead.map(|p| terrain.height(p.x, p.z));
            if ahead.windows(2).any(|y| y[1] - y[0] > 0.3) {
                free = fmin(free, -0.06);
            }
            // Keep the boots and torso clear of spans, including the space
            // between fence posts. A high cable needn't block the way out.
            let mut path = None;
            terrain.contacts(at.x, at.z, 4. + room, time, &mut |c| {
                if c.kind != ContactKind::Barrier {
                    return;
                }
                let path = path.get_or_insert_with(|| {
                    [at, at + way * 4.].map(|p| p.with_y(terrain.height(p.x, p.z)))
                });
                for height in [0.22, 0.88, 1.54] {
                    let line = path.map(|p| p + DVec3::Y * height);
                    let (s, t) = crate::math::closest(line, c.axis);
                    let gap = line[0]
                        .lerp(line[1], s)
                        .distance(c.axis[0].lerp(c.axis[1], t));
                    free = fmin(free, gap - c.radius - room);
                }
            });
            // Stand clear of a wall of rock, and on the side where the body lies.
            terrain.rock_faces(at, 6. + room, &mut |face| {
                let gap = |line: [DVec3; 2]| {
                    let p = crate::math::closest_on_face(line, face);
                    let (s, _) = crate::math::closest(line, [p; 2]);
                    line[0].lerp(line[1], s).distance(p)
                };
                let path = [at, at + way * 4.].map(|p| p.with_y(terrain.height(p.x, p.z)));
                for height in [0.22, 0.88, 1.54] {
                    free = fmin(free, gap(path.map(|p| p + DVec3::Y * height)) - room);
                }
                if at != w.com && gap([w.com, at]) < 0.05 {
                    free = fmin(free, -room);
                }
            });
            if rock.len() > 0 {
                let mut along = |from: DVec3, a: f64, b: f64| {
                    for height in [0.22, 0.88, 1.54] {
                        let line = [a, b].map(|s| over(from + way * s, height));
                        free = fmin(free, rock.gap(line) - room);
                    }
                };
                for part in 0..if rolling { 3 } else { 1 } {
                    let a = 4. * f64::from(part);
                    along(at, a, a + 4.);
                }
                // The tails, and the sideslip before the edges hold: never stand where
                // that leads back into the rock.
                for slid in [drift, drift + 0.5 * slip, drift + slip] {
                    along(at + slid, -0.9, 3.);
                }
                let from = rock.gap([w.com; 2]);
                let through = rock.gap([w.com, over(at, 0.4)]);
                if !on_top && at != w.com && through < fmin(from, 0.) - 0.05 {
                    free = fmin(free, -room);
                }
            }
            for rail in &terrain.rails()[terrain.rails_near(at)] {
                let (near, r) = rail.near(at.with_y(terrain.height(at.x, at.z)));
                free = fmin(free, flat(near - at).length() - r - room);
            }
            free
        };
        let fits = |at: DVec3, way: DVec3, rolling: bool| {
            let slid = at + way * (speed * t.time[1]);
            let deep = fmax(lodged(terrain, at, way), lodged(terrain, slid, way));
            let room = 2. * (0.03 - deep);
            // Nobody stands on the wall of a gully if there is flatter snow close by.
            if speed > 1. || rolling {
                return room;
            }
            fmin(room, terrain.surface(at.x, at.z).normal().y - 0.64)
        };
        // A press asks to ski on. Prefer the fall line, then a shallow
        // turn to either side. Keep an automatic balance save on its feet.
        let restart = self.asked && !self.saved(&w);
        if restart {
            let room = 0.5 * OPENING;
            // With one overturned ski still on, let it roll with the
            // shin before asking it to turn across the old track.
            let held = self.bodies[SKI + usize::from(self.attached[1])].pose;
            let align = if self.attached[0] != self.attached[1] && held.up().dot(n) < 0. {
                let tip = flat(held.forward().reject_from(n));
                clamp(
                    crate::math::atan2(side * tip.dot(across), tip.dot(down)),
                    -0.66,
                    0.66,
                )
            } else {
                0.
            };
            // A tipped ski across the body has to pass the supporting
            // forearm. Turn with its tip until the arm bears weight.
            let low = usize::from(self.bodies[2].pose.left().dot(n) > 0.);
            let lower = self.bodies[SKI + low].pose;
            let tip = lower.forward().reject_from(n);
            let inward = if low == 0 { across } else { -across };
            let bracing =
                self.attached == [true; 2] && lower.up().dot(n) < 0. && tip.dot(inward) > 0.35;
            for angle in [align, 0.22, -0.22, 0.44, -0.44, 0.66, -0.66] {
                let way = course(angle);
                if bracing && tip.dot(way) < 0. {
                    continue;
                }
                // Skier::place projects a heading onto the slope. Undo
                // that projection in plan so the skis follow the tested line.
                let heading = (way + flat(n) * (way.dot(n) / (n.y * n.y))).normalize();
                if clear(w.com, way, room, true) >= 0.
                    && fits(w.com, heading, true) >= 0.
                    && self.squeeze(terrain, w.com, drift) == 0.
                    && runout::clear(terrain, w.com + drift, way)
                {
                    return Some(Spawn {
                        x: w.com.x,
                        z: w.com.z,
                        heading,
                        speed: fmax(PUSH_OFF, speed),
                    });
                }
            }
            // Slow down before shuffling to a safe stance. Never add
            // forward speed when there is no clear line out.
            if speed > 1. {
                return None;
            }
        }
        let map = terrain.bounds();
        let preferred = course(turn);
        let mut best = (f64::MIN, w.com, preferred);
        // Somebody who still glides has to get up right there.
        let rings = if rock.len() > 0 { 17 } else { 9 };
        for ring in 0..if speed > 1. { 1 } else { rings } {
            for k in 0..if ring == 0 { 1 } else { 8 } {
                let angle = f64::from(k) * PI / 4.;
                let out = down * cos(angle) + across * sin(angle);
                let at = w.com + out * (0.5 * f64::from(ring));
                if !map.contains(at.x, at.z) {
                    continue;
                }
                // On ice, prefer shuffling across the slope to climbing
                // straight above the same tree and sliding back into it.
                let climb = ice * fmax((w.com - at).dot(n), 0.);
                let squeeze = self.squeeze(terrain, w.com, flat(at - w.com) + drift);
                for turn in [turn, -turn, turn + 0.5, -turn - 0.5, 1.4, -1.4, 0.2, -0.2] {
                    let way = course(turn);
                    let mut free = fmin(clear(at, way, 0.55, false), fits(at, way, false));
                    if squeeze > 0. {
                        free = fmin(free, -0.05 - squeeze);
                    }
                    // Room first, then close by, then the course it was on.
                    let score = fmin(free, 0.) * 100. - 0.5 * f64::from(ring) - climb
                        + way.dot(preferred) * 0.2;
                    if score > best.0 + 1e-9 {
                        best = (score, at, way);
                    }
                }
            }
            if best.0 > -5. {
                break;
            }
        }
        if speed > 1. && best.0 <= -5. {
            return None;
        }
        Some(Spawn {
            x: best.1.x,
            z: best.1.z,
            heading: best.2,
            speed: if restart { 0. } else { speed },
        })
    }

    /// How far short of a ski's length the narrowest opening between two trees
    /// on the way there is, m. The ski still on cannot turn in it.
    fn squeeze(&self, terrain: &dyn Terrain, from: DVec3, step: DVec3) -> f64 {
        if self.attached[0] == self.attached[1] {
            return 0.;
        }
        let tree = |o: &Obstacle| o.is_whole() && o.kind == ObstacleKind::Tree;
        let cross = |a: DVec3, b: DVec3| a.x * b.z - a.z * b.x;
        let mut short: f64 = 0.;
        terrain.obstacles(from.x, from.z, NEAR_TREES, &mut |a| {
            if !tree(a) {
                return;
            }
            terrain.obstacles(from.x, from.z, NEAR_TREES, &mut |b| {
                let line = (b.position - a.position).with_y(0.);
                let missing = OPENING - (line.length() - a.radius - b.radius);
                let det = cross(step, line);
                if !tree(b) || missing <= 0. || det.abs() < 1e-9 {
                    return;
                }
                let to = a.position - from;
                let along = [cross(to, line) / det, cross(to, step) / det];
                if along.iter().all(|t| (0. ..=1.).contains(t)) {
                    short = fmax(short, missing);
                }
            });
        });
        short
    }

    fn rise_time(&self, turn: f64) -> f64 {
        let [slip, hard, each] = self.tune.rise.time;
        let lost = self.attached.iter().filter(|a| !**a).count() as f64;
        // A boot that has rolled over with the ski still on has to
        // unwind before the knee can come under the hips. The legs can
        // do this in parallel, so only the slower one sets the pace.
        let untwist = (0..2)
            .filter(|&i| self.attached[i])
            .map(|i| self.bodies[SKI + i].pose.up().dot(self.mind.normal))
            .map(|up| smoothstep(0.1, -0.8, up))
            .fold(0., fmax);
        slip + (hard - slip) * smoothstep(4., 14., self.worst)
            + each * lost
            + 0.14 * smoothstep(1.5, PI, turn)
            + 0.24 * untwist
    }

    /// Starts to get up into the stance `to`, standing at `spawn`.
    pub fn begin_rise(&mut self, terrain: &dyn Terrain, mut spawn: Spawn, to: &CrashStart) {
        let end = Self::fit(to, self.tune.clone(), self.board.clone());
        let w = self.whole();
        let joints = |bodies: &[Body; N]| {
            let mut q = [DQuat::IDENTITY; N];
            for i in 1..N {
                let parent = bodies[self.joints[i - 1].parent].pose.q;
                q[i] = parent.conjugate() * bodies[i].pose.q;
            }
            q
        };
        let lost = self.attached.map(|a| !a);
        let turn = self.bodies[0].pose.q.angle_between(to.pelvis.pose.q);
        let standing = self.saved(&w);
        let time = if standing {
            self.tune.rise.time[0] * (0.6 + 0.2 * smoothstep(0.2, 1., turn))
        } else {
            self.rise_time(turn)
        };
        let floor = |x: f64, z: f64| DVec3::new(x, terrain.height(x, z), z);
        let left = self.bodies[2].pose.left().dot(self.mind.normal);
        let glide = DVec3::new(w.velocity.x, 0., w.velocity.z);
        let speed = glide.length();
        let roll = if self.asked && !standing && spawn.speed > 0. && spawn.speed <= PUSH_OFF {
            to.feet[0].velocity.with_y(0.)
        } else {
            spawn.speed = fmin(speed, spawn.speed);
            DVec3::ZERO
        };
        let mut deep: f64 = 0.;
        for i in (0..SKI).filter(|&i| self.solid(i)) {
            let (b, r) = (&self.bodies[i], self.tune.radii[i]);
            deep = fmax(
                deep,
                terrain.height(b.pose.p.x, b.pose.p.z) + r - b.pose.p.y,
            );
        }
        let from = self.bodies.map(|b| b.pose);
        let mut slack = [DVec3::ZERO; N];
        for i in 1..N {
            if self.linked(i) {
                let j = self.joints[i - 1];
                slack[i] = slack[j.parent] + (from[i].point(j.b) - from[j.parent].point(j.a));
            }
        }
        // The rig stands a little beside the stance it was fitted to.
        let mut goal = end.bodies.map(|b| b.pose);
        goal[0] = to.pelvis.pose;
        for i in 0..2 {
            goal[SKI + i] = to.feet[i].pose;
        }
        let low = usize::from(left > 0.);
        let hand = from[6 + 3 * low].p;
        let across = goal[SKI].left() * if low == 0 { 1. } else { -1. };
        let place = floor(spawn.x, spawn.z);
        // When rolling off a hip with both boots pinned, an overturned
        // ski pointing inwards must swing past the arms. Plant wide of
        // the heel. A tip already pointing away needs no extra reach.
        let crossing = if lost.contains(&true) {
            0.
        } else {
            let ski = from[SKI + low];
            smoothstep(0., 0.5, from[2].forward().dot(self.mind.normal))
                * smoothstep(0.20, 0.48, left.abs())
                * smoothstep(0., -0.05, ski.up().dot(self.mind.normal))
                * smoothstep(-0.35, -0.7, ski.forward().dot(across))
        };
        let beside = place
            + across * (0.42 + 0.10 * crossing)
            + goal[SKI].forward() * (0.12 - 0.20 * crossing);
        // Keep a nearby print. Reach again if the body has to roll over.
        let brace = beside + (hand - beside).with_y(0.).clamp_length_max(0.12);
        let way = glide.normalize_or(spawn.heading);
        let yaw = crate::math::atan2(way.cross(spawn.heading).y, way.dot(spawn.heading));
        // The hip can still be falling as the rest of the skier turns
        // across the hill. Use its last displacement including split
        // corrections. The glide below already carries the whole body.
        let n = terrain.surface(w.com.x, w.com.z).normal();
        let slide = glide.with_y(-glide.dot(n) / n.y.max(0.25));
        let (drift, spin) = if self.finished() {
            (DVec3::ZERO, DVec3::ZERO)
        } else {
            (
                (self.hip_velocity - slide).clamp_length_max(1.5),
                self.bodies[0].spin.clamp_length_max(5.),
            )
        };
        self.trace.end_slide();
        self.rise = Some(Rise {
            from,
            to: goal,
            slack,
            joints: [joints(&self.bodies), joints(&end.bodies)],
            start: floor(w.com.x, w.com.z),
            end: place,
            brace: brace - place,
            crossing,
            way,
            yaw,
            speed: [speed, if roll == DVec3::ZERO { spawn.speed } else { 0. }],
            roll,
            drift,
            spin,
            support: 0.,
            support_speed: 0.,
            pressure: w.mass * G / (2. * self.board.area),
            sink: 0.,
            time,
            done: 0.,
            deep,
            lost,
            standing,
            low,
            spawn,
        });
    }

    /// Moves every part along the way up for `h` seconds.
    pub(super) fn climb(&mut self, terrain: &dyn Terrain, h: f64, mut event: impl FnMut(SimEvent)) {
        let Some(mut r) = self.rise.take() else {
            return;
        };
        let old = self.bodies.map(|b| b.pose);
        r.done += h;
        let part = fmin(r.done / r.time, 1.);
        // Slide and rise together so the boots never jump at handoff.
        let gone = r.glide(part) * h;
        shift(terrain, &mut r.start, gone, &mut r.from);
        shift(terrain, &mut r.end, gone, &mut r.to);
        (r.spawn.x, r.spawn.z) = (r.end.x, r.end.z);
        if r.standing {
            self.regain(terrain, &mut r, part, &old, h);
        } else {
            self.shape(terrain, &mut r, part, &old, h);
        }
        // Pick up the slack without turning a bank under one ski into a
        // launch. Leave the actual slide and the motion of the hips alone.
        if part < 0.24 {
            let left = 1. - smoothstep(0., 0.24, part);
            // In a save the two skis already follow their original tracks.
            let end = if r.standing { SKI } else { N };
            for (body, slack) in self.bodies[..end].iter_mut().zip(&r.slack) {
                body.pose.p += *slack * left;
            }
        }
        for (b, old) in self.bodies.iter_mut().zip(old) {
            b.velocity = (b.pose.p - old.p) / h;
            let turn = b.pose.q * old.q.conjugate();
            let turn = if turn.w < 0. { -turn } else { turn };
            b.spin = turn.xyz() * (2. / h);
        }
        for (ski, attached) in self.attached.iter_mut().enumerate() {
            if !*attached && part > r.latch(ski) {
                *attached = true;
                event(SimEvent::BindingLatch { ski });
            }
        }
        self.rise = Some(r);
    }

    /// Weight stayed on the skis. Follow the two existing tracks while
    /// bringing the hips back between them. No roll or hand plant.
    fn regain(&mut self, terrain: &dyn Terrain, r: &mut Rise, part: f64, old: &[Pose; N], h: f64) {
        let t = smoothstep(0., 1., part);
        let most = self.tune.rise.nimble * h;
        let pelvis = r.from[0].mix(&r.to[0], t);
        self.bodies[0].pose = pelvis;
        for i in (1..10).chain([14]) {
            self.hang(i, r.joints[0][i].slerp(r.joints[1][i], t));
        }
        for side in 0..2 {
            let ski = SKI + side;
            let foot = r.from[ski].mix(&r.to[ski], t);
            self.bodies[ski].pose = foot;
            let thigh = 10 + 2 * side;
            let hip = pelvis.point(self.joints[thigh - 1].a);
            let aim = leg(hip, foot.point(ANKLE), foot.forward());
            for (k, target) in aim.into_iter().enumerate() {
                let i = thigh + k;
                self.bodies[i].pose.q = r.from[i].q.slerp(target, smoothstep(0., 0.42, part));
                self.follow(i, old, most, 0.);
            }
        }
        self.support(terrain, r, part, h, 0.);
    }

    /// The skier `part` of the way up.
    fn shape(&mut self, terrain: &dyn Terrain, r: &mut Rise, part: f64, old: &[Pose; N], h: f64) {
        let most = h * self.tune.rise.nimble;
        let [drop, back] = self.tune.rise.low;
        let ease = |a: f64, b: f64| smoothstep(a, b, part);
        let face = r.from[2].forward().dot(self.mind.normal);
        let roll = smoothstep(0., 0.9, face);
        // On the back, roll the shoulders over the low arm first. Face
        // down, pull both knees in before lifting the chest.
        // Be over a returning binding before trying to put the toe in.
        // With the hips still rolled onto the low side, that knee cannot
        // clear the plate without exceeding the range of the hip joint.
        let stepping = r.lost.contains(&true);
        let down = ease(
            0.,
            if stepping {
                Ragdoll::ON_FEET[0]
            } else {
                0.68 + 0.016 * roll
            },
        );
        let up = ease(0.50, 1.);
        let n = terrain.surface(r.end.x, r.end.z).normal();
        let ahead = r.to[SKI].forward() + r.to[SKI + 1].forward();
        let side = if r.low == 0 { 1. } else { -1. };
        let low = ((r.to[0].p - r.from[0].p).dot(n) / 0.65).clamp(0., 1.);
        // Crouched over the skis with one hand on the snow.
        let mut crouch = Stance {
            spine: [0.53, side * 0.14, side * -0.09],
            neck: [-0.35, 0., 0.],
            arms: [[1.02, 0.74, 0.1, 0.94]; 2],
            legs: [[1.5, 0.15, 0.05, 1.8, 0.3]; 2],
        };
        crouch.arms[r.low] = [1.13, 1.14, 0., 0.27];
        let crouch = crouch.joints();
        let back = if stepping { back * 0.5 } else { back };
        let hips = r.to[0].p
            - n * drop * (0.4 + 0.6 * low)
            - ahead.normalize_or(DVec3::Z) * back * (1. - 0.35 * ease(0.50, 0.82))
            + r.to[SKI].left() * (0.027 * side);
        let pitch = if stepping { 0. } else { 0.54 };
        let lean = r.to[0].q * DQuat::from_rotation_z(-side * 0.12) * DQuat::from_rotation_x(pitch);
        let gather = ease(0., if stepping { 0.50 } else { 0.63 });
        let push = ease(0.14 + 0.04 * roll, 0.65);
        let shift = hips - r.from[0].p;
        // Leave room for the long ends of skis still on the feet.
        let high = shift
            .dot(n)
            .clamp(0., if r.lost == [true; 2] { 0.23 } else { 0. })
            * low;
        let gathered = r.from[0].p + shift * gather + n * high * (push - gather);
        let mut pelvis = Pose::new(
            gathered.lerp(r.to[0].p, up),
            r.from[0].q.slerp(lean, down).slerp(r.to[0].q, up),
        );
        // A cubic tangent carries the last velocity into the push. Both
        // the offset and its derivative vanish before the legs bear weight.
        let remaining = (1. - r.done / fmin(0.16, 0.24 * r.time)).max(0.);
        if remaining > 0. {
            let coast = r.done * remaining * remaining;
            pelvis.p += r.drift * coast;
            pelvis.q = DQuat::from_scaled_axis(r.spin * coast) * pelvis.q;
        }
        // Swing a tucked hand around the hip. Taking the shortest
        // rotation straight to the crouch can cut through the pelvis.
        let arm = 4 + 3 * r.low;
        let free = 4 + 3 * (1 - r.low);
        let hand = r.from[free + 2].p - r.from[0].p;
        let radius = self.tune.width(0);
        let tucked = smoothstep(0., -0.5 * radius, hand.dot(r.from[2].up()))
            * smoothstep(radius, 0., hand.dot(r.from[2].left()).abs());
        let arc = ease(0., 0.18) * (1. - ease(0.18, 0.45));
        let outward = 0.24 * tucked * arc;
        // As the skis turn over, reach back with the supporting arm
        // and turn the free forearm in until the other tip has passed.
        let reach = r.crossing * ease(0.12, 0.25) * (1. - ease(0.32, 0.55));
        let joint = |i: usize| {
            let blend = if (arm..arm + 3).contains(&i) {
                ease(0., 0.55)
            } else {
                down
            };
            let q = r.joints[0][i].slerp(crouch[i], blend);
            let mut q = q.slerp(r.joints[1][i], up);
            if reach > 0. {
                if i == arm {
                    q = DQuat::from_rotation_x(0.95 * reach)
                        * q
                        * DQuat::from_rotation_y(side * 0.30 * reach);
                } else if i == arm + 1 {
                    q *= DQuat::from_rotation_x(0.65 * reach);
                } else if i == free {
                    q *= DQuat::from_rotation_y(-side * 0.95 * reach);
                }
            }
            if i == free && outward > 0. {
                DQuat::from_rotation_z(-side * outward) * q
            } else {
                q
            }
        };
        let deep = r.deep * (1. - ease(0., 0.48));
        let over = |p: DVec3, room: f64| (terrain.height(p.x, p.z) + room - deep - p.y) * n.y;
        // Trunk and head, clear of the snow.
        for _ in 0..2 {
            self.bodies[0].pose = pelvis;
            let mut under: f64 = 0.;
            for i in [1, 2, 3, 14] {
                self.hang(i, joint(i));
            }
            for i in 0..4 {
                under = fmax(under, over(self.bodies[i].pose.p, self.tune.radii[i]));
            }
            pelvis.p += n * under;
        }
        for arm in [4, 7] {
            let shoulder = self.bodies[2].pose.point(self.joints[arm - 1].a);
            let mut lift = DQuat::IDENTITY;
            for _ in 0..3 {
                self.hang(arm, joint(arm));
                self.bodies[arm].pose.q = lift * self.bodies[arm].pose.q;
                let q = self.bodies[arm].pose.q;
                self.bodies[arm].pose.p = shoulder - q * self.joints[arm - 1].b;
                self.hang(arm + 1, joint(arm + 1));
                self.hang(arm + 2, joint(arm + 2));
                let hand = self.bodies[arm + 2].pose.p;
                let under = over(hand, self.tune.radii[arm + 2]);
                if under <= 0. {
                    break;
                }
                let reach = hand - shoulder;
                let axis = reach.cross(DVec3::Y).normalize_or(pelvis.left());
                lift = DQuat::from_axis_angle(axis, under / fmax(reach.length(), 0.2)) * lift;
            }
        }
        // Hold a point on the snow with the low glove while the elbow
        // straightens. Let a crossing tip pass before taking weight.
        let load = low
            * ease(0.12 + 0.12 * r.crossing, 0.36 + 0.08 * r.crossing)
            * (1. - ease(0.49, 0.71));
        if load > 0. {
            let at = r.end + r.brace;
            let glove = at.with_y(terrain.height(at.x, at.z) + 0.048 - deep * 0.55);
            self.push_from(arm, glove, load);
        }
        for i in 4..10 {
            self.follow(i, old, most * 1.5, 0.);
        }
        let mut edge_load = 0.;
        for i in 0..2 {
            // One foot after the other, and never through the snow.
            let turn = 0.065 * if i == r.low { 0. } else { 1. };
            let step = ease(turn, 0.58 + turn);
            let (thigh, shank, ski) = (10 + 2 * i, SHANK[i], SKI + i);
            let goal = r.to[ski];
            if r.lost[i] {
                let [out, back] = Self::SKI_RETURN;
                let come = ease(out, back);
                let mut p = r.from[ski].p.lerp(goal.p, come);
                let under = terrain.surface(p.x, p.z);
                let (ground, m) = (under.height, under.normal());
                let over_snow = 0.03 + 0.08 * fmax(-old[ski].up().dot(m), 0.);
                p.y += (ground + over_snow - p.y) * (1. - ease(back - 0.1, back)) * ease(0., out);
                let q = turn_on_snow(
                    old[ski].q,
                    goal.q,
                    m,
                    (p.y - ground) * m.y,
                    most * 1.23 * ease(0., out),
                );
                self.bodies[ski].pose = Pose::new(p, q);
            }
            // The leg folds the way it bends, and goes where the ski will be.
            self.hang(thigh, joint(thigh));
            self.hang(shank, joint(shank));
            let q = self.bodies[shank].pose.q
                * if r.lost[i] {
                    DQuat::from_rotation_x(-0.24)
                } else {
                    joint(ski)
                };
            let foot = Pose::new(
                self.bodies[shank].pose.point(-DVec3::Y * 0.215) - q * ANKLE,
                q,
            );
            let mut foot = foot.mix(&goal, step);
            let fold = self.bodies[thigh].pose.forward();
            let knee = fold.lerp(goal.forward(), step);
            let hip = self.bodies[0].pose.point(self.joints[thigh - 1].a);
            let out = pelvis.left() * if i == 0 { 1. } else { -1. };
            // Make space while folding. Once both boots are over their
            // bindings the slope itself sets the stagger across the hips.
            let width = 0.11 * ease(0., 0.30) * (1. - ease(0.44, 0.66));
            for _ in 0..3 {
                let lateral = (foot.point(ANKLE) - pelvis.p).dot(out);
                foot.p += out * fmax(width - lateral, 0.);
                let mut under: f64 = 0.;
                for z in if r.lost[i] {
                    [-0.1, 0.1]
                } else {
                    [self.board.edges[1].z, self.board.edges[3].z]
                } {
                    under = fmax(under, over(foot.point(DVec3::Z * z), 0.));
                }
                foot.p += n * under;
                let reach = foot.point(ANKLE) - hip;
                let size = clamp(reach.length(), 0.32, 0.855);
                let ankle = hip + reach.normalize_or(-DVec3::Y) * size;
                let mut q = leg(hip, ankle, knee);
                let own = self.bodies[0].pose.q.conjugate() * q[0];
                let able = self.bodies[0].pose.q * self.joints[thigh - 1].limit.project(own);
                q = [able, able * (q[0].conjugate() * q[1])];
                self.bodies[thigh].pose = Pose::new(hip - q[0] * (DVec3::Y * 0.215), q[0]);
                let bend = self.bodies[thigh].pose.point(-DVec3::Y * 0.215);
                self.bodies[shank].pose = Pose::new(bend - q[1] * (DVec3::Y * 0.215), q[1]);
                foot.p = self.bodies[shank].pose.point(-DVec3::Y * 0.215) - foot.q * ANKLE;
                if under <= 0. {
                    break;
                }
            }
            // Ease into the ankle constraint after the fall. For an inverted
            // ski the closest reachable bend may be far from the starting one.
            let lock = ease(0., 0.33);
            let thigh_q = self.bodies[thigh].pose.q;
            let shank_q = self.bodies[shank].pose.q;
            let aim = self.bodies[0].pose.q * joint(thigh);
            self.bodies[thigh].pose.q = aim.slerp(thigh_q, lock);
            self.bodies[shank].pose.q = (aim * joint(shank)).slerp(shank_q, lock);
            // No joint turns faster than legs can.
            // A loose boot has no ski to brake its swing. Start braking
            // before it meets the binding, then let the binding guide it.
            let brake = if r.lost[i] {
                0.42 * ease(0.22, 0.42) * (1. - ease(0.60, 0.80))
            } else {
                0.
            };
            // A short tail can clear the snow as the knees come up. A
            // longer ski still needs to sweep around the slope instead.
            let guide = !r.lost[i] && r.lost[1 - i];
            let raised = if r.lost[i] {
                0.
            } else {
                let tip = r.from[ski].forward();
                let lift = if guide {
                    // With no other ski to cross, a raised boot can turn
                    // sooner. A tip pointing backwards has farther to go.
                    let clear = smoothstep(0., 0.12, (r.from[ski].p - r.start).dot(n));
                    let back = smoothstep(0., -0.5, tip.dot(goal.forward()));
                    clear * smoothstep(0.50, 0.75, tip.dot(n) + 0.40 * back)
                } else {
                    smoothstep(0.65, 0.92, tip.dot(n))
                };
                let short = smoothstep(0.64, 0.46, -self.board.edges[0].z) * lift;
                if guide {
                    // Only one ski can be retained. Keep its edge in the
                    // support check as the early lift fades.
                    edge_load = short;
                }
                short * (1. - ease(0.44, BACK))
            };
            if raised > 0. {
                let lift = raised * ease(0., 0.10) * (1. - ease(LINE_UP, 0.46));
                self.bodies[thigh].pose.q *= DQuat::from_rotation_x(-0.44 * lift);
                self.bodies[shank].pose.q *= DQuat::from_rotation_x(-0.22 * lift);
            }
            self.follow(thigh, old, most, brake);
            self.follow(shank, old, most, brake);
            if !r.lost[i] {
                let ankle = self.bodies[shank].pose.point(-DVec3::Y * 0.215);
                let room = -over(ankle, ANKLE.y);
                // Don't wait for the other leg to step if this ski is
                // already on its side or a tip points into the snow.
                let across = smoothstep(0.35, -0.35, r.from[ski].up().dot(n));
                let start = fmax(across, ease(turn + 0.08, turn + 0.25));
                let start = if guide { fmax(start, raised) } else { start };
                let max_turn = most * start * 0.81;
                let mut q = turn_on_snow(old[ski].q, goal.q, n, room, max_turn);
                if let Some(aim) = self.cuff_aim(r, i, part, n, room, q) {
                    q = turn_on_snow(old[ski].q, aim, n, room, max_turn);
                }
                if raised > 0. {
                    // A near-vertical ski has no stable heading on the snow.
                    // Rotate with the shin until the base can carry weight.
                    let shin = self.bodies[shank].pose.q;
                    let cuff = self.joints[ski - 1]
                        .limit
                        .project(shin.conjugate() * goal.q);
                    let boot = shin * cuff;
                    let aim = toward(boot, goal.q, 0.22 * (1. - ease(LINE_UP, TOE_IN)));
                    let mut guided = toward(old[ski].q, aim, max_turn);
                    if guide {
                        // Check the proposed sweep about the ankle, including
                        // the support and joint offsets applied after this step.
                        let height = room + (ANKLE.y - deep) * n.y
                            - r.support * (1. - ease(0.56, 0.82))
                            + r.slack[ski].dot(n) * (1. - ease(0., 0.24));
                        let clear = self.clear_ends(guided, n, height);
                        guided = toward(old[ski].q, clear, max_turn);
                    }
                    q = q.slerp(guided, raised);
                }
                self.bodies[ski].pose = Pose::new(ankle - q * ANKLE, q);
            }
        }

        self.support(terrain, r, part, h, edge_load);
        // Meet the boot before the latch closes. On a traverse the last
        // centimetres along the slope differ for the uphill and downhill ski.
        for (i, shank) in SHANK.into_iter().enumerate() {
            let seat = r.seating(i, part);
            if r.lost[i] && seat > 0. {
                let ankle = self.bodies[shank].pose.point(DVec3::NEG_Y * 0.215);
                let ski = &mut self.bodies[SKI + i].pose;
                ski.p = ski.p.lerp(ankle - ski.q * ANKLE, seat);
            }
        }
    }

    /// Limit pitch at the end moving down into the snow. On a banked
    /// ski the low edge touches first. Allow part of the rocker rise as
    /// contact moves from the running surface toward the curved end.
    fn clear_ends(&self, q: DQuat, n: DVec3, height: f64) -> DQuat {
        let normal = q.conjugate() * n;
        let [tail, heel, _, toe, tip] = self.board.edges;
        let (edge, end) = if normal.z > 0. {
            (heel, tail)
        } else {
            (toe, tip)
        };
        let base = edge.y + 0.5 * (end.y - edge.y) * smoothstep(0., 0.25, normal.z.abs());
        let room = height - edge.x * normal.x.abs() + (base - ANKLE.y) * normal.y;
        limit_pitch(q, n, room / (end.z - ANKLE.z).abs())
    }

    /// With the other ski off, roll an overturned ski with the shin.
    /// A backward ski needs the full sweep around the snow normal.
    fn cuff_aim(
        &self,
        r: &Rise,
        i: usize,
        part: f64,
        n: DVec3,
        room: f64,
        q: DQuat,
    ) -> Option<DQuat> {
        if !r.lost[1 - i] || part >= TOE_IN {
            return None;
        }
        let ski = SKI + i;
        let from = r.from[ski];
        let guide = smoothstep(0., -0.5, from.up().dot(n))
            * smoothstep(0., 0.5, from.forward().dot(r.to[ski].forward()))
            * (1. - smoothstep(0.32, TOE_IN, part));
        if guide <= 0. {
            return None;
        }
        let shin = self.bodies[SHANK[i]].pose.q;
        let cuff = self.joints[ski - 1].limit.project(shin.conjugate() * q);
        let boot = shin * cuff;
        // Let the tip level as the free boot lines up. Restore the cuff's
        // pull gradually from 8 to 16 degrees past the stop.
        let strain = 2. * (boot.conjugate() * q).xyz().length();
        let give =
            smoothstep(Self::SKI_RETURN[0], LINE_UP, part) * (1. - smoothstep(0.14, 0.28, strain));
        if give >= 1. {
            return None;
        }
        Some(q.slerp(flatten(boot, n, room), guide * (1. - give)))
    }

    /// Bend the elbow to the distance of the print, then turn the whole
    /// arm toward it. The upper arm keeps its outward elbow plane. The
    /// ordinary joint and speed limits still apply in follow().
    fn push_from(&mut self, arm: usize, glove: DVec3, load: f64) {
        let a = self.bodies[arm].pose;
        let shoulder = a.point(self.joints[arm - 1].b);
        let reach = glove - shoulder;
        // Don't reach across the ribs to a print on the far side
        // while rolling over. Use the outside of the arm until it is near.
        let chest = self.bodies[2].pose;
        let out = chest.left() * if arm == 4 { 1. } else { -1. };
        let load =
            load * smoothstep(-0.07, 0.09, reach.dot(out)) * smoothstep(0.25, 0.42, reach.length());
        let upper = 0.31;
        let lower = 0.27 + 0.07;
        let cosine =
            (reach.length_squared() - upper * upper - lower * lower) / (2. * upper * lower);
        let bend = DQuat::from_rotation_x(-acos(clamp(cosine, -0.72, 0.98)));
        let along = a.q * (DVec3::NEG_Y * upper + bend * DVec3::NEG_Y * lower);
        let turn = DQuat::from_rotation_arc(along.normalize(), reach.normalize_or(DVec3::NEG_Y));
        let aimed = turn * a.q;
        let fore = aimed * bend;
        for (i, q) in [(arm, aimed), (arm + 1, fore), (arm + 2, fore)] {
            let pose = &mut self.bodies[i].pose;
            pose.q = pose.q.slerp(q, load);
        }
    }

    /// Pass weight from the hands and knees to the boots. Follow the lowest
    /// contact gently so a change of support cannot wrench the whole body.
    fn support(&mut self, terrain: &dyn Terrain, r: &mut Rise, part: f64, h: f64, edge_load: f64) {
        let n = terrain.surface(r.end.x, r.end.z).normal();
        let ease = |a: f64, b: f64| smoothstep(a, b, part);
        let deep = r.deep * (1. - ease(0., 0.48));
        let clearance = |p: DVec3, room: f64| (p.y - room - terrain.height(p.x, p.z)) * n.y;
        let mut gap = 2.;
        for i in (0..SKI).filter(|&i| self.solid(i)) {
            gap = fmin(gap, clearance(self.bodies[i].pose.p, self.tune.radii[i]));
        }
        for i in 0..2 {
            if !r.lost[i] {
                let ski = self.bodies[SKI + i].pose;
                if edge_load > 0. {
                    // Transfer weight onto the same low edge before the ski
                    // rolls flat. The centre line alone can still be clear.
                    let mut normal = ski.q.conjugate() * n;
                    normal.x = -normal.x.abs();
                    let base = clearance(ski.p, 0.);
                    let edge = self
                        .board
                        .edges
                        .into_iter()
                        .map(|p| base + normal.dot(p))
                        .fold(gap, fmin);
                    gap += (edge - gap) * edge_load;
                }
                for z in [self.board.edges[1].z, 0., self.board.edges[3].z] {
                    let at = ski.point(DVec3::Z * z);
                    gap = fmin(gap, clearance(at, 0.));
                }
            }
            gap = fmin(gap, clearance(self.boot(i).p, ANKLE.y));
        }
        let spare = fmax(gap - 0.012, 0.) * ease(0., 0.30) + fmin(gap + deep * n.y + 0.01, 0.);
        // A swinging heel can replace a hand as the lowest point in one
        // tick. The new contact changes the force on the hips, not their
        // velocity. Give the new support about 60 ms to take the load.
        let rate = 34.;
        r.support_speed += h * rate * (rate * (spare - r.support) - 2. * r.support_speed);
        r.support += h * clamp(r.support_speed, -1.45, 1.40);
        let correction = r.support * (1. - ease(0.56, 0.82));
        // As the knees come under the skier, transfer the weight onto two
        // bases. Stop short of full static sink so the first live ski step
        // can finish loading the edges. The skier may cross a snow boundary.
        if part > 0.5 {
            terrain.profile(r.end.x, r.end.z, &mut self.profile);
            let depth = if self.profile.crust_break > 0. {
                0.
            } else {
                self.profile.depth_at(r.pressure * n.y).min(0.09)
            };
            let target = ease(0.5, 0.86) * depth / n.y.max(0.7);
            r.sink += clamp(target - r.sink, -h, h);
        }
        for (i, b) in self.bodies.iter_mut().enumerate() {
            if i < SKI || !r.lost[i - SKI] {
                b.pose.p -= n * correction;
            }
            if i < SKI || !r.lost[i - SKI] || part >= Self::SKI_RETURN[1] {
                b.pose.p.y -= r.sink;
            }
        }
    }

    /// Lets a limb turn from its old pose to the new one as fast as it can.
    fn follow(&mut self, i: usize, old: &[Pose; N], most: f64, brake: f64) {
        let j = self.joints[i - 1];
        let q = turn_limb(old[i].q, self.bodies[i].pose.q, most, brake);
        let parent = self.bodies[j.parent].pose.q;
        self.hang(i, j.limit.project(parent.conjugate() * q));
    }

    /// Hangs a part on the one that carries it, turned by `q` against it.
    fn hang(&mut self, i: usize, q: DQuat) {
        let j = self.joints[i - 1];
        let parent = self.bodies[j.parent].pose;
        let q = (parent.q * q).normalize();
        self.bodies[i].pose = Pose::new(parent.point(j.a) - q * j.b, q);
    }
}

/// Turns from one pose toward another, by `most` radians at the most.
fn toward(from: DQuat, to: DQuat, most: f64) -> DQuat {
    turn_limb(from, to, most, 0.)
}

fn turn_limb(from: DQuat, to: DQuat, most: f64, brake: f64) -> DQuat {
    let angle = 2. * acos(clamp(fmax(from.dot(to), -from.dot(to)), 0., 1.));
    from.slerp(to, fmin(most / fmax(angle, fmax(brake, 1e-9)), 1.))
}

/// A ski lying upside down and backwards cannot pitch end over end
/// through the ground. Swing the tips around the snow normal while
/// rolling the bases down, sharing one angular speed limit between them.
fn turn_on_snow(from: DQuat, to: DQuat, n: DVec3, room: f64, most: f64) -> DQuat {
    let (a, b) = (from * DVec3::Z, to * DVec3::Z);
    let swing = crate::math::atan2(n.dot(a.cross(b)), a.reject_from(n).dot(b));
    let roll = DQuat::from_axis_angle(n, -swing) * to;
    let angle = swing.abs() + from.angle_between(roll);
    let t = fmin(most / fmax(angle, 1e-9), 1.);
    let turned = DQuat::from_axis_angle(n, swing * t) * from.slerp(roll, t);
    toward(from, flatten(turned, n, room), most)
}

/// Tilts a ski up until neither end is deeper than `room` below its middle.
fn flatten(q: DQuat, n: DVec3, room: f64) -> DQuat {
    limit_pitch(q, n, room / 0.85)
}

fn limit_pitch(q: DQuat, n: DVec3, most: f64) -> DQuat {
    let f = q * DVec3::Z;
    let most = clamp(most, 0., 1.);
    let up = f.dot(n);
    let want = clamp(up, -most, most);
    if up == want {
        return q;
    }
    let along = (f - n * up).normalize_or(n.any_orthonormal_vector());
    let to = along * crate::math::sqrt(1. - want * want) + n * want;
    DQuat::from_rotation_arc(f, to) * q
}

/// Moves the ground point and all that stands on it over the snow.
fn shift(terrain: &dyn Terrain, floor: &mut DVec3, by: DVec3, poses: &mut [Pose; N]) {
    let to = *floor + by;
    let to = to.with_y(terrain.height(to.x, to.z));
    let by = to - *floor;
    *floor = to;
    for p in poses {
        p.p += by;
    }
}

impl Rise {
    /// The foot on the bracing side takes the weight first. With one
    /// ski already on, step onto the other at the end of the same beat.
    fn latch(&self, side: usize) -> f64 {
        if self.lost == [true; 2] && side == self.low {
            BACK - 0.11
        } else {
            BACK
        }
    }

    fn seating(&self, side: usize, part: f64) -> f64 {
        smoothstep(TOE_IN, self.latch(side), part)
    }

    /// Bring the toe forward into the jaws, then pivot about the front
    /// lug until the heel presses flat. The sole is 10 cm below the ankle.
    fn step_in(&self, side: usize, goal: Pose, part: f64) -> Pose {
        let remaining = self.latch(side) - part;
        let toe = DVec3::new(0., -0.10, 0.195);
        // Keep the trailing sole beside its ski until the first toe
        // takes the weight. Lift clear of the heel piece before crossing.
        let trail = self.lost == [true; 2] && side != self.low;
        let lift = if trail {
            smoothstep(Ragdoll::ON_FEET[0], 0.56, part)
        } else {
            1.
        };
        let out = if side == 0 { 0.12 } else { -0.12 };
        let beside = if trail {
            out * smoothstep(0.08, 0.18, remaining)
        } else {
            0.
        };
        let reach = smoothstep(0.095, 0.17, remaining);
        let high = 0.065 * lift * reach - 0.045 * (1. - lift);
        let approach = DVec3::new(beside, high, -0.05 * reach);
        // Carry the sole nearly level, then tip it into the toe piece.
        let pitch = (0.28 - 0.19 * reach) * lift * smoothstep(0., 0.08, remaining);
        let heel = DQuat::from_rotation_x(pitch);
        let ankle = ANKLE + approach + toe - heel * toe;
        Pose::new(goal.point(ankle), goal.q * heel)
    }

    /// Give the drawn legs the actual stance they will ski away from.
    /// The collision legs stop at 85.5 cm and can leave the downhill
    /// ski short of its mark on a traverse.
    pub(super) fn stance(&self, side: usize, part: f64, ski: &mut Pose, boot: &mut Pose) {
        let mut goal = self.to[SKI + side];
        goal.p.y -= self.sink;
        if self.standing {
            *boot = Pose::new(ski.point(ANKLE), ski.q);
        } else if self.lost[side] {
            // Aim at the final print, independently of the loose ski.
            // Once back in view the binding stays put under the boot.
            let [away, here] = Ragdoll::SKI_RETURN;
            if part > away {
                *ski = ski.mix(&goal, smoothstep(away, here, part));
            }
            let align = Ragdoll::lining_up(part);
            if align > 0. {
                *boot = boot.mix(&self.step_in(side, goal, part), align);
            }
        } else if part > BACK {
            *ski = ski.mix(&goal, smoothstep(BACK, 1., part));
            *boot = Pose::new(ski.point(ANKLE), ski.q);
        }
    }

    /// Horizontal speed `part` of the way up: from the slide into the skis.
    fn glide(&self, part: f64) -> DVec3 {
        // Lose the last of a stopped slide before loading the glove.
        // Follow a continuous arc even when the tips began uphill.
        let brake = if self.speed[1] == 0. { BRAKE } else { 1. };
        let speed = self.speed[0] + (self.speed[1] - self.speed[0]) * smoothstep(0., brake, part);
        DQuat::from_rotation_y(self.yaw * smoothstep(0., 1., part)) * self.way * speed
            + self.roll * smoothstep(BACK, 1., part)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        sim::{Setup, Sim},
        ski::{SkiPreset, SkiShape},
        snow::SnowPreset,
        terrain::{Obstacle, ObstacleKind},
        test_hill::Plane,
    };

    fn short_rig(hill: &Plane, spawn: Spawn) -> (Ragdoll, CrashStart) {
        let setup = Setup {
            ski: SkiPreset::UltraCompact,
            ..Default::default()
        };
        let skier = Sim::new(hill, spawn, setup).skier;
        let stance = CrashStart {
            upper: skier.upper,
            pelvis: skier.pelvis,
            feet: skier.feet,
            attached: [true; 2],
            seed: 0,
        };
        let rig = Ragdoll::fit(
            &stance,
            CrashTuning::default(),
            Box::new(board::Board::new(&skier.skis[0].shape)),
        );
        (rig, stance)
    }

    #[test]
    fn raised_tips_come_down_with_the_shins() {
        let hill = Plane::preset(0., SnowPreset::FirmGroomed);
        let spawn = Spawn {
            heading: DVec3::X,
            ..Default::default()
        };
        let (rig, stance) = short_rig(&hill, spawn);
        let rise = |attached: [bool; 2], pelvis: Pose| {
            let mut rag = rig.clone();
            rag.attached = attached;
            rag.bodies[0].pose = pelvis;
            let joints = Stance {
                spine: [0.2, 0., 0.],
                neck: [0.; 3],
                arms: [[0.4, 0.4, 0., 0.3]; 2],
                legs: [[0.7, 0.15, 0., 0.75, 0.26]; 2],
            }
            .joints();
            for (i, q) in joints.into_iter().enumerate().skip(1) {
                rag.hang(i, q);
            }
            rag.begin_rise(&hill, spawn, &stance);
            let mut worst = 0_f64;
            let mut latches = [0; 2];
            for _ in 0..1500 {
                rag.climb(&hill, 0.001, |event| {
                    if let SimEvent::BindingLatch { ski } = event {
                        latches[ski] += 1;
                    }
                });
                worst = worst.max(rag.limit_error());
                if rag.up().is_some() {
                    break;
                }
            }
            assert!(rag.up().is_some());
            assert_eq!(rag.attached(), [true; 2]);
            assert_eq!(latches, attached.map(|held| i32::from(!held)));
            2. * (0.5 * worst).asin().to_degrees()
        };

        // Lying back with the knees drawn up, about to turn across the hill.
        for attached in [[false, true], [true, false], [true; 2]] {
            let back = Pose::new(DVec3::Y * 0.16, DQuat::from_rotation_x(-PI * 0.5));
            let excess = rise(attached, back);
            assert!(excess < 20., "{attached:?} {excess:.1}° past the stop");
        }

        // Rolled onto one hip, the upper ski pointing up and back.
        // A ski that waited for the stepping foot would twist the other cuff.
        for right in [false, true] {
            let side = if right { 1. } else { -1. };
            let rotation = DQuat::from_rotation_y(PI * 0.5 + side * 2.4)
                * DQuat::from_rotation_x(-0.45)
                * DQuat::from_rotation_z(-side * 1.28);
            let hip = Pose::new(DVec3::Y * 0.18, rotation);
            let attached = [!right, right];
            let excess = rise(attached, hip);
            assert!(excess < 20., "{attached:?} {excess:.1}° past the stop");
        }
    }

    #[test]
    fn a_loaded_short_tail_lifts_before_the_ski_swings_around() {
        let hill = Plane::preset(42., SnowPreset::FirmGroomed);
        let n = hill.surface(0., 0.).normal();
        let shape = SkiShape::preset(SkiPreset::UltraCompact);
        // A banked edge can dig in between the rocker and the end even
        // when the centre of the running surface is above the snow.
        let depth = |pose: Pose| {
            let mut below = 0_f64;
            for j in 0..=180 {
                let z = shape.tail() + (shape.tip() - shape.tail()) * f64::from(j) / 180.;
                for x in [-shape.half_width(z), shape.half_width(z)] {
                    let p = pose.point(DVec3::new(x, shape.base(z), z));
                    below = below.max(-p.dot(n));
                }
            }
            below
        };
        for (held, bank) in (0..2).flat_map(|i| [(i, 0.), (i, -0.10), (i, 0.10)]) {
            let side = if held == 0 { -1. } else { 1. };
            let spawn = Spawn {
                heading: DVec3::new(-0.9 * side, 0., 0.436).normalize(),
                ..Default::default()
            };
            let (mut rag, stance) = short_rig(&hill, spawn);
            rag.mind.normal = n;
            rag.worst = 4.;
            rag.attached[1 - held] = false;
            // Resting on the lower hip with the retained tail pressed
            // into the slope and the tip raised, facing back up the run.
            let roll = DQuat::from_rotation_x(hill.slope)
                * DQuat::from_rotation_y(1.16 * side)
                * DQuat::from_rotation_x(-0.32)
                * DQuat::from_rotation_z(-1.28 * side);
            rag.bodies[0].pose = Pose::new(n * 0.18, roll);
            let mut rest = Stance {
                spine: [0.56, -0.1 * side, -0.1 * side],
                neck: [0.4, 0., 0.],
                arms: [[1.1, 0.3, 0.3, 0.65], [0.65, -0.2, -0.7, 1.]],
                legs: [[0.9, 0., 0.1, 0.6, 0.26], [0.83, 0.06, 0., 0.98, 0.26]],
            };
            if held == 0 {
                rest.legs.swap(0, 1);
                rest.arms.swap(0, 1);
            }
            let ski = SKI + held;
            let mut joints = rest.joints();
            joints[ski] *= DQuat::from_rotation_z(side * bank);
            for (i, q) in joints.into_iter().enumerate().skip(1) {
                rag.hang(i, q);
            }
            // The low edge carries the load even with the centre clear.
            // Leave a little play in the rolled starts for the joint to take up.
            if bank != 0. {
                rag.bodies[ski].pose.p += n * 0.003;
            }
            let initial = rag.bodies[ski].pose;
            let load = depth(initial);
            let expected = if bank == 0. {
                0.025..0.035
            } else {
                0.015..0.040
            };
            assert!(
                expected.contains(&load),
                "{held} bank {bank} started {load} m deep"
            );
            for j in 0..=90 {
                let z = shape.tail() * f64::from(j) / 90.;
                assert!(initial.point(DVec3::new(0., shape.base(z), z)).dot(n) > 0.);
            }
            rag.begin_rise(&hill, spawn, &stance);
            let mut blended = false;
            let mut latches = [0; 2];
            let mut deep = 0;
            for ms in 1..=1500 {
                rag.climb(&hill, 0.001, |event| {
                    if let SimEvent::BindingLatch { ski } = event {
                        latches[ski] += 1;
                    }
                });
                let part = rag.rising();
                let p = rag.bodies[ski].pose;
                assert!(rag.attached()[held]);
                assert_eq!(latches[held], 0);
                assert_eq!(latches[1 - held], i32::from(part > BACK));
                let ankle = rag.bodies[SHANK[held]].pose.point(binding::ANKLE_ON_SHIN);
                if part >= 0.24 {
                    let gap = ankle.distance(p.point(ANKLE));
                    assert!(gap < 1e-9, "{held} at {ms} ms separated by {gap} m");
                }
                // After the heel locks the snapshot and snow use a stance
                // that blends away from the collision leg on a traverse.
                if part > BACK {
                    let (contact, boot) = rag.stance(held);
                    let shown = depth(contact);
                    assert!(shown < 0.020, "{held} at {ms} ms settled {shown} m");
                    assert!(boot.p.distance(ankle) < 0.001);
                    let goal = stance.feet[held].pose.p - DVec3::Y * rag.settling();
                    blended |= contact.p.distance(goal) + 0.0001 < p.p.distance(goal);
                }
                let sunk = depth(p);
                if ms <= 200 {
                    assert!(sunk <= load + 0.001, "{held} at {ms} ms: {sunk}");
                }
                assert!(sunk < 0.06, "{held} at {ms} ms sank {sunk} m");
                deep += usize::from(sunk > 0.04);
                let excess = 2. * (0.5 * rag.limit_error()).asin().to_degrees();
                assert!(
                    excess < 20.,
                    "{held} at {ms} ms bent {excess:.1}° past the stop"
                );
                if rag.up().is_some() {
                    break;
                }
            }
            assert!(rag.up().is_some() && rag.attached() == [true; 2]);
            assert!(blended, "the held ski should ease into its final print");
            let goal = stance.feet[held].pose.p - DVec3::Y * rag.settling();
            assert!(rag.stance(held).0.p.distance(goal) < 1e-6);
            assert!(deep < 60, "{held} stayed over 4 cm deep for {deep} ms");
        }
    }

    #[test]
    fn a_loose_boot_slows_down_before_it_seats() {
        let target = DQuat::IDENTITY;
        let from = DQuat::from_rotation_x(0.1);
        let step = turn_limb(from, target, 0.013, 0.42);
        assert!(step.angle_between(from) < 0.004);
        assert!(step.angle_between(target) < from.angle_between(target));
        assert!(toward(from, target, 0.013).angle_between(from) > 0.012);
    }

    #[test]
    fn a_stopped_skier_sets_edges_across_the_hill_and_looks_beyond_the_first_four_metres() {
        let case = trial::cases().into_iter().find(|c| c.slope > 29.).unwrap();
        let rag = Ragdoll::from_skier(&case.start);
        let mut hill = case.ground();
        let first = rag.place(&hill, 0.).unwrap();
        assert!(first.heading.x.abs() > 0.8, "{:?}", first.heading);
        let p = DVec3::new(first.x, 0., first.z) + first.heading * 8.;
        hill.solid.push(Obstacle {
            kind: ObstacleKind::Tree,
            position: p.with_y(hill.height(p.x, p.z)),
            radius: 0.5,
            height: 5.,
            variant: 1,
        });
        let safe = rag.place(&hill, 0.).unwrap();
        assert!(safe.heading.dot(first.heading) < 0.98);
        assert_eq!(safe.speed, 0.);
    }

    #[test]
    fn get_up_rolls_down_a_clear_face_and_turns_away_from_a_tree() {
        let case = trial::cases().into_iter().find(|c| c.slope > 29.).unwrap();
        let mut hill = case.ground();
        hill.plane = Plane::preset(46., SnowPreset::Crust);
        hill.solid.clear();
        let mut rag = Ragdoll::from_skier(&case.start);
        for b in &mut rag.bodies {
            b.velocity = DVec3::ZERO;
        }
        rag.elapsed = 1.;
        rag.ask();
        let first = rag.place(&hill, 0.).unwrap();
        assert!(first.speed >= 2. && first.heading.z > 0.99, "{first:?}");
        hill.plane = Plane::preset(54., SnowPreset::Crust);
        let steep = rag.place(&hill, 0.).unwrap();
        assert!(steep.speed >= 2. && steep.heading.z > 0.99, "{steep:?}");
        hill.plane = Plane::preset(46., SnowPreset::Crust);
        let z = first.z + 8.;
        hill.solid.push(Obstacle {
            kind: ObstacleKind::Tree,
            position: DVec3::new(first.x, hill.height(first.x, z), z),
            radius: 0.5,
            height: 5.,
            variant: 1,
        });
        let safe = rag.place(&hill, 0.).unwrap();
        let mut sim = Sim::new(&hill, safe, Setup::default());
        let line = sim.skier.velocity().with_y(0.).normalize();
        assert!(
            line.z > 0.7 && line.x.abs() * 8. > 1.3 && safe.speed > 0.,
            "{safe:?}"
        );
        for _ in 0..2200 {
            sim.step(&hill, &crate::input::InputFrame::default());
            assert!(
                sim.fall().is_none(),
                "ran into tree on {line:?} at {:?}",
                sim.snapshot().com
            );
        }
        // A gap narrower than the skis must not become a launch lane.
        hill.solid.clear();
        for dx in [-0.95, 0.95] {
            hill.solid.push(Obstacle {
                kind: ObstacleKind::Tree,
                position: DVec3::new(first.x + dx, 0., first.z + 1.),
                radius: 0.3,
                height: 8.,
                variant: 1,
            });
        }
        assert_eq!(rag.place(&hill, 0.).unwrap().speed, 0.);
    }

    #[test]
    fn one_ski_does_not_go_between_two_close_trees() {
        let case = trial::cases().into_iter().find(|c| c.slope > 29.).unwrap();
        let mut rag = Ragdoll::from_skier(&case.start);
        let at = rag.whole().com;
        let mut hill = case.ground();
        // An opening of 1.05 m, one metre in front of the skier.
        for x in [-0.825, 0.825] {
            let p = at + DVec3::new(x, 0., 1.);
            hill.solid.push(Obstacle {
                kind: ObstacleKind::Tree,
                position: p.with_y(hill.height(p.x, p.z)),
                radius: 0.3,
                height: 9.,
                variant: 1,
            });
        }
        let through = DVec3::Z * 2.;
        assert_eq!(rag.squeeze(&hill, at, through), 0.);
        rag.attached = [true, false];
        assert!((rag.squeeze(&hill, at, through) - 0.55).abs() < 1e-9);
        // Stopping short of it, or going round.
        for step in [DVec3::Z * 0.8, DVec3::X * 2., DVec3::new(2.4, 0., 2.)] {
            assert_eq!(rag.squeeze(&hill, at, step), 0., "{step}");
        }
        hill.solid.pop();
        assert_eq!(rag.squeeze(&hill, at, through), 0.);
    }

    #[test]
    fn both_tails_clear_a_boulder_behind_the_boots() {
        // On a 44 degree pitch a 57 cm gap at the boots
        // still let a tail catch the rock 160 ms after standing up.
        let case = trial::cases().into_iter().find(|c| c.slope > 29.).unwrap();
        let mut rag = Ragdoll::from_skier(&case.start);
        for body in &mut rag.bodies {
            body.velocity = DVec3::ZERO;
        }
        let mut hill = case.ground();
        let first = rag.place(&hill, 0.).unwrap();
        let radius = 2.27;
        let centre = DVec3::new(first.x, 0., first.z) - first.heading * (radius + 0.57);
        hill.solid.push(Obstacle {
            kind: ObstacleKind::Rock,
            position: centre.with_y(hill.height(centre.x, centre.z)),
            radius,
            height: 0.,
            variant: Obstacle::PART,
        });
        let stand = rag.place(&hill, 0.).unwrap();
        // Allow for the width of the stance and the outside edge.
        let tail = DVec3::new(stand.x, 0., stand.z) - 0.9 * stand.heading;
        assert!(tail.distance(centre) > radius + 0.25, "{stand:?}");
    }

    #[test]
    fn returning_bindings_close_on_the_actual_boot() {
        use crate::{
            input::InputFrame,
            sim::{Setup, Sim},
        };
        let case = trial::cases()
            .into_iter()
            .find(|c| c.cause == trial::Cause::Release && c.slope > 24.)
            .unwrap();
        let ground = case.ground();
        let mut sim = Sim::new(&ground, Spawn::default(), Setup::default());
        sim.falls.get_up = true;
        sim.topple(&case.start);
        let mut open = [false; 2];
        let mut closed = false;
        for _ in 0..6000 {
            sim.step(&ground, &InputFrame::default());
            let Some(fall) = sim.fall() else { break };
            for (i, lost) in open.iter_mut().enumerate() {
                let ski = fall.bodies[SKI + i].pose;
                *lost |= !fall.attached[i];
                if *lost && fall.attached[i] {
                    assert!(ski.point(ANKLE).distance(fall.boot(i).p) < 1e-6);
                    closed = true;
                }
            }
        }
        assert!(closed);
    }
}
