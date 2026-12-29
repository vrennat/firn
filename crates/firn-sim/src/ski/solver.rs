//! Balances bending skis against the snow, once per tick (SPEC section 7.2).
//!
//! # How it works
//!
//! The snow is cut into slices 2 cm apart along the ski's path. Slices are fixed
//! in the world and the ski slides over them, so each slice remembers exactly
//! what the shovel did to it by the time the tail arrives.
//!
//! Each tick solves one implicit step for the body (6 unknowns) together with
//! the bent shape of every ski it carries. Contact is far too stiff for an
//! explicit step: a ski edge on ice is about 10⁸ N/m under a 15 kg foot.
//! Newton's method handles it, usually in two to four passes. Snow memory is
//! written once, after the solve.

use alloc::boxed::Box;
use alloc::vec::Vec;

use glam::{DMat3, DQuat, DVec3};
use serde::{Deserialize, Serialize};

use super::beam::{BAND, Banded, Beam, DOF, Interp, MAX_DOF, factor, multiply, solve_many};
use super::displacement::Displacement;
use super::shape::{CLAMP, SkiShape};
use crate::math::{G, Pose, clamp, exp, fabs, fmax, fmin, sqrt};
#[cfg(test)]
use crate::snow::contact::strip;
use crate::snow::contact::{Ground, StripLaw, StripLoad, strip_with_loads};
use crate::snow::profile::Loading;
use crate::snow::{CELL, ContactProfile, SnowTiles, SnowTuning, Spray};
use crate::terrain::Terrain;

/// Slices remembered per ski. At 2 cm that is about 5 m of groove.
const RING: usize = 256;
/// Strips across the base, so half a ski can sit in an old track.
const STRIPS: usize = 3;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SolverTuning {
    /// Spacing of snow slices, m.
    pub slice: f64,
    /// Beam elements per ski end.
    pub elements: usize,
    pub max_iterations: usize,
    /// Extra passes after convergence. For the "iterations" test only.
    pub min_iterations: usize,
    /// Stop when forces balance to this share of the load.
    pub balance: f64,
    /// SPEC section 6.5: elastic snow, for the comparison test only.
    pub elastic: bool,
    /// Distance the edge can shift before it slides, as a share of its depth.
    pub bristle: f64,
    /// How gradually snow yields, as a share of its strength.
    pub corner: f64,
    /// Internal damping of the ski, s. Force per unit bending rate over stiffness.
    pub ski_damping: f64,
    /// Most a slice can stiffen when unloading, N/m². Edge, base and boot sole
    /// give a little even on ice.
    pub ski_give: f64,
    /// Cap on snow damping, N·s/m². More is still correct but slower to solve.
    pub most_damping: f64,
    /// Fastest the snow pushes a ski out of itself, m/s. In 23 minutes of the player's
    /// skiing it did so at up to 4, and at 9 once as an edge caught.
    pub push_out: f64,
}

impl Default for SolverTuning {
    fn default() -> Self {
        Self {
            slice: 0.02,
            elements: 8,
            max_iterations: 12,
            min_iterations: 0,
            balance: 1.0e-5,
            elastic: false,
            bristle: 0.1,
            corner: 0.06,
            ski_damping: 2.0e-4,
            ski_give: 3.0e7,
            most_damping: 4.0e2,
            push_out: 5.0,
        }
    }
}

/// A rigid body that carries skis. The pose origin is a fixed body point (the
/// ski base under the boot, for a foot), not the centre of mass.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Body {
    pub pose: Pose,
    /// Velocity of the centre of mass, world, m/s.
    pub velocity: DVec3,
    /// World, rad/s.
    pub spin: DVec3,
    pub mass: f64,
    /// Principal inertia about the centre of mass, body axes, kg·m².
    pub inertia: DVec3,
    /// Centre of mass, body frame.
    pub centre: DVec3,
}

impl Body {
    pub fn com(&self) -> DVec3 {
        self.pose.point(self.centre)
    }

    /// Velocity of a world point fixed to the body.
    pub fn velocity_at(&self, world: DVec3) -> DVec3 {
        self.velocity + self.spin.cross(world - self.com())
    }

    pub fn kinetic(&self) -> f64 {
        let w = self.pose.q.conjugate() * self.spin;
        0.5 * self.mass * self.velocity.length_squared() + 0.5 * w.dot(self.inertia * w)
    }
}

/// Loads on a body from everything except the snow. Gravity is added by the
/// solver.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ExternalLoad {
    /// World, N.
    pub force: DVec3,
    /// World, about the centre of mass, N·m.
    pub torque: DVec3,
    /// Fraction of the edge deliberately released in a flat pivot, 0 to 1.
    /// Limits transverse resistance only. The base still carries the skier.
    pub edge_release: f64,
    /// How the load falls as the body moves away from its predicted position,
    /// body axes, order (translation, rotation). Includes damping over the
    /// time step. Lets stiff joints stay stable.
    pub stiffness: [[f64; 6]; 6],
}

/// What a slice of snow remembers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Slice {
    /// Index along the path. `i64::MIN` when unused.
    index: i64,
    /// Snow surface here: a point and a unit normal.
    origin: DVec3,
    normal: DVec3,
    ground: [Pack; STRIPS],
    crust_broken: bool,
    /// Plastic memory. `loaded` is false until the snow first yields.
    loaded: bool,
    force: f64,
    stiffness: f64,
    /// Offset across the base of the remembered contact, m, + left.
    offset: f64,
    /// World position of that contact when the snow last yielded, and the base
    /// normal at that moment.
    anchor: DVec3,
    anchor_normal: DVec3,
    /// Sideways bristle: where the holding part of the ski gripped, and which
    /// part that was, from -1 (left edge) through 0 (middle) to 1 (right edge).
    grip_anchor: DVec3,
    grip_part: f64,
    /// Where and how deep this slice was last written to the tiles.
    stamped_at: DVec3,
    stamped_depth: f64,
    stamped_s: f64,
    /// Snow over the top sheet when the ski first met this slice, m. A ski that
    /// comes in under the surface has snow above it. One that rode over the top
    /// and sank leaves an open trench.
    cover: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Pack {
    pack: f64,
    loose: f64,
}

/// Fixed geometry of a slice during one tick, and its latest contact result.
#[derive(Clone, Copy, Debug, Default)]
struct Station {
    slot: usize,
    s: f64,
    weight: f64,
    half: f64,
    /// How fast `half` grows toward the tip.
    taper: f64,
    base: f64,
    slope: f64,
    thick: f64,
    /// 0 is the middle, 1 the front beam, 2 the back beam.
    part: u8,
    it: Interp,
    start: (f64, f64),
    contact_depth: f64,
    paid: f64,
    pristine: bool,
    // Only valid when the corresponding strip has positive pack.
    packed: [Loading; STRIPS],
    jacobian: Option<[[f64; 3]; 3]>,
    // Results of the last evaluation.
    centre: DVec3,
    depth: [f64; 2],
    force: f64,
    /// The part of `force` the snow would keep if the ski stopped, and where.
    rest: f64,
    rest_offset: f64,
    loading: bool,
    contact_width: f64,
    stiffness: f64,
    normal: DVec3,
    side_axis: DVec3,
    grip: f64,
    /// Stretch of the bristle that is not momentum, N/m.
    grip_rest: f64,
    grip_stiff: f64,
    edge_at: DVec3,
    edge_part: f64,
    slipping: bool,
    failed: bool,
    lateral: f64,
    capacity: f64,
    slip: f64,
    rho: f64,
    crust_breaks: bool,
    /// Work spent pressing a square metre here from the surface down, J/m².
    pressed: f64,
    height: f64,
}

impl Station {
    /// The three old tracks and the profile stay fixed during Newton trials.
    /// Use the highest possible contact across the whole width. An intact
    /// crust or the elastic comparison can still carry load at the surface.
    fn prepare_ground(
        &mut self,
        slice: &Slice,
        profile: &ContactProfile,
        t: &SnowTuning,
        elastic: bool,
    ) {
        self.paid = 0.0;
        self.pristine = slice.ground.iter().all(|g| g.pack == 0.0 && g.loose == 0.0);
        if self.pristine {
            self.contact_depth = 0.0;
            return;
        }
        let crust = profile.crust_break > 0.0 && !slice.crust_broken;
        self.contact_depth = f64::INFINITY;
        for (j, ground) in slice.ground.iter().enumerate() {
            let mut depth = 0.0;
            if ground.pack > 0.0 {
                let top = profile.loading(ground.pack);
                self.packed[j] = top;
                if j == STRIPS / 2 {
                    self.paid = top.work;
                }
                if !elastic && !crust {
                    // Unloading cannot press before the spring reaches
                    // this depth. Loose debris can sit higher still.
                    depth = fmin(ground.pack, ground.pack - top.p / (t.r_u * top.slope));
                }
            }
            if ground.loose > 0.0 {
                depth = fmin(depth, ground.pack - ground.loose);
            }
            self.contact_depth = fmin(self.contact_depth, depth);
        }
    }

    /// The base or the sidewall presses on snow.
    fn touches(&self) -> bool {
        self.force > 0.0 || self.grip != 0.0
    }
}

/// Most the snow can resist sliding along the ski.
///
/// Friction is one part. The other is ploughing. Where the ski is widest at its
/// front, or its end is under the surface, fresh snow is pressed to full depth
/// at once. The work of pressing it is paid as drag. Without this a ski that
/// slides into fresh snow at depth would be held up by snow it never paid for.
#[derive(Clone, Copy, Debug, Default)]
struct Hold {
    /// N, against forward and against backward motion.
    limit: [f64; 2],
    /// Share of each that is ploughing, and its mean height above the boot.
    plough: [f64; 2],
    height: [f64; 2],
}

impl Hold {
    /// Force along the ski given stretch and speed, and how much it turns the
    /// boot about its sideways axis.
    fn pull(&self, stretch: f64, along: f64) -> (f64, f64) {
        let f = clamp(
            -HOLD_K * stretch - HOLD_C * along,
            -self.limit[0],
            self.limit[1],
        );
        let i = usize::from(f > 0.0);
        let share = if self.limit[i] > 0.0 {
            self.plough[i] / self.limit[i]
        } else {
            0.0
        };
        (f, f * share * self.height[i])
    }

    fn holds(&self, f: f64) -> bool {
        f > -self.limit[0] && f < self.limit[1]
    }
}

/// Stiffness and damping of snow gripping the base lengthwise, N/m and N·s/m.
const HOLD_K: f64 = 4.0e5;
const HOLD_C: f64 = 400.0;

/// Totals for one ski after a tick.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SkiReport {
    /// Snow force on the ski, world, N.
    pub force: DVec3,
    /// Snow torque about the boot centre, world, N·m.
    pub torque: DVec3,
    /// Along the snow normal, N.
    pub load: f64,
    /// In the snow plane across the ski, + left, N.
    pub side: f64,
    /// Share of `side` that comes from edge shear rather than base pressure.
    pub side_shear: f64,
    /// Along the ski, N. Negative is drag.
    pub drag: f64,
    /// Signed edge angle to the snow, rad. + turns right.
    pub edge_angle: f64,
    /// Sideways speed under the boot, + left, m/s.
    pub slip_speed: f64,
    pub forward_speed: f64,
    /// Depth of the deepest edge below the undisturbed surface: under the boot,
    /// front third, back third, m.
    pub depth_mid: f64,
    pub depth_front: f64,
    pub depth_back: f64,
    /// Share of sideways capacity in use, 0 to 1.
    pub grip_used: f64,
    /// The sideways force the snow under the ski could carry just now, N.
    pub side_limit: f64,
    /// kg/s
    pub spray_rate: f64,
    pub crust_broke: bool,
    pub contact: bool,
    pub iterations: usize,
    /// Force the last solve left out of balance, N. Near zero unless a hit was
    /// too hard to solve even in the smallest step.
    pub unbalanced: f64,
}

/// Contact at one slice, per metre of ski.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TracePoint {
    pub s: f64,
    /// Along the base normal, N/m.
    pub force: f64,
    /// Along the base, N/m.
    pub grip: f64,
    /// In the snow plane across the ski, + left, N/m, and its limit.
    pub lateral: f64,
    pub capacity: f64,
    /// Deepest edge, m.
    pub depth: f64,
    pub loading: bool,
    pub failed: bool,
    pub slipping: bool,
}

#[derive(Clone, Copy, Debug, Default)]
struct ShapeSample {
    half: f64,
    taper: f64,
    base: f64,
    slope: f64,
    thick: f64,
}

/// A ski and everything it remembers about the snow beneath it.
#[derive(Clone, Debug)]
pub struct Ski {
    pub shape: SkiShape,
    /// Ski frame in the body frame. Fixes the edge angle on the sled.
    pub mount: Pose,
    front: Beam,
    back: Beam,
    /// Deflection, slope and twist at each node, relative to the boot.
    bend: [[f64; MAX_DOF]; 2],
    /// How fast they change, per second.
    bend_rate: [[f64; MAX_DOF]; 2],
    table: Vec<ShapeSample>,
    table_step: f64,
    slices: Vec<Slice>,
    stations: Vec<Station>,
    /// Distance travelled along the ski, m.
    path: f64,
    /// Longitudinal friction bristle, m, and its trial value.
    glide: f64,
    stretch: f64,
    /// Resistance to sliding along the ski.
    hold: Hold,
    front_profile: ContactProfile,
    back_profile: ContactProfile,
    displacement: Displacement,
    /// Bend at the start of the step being solved.
    bend_start: [[f64; MAX_DOF]; 2],
    /// Slices replaced by the step being solved, so it can be undone.
    undo: Vec<(usize, Slice)>,
    /// Snow force and torque about the boot centre, world, from the last solve.
    wrench: [DVec3; 2],
    pub report: SkiReport,
    samples: usize,
    work: Box<Work>,
    /// Contact along the ski, tail to tip, for tests and graphs.
    pub trace: Vec<TracePoint>,
    pub record_trace: bool,
}

impl Ski {
    pub fn new(shape: SkiShape, mount: Pose, tuning: &SolverTuning) -> Self {
        let steps = 720;
        let table_step = shape.length / f64::from(steps);
        let table = (0..=steps)
            .map(|i| {
                let s = shape.tail() + f64::from(i) * table_step;
                let (base, slope) = shape.base_and_slope(s);
                let h = 1.0e-4;
                ShapeSample {
                    half: shape.half_width(s),
                    taper: (shape.half_width(s + h) - shape.half_width(s - h)) / (2.0 * h),
                    base,
                    slope,
                    thick: shape.thickness(s),
                }
            })
            .collect();
        let empty = Slice {
            index: i64::MIN,
            ..Slice::default()
        };
        Self {
            front: Beam::new(&shape, true, tuning.elements),
            back: Beam::new(&shape, false, tuning.elements),
            shape,
            mount,
            bend: [[0.0; MAX_DOF]; 2],
            bend_rate: [[0.0; MAX_DOF]; 2],
            table,
            table_step,
            slices: alloc::vec![empty; RING],
            stations: Vec::with_capacity(RING),
            path: 0.0,
            glide: 0.0,
            stretch: 0.0,
            hold: Hold::default(),
            front_profile: ContactProfile::default(),
            back_profile: ContactProfile::default(),
            displacement: Displacement::default(),
            bend_start: [[0.0; MAX_DOF]; 2],
            undo: Vec::with_capacity(RING),
            wrench: [DVec3::ZERO; 2],
            report: SkiReport::default(),
            samples: 0,
            work: Box::new(Work::new()),
            trace: Vec::new(),
            record_trace: false,
        }
    }

    /// Extent of the loaded edge on the last tick, in metres from the boot.
    pub(crate) fn contact_span(&self) -> Option<[f64; 2]> {
        let mut loaded = self.stations.iter().filter(|st| st.touches());
        let first = loaded.next()?.s;
        Some(loaded.fold([first; 2], |[a, b], st| [fmin(a, st.s), fmax(b, st.s)]))
    }

    /// Forgets the snow. Call after moving the ski by hand.
    pub fn reset(&mut self) {
        for s in &mut self.slices {
            s.index = i64::MIN;
        }
        self.bend = [[0.0; MAX_DOF]; 2];
        self.bend_rate = [[0.0; MAX_DOF]; 2];
        self.glide = 0.0;
        self.path = 0.;
        self.stretch = 0.;
        self.wrench = [DVec3::ZERO; 2];
        self.displacement = Displacement::default();
        self.hold = Hold::default();
        self.report = SkiReport::default();
        self.samples = 0;
    }

    /// Station evaluations in the last body step, including rejected attempts.
    pub fn samples(&self) -> usize {
        self.samples
    }

    /// Snow lifted but not yet thrown, kg. Part of the conserved total.
    pub fn pending_mass(&self) -> f64 {
        self.displacement.mass()
    }

    /// Return lifted snow to its source before moving the ski.
    pub(crate) fn settle_snow(&mut self, tiles: &mut SnowTiles) {
        self.displacement.settle(tiles);
    }

    /// Bent base height above the boot plane, and twist, at `s`.
    pub fn deflection(&self, s: f64) -> (f64, f64) {
        let base = self.sample(s).base;
        if fabs(s) <= CLAMP {
            return (base, 0.0);
        }
        let (beam, q) = if s > 0.0 {
            (&self.front, &self.bend[0])
        } else {
            (&self.back, &self.bend[1])
        };
        let it = beam.interp(s);
        (base + it.bend(q), it.twist(q))
    }

    #[inline]
    fn sample(&self, s: f64) -> ShapeSample {
        let u = clamp(
            (s - self.shape.tail()) / self.table_step,
            0.0,
            (self.table.len() - 1) as f64 - 1.0e-9,
        );
        let i = u as usize;
        let t = u - i as f64;
        let (a, b) = (self.table[i], self.table[i + 1]);
        ShapeSample {
            half: a.half + (b.half - a.half) * t,
            taper: a.taper + (b.taper - a.taper) * t,
            base: a.base + (b.base - a.base) * t,
            slope: a.slope + (b.slope - a.slope) * t,
            thick: a.thick + (b.thick - a.thick) * t,
        }
    }

    /// Finds or creates the slices under the ski for this tick.
    fn gather(
        &mut self,
        pose: &Pose,
        terrain: &dyn Terrain,
        tiles: &mut SnowTiles,
        t: &SnowTuning,
        tuning: &SolverTuning,
    ) {
        let (tail, tip) = (self.shape.tail(), self.shape.tip());
        // Every slice under the ski needs its own place in the ring.
        let ds = fmax(tuning.slice, self.shape.length / (RING - 8) as f64);
        let first = libm::ceil((self.path + tail) / ds) as i64;
        let last = libm::floor((self.path + tip) / ds) as i64;
        // Only rewrite geometry here. evaluate overwrites the contact
        // results on each trial, including the first one.
        let indices = first..=last;
        self.stations
            .resize_with(indices.clone().count(), Station::default);
        for (i, index) in indices.enumerate() {
            let s = index as f64 * ds - self.path;
            let shape = self.sample(s);
            let st = &mut self.stations[i];
            st.slot = index.rem_euclid(RING as i64) as usize;
            st.s = s;
            // Ease in and out at the ends so a slice never pops.
            st.weight =
                ds * clamp((s - tail) / ds + 0.5, 0.0, 1.0) * clamp((tip - s) / ds + 0.5, 0.0, 1.0);
            st.half = shape.half;
            st.taper = shape.taper;
            st.base = shape.base;
            st.slope = shape.slope;
            st.thick = shape.thick;
            st.part = 0;
            st.start = (0.0, 0.0);
            if s > CLAMP {
                st.part = 1;
                st.it = self.front.interp(s);
            } else if s < -CLAMP {
                st.part = 2;
                st.it = self.back.interp(s);
            }
            if st.part != 0 {
                let q = &self.bend[usize::from(st.part) - 1];
                st.start = (st.it.bend(q), st.it.twist(q));
            }
            let height = shape.base + st.start.0;
            let centre = pose.point(DVec3::new(0.0, height, s));
            let slice = &mut self.slices[st.slot];
            if slice.index != index {
                self.undo.push((st.slot, *slice));
                *slice = Slice {
                    index,
                    stamped_s: s,
                    ..Slice::default()
                };
                read_ground(slice, centre, pose.left(), st.half, terrain, tiles, t);
                let top = centre + pose.up() * st.thick;
                slice.cover = fmax((slice.origin - top).dot(slice.normal), 0.0);
            } else {
                // Sliding sideways brings new snow under the slice.
                let off = centre - slice.origin;
                let moved = off - slice.normal * off.dot(slice.normal);
                if moved.length_squared() > 0.03 * 0.03 {
                    self.undo.push((st.slot, *slice));
                    read_ground(slice, centre, pose.left(), st.half, terrain, tiles, t);
                    slice.loaded = false;
                }
            }
            let profile = if s >= 0.0 {
                &self.front_profile
            } else {
                &self.back_profile
            };
            st.prepare_ground(slice, profile, t, tuning.elastic);
        }
    }
}

/// Reads the snow surface and old tracks under a slice.
fn read_ground(
    slice: &mut Slice,
    centre: DVec3,
    left: DVec3,
    half: f64,
    terrain: &dyn Terrain,
    tiles: &SnowTiles,
    _t: &SnowTuning,
) {
    (slice.origin, slice.normal) = terrain.touch(centre);
    slice.crust_broken = false;
    for (i, g) in slice.ground.iter_mut().enumerate() {
        // Strip 0 is on the left.
        let at = centre + left * half * (2.0 / 3.0) * (1.0 - i as f64);
        let c = tiles.cell(at.x, at.z);
        *g = Pack {
            pack: f64::from(c.packed),
            loose: f64::from(c.loose),
        };
        slice.crust_broken |= c.broken;
    }
}

/// Contact forces and stiffness of one ski, in ski axes about the boot centre.
#[derive(Clone, Debug)]
struct Assembly {
    /// Force and torque.
    wrench: [f64; 6],
    /// `d(wrench)/d(motion)`, negated so it is positive when stiff.
    rigid: [[f64; 6]; 6],
    /// Contact stiffness in beam unknowns.
    band: [Banded; 2],
    /// Force in beam unknowns.
    nodal: [[f64; MAX_DOF]; 2],
    /// Beam forces from sideways motion and yaw.
    side: [[[f64; 2]; MAX_DOF]; 2],
    /// Sideways force and yaw torque from beam motion.
    side_out: [[[f64; 2]; MAX_DOF]; 2],
}

impl Assembly {
    fn new() -> Self {
        Self {
            wrench: [0.0; 6],
            rigid: [[0.0; 6]; 6],
            band: [[[0.0; BAND]; MAX_DOF]; 2],
            nodal: [[0.0; MAX_DOF]; 2],
            side: [[[0.0; 2]; MAX_DOF]; 2],
            side_out: [[[0.0; 2]; MAX_DOF]; 2],
        }
    }

    fn clear(&mut self, dofs: usize) {
        self.wrench = [0.0; 6];
        self.rigid = [[0.0; 6]; 6];
        for e in 0..2 {
            for i in 0..dofs {
                self.band[e][i] = [0.0; BAND];
                self.nodal[e][i] = 0.0;
                self.side[e][i] = [0.0; 2];
                self.side_out[e][i] = [0.0; 2];
            }
        }
    }
}

/// Smaller of two values with the corner rounded over a width `h`, and the
/// share of each side in the slope. Sharp corners make Newton's method cycle.
#[inline]
fn round_min(a: f64, b: f64, h: f64) -> (f64, f64, f64) {
    let gap = b - a;
    if gap >= h {
        (a, 1.0, 0.0)
    } else if gap <= -h {
        (b, 0.0, 1.0)
    } else {
        let u = h - fabs(gap);
        let low = fmin(a, b) - u * u / (4.0 * h);
        // Slope share moves evenly from one side to the other.
        let wa = 0.5 + 0.5 * gap / h;
        (low, wa, 1.0 - wa)
    }
}

struct Frame {
    x: DVec3,
    y: DVec3,
    z: DVec3,
    origin: DVec3,
    /// Velocity of the boot centre and spin, world.
    velocity: DVec3,
    spin: DVec3,
}

/// Initial loading with known endpoints. Adjacent strips and the
/// sidewall share these. Preserve strip's rounding, including its
/// moment divisions, so both paths give the same forces.
#[inline]
fn fresh_strip(
    profile: &ContactProfile,
    a: &Loading,
    b: &Loading,
    deep: f64,
    shallow: f64,
    width: f64,
) -> StripLoad {
    let span = fmax(deep - shallow, 1.0e-12);
    let run = width / span;
    let lo = fmax(0.0, shallow);
    let d = deep - lo;
    let w = if span < 1.0e-9 { width } else { d * run };
    let force = if d < 0.2 * deep {
        let mid = if lo == deep {
            a.p
        } else {
            profile.pressure(0.5 * (deep + lo))
        };
        w * (a.p + 4.0 * mid + b.p) / 6.0
    } else {
        run * (a.work - b.work)
    };
    let slope = if d < 1.0e-6 {
        a.slope * w
    } else {
        (a.p - b.p) / d * w
    };
    let sum = a.p + b.p;
    let c = if sum > 0.0 {
        w * (a.p + 2.0 * b.p) / (3.0 * sum)
    } else {
        0.5 * w
    };
    StripLoad {
        force,
        arm: if force > 0.0 { force * c / force } else { 0.0 },
        slope,
        slope_arm: if slope > 0.0 {
            slope * (0.5 * w) / slope
        } else {
            0.0
        },
        fresh: w,
    }
}

/// Evaluates every slice under a ski at a trial position.
#[inline(never)]
fn evaluate(
    ski: &mut Ski,
    frame: &Frame,
    slip_velocity: &Frame,
    release: f64,
    snow: &SnowTuning,
    tuning: &SolverTuning,
    dt: f64,
) -> f64 {
    let mut friction = 0.0;
    let mut carried = 0.0;
    let out = &mut ski.work.part;
    out.clear(ski.front.dofs().max(ski.back.dofs()));
    let mut law = StripLaw {
        r_u: snow.r_u,
        debris_k: snow.debris_k,
        crust: None,
    };
    let mut last_normal = DVec3::ZERO;
    let mut lateral_axis = frame.x;
    let (mut nx, mut ny) = (0.0, 0.0);
    for st in &mut ski.stations {
        let slice = &ski.slices[st.slot];
        // Deflection, slope, twist, and how fast deflection and twist change.
        let (w, dw, twist, w_rate, twist_rate) = match st.part {
            0 => (0.0, 0.0, 0.0, 0.0, 0.0),
            p => {
                let q = &ski.bend[usize::from(p) - 1];
                let w = st.it.bend(q);
                let t = st.it.twist(q);
                (
                    w,
                    st.it.slope(q),
                    t,
                    (w - st.start.0) / dt,
                    (t - st.start.1) / dt,
                )
            }
        };
        let height = st.base + w;
        let slope = st.slope + dw;
        let centre = frame.origin + frame.y * height + frame.z * st.s;
        let c = 1.0 / sqrt(1.0 + twist * twist);
        let n = slice.normal;
        // After a tumble the top sheet meets the snow instead of the base. A ski
        // has nearly the same section either way up, so turn the axes over.
        let up = (frame.y - frame.x * twist) * c;
        let face = if up.dot(n) < 0.0 { -1.0 } else { 1.0 };
        let across = (frame.x + frame.y * twist) * (c * face);
        let up = up * face;

        let mid = (slice.origin - centre).dot(n);
        let lean = across.dot(n);
        let depth_left = mid - st.half * lean;
        let depth_right = mid + st.half * lean;
        st.depth = [depth_left, depth_right];
        st.side_axis = across;
        st.jacobian = None;
        st.force = 0.0;
        st.loading = false;
        st.grip = 0.0;
        st.slipping = false;
        st.failed = false;
        st.lateral = 0.0;
        st.capacity = 0.0;
        st.crust_breaks = false;
        st.pressed = 0.0;
        st.height = height;
        let deep = fmax(depth_left, depth_right);
        if deep <= st.contact_depth {
            continue;
        }
        let profile = if st.s >= 0.0 {
            &ski.front_profile
        } else {
            &ski.back_profile
        };
        let mu = profile.mu;

        // First loading, strip by strip from the deep edge.
        let right_deep = depth_right >= depth_left;
        // Offset across the base of a point `u` metres in from the deep edge.
        let sign = if right_deep { 1.0 } else { -1.0 };
        let width = 2.0 * st.half / STRIPS as f64;
        let shallow = fmin(depth_left, depth_right);
        let step = (deep - shallow) / STRIPS as f64;
        law.crust = (profile.crust_break > 0.0 && !slice.crust_broken)
            .then_some((profile.crust_k, profile.crust_break));
        let deep_load = profile.loading(deep);
        let (mut f, mut m, mut k, mut km, mut kmm, mut fresh, mut touch) =
            (0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
        let mut endpoint = (deep, deep_load);
        // On an edge, the first strip often contains all of the
        // contact. Only a berm can reach above the undisturbed surface.
        let strips = if st.pristine && deep <= step {
            1
        } else {
            STRIPS
        };
        for j in 0..strips {
            let d0 = deep - step * j as f64;
            let index = if right_deep { STRIPS - 1 - j } else { j };
            let g = slice.ground[index];
            let g = if tuning.elastic || st.pristine {
                Ground::default()
            } else {
                Ground {
                    pack: g.pack,
                    loose: g.loose,
                }
            };
            // Another strip may still reach a berm.
            if d0 <= 0.0 && d0 <= g.pack - g.loose {
                continue;
            }
            let d1 = d0 - step;
            // Below the old track floor the entire strip is loading new
            // snow. At the floor itself the unloading spring can still act.
            let load = if law.crust.is_none()
                && (st.pristine || (g.loose == 0.0 && (g.pack == 0.0 || d1 > g.pack)))
            {
                // Subtracting the step twice may round differently from
                // subtracting twice the step. Share only identical depths.
                let a = if d0 == endpoint.0 {
                    endpoint.1
                } else {
                    profile.loading(d0)
                };
                let b = if d1 == d0 { a } else { profile.loading(d1) };
                endpoint = (d1, b);
                fresh_strip(profile, &a, &b, d0, d1, width)
            } else {
                let a = if j == 0 {
                    deep_load
                } else {
                    profile.loading(d0)
                };
                let top = if g.pack > 0.0 {
                    &st.packed[index]
                } else {
                    &Loading::default()
                };
                strip_with_loads(profile, &law, g, d0, d1, width, (&a, top))
            };
            let start = width * j as f64;
            let at = sign * (start + load.arm - st.half);
            let at_k = sign * (start + load.slope_arm - st.half);
            f += load.force;
            m += load.force * at;
            k += load.slope;
            km += load.slope * at_k;
            kmm += load.slope * (at_k * at_k + load.fresh * load.fresh / 12.0);
            fresh += load.fresh;
            touch = start + fmin(width, 2.5 * load.arm);
        }
        if f <= 0.0 {
            continue;
        }
        if let Some((_, limit)) = law.crust {
            let most = limit * (fresh + snow.crust_spread);
            if f > most {
                let r = most / f;
                f = most;
                m *= r;
                k *= 0.05;
                km *= 0.05;
                kmm *= 0.05;
                st.crust_breaks = true;
            }
        }
        let offset = m / f;
        let tilt = 1.0 / sqrt(1.0 + slope * slope);
        let normal = (up - frame.z * (slope * face)) * tilt;
        st.normal = normal;
        st.centre = centre;

        // How force `F` and roll moment respond to slice motion (sideways, up,
        // roll), as `-dF` and `-dM`.
        // Adjacent slices on constant slopes share a lateral frame.
        if n != last_normal {
            (nx, ny) = (n.dot(frame.x), n.dot(frame.y));
            lateral_axis = n.cross(frame.z).normalize_or(frame.x);
            last_normal = n;
        }
        let ny_roll = ny * face;
        let mut df = [k * nx, k * ny, km * ny_roll];
        let mut dm = [km * nx, km * ny, kmm * ny_roll];

        let r = centre - frame.origin;
        let v = frame.velocity + frame.spin.cross(r);
        // Speed into the snow at the middle of the base, and how much faster a
        // point to the left of it comes down.
        let lift = normal.dot(frame.y);
        let sinking = -v.dot(normal) - w_rate * lift;
        let rolling = -frame.spin.cross(across).dot(normal) - twist_rate * lift * face;
        let facing = [normal.dot(frame.x), normal.dot(frame.y)];

        // Unloading follows the stiff line from the last yield.
        let mut loading = true;
        let mut fresh_share = 1.0;
        // How that share changes with motion, while part way.
        let mut share_rate = [0.0; 3];
        let (mut force, mut roll) = (f, m);

        // Memory of a push in another direction means nothing to this face.
        let known = slice.loaded && slice.anchor_normal.dot(normal) > 0.7;
        if known && !tuning.elastic {
            let at = centre + across * slice.offset;
            let away = (at - slice.anchor).dot(slice.anchor_normal);
            // Pressed snow is a poor spring: it loses energy as it flexes.
            let loss = fmin(snow.damping * slice.stiffness, tuning.most_damping);
            let trial =
                slice.force - slice.stiffness * away + loss * (sinking + rolling * slice.offset);
            let (low, wa, wb) = round_min(trial, f, tuning.corner * f);
            loading = trial > f;
            fresh_share = wb;
            // Round the corner where the ski lifts off as well.
            let (below, _, gone) = round_min(-low, 0.0, tuning.corner * f);
            let touch = 1.0 - gone;
            let o = slice.offset;
            force = -below;
            roll = force * (wa * o + wb * offset);
            let stiff = touch * wa * slice.stiffness;
            let wb = touch * wb;
            let lossy = touch * wa * loss / dt;
            let el = [
                stiff * slice.anchor_normal.dot(frame.x) + lossy * facing[0],
                stiff * slice.anchor_normal.dot(frame.y) + lossy * facing[1],
                (stiff + lossy) * o,
            ];
            if wa > 0.0 && wa < 1.0 {
                for i in 0..3 {
                    share_rate[i] = (el[i] / wa - df[i]) * 0.5 / (tuning.corner * f);
                }
            }
            for i in 0..3 {
                df[i] = wb * df[i] + el[i];
                dm[i] = wb * dm[i] + el[i] * o;
            }
        }

        st.rest = force;
        st.rest_offset = if force > 0.0 { roll / force } else { offset };

        // Rate hardening and inertia of snow being pressed for the first time.
        let closing = sinking + rolling * offset;
        if fresh_share > 0.0 && fresh > 0.0 {
            let fresh = fresh * fresh_share;
            if closing > 0.0 {
                let rho = deep_load.rho;
                let rate = snow.c_rate * rho;
                let extra = (rate + snow.inertia * rho * closing) * closing * fresh;
                force += extra;
                roll += extra * offset;
                for i in 0..3 {
                    let v = extra / fresh_share * share_rate[i];
                    df[i] += v;
                    dm[i] += v * offset;
                }
                let damp = (rate + 2.0 * snow.inertia * rho * closing) * fresh / dt;
                let (dx, dy) = (damp * facing[0], damp * facing[1]);
                df[0] += dx;
                df[1] += dy;
                df[2] += damp * offset;
                dm[0] += dx * offset;
                dm[1] += dy * offset;
                dm[2] += damp * offset * offset;
            }
        }
        let offset = if force > 0.0 { roll / force } else { offset };

        // Snow over the top sheet pushes the ski down when it dives.
        let mut lid = 0.0;
        let over = fmin(mid - st.thick * up.dot(n), slice.cover);
        if over > 0.0 {
            let rising = -sinking;
            if rising > 0.0 {
                let top = profile.loading(over);
                let engage = fmin(rising / 0.3, 1.0);
                let rate = snow.c_rate * top.rho;
                lid = (fmin(top.p, 8.0e3) * engage
                    + rate * rising
                    + snow.inertia * top.rho * rising * rising)
                    * 2.0
                    * st.half;
                // How the whole of it answers to rising faster. The part that
                // engages is by far the stiffest: leave it out and Newton's
                // method overshoots on every pass of a slow, buried ski.
                let engaging = if engage < 1.0 {
                    fmin(top.p, 8.0e3) / 0.3
                } else {
                    0.0
                };
                let damp =
                    (engaging + rate + 2.0 * snow.inertia * top.rho * rising) * 2.0 * st.half / dt;
                df[0] += damp * normal.dot(frame.x);
                df[1] += damp * normal.dot(frame.y);
            }
        }

        // Sideways: a bristle along the base, then the strength of the snow wall.
        let vs = slip_velocity.velocity + slip_velocity.spin.cross(r);
        let slip = vs.dot(lateral_axis);
        let e = fmax(deep, 0.0);
        let high = fmax(shallow, 0.0);
        let rub = mu * force;
        let high_load = if high == endpoint.0 {
            endpoint.1
        } else {
            profile.loading(high)
        };
        let shear_high = high_load.shear;
        let rho = deep_load.rho;
        // The side of the ski is a second face at right angles to the base. It
        // compacts snow by the same pressure law, or shears it off if that is
        // easier. `rise` is how much of a sidewall point's depth it loses per
        // metre up the face.
        let rise = fmax(sqrt(fmax(1.0 - lean * lean, 0.0)), 0.2);
        let face = |depth: f64, load: &crate::snow::profile::Loading, shear: f64| {
            let top = fmax(depth - st.thick * rise, 0.0);
            let above = if top > 0.0 {
                profile.loading(top)
            } else {
                Default::default()
            };
            let press = (load.work - above.work) / rise;
            let strong = snow.side_grip * shear;
            if press < strong {
                (press, (load.p - above.p) / rise)
            } else {
                (strong, snow.side_grip * shear / fmax(depth, 1.0e-6))
            }
        };
        let (deep_face, deep_face_rate) = face(e, &deep_load, deep_load.shear);
        let high_face = if high > 0.0 {
            face(high, &high_load, shear_high).0
        } else {
            0.0
        };
        // Into the edge, and out over the high side.
        let into = deep_face + rub;
        let out_of = high_face + rub;
        let reach = clamp(tuning.bristle * e, 1.0e-4, 3.0e-3);
        let kt = (into + out_of) / reach;
        // The sideways hold belongs to the edge, not the middle of the ski. As a
        // slice passes from the wide shovel to the narrow waist, the edge moves
        // across the snow. That is what makes a sidecut ski turn. A flat ski has
        // no working edge, so fade to the middle. Which part holds is settled
        // when the snow is gripped: if it followed the lean, rocking the ski
        // would push it sideways for free.
        let edge_part = sign * clamp(fabs(lean) / 0.1, 0.0, 1.0);
        let part = if known { slice.grip_part } else { edge_part };
        let edge_at = centre - across * (part * st.half);
        let shift = if known {
            (edge_at - slice.grip_anchor).dot(across)
        } else {
            0.0
        };
        // Strength per metre of depth, and how the deep edge's depth moves.
        let wall_rate = if e > 1.0e-7 { deep_load.shear / e } else { 0.0 };
        let deep_at = -sign * st.half;
        let de = [nx, ny, deep_at * ny_roll];
        let mut grip = -kt * shift;
        // Right edge deep: moving right (-across) meets the edge wall.
        let (most, least, deep_limit) = if right_deep {
            (into, -out_of, grip > 0.0)
        } else {
            (out_of, -into, grip < 0.0)
        };
        let mut dg = [kt * across.dot(frame.x), kt * across.dot(frame.y), 0.0];
        // The bristle also stiffens as the edge goes deeper.
        let soften = if reach > 1.0e-4 && reach < 3.0e-3 {
            kt * tuning.bristle
        } else {
            0.0
        };
        let per_depth = (deep_face_rate - soften) / reach;
        for i in 0..3 {
            dg[i] -= shift * (per_depth * de[i] + 2.0 * mu * df[i] / reach);
        }
        let s = if grip >= 0.0 { 1.0 } else { -1.0 };
        let limit = if grip >= 0.0 { most } else { -least };
        let (held, stick, slide) = round_min(s * grip, limit, tuning.corner * (most - least));
        if slide > 0.0 {
            st.slipping = s * grip > limit;
            grip = s * fmax(held, 0.0);
            let wall = if deep_limit { deep_face_rate } else { 0.0 };
            for i in 0..3 {
                dg[i] = stick * dg[i] + slide * s * (wall * de[i] + mu * df[i]);
            }
            dg[0] += 0.002 * kt;
        }
        st.grip_rest = grip;
        // Snow pushed aside has weight.
        let plough = (1. - release)
            * snow.inertia
            * rho
            * (if slip * lean > 0.0 { high } else { e })
            * fabs(slip);
        let momentum = plough * v.dot(across);
        grip -= momentum;
        dg[0] += plough / dt;

        // The wall can carry only so much.
        let push = force - lid;
        let mut total = normal * push + across * grip;
        let side = total.dot(lateral_axis);
        let held = snow.c_cut + (1.0 - snow.c_cut) * exp(-fabs(slip) / snow.cut_speed);
        let wall = deep_load.shear * held
            + snow.inertia * rho * e * slip * slip
            + rub
            + if law.crust.is_some() {
                snow.crust_hold * force
            } else {
                0.0
            };
        // A flat pivot smears the loose wall under the base rather than
        // driving the full length of a buried edge sideways through it. Keep
        // sliding friction, normal support and the original along-ski drag.
        let slide = mu + 0.085;
        let eased = if wall > slide * force { release } else { 0. };
        let wall = wall + (slide * force - wall) * eased;
        // Directions in which `F` and `grip` act once the wall is accounted for.
        let mut dir_f = normal;
        let mut dir_g = across;
        let mut dw = [0.0; 3];
        // The wall's correction acts at the edge, so it also changes the roll.
        let mut fix = 0.0;
        let reach_up = offset * lateral_axis.dot(up);
        let s = if side >= 0.0 { 1.0 } else { -1.0 };
        let (supported, free_share, wall_share) =
            round_min(s * side, wall, tuning.corner * wall.max(1.0));
        if wall_share > 0.0 {
            fix = s * fmax(supported, 0.0) - side;
            total += lateral_axis * fix;
            st.failed = s * side > wall;
            let lost = 1.0 - free_share;
            dir_f -= lateral_axis * (normal.dot(lateral_axis) * lost);
            dir_g -= lateral_axis * (across.dot(lateral_axis) * lost);
            for i in 0..3 {
                let full = held * wall_rate * de[i] + mu * df[i];
                dw[i] = wall_share * s * (full + (slide * df[i] - full) * eased);
            }
        }

        // The edge follows the ski's sidecut, so the groove wall is not quite
        // parallel to the ski: it also pushes along it. Without this the wall
        // could do work for free as the edge moves across the ski.
        let kept = if side == 0.0 { 1.0 } else { 1.0 + fix / side };
        let along_edge = part * st.taper * st.grip_rest * kept;
        total += frame.z * along_edge;

        // Snow already pressed by an earlier pass costs nothing to press again.
        st.pressed = fmax(0.5 * (deep_load.work + high_load.work) - st.paid, 0.0);

        friction += mu * force * st.weight;
        carried += force * st.weight;
        st.force = force;
        st.loading = loading;
        st.contact_width = touch;
        st.stiffness = k;
        st.grip = grip;
        st.grip_stiff = kt;
        st.edge_at = centre - across * (edge_part * st.half);
        st.edge_part = edge_part;
        st.lateral = total.dot(lateral_axis);
        st.capacity = wall;
        st.slip = slip;
        st.rho = rho;

        // Into ski axes, per slice.
        let q = st.weight;
        let (fx, fy, fz) = (
            total.dot(frame.x) * q,
            total.dot(frame.y) * q,
            total.dot(frame.z) * q,
        );
        // The force acts `offset` across the base from its middle.
        let (ox, oy) = (offset * across.dot(frame.x), offset * across.dot(frame.y));
        let mr = ox * fy - oy * fx;
        out.wrench[0] += fx;
        out.wrench[1] += fy;
        out.wrench[2] += fz;
        out.wrench[3] += (height + oy) * fz - st.s * fy;
        out.wrench[4] += st.s * fx - ox * fz;
        out.wrench[5] += mr - height * fx;

        // Stiffness: rows (sideways, up, roll), columns the same motions.
        let (fdx, fdy) = (dir_f.dot(frame.x) * q, dir_f.dot(frame.y) * q);
        let (gdx, gdy) = (dir_g.dot(frame.x) * q, dir_g.dot(frame.y) * q);
        let (wdx, wdy) = (lateral_axis.dot(frame.x) * q, lateral_axis.dot(frame.y) * q);
        let row = |a: f64, b: f64, c: f64| -> [f64; 3] {
            [
                a * df[0] + b * dg[0] + c * dw[0],
                a * df[1] + b * dg[1] + c * dw[1],
                a * df[2] + b * dg[2] + c * dw[2],
            ]
        };
        let kx = row(fdx, gdx, wdx);
        let ky = row(fdy, gdy, wdy);
        let mut kr = [dm[0] * q, dm[1] * q, dm[2] * q];
        if wall_share > 0.0 {
            let lost = 1.0 - free_share;
            let (fl, gl) = (
                normal.dot(lateral_axis) * lost,
                across.dot(lateral_axis) * lost,
            );
            for i in 0..3 {
                kr[i] += reach_up * (dw[i] - fl * df[i] - gl * dg[i]) * q;
            }
        }
        st.jacobian = Some([kx, ky, kr]);
        if st.part != 0 {
            let end = usize::from(st.part) - 1;
            let a = st.it.at;
            let nodal = &mut out.nodal[end][a..a + BAND];
            for i in 0..BAND {
                nodal[i] += if i % DOF == 2 {
                    st.it.t[i] * mr
                } else {
                    st.it.w[i] * fy
                };
            }
        }
    }
    // Colbeck/Stribeck speed- & wetness-dependent longitudinal glide friction:
    // higher dry breakaway below 2 m/s, normalized to 1.0 at moderate speed (~6.5 m/s),
    // faster meltwater-film glide at high dry speed, and capillary suction drag in wet snow.
    let run_speed = fabs(slip_velocity.velocity.dot(frame.z));
    let wet = 0.5 * f64::from(ski.front_profile.surface.wetness + ski.back_profile.surface.wetness);
    let dry_start = 1.0 + 0.16 * exp(-run_speed / 1.3);
    let fast_film = 1.0 - 0.055 * (1.0 - wet) * clamp((run_speed - 8.5) / 14.0, 0.0, 1.0);
    let wet_suction = 1.0 + 0.16 * wet * clamp((run_speed - 5.0) / 14.0, 0.0, 1.0);
    let glide_friction = friction * dry_start * fast_film * wet_suction;
    ski.hold = hold(
        &ski.stations,
        glide_friction,
        frame.velocity.dot(frame.z),
        snow,
    );
    carried
}

// The last evaluation and rejected line-search trials need forces only.
// Assemble the beam and boot matrices only if Newton will use them.
fn assemble(stations: &[Station], out: &mut Assembly) {
    for st in stations {
        let Some([kx, ky, kr]) = st.jacobian else {
            continue;
        };
        let height = st.height;
        let s = st.s;
        let r = &mut out.rigid;
        r[0][0] += kx[0];
        r[0][4] += kx[0] * s;
        r[4][0] += kx[0] * s;
        r[4][4] += kx[0] * s * s;
        // The base is a little above or below the boot axis, so rolling the boot
        // also moves it sideways.
        let h = height;
        r[0][5] -= kx[0] * h;
        r[5][0] -= kx[0] * h;
        r[4][5] -= kx[0] * h * s;
        r[5][4] -= kx[0] * h * s;
        r[5][5] += kx[0] * h * h;
        if st.part == 0 {
            // Directly on the boot: y = Y - s * pitch, roll = R, x = X + s * yaw.
            r[1][1] += ky[1];
            r[1][3] -= ky[1] * s;
            r[3][1] -= ky[1] * s;
            r[3][3] += ky[1] * s * s;
            r[1][5] += ky[2];
            r[3][5] -= ky[2] * s;
            r[5][1] += kr[1];
            r[5][3] -= kr[1] * s;
            r[5][5] += kr[2];
            r[1][0] += ky[0];
            r[1][4] += ky[0] * s;
            r[3][0] -= ky[0] * s;
            r[3][4] -= ky[0] * s * s;
            r[5][0] += kr[0];
            r[5][4] += kr[0] * s;
            r[0][1] += kx[1];
            r[0][3] -= kx[1] * s;
            r[0][5] += kx[2];
            r[4][1] += kx[1] * s;
            r[4][3] -= kx[1] * s * s;
            r[4][5] += kx[2] * s;
        } else {
            let e = usize::from(st.part) - 1;
            // Each unknown bends or twists, never both. Assemble the
            // symmetric band without multiplying the structural zeros.
            let cross = 0.5 * (ky[2] + kr[1]);
            let range = st.it.at..st.it.at + BAND;
            let band = &mut out.band[e][range.clone()];
            let side = &mut out.side[e][range.clone()];
            let back = &mut out.side_out[e][range];
            let [w0, w1, _, w3, w4, _] = st.it.w;
            let [_, _, t2, _, _, t5] = st.it.t;
            let weights = [w0, w1, t2, w3, w4, t5];
            for i in 0..BAND {
                let twist = i % DOF == 2;
                let w = weights[i];
                let into = w * if twist { kr[0] } else { ky[0] };
                side[i][0] += into;
                side[i][1] += into * s;
                let from = w * if twist { kx[2] } else { kx[1] };
                back[i][0] += from;
                back[i][1] += from * s;
                let cw = w * if twist { cross } else { ky[1] };
                let ct = w * if twist { kr[2] } else { cross };
                for j in 0..=i {
                    band[i][i - j] += weights[j] * if j % DOF == 2 { ct } else { cw };
                }
            }
        }
    }
}

/// Adds up friction and ploughing along the ski.
fn hold(stations: &[Station], friction: f64, along: f64, snow: &SnowTuning) -> Hold {
    let mut out = Hold::default();
    let mut add = |i: usize, st: &Station, wider: f64| {
        if wider > 0.0 && st.pressed > 0.0 {
            let deep = fmax(0.5 * (st.depth[0] + st.depth[1]), 0.0);
            let rush = 0.5 * snow.inertia * st.rho * along * along * deep;
            let f = 2.0 * wider * (st.pressed + rush);
            out.plough[i] += f;
            out.height[i] += f * st.height;
        }
    };
    if let (Some(back), Some(front)) = (stations.first(), stations.last()) {
        add(0, front, front.half);
        add(1, back, back.half);
        for pair in stations.windows(2) {
            add(0, &pair[0], pair[0].half - pair[1].half);
            add(1, &pair[1], pair[1].half - pair[0].half);
        }
    }
    for i in 0..2 {
        if out.plough[i] > 0.0 {
            out.height[i] /= out.plough[i];
        }
        out.limit[i] = friction + out.plough[i];
    }
    out
}

/// Rigid motion of the boot as beam unknowns: columns (Y, pitch, roll).
#[cfg(test)]
#[inline]
fn node_motion(beam: &Beam, i: usize) -> [f64; 3] {
    let node = i / DOF;
    match i % DOF {
        0 => [1.0, -beam.nodes[node], 0.0],
        1 => [0.0, -1.0, 0.0],
        _ => [0.0, 0.0, 1.0],
    }
}

/// Dense solve with partial pivoting.
fn solve6(a: &mut [[f64; 6]; 6], b: &mut [f64; 6]) {
    for c in 0..6 {
        let mut p = c;
        for r in c + 1..6 {
            if fabs(a[r][c]) > fabs(a[p][c]) {
                p = r;
            }
        }
        a.swap(c, p);
        b.swap(c, p);
        let d = 1.0 / a[c][c];
        for r in c + 1..6 {
            let f = a[r][c] * d;
            if f != 0.0 {
                for k in c..6 {
                    a[r][k] -= f * a[c][k];
                }
                b[r] -= f * b[c];
            }
        }
    }
    for c in (0..6).rev() {
        for k in c + 1..6 {
            b[c] -= a[c][k] * b[k];
        }
        b[c] /= a[c][c];
    }
}

fn rotate(q: DQuat, v: DVec3) -> DQuat {
    (q * DQuat::from_scaled_axis(v)).normalize()
}

fn to_array(a: DVec3, b: DVec3) -> [f64; 6] {
    [a.x, a.y, a.z, b.x, b.y, b.z]
}

/// Steps one body and its skis. Returns the number of Newton passes.
///
/// A step that does not converge (a hard landing, usually) is thrown away and
/// taken again as two half steps. Nothing touches the snow until a step is
/// accepted, so a retry leaves no trace.
pub fn step_body(
    body: &mut Body,
    skis: &mut [Ski],
    load: &ExternalLoad,
    terrain: &dyn Terrain,
    tiles: &mut SnowTiles,
    spray: &mut Spray,
    snow: &SnowTuning,
    tuning: &SolverTuning,
    dt: f64,
) -> usize {
    for ski in skis.iter_mut() {
        ski.samples = 0;
        ski.work.total = Total::default();
    }
    let mut done = 0.0;
    let mut passes = 0;
    let mut h = dt;
    while done < dt * (1.0 - 1.0e-9) {
        let last = h <= dt / 15.0;
        let (n, ok) = attempt(
            body, skis, load, terrain, tiles, spray, snow, tuning, h, last,
        );
        passes += n;
        if ok {
            done += h;
            for ski in skis.iter_mut() {
                ski.work.total.add(&ski.report, h / dt);
            }
        } else {
            h *= 0.5;
        }
    }
    for ski in skis.iter_mut() {
        ski.work.total.finish(&mut ski.report);
        ski.report.iterations = passes;
    }
    passes
}

/// Averages forces over substeps.
#[derive(Clone, Copy, Debug, Default)]
struct Total {
    force: DVec3,
    torque: DVec3,
    load: f64,
    side: f64,
    drag: f64,
    side_shear: f64,
    spray: f64,
    broke: bool,
}

impl Total {
    fn add(&mut self, r: &SkiReport, w: f64) {
        self.force += r.force * w;
        self.torque += r.torque * w;
        self.load += r.load * w;
        self.side += r.side * w;
        self.drag += r.drag * w;
        self.side_shear += r.side_shear * w;
        self.spray += r.spray_rate * w;
        self.broke |= r.crust_broke;
    }

    fn finish(&self, r: &mut SkiReport) {
        r.force = self.force;
        r.torque = self.torque;
        r.load = self.load;
        r.side = self.side;
        r.drag = self.drag;
        r.side_shear = self.side_shear;
        r.spray_rate = self.spray;
        r.crust_broke = self.broke;
    }
}

/// Work space for one ski while a step is being solved.
#[derive(Clone, Debug)]
struct Work {
    total: Total,
    saved: (f64, f64),
    part: Assembly,
    /// Force left on each beam unknown.
    left: [[f64; MAX_DOF]; 2],
    beams: [Reduced; 2],
    last: [[f64; MAX_DOF]; 2],
    best: [[f64; MAX_DOF]; 2],
}

/// One implicit step. Returns the passes used and whether it was accepted.
/// `force_accept` takes the best answer found, for the smallest substep.
#[allow(clippy::too_many_lines)]
fn attempt(
    body: &mut Body,
    skis: &mut [Ski],
    load: &ExternalLoad,
    terrain: &dyn Terrain,
    tiles: &mut SnowTiles,
    spray: &mut Spray,
    snow: &SnowTuning,
    tuning: &SolverTuning,
    dt: f64,
    force_accept: bool,
) -> (usize, bool) {
    let start = *body;
    let com = start.com();
    let to_body = start.pose.q.conjugate();
    // Predicted motion with no change in velocity, body axes.
    let free = to_array(to_body * start.velocity * dt, to_body * start.spin * dt);

    // Where the skis will be if nothing changes. Snow is sampled there.
    let ahead = {
        let q = rotate(start.pose.q, to_body * start.spin * dt);
        Pose::new(com + start.velocity * dt - q * start.centre, q)
    };
    let mut any = false;
    for ski in skis.iter_mut() {
        ski.work.saved = (ski.path, ski.glide);
        ski.work.last = [[0.0; MAX_DOF]; 2];
        ski.work.best = [[0.0; MAX_DOF]; 2];
        let from = start.pose.point(ski.mount.p);
        let pose = Pose::new(ahead.point(ski.mount.p), ahead.q * ski.mount.q);
        ski.path += (pose.p - from).dot(pose.forward());
        ski.report = SkiReport::default();
        ski.undo.clear();
        ski.hold = Hold::default();
        ski.wrench = [DVec3::ZERO; 2];
        ski.bend_start = ski.bend;
        let mut near = false;
        for s in [0.0, ski.shape.tail(), ski.shape.tip()] {
            let p = pose.point(DVec3::new(0.0, 0.0, s));
            if p.y - terrain.height(p.x, p.z) < 0.35 {
                near = true;
                break;
            }
        }
        if near {
            let f = pose.point(DVec3::new(0.0, 0.0, 0.45));
            let b = pose.point(DVec3::new(0.0, 0.0, -0.35));
            terrain.profile(f.x, f.z, &mut ski.front_profile);
            terrain.profile(b.x, b.z, &mut ski.back_profile);
            ski.gather(&pose, terrain, tiles, snow, tuning);
            for e in 0..2 {
                for i in 0..MAX_DOF {
                    ski.bend[e][i] += ski.bend_rate[e][i] * dt;
                }
            }
            any = true;
        } else {
            ski.stations.clear();
            for s in &mut ski.slices {
                s.index = i64::MIN;
            }
            relax(ski);
        }
    }
    let braced = load.stiffness.iter().flatten().any(|k| *k != 0.0);
    if !any && !braced {
        free_flight(body, load.force, load.torque, dt);
        return (0, true);
    }

    let mass = [
        start.mass,
        start.mass,
        start.mass,
        start.inertia.x,
        start.inertia.y,
        start.inertia.z,
    ];
    // Gyroscopic torque at the middle of the step.
    let w = to_body * start.spin;
    let turn = |w: DVec3| -w.cross(start.inertia * w);
    let gyro = turn(w + turn(w) / start.inertia * (0.5 * dt));
    let push = to_body * (load.force - DVec3::Y * G * start.mass);
    let twist = to_body * load.torque + gyro;
    let applied = to_array(push, twist);

    // Start from last tick's motion.
    let mut d = free;
    let mut best_d = d;
    let mut best = f64::INFINITY;
    let mut best_scale = 0.0;
    let mut passes = 0;
    let mut last_step = [0.0; 6];
    // Work left along the last step, before it was taken. Zero on the first pass.
    let mut last_slope = 0.0;
    let mut cuts = 0;
    let mut last_look = false;
    let mut converged = true;
    let mut unbalanced = 0.0;
    // Everything but inertia, body axes at the start of the step.
    let mut acting;
    loop {
        acting = applied;
        for i in 0..6 {
            for j in 0..6 {
                acting[i] -= load.stiffness[i][j] * (d[j] - free[j]);
            }
        }
        let moved = start.pose.q * DVec3::new(d[0], d[1], d[2]);
        let turned = DVec3::new(d[3], d[4], d[5]);
        let turn = DMat3::from_quat(DQuat::from_scaled_axis(turned));
        let q = rotate(start.pose.q, turned);
        let pose = Pose::new(com + moved - q * start.centre, q);
        let velocity = moved / dt;
        let spin = start.pose.q * (turned / dt);

        let mut beam_norm = 0.0;
        let mut slope = 0.0;
        let mut carried = 0.0;
        for ski in skis.iter_mut() {
            if ski.stations.is_empty() {
                continue;
            }
            let at = Pose::new(pose.point(ski.mount.p), pose.q * ski.mount.q);
            let m = DMat3::from_quat(at.q);
            let arm = at.p - (com + moved);
            let frame = Frame {
                x: m.x_axis,
                y: m.y_axis,
                z: m.z_axis,
                origin: at.p,
                velocity: velocity + spin.cross(arm),
                spin,
            };
            let old = Frame {
                velocity: start.velocity + start.spin.cross(arm),
                spin: start.spin,
                ..frame
            };
            ski.samples += ski.stations.len();
            carried += evaluate(ski, &frame, &old, load.edge_release, snow, tuning, dt);
            let work = &mut *ski.work;
            let part = &mut work.part;

            // Friction and ploughing along the ski, held by a bristle near zero
            // speed.
            let along = old.velocity.dot(frame.z);
            ski.stretch = ski.glide + along * dt;
            let (drag, dip) = ski.hold.pull(ski.stretch, along);
            part.wrench[2] += drag;
            part.wrench[3] += dip;
            // Slipping friction has no stiffness; holding friction does.
            if ski.hold.holds(drag) {
                part.rigid[2][2] += HOLD_C / dt;
            }

            let p = &part.wrench;
            let (f, t) = (DVec3::new(p[0], p[1], p[2]), DVec3::new(p[3], p[4], p[5]));
            ski.wrench = [m * f, m * t];
            // Boot axes to body axes about the centre of mass. They have turned
            // by `turned` since the start of the step.
            let fix = turn * DMat3::from_quat(ski.mount.q);
            let f = fix * f;
            let t = fix * t + (turn * (ski.mount.p - start.centre)).cross(f);
            for (total, v) in acting.iter_mut().zip(to_array(f, t)) {
                *total += v;
            }

            // The ski's own weight resists fast bending, and the laminate damps
            // it. Both are relative to the boot: the ski's mass as a whole is
            // part of the foot.
            let damp = tuning.ski_damping / dt;
            for e in 0..2 {
                let beam = if e == 0 { &ski.front } else { &ski.back };
                let n = beam.dofs();
                let mut bent = [0.0; MAX_DOF];
                for i in 0..n {
                    let change = ski.bend[e][i] - ski.bend_start[e][i];
                    bent[i] = ski.bend[e][i] + damp * change;
                }
                let mut elastic = [0.0; MAX_DOF];
                multiply(&beam.stiffness, n, &bent, &mut elastic);
                let left = &mut work.left[e];
                for i in DOF..n {
                    let change = ski.bend[e][i] - ski.bend_start[e][i];
                    let inertia = beam.mass[i] * (change / dt - ski.bend_rate[e][i]) / dt;
                    let v = part.nodal[e][i] - elastic[i] - inertia;
                    left[i] = v;
                    slope += work.last[e][i] * v;
                    let scaled = if i % DOF == 0 { v } else { 4.0 * v };
                    beam_norm += scaled * scaled;
                }
            }
        }

        let mut full = acting;
        for i in 0..6 {
            full[i] -= mass[i] * (d[i] - free[i]) / (dt * dt);
        }
        let norm = sqrt(
            full[..3].iter().map(|r| r * r).sum::<f64>()
                + full[3..].iter().map(|r| 16.0 * r * r).sum::<f64>()
                + beam_norm,
        );
        // Converged when the forces balance to a small share of the load.
        let scale = carried + 100.0;
        if last_look || norm < tuning.balance * scale && passes > tuning.min_iterations {
            unbalanced = norm;
            break;
        }
        if norm < best {
            best = norm;
            best_scale = scale;
            best_d = d;
            for ski in skis.iter_mut() {
                let work = &mut *ski.work;
                work.best = ski.bend;
            }
        }
        // The last step overshot if following it further back would release
        // energy. Go back to where the slope along it crosses zero.
        slope += (0..6).map(|i| last_step[i] * full[i]).sum::<f64>();
        if slope < -0.5 * last_slope && cuts < 2 && passes < tuning.max_iterations {
            cuts += 1;
            let keep = clamp(last_slope / (last_slope - slope), 0.1, 0.9);
            for i in 0..6 {
                d[i] -= last_step[i] * (1.0 - keep);
                last_step[i] *= keep;
            }
            for ski in skis.iter_mut() {
                let work = &mut *ski.work;
                for e in 0..2 {
                    for i in 0..MAX_DOF {
                        ski.bend[e][i] -= work.last[e][i] * (1.0 - keep);
                        work.last[e][i] *= keep;
                    }
                }
            }
            last_slope *= keep;
            passes += 1;
            continue;
        }
        cuts = 0;
        if passes >= tuning.max_iterations {
            // Judge the saved answer against its own load. An overshoot
            // on the last pass can make even a huge error look small.
            converged = best < 0.01 * best_scale;
            if !converged && !force_accept {
                break;
            }
            // Go back to the best answer and look at it once more.
            d = best_d;
            for ski in skis.iter_mut() {
                let work = &*ski.work;
                ski.bend = work.best;
            }
            last_look = true;
            continue;
        }

        // Newton step. Eliminate the beams, solve for the boot, then put the
        // beams back.
        let mut a = load.stiffness;
        let mut step = full;
        for i in 0..6 {
            a[i][i] += mass[i] / (dt * dt);
        }
        for ski in skis.iter_mut() {
            let work = &mut *ski.work;
            if ski.stations.is_empty() {
                continue;
            }
            assemble(&ski.stations, &mut work.part);
            let mut back = [0.0; 5];
            for e in 0..2 {
                let beam = if e == 0 { &ski.front } else { &ski.back };
                let r = &mut work.beams[e];
                r.eliminate(beam, e, &mut work.part, &work.left[e], tuning, dt);
                for (sum, v) in back.iter_mut().zip(r.back) {
                    *sum += v;
                }
            }
            let rot = DMat3::from_quat(ski.mount.q);
            let lever = ski.mount.p - start.centre;
            let fix = turn * rot;
            let f = fix * DVec3::new(back[3], back[0], 0.0);
            let t = fix * DVec3::new(back[1], back[4], back[2]) + (turn * lever).cross(f);
            for (total, v) in step.iter_mut().zip(to_array(f, t)) {
                *total -= v;
            }
            add_congruent(&mut a, &work.part.rigid, &rot, lever);
        }
        solve6(&mut a, &mut step);
        last_slope = 0.0;
        for i in 0..6 {
            d[i] += step[i];
            last_slope += step[i] * full[i];
        }
        last_step = step;
        for ski in skis.iter_mut() {
            let work = &mut *ski.work;
            if ski.stations.is_empty() {
                continue;
            }
            // Body step seen from the boot.
            let back = ski.mount.q.conjugate();
            let turn = DVec3::new(step[3], step[4], step[5]);
            let lever = ski.mount.p - start.centre;
            let move_ = back * (DVec3::new(step[0], step[1], step[2]) + turn.cross(lever));
            let turn = back * turn;
            let boot = [move_.y, turn.x, turn.z, move_.x, turn.y];
            for e in 0..2 {
                let r = &work.beams[e];
                for i in DOF..r.n {
                    let row = &r.gain[i];
                    let mut v = row[5];
                    for c in 0..5 {
                        v -= row[c] * boot[c];
                    }
                    ski.bend[e][i] += v;
                    work.last[e][i] = v;
                    last_slope += v * work.left[e][i];
                }
            }
        }
        passes += 1;
    }

    if !(converged || force_accept) {
        for ski in skis.iter_mut() {
            let (path, glide) = ski.work.saved;
            ski.path = path;
            ski.glide = glide;
            ski.bend = ski.bend_start;
            while let Some((slot, slice)) = ski.undo.pop() {
                ski.slices[slot] = slice;
            }
        }
        return (passes, false);
    }

    // Positions come from the solve. Velocities come from the forces it found,
    // so what the snow is reported to do is exactly what it did.
    let mut pushed = DVec3::new(acting[0], acting[1], acting[2]) / start.mass;
    let mut spun = DVec3::new(acting[3], acting[4], acting[5]) / start.inertia;
    // What the snow gave, and how fast the body moves the way it was pushed.
    // Weighted so that half the square of each is an energy.
    let mut push = [0.0; 6];
    let (mut given, mut away, mut astray) = (0.0, 0.0, 0.0);
    for i in 0..6 {
        let held: f64 = (0..6)
            .map(|j| load.stiffness[i][j] * (d[j] - free[j]))
            .sum();
        push[i] = (acting[i] - applied[i] + held) * dt;
        given += push[i] * push[i] / mass[i];
        let moved = free[i] + acting[i] / mass[i] * dt * dt;
        away += push[i] * moved / dt;
        astray = fmax(astray, fabs(d[i] - moved));
    }
    // The law of the snow gives the force at a depth, whoever pressed it there. A
    // ski set down deep in hard ground would be out of it within the step, at
    // hundreds of metres a second. It comes out slowly, and the snow forgets it.
    let over = away - sqrt(given * start.mass) * tuning.push_out;
    // Against such a load a place metres off can pass for an answer, so the forces
    // decide. In play the two agree to 3 mm.
    if over > 0.0 || astray > 1.0e-2 {
        let share = if over > 0.0 {
            fmin(over / given, 1.0)
        } else {
            0.0
        };
        pushed -= DVec3::new(push[0], push[1], push[2]) / start.mass * (share / dt);
        spun -= DVec3::new(push[3], push[4], push[5]) / start.inertia * (share / dt);
        for (i, a) in to_array(pushed, spun).into_iter().enumerate() {
            d[i] = free[i] + a * dt * dt;
        }
        for ski in skis.iter_mut() {
            ski.wrench = ski.wrench.map(|w| w * (1.0 - share));
            ski.bend = ski.bend_start;
            for st in &mut ski.stations {
                (st.force, st.grip) = (0.0, 0.0);
            }
        }
    }
    let moved = start.pose.q * DVec3::new(d[0], d[1], d[2]);
    let q = rotate(start.pose.q, DVec3::new(d[3], d[4], d[5]));
    body.pose = Pose::new(com + moved - q * start.centre, q);
    body.velocity = start.velocity + start.pose.q * pushed * dt;
    body.spin = start.spin + start.pose.q * spun * dt;

    for ski in skis.iter_mut() {
        for e in 0..2 {
            for i in 0..MAX_DOF {
                ski.bend_rate[e][i] = (ski.bend[e][i] - ski.bend_start[e][i]) / dt;
            }
        }
        commit(ski, body, terrain, tiles, spray, snow, tuning, dt);
        ski.report.unbalanced = unbalanced;
    }
    (passes, true)
}

/// Moves a body that touches nothing. Angular momentum changes only by the
/// torque, and spin follows from it at the new orientation, so a tumbling body
/// neither gains nor loses energy.
pub fn free_flight(b: &mut Body, force: DVec3, torque: DVec3, dt: f64) {
    let com = b.com();
    b.velocity += (force / b.mass - DVec3::Y * G) * dt;
    let q = b.pose.q;
    let momentum = q * (b.inertia * (q.conjugate() * b.spin)) + torque * dt;
    let spin_at = |q: DQuat| q * (q.conjugate() * momentum / b.inertia);
    let turn = |spin: DVec3, dt: f64| (DQuat::from_scaled_axis(spin * dt) * q).normalize();
    let mut half = turn(spin_at(q), 0.5 * dt);
    half = turn(spin_at(half), 0.5 * dt);
    b.pose.q = turn(spin_at(half), dt);
    b.spin = spin_at(b.pose.q);
    b.pose.p = com + b.velocity * dt - b.pose.q * b.centre;
}

/// A ski in the air springs back to its own shape.
fn relax(ski: &mut Ski) {
    for (bend, rate) in ski.bend.iter_mut().zip(&mut ski.bend_rate) {
        for v in bend.iter_mut() {
            *v *= 0.97;
        }
        *rate = [0.0; MAX_DOF];
    }
    ski.glide = 0.0;
}

impl Ski {
    /// Bends a ski that something else than snow holds up: pushes at places along
    /// it, m from the boot and N.
    pub fn bow(&mut self, pushes: &[(f64, f64)], dt: f64) {
        let soon = 1.0 - exp(-dt / 0.02);
        for e in 0..2 {
            let beam = if e == 0 { &self.front } else { &self.back };
            let n = beam.dofs();
            let mut to = [[0.0; 6]; MAX_DOF];
            for &(s, push) in pushes {
                if s * beam.sign > CLAMP {
                    let it = beam.interp(s);
                    for k in 0..BAND {
                        to[it.at + k][0] += it.w[k] * push;
                    }
                }
            }
            let mut matrix = beam.stiffness;
            factor(&mut matrix, DOF, n);
            solve_many(&matrix, DOF, n, &mut to);
            for i in DOF..n {
                self.bend[e][i] += (to[i][0] - self.bend[e][i]) * soon;
            }
            self.bend_rate[e] = [0.0; MAX_DOF];
        }
    }
}

/// Contact terms that couple a beam to the boot: up, pitch, roll, sideways and
/// yaw, as places in the boot's six motions.
const COL: [usize; 5] = [1, 3, 5, 0, 4];

/// One beam after elimination.
#[derive(Clone, Debug)]
struct Reduced {
    n: usize,
    matrix: Banded,
    /// Beam motion per unit of each boot motion, then the answer with the boot
    /// held still.
    gain: [[f64; 6]; MAX_DOF],
    back: [f64; 5],
}

impl Reduced {
    fn new() -> Self {
        Self {
            n: 0,
            matrix: [[0.0; BAND]; MAX_DOF],
            gain: [[0.0; 6]; MAX_DOF],
            back: [0.0; 5],
        }
    }

    /// Solves `K_bb q = f_b` for the beam in terms of the boot, and takes its
    /// share out of the boot's stiffness.
    fn eliminate(
        &mut self,
        beam: &Beam,
        e: usize,
        part: &mut Assembly,
        left: &[f64; MAX_DOF],
        tuning: &SolverTuning,
        dt: f64,
    ) {
        let n = beam.dofs();
        self.n = n;
        let elastic = 1.0 + tuning.ski_damping / dt;
        for i in 0..n {
            for j in 0..BAND {
                self.matrix[i][j] = elastic * beam.stiffness[i][j] + part.band[e][i][j];
            }
            self.matrix[i][0] += beam.mass[i] / (dt * dt);
        }
        // Contact stiffness times rigid motion: beam rows, boot columns.
        let mut cols = [[0.0; 6]; MAX_DOF];
        // At node s, a rigid displacement gives (Y - s*pitch, -pitch,
        // roll). Each row sees only its node and the two adjacent nodes.
        // Accumulate from the diagonal down, then up, as in multiply().
        let band = &part.band[e];
        for (node, &s) in beam.nodes.iter().enumerate() {
            let a = node * DOF;
            let rows = &band[a..a + DOF];
            for r in 0..DOF {
                let i = a + r;
                let col = &mut cols[i];
                let mut add = |dof, z: f64, k| match dof {
                    0 => {
                        col[0] += k;
                        col[1] -= z * k;
                    }
                    1 => col[1] -= k,
                    _ => col[2] += k,
                };
                for j in (0..=r).rev() {
                    add(j, s, rows[r][r - j]);
                }
                if node > 0 {
                    for j in (0..DOF).rev() {
                        add(j, beam.nodes[node - 1], rows[r][r + DOF - j]);
                    }
                }
                for j in r + 1..DOF {
                    add(j, s, rows[j][j - r]);
                }
                if node < beam.n {
                    for j in 0..DOF {
                        add(j, beam.nodes[node + 1], band[a + DOF + j][DOF + j - r]);
                    }
                }
                col[3] = part.side[e][i][0];
                col[4] = part.side[e][i][1];
                col[5] = left[i];
            }
            // Contact on the boot rows: T^T K T and the side terms.
            for (c, j) in COL.into_iter().enumerate() {
                part.rigid[1][j] += cols[a][c];
                part.rigid[3][j] -= s * cols[a][c];
                part.rigid[3][j] -= cols[a + 1][c];
                part.rigid[5][j] += cols[a + 2][c];
            }
            let side = &part.side_out[e];
            for (c, j) in [0, 4].into_iter().enumerate() {
                part.rigid[j][1] += side[a][c];
                part.rigid[j][3] -= side[a][c] * s;
                part.rigid[j][3] -= side[a + 1][c];
                part.rigid[j][5] += side[a + 2][c];
            }
        }
        factor(&mut self.matrix, DOF, n);
        self.gain[DOF..n].copy_from_slice(&cols[DOF..n]);
        solve_many(&self.matrix, DOF, n, &mut self.gain);
        // Schur complement. The boot feels the beam only through contact.
        let mut sums = [[0.0; 6]; 5];
        for i in DOF..n {
            let row = [
                cols[i][0],
                cols[i][1],
                cols[i][2],
                part.side_out[e][i][0],
                part.side_out[e][i][1],
            ];
            for (sum, l) in sums.iter_mut().zip(row) {
                for c in 0..6 {
                    sum[c] += l * self.gain[i][c];
                }
            }
        }
        for (line, sum) in sums.iter().enumerate() {
            for c in 0..5 {
                part.rigid[COL[line]][COL[c]] -= sum[c];
            }
            self.back[line] = sum[5];
        }
    }
}

impl Work {
    fn new() -> Self {
        Self {
            total: Total::default(),
            saved: (0., 0.),
            part: Assembly::new(),
            left: [[0.0; MAX_DOF]; 2],
            beams: [Reduced::new(), Reduced::new()],
            last: [[0.0; MAX_DOF]; 2],
            best: [[0.0; MAX_DOF]; 2],
        }
    }
}

/// `a += J^T k J`, where `J` takes body motion about the centre of mass to
/// motion of the boot in boot axes.
fn add_congruent(a: &mut [[f64; 6]; 6], k: &[[f64; 6]; 6], rot: &DMat3, lever: DVec3) {
    let r = rot.transpose();
    // J = [R^T, -R^T [lever]x ; 0, R^T]
    let cross = DMat3::from_cols(
        DVec3::new(0.0, lever.z, -lever.y),
        DVec3::new(-lever.z, 0.0, lever.x),
        DVec3::new(lever.y, -lever.x, 0.0),
    );
    let upper = r * cross * -1.0;
    let mut j = [[0.0; 6]; 6];
    for c in 0..3 {
        for i in 0..3 {
            j[i][c] = r.col(c)[i];
            j[i + 3][c + 3] = r.col(c)[i];
            j[i][c + 3] = upper.col(c)[i];
        }
    }
    let mut kj = [[0.0; 6]; 6];
    for i in 0..6 {
        for m in 0..6 {
            let v = k[i][m];
            if v != 0.0 {
                for c in 0..6 {
                    kj[i][c] += v * j[m][c];
                }
            }
        }
    }
    for i in 0..6 {
        for m in 0..6 {
            let v = j[m][i];
            if v != 0.0 {
                for c in 0..6 {
                    a[i][c] += v * kj[m][c];
                }
            }
        }
    }
}

/// Writes this tick's result into the snow, once.
fn commit(
    ski: &mut Ski,
    body: &Body,
    terrain: &dyn Terrain,
    tiles: &mut SnowTiles,
    spray: &mut Spray,
    snow: &SnowTuning,
    tuning: &SolverTuning,
    dt: f64,
) {
    let pose = Pose::new(body.pose.point(ski.mount.p), body.pose.q * ski.mount.q);
    let boot_velocity = body.velocity_at(pose.p);
    let along = boot_velocity.dot(pose.forward());
    let mut report = SkiReport {
        forward_speed: along,
        slip_speed: boot_velocity.dot(pose.left()),
        ..SkiReport::default()
    };
    ski.trace.clear();
    let (mut used, mut capacity) = (0.0, 0.0);
    let (mut lean_sum, mut lean_weight) = (0.0, 0.0);
    let mut lifted = 0.;
    let mut shear_side = 0.0;
    let mut normal_sum = DVec3::ZERO;
    for st in &ski.stations {
        let slice = &mut ski.slices[st.slot];
        let lean = st.side_axis.dot(slice.normal);
        let wt = st.weight * (1.0 + st.force * 1.0e-3);
        lean_sum += crate::math::asin(clamp(lean, -1.0, 1.0)) * wt;
        lean_weight += wt;
        normal_sum += slice.normal * wt;
        let deep = fmax(st.depth[0], st.depth[1]);
        if st.part == 0 {
            report.depth_mid = fmax(report.depth_mid, deep);
        } else if st.part == 1 && st.s < 0.62 {
            report.depth_front = fmax(report.depth_front, deep);
        } else if st.part == 2 && st.s > -0.62 {
            report.depth_back = fmax(report.depth_back, deep);
        }
        if ski.record_trace {
            ski.trace.push(TracePoint {
                s: st.s,
                force: st.force,
                grip: st.grip,
                lateral: st.lateral,
                capacity: st.capacity,
                depth: deep,
                loading: st.loading,
                failed: st.failed,
                slipping: st.slipping,
            });
        }
        if !st.touches() {
            slice.loaded = slice.loaded && deep > 0.0;
            continue;
        }
        report.contact = true;
        let q = st.weight;
        used += fabs(st.lateral) * q;
        capacity += st.capacity * q;
        report.side += st.lateral * q;
        shear_side += st.grip * q;
        if st.crust_breaks {
            slice.crust_broken = true;
            report.crust_broke = true;
            // The break lasts even if the slice leaves no other mark.
            for side in [-0.6, 0.0, 0.6] {
                let p = st.centre + st.side_axis * (side * st.half);
                tiles.edit(p.x, p.z, |c| c.broken = true);
            }
        }

        // Plastic memory moves only when the snow yields.
        let at = st.centre + st.side_axis * st.rest_offset;
        let fresh = !slice.loaded || slice.anchor_normal.dot(st.normal) <= 0.7;
        if st.loading || st.failed || fresh {
            slice.force = st.rest;
            slice.stiffness = clamp(
                snow.r_u * st.stiffness,
                1.0,
                fmax(tuning.ski_give, st.stiffness),
            );
            slice.offset = st.rest_offset;
            slice.anchor = at;
            slice.anchor_normal = st.normal;
        }
        if fresh || st.slipping || st.failed || st.loading {
            slice.grip_anchor =
                st.edge_at + st.side_axis * (st.grip_rest / fmax(st.grip_stiff, 1.0e-9));
            slice.grip_part = st.edge_part;
        }
        slice.loaded = true;

        // Write tracks when the slice has moved on enough to matter.
        let shifted = (st.centre - slice.stamped_at).length_squared();
        let passed = fabs(slice.stamped_s - st.s) > 0.24;
        let deeper = deep > slice.stamped_depth + fmax(0.002, 0.1 * slice.stamped_depth);
        if !tuning.elastic && (passed || deeper || shifted > 0.02 * 0.02 && fabs(st.slip) > 0.3) {
            let mass = stamp(slice, st, tiles, snow);
            lifted += mass;
            ski.displacement.lift(st.s, st.centre, mass, st.rho);
            slice.stamped_at = st.centre;
            slice.stamped_depth = deep;
            slice.stamped_s = st.s;
        }
    }

    let n = normal_sum.normalize_or(DVec3::Y);
    let lateral = n.cross(pose.forward()).normalize_or(pose.left());
    let [force, torque] = ski.wrench;
    ski.glide = clamp(
        ski.stretch,
        -ski.hold.limit[1] / HOLD_K,
        ski.hold.limit[0] / HOLD_K,
    );
    if fabs(along) > 0.5 {
        ski.glide = 0.0;
    }
    report.force = force;
    report.torque = torque;
    report.load = force.dot(n);
    report.drag = force.dot(pose.forward());
    report.side = force.dot(lateral);
    report.side_shear = shear_side;
    report.slip_speed = boot_velocity.dot(lateral);
    if lean_weight > 0.0 {
        report.edge_angle = lean_sum / lean_weight;
    }
    report.grip_used = if capacity > 0.0 {
        clamp(used / capacity, 0.0, 1.0)
    } else {
        0.0
    };
    report.side_limit = capacity;

    report.spray_rate = lifted / dt;
    ski.displacement.release(
        &ski.shape, body, pose, &report, n, terrain, tiles, spray, dt,
    );
    ski.report = report;
}

/// Presses a slice into the tiles. Returns the mass of snow moved aside, kg.
fn stamp(slice: &Slice, st: &Station, tiles: &mut SnowTiles, snow: &SnowTuning) -> f64 {
    let (left, right) = (st.depth[0], st.depth[1]);
    let deep = fmax(left, right);
    if deep <= 0.0 {
        return 0.0;
    }
    let ploughing = clamp(fabs(st.slip) / 3.0, 0.0, 1.0);
    let share = snow.displace_straight + (snow.displace_side - snow.displace_straight) * ploughing;
    // Cover the ground swept sideways since the last stamp.
    let from = slice.stamped_at;
    let sweep = if slice.stamped_depth > 0.0 {
        let d = st.centre - from;
        let side = d.dot(st.side_axis);
        if fabs(side) < 0.5 { side } else { 0.0 }
    } else {
        0.0
    };
    // On hard snow the groove is narrower than a cell, so scale its depth.
    let cover = fmin(1.0, fmax(st.contact_width, 0.002) / CELL);
    let scrape = clamp(fabs(st.slip) * 0.25 + 0.15, 0.0, 1.0) as f32;
    let step = CELL * 0.5;
    let reach = st.half;
    let (lo, hi) = (-reach - fmax(sweep, 0.0), reach - fmin(sweep, 0.0));
    let count = libm::ceil((hi - lo) / step) as i32;
    let mut moved = 0.0;
    for i in 0..=count {
        let x = lo + (hi - lo) * f64::from(i) / f64::from(count);
        let inside = clamp(x, -reach, reach);
        let depth = 0.5 * (left + right) + (left - right) * 0.5 * inside / reach;
        if depth <= 0.0 {
            continue;
        }
        let p = st.centre + st.side_axis * x;
        let depth = (depth * cover) as f32;
        let broken = slice.crust_broken;
        tiles.edit(p.x, p.z, |c| {
            if depth > c.packed {
                let mass = f64::from(depth - c.packed) * st.rho * share;
                c.mass -= mass as f32;
                moved += mass * CELL * CELL;
                c.packed = depth;
            }
            c.loose = c.loose.min((c.packed - depth).max(0.0));
            c.scraped = c.scraped.max(scrape);
            c.broken |= broken;
        });
    }
    moved
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ski::{SkiPreset, Sled};
    use crate::snow::SnowPreset;
    use crate::test_hill::Plane;
    use std::println;

    #[test]
    fn contact_bound_accounts_for_return_debris_and_intact_crust() {
        let snow = SnowTuning::default();
        let plane = Plane::preset(0.0, SnowPreset::Crust);
        let profile = &plane.profile;
        let mut slice = Slice {
            ground: [Pack {
                pack: 0.01,
                loose: 0.0,
            }; STRIPS],
            ..Slice::default()
        };
        let mut st = Station::default();
        st.prepare_ground(&slice, profile, &snow, false);
        assert_eq!(st.contact_depth, 0.0);
        slice.crust_broken = true;
        st.prepare_ground(&slice, profile, &snow, false);
        assert!(st.contact_depth > 0.0 && st.contact_depth < 0.01);
        assert_eq!(st.paid, profile.loading(0.01).work);
        assert_eq!(st.packed, [profile.loading(0.01); STRIPS]);
        let law = StripLaw {
            r_u: snow.r_u,
            debris_k: snow.debris_k,
            crust: None,
        };
        let force = |d| {
            strip(
                profile,
                &law,
                Ground {
                    pack: 0.01,
                    loose: 0.0,
                },
                d,
                d,
                0.03,
            )
            .force
        };
        assert_eq!(force(st.contact_depth), 0.0);
        assert!(force(st.contact_depth + 1.0e-8) > 0.0);
        st.prepare_ground(&slice, profile, &snow, true);
        assert_eq!(st.contact_depth, 0.0);
        slice.ground[0].loose = 0.02;
        st.prepare_ground(&slice, profile, &snow, false);
        assert_eq!(st.contact_depth, -0.01);
        st.prepare_ground(&Slice::default(), profile, &snow, false);
        assert!(st.pristine);
        assert_eq!((st.contact_depth, st.paid), (0.0, 0.0));
    }

    #[test]
    fn fresh_loading_matches_general_strip() {
        let law = StripLaw {
            r_u: 15.,
            debris_k: 6e4,
            crust: None,
        };
        for preset in SnowPreset::ALL {
            let plane = Plane::preset(0., preset);
            let p = &plane.profile;
            for d in [1e-13, 2e-10, 1e-7, 1e-6, 0.0002, 0.003, 0.02, 0.1] {
                for lo in [0., -0.0003, -0.05, d * 0.8, d * 0.99, d] {
                    assert_eq!(
                        fresh_strip(p, &p.loading(d), &p.loading(lo), d, lo, 0.03),
                        strip(p, &law, Ground::default(), d, lo, 0.03)
                    );
                    if lo > 0.0 {
                        let track = Ground {
                            pack: lo * 0.5,
                            loose: 0.0,
                        };
                        assert_eq!(
                            fresh_strip(p, &p.loading(d), &p.loading(lo), d, lo, 0.03),
                            strip(p, &law, track, d, lo, 0.03)
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn a_tail_catching_on_hardpack_has_to_balance_its_own_load() {
        let plane = Plane::preset(0.0, SnowPreset::Hardpack);
        let solver = SolverTuning::default();
        let shape = SkiShape::preset(SkiPreset::Carver);
        let mut skier = crate::skier::Skier::new(&shape, Default::default(), &solver);
        let foot = &mut skier.feet[0];
        foot.velocity = DVec3::Z * 35.0;
        foot.pose.q = DQuat::from_rotation_x(-5.0_f64.to_radians())
            * DQuat::from_rotation_z(45.0_f64.to_radians());
        let ski = &mut skier.skis[0];
        step_body(
            foot,
            core::slice::from_mut(ski),
            &ExternalLoad::default(),
            &plane,
            &mut SnowTiles::default(),
            &mut Spray::default(),
            &SnowTuning::default(),
            &solver,
            1.0e-3,
        );
        // A bad final pass used to leave more error than the entire impact.
        let r = ski.report;
        assert!(r.load > 0.0);
        assert!(
            r.unbalanced < 0.01 * r.load,
            "left {} N out of balance under {} N",
            r.unbalanced,
            r.load
        );
    }

    /// Rejecting a step must leave no trace in the snow's memory. A ski crosses
    /// old tracks at 40 m/s, so every step meets new slices.
    #[test]
    fn a_rejected_step_leaves_no_trace() {
        let plane = Plane::preset(0.0, SnowPreset::FirmGroomed);
        let snow = SnowTuning::default();
        let good = SolverTuning::default();
        let hopeless = SolverTuning {
            max_iterations: 0,
            balance: 0.0,
            ..good.clone()
        };
        let run = |fail: bool| {
            let shape = crate::ski::SkiShape::preset(SkiPreset::Carver);
            let mut s = Sled::new(&shape, 90.0, 12.0, snow.clone(), good.clone());
            s.place(&plane, 0.0, 0.0, DVec3::Z, 40.0);
            for k in (-40..200).step_by(3) {
                for j in -10..10 {
                    s.tiles
                        .edit(f64::from(j) * 0.05 + 0.02, f64::from(k) * 0.05, |c| {
                            c.packed = 0.01;
                        });
                }
            }
            for _ in 0..30 {
                s.step(&plane, 1.0e-3);
            }
            let mut go = |t: &SolverTuning, dt: f64| {
                attempt(
                    &mut s.body,
                    &mut s.skis,
                    &ExternalLoad::default(),
                    &plane,
                    &mut s.tiles,
                    &mut s.spray,
                    &snow,
                    t,
                    dt,
                    false,
                )
                .1
            };
            if fail {
                assert!(!go(&hopeless, 1.0e-3), "the first try must be rejected");
            }
            assert!(go(&good, 0.5e-3));
            assert!(go(&good, 0.5e-3));
            (s.body, s.skis[0].slices.clone(), s.skis[0].report)
        };
        assert!(run(true) == run(false));
    }

    /// Wrench on the boot for a boot moved by `d` and beams moved by `q`.
    fn wrench(
        sled: &mut Sled,
        d: &[f64; 6],
        bump: Option<(usize, usize, f64)>,
        out: &mut Assembly,
    ) {
        let body = sled.body;
        let ski = &mut sled.skis[0];
        let pose = Pose::new(body.pose.point(ski.mount.p), body.pose.q * ski.mount.q);
        let q = rotate(pose.q, DVec3::new(d[3], d[4], d[5]));
        let m = DMat3::from_quat(q);
        let dt = 1.0e-3;
        let base = body.velocity_at(pose.p);
        let shift = pose.q * DVec3::new(d[0], d[1], d[2]);
        let spin = body.spin + pose.q * DVec3::new(d[3], d[4], d[5]) / dt;
        let frame = Frame {
            x: m.x_axis,
            y: m.y_axis,
            z: m.z_axis,
            origin: pose.p + shift,
            velocity: base + shift / dt,
            spin,
        };
        let old = Frame {
            velocity: base,
            spin: body.spin,
            ..frame
        };
        let saved = ski.bend;
        if let Some((e, i, v)) = bump {
            ski.bend[e][i] += v;
        }
        evaluate(ski, &frame, &old, 0., &sled.snow, &sled.solver, dt);
        assemble(&ski.stations, &mut ski.work.part);
        core::mem::swap(out, &mut ski.work.part);
        ski.bend = saved;
    }

    #[test]
    fn stiffness_matches_finite_differences() {
        let plane = Plane::preset(0.0, SnowPreset::FirmGroomed);
        let mut sled = Sled::new(
            &SkiShape::preset(SkiPreset::Carver),
            90.0,
            45.0,
            SnowTuning::default(),
            SolverTuning::default(),
        );
        sled.place(&plane, 0.0, 0.0, DVec3::Z, 8.0);
        for _ in 0..200 {
            sled.step(&plane, 1.0e-3);
        }
        let mut base = Assembly::new();
        wrench(&mut sled, &[0.0; 6], None, &mut base);
        let ski = &sled.skis[0];
        let (front, back) = (ski.front.clone(), ski.back.clone());
        // Full boot stiffness: middle slices plus beams moving rigidly.
        let mut full = base.rigid;
        for (e, beam) in [&front, &back].into_iter().enumerate() {
            let n = beam.dofs();
            for (c, col) in [1, 3, 5].into_iter().enumerate() {
                let mut x = [0.0; MAX_DOF];
                for (i, v) in x.iter_mut().enumerate().take(n) {
                    *v = node_motion(beam, i)[c];
                }
                let mut y = [0.0; MAX_DOF];
                multiply(&base.band[e], n, &x, &mut y);
                for i in 0..n {
                    let t = node_motion(beam, i);
                    full[1][col] += t[0] * y[i];
                    full[3][col] += t[1] * y[i];
                    full[5][col] += t[2] * y[i];
                    full[0][col] += base.side_out[e][i][0] * x[i];
                    full[4][col] += base.side_out[e][i][1] * x[i];
                }
            }
            for i in 0..n {
                let t = node_motion(beam, i);
                for (c, col) in [0, 4].into_iter().enumerate() {
                    full[1][col] += t[0] * base.side[e][i][c];
                    full[3][col] += t[1] * base.side[e][i][c];
                    full[5][col] += t[2] * base.side[e][i][c];
                }
            }
        }
        let names = ["X", "Y", "Z", "pitch", "yaw", "roll"];
        let mut other = Assembly::new();
        let mut worst: f64 = 0.0;
        for c in [0, 1, 3, 4, 5] {
            let h = if c < 3 { 1.0e-9 } else { 2.0e-9 };
            let mut d = [0.0; 6];
            d[c] = h;
            wrench(&mut sled, &d, None, &mut other);
            for r in [0, 1, 3, 4, 5] {
                let fd = -(other.wrench[r] - base.wrench[r]) / h;
                let scale = sqrt(fabs(full[r][r] * full[c][c]));
                let err = fabs(fd - full[r][c]) / scale;
                println!(
                    "{:>5} <- {:<5} fd {:>12.4e}  model {:>12.4e}  err {:.3}",
                    names[r], names[c], fd, full[r][c], err
                );
                worst = fmax(worst, err);
            }
        }
        assert!(worst < 0.10, "worst error {worst}");
    }

    /// A ski buried in deep snow that slowly comes up is held down by the snow on
    /// top of it. Newton's method must know how stiff that is, or every step takes
    /// four times the passes and the game stutters (found in play, 2026-12-24).
    #[test]
    fn a_slow_buried_ski_is_no_harder_to_solve() {
        let plane = Plane::preset(0.0, SnowPreset::ColdPowder);
        let mut sled = Sled::new(
            &SkiShape::preset(SkiPreset::Powder),
            90.0,
            20.0,
            SnowTuning::default(),
            SolverTuning::default(),
        );
        sled.place(&plane, 0.0, 0.0, DVec3::Z, 1.0);
        for _ in 0..600 {
            sled.step(&plane, 1.0e-3);
        }
        // Creep on with the tips held down, a little under and over its weight.
        let (mut passes, mut lids) = (0, 0);
        for i in 0..1500 {
            let lift = 0.6 + 0.6 * libm::sin(f64::from(i) * 0.02);
            let v = sled.body.velocity;
            let load = ExternalLoad {
                force: DVec3::new(-v.x, 0.0, 1.0 - v.z) * 600.0
                    + DVec3::Y * lift * sled.body.mass * G,
                torque: DVec3::X * 60.0,
                ..ExternalLoad::default()
            };
            passes += sled.step_with(&plane, &load, 1.0e-3);
            let buried = |s: &Slice| s.index != i64::MIN && s.cover > 0.02;
            lids += usize::from(v.y > 0.01 && sled.skis[0].slices.iter().any(buried));
        }
        assert!(lids > 300, "the ski must come up under the snow");
        assert!(
            passes < 4000,
            "{passes} passes in 1500 steps, 5402 before the fix"
        );
    }

    #[test]
    fn beam_stiffness_matches_finite_differences() {
        let plane = Plane::preset(0.0, SnowPreset::FirmGroomed);
        let mut sled = Sled::new(
            &SkiShape::preset(SkiPreset::Carver),
            90.0,
            45.0,
            SnowTuning::default(),
            SolverTuning::default(),
        );
        sled.place(&plane, 0.0, 0.0, DVec3::Z, 8.0);
        for _ in 0..600 {
            sled.step(&plane, 1.0e-3);
        }
        let (mut base, mut other) = (Assembly::new(), Assembly::new());
        wrench(&mut sled, &[0.0; 6], None, &mut base);
        let mut worst: f64 = 0.0;
        for e in 0..2 {
            let n = sled.skis[0].front.dofs();
            for i in DOF..n {
                let h = if i % DOF == 0 { 1.0e-9 } else { 1.0e-8 };
                wrench(&mut sled, &[0.0; 6], Some((e, i, h)), &mut other);
                for j in i.saturating_sub(BAND - 1).max(DOF)..=i {
                    let k = base.band[e][i][i - j];
                    let fd = -(other.nodal[e][j] - base.nodal[e][j]) / h;
                    let scale = sqrt(fabs(base.band[e][i][0] * base.band[e][j][0])) + 1.0e3;
                    let err = fabs(fd - k) / scale;
                    if err > 0.08 {
                        println!("beam {e} [{j},{i}] fd {fd:.3e} model {k:.3e} err {err:.2}");
                    }
                    worst = fmax(worst, err);
                }
            }
        }
        for st in sled.skis[0].stations.iter().step_by(3) {
            println!(
                "s {:.3} F {:.0} load {} fail {} slip {} grip {:.0} depth {:.2} {:.2}",
                st.s,
                st.force,
                st.loading,
                st.failed,
                st.slipping,
                st.grip,
                st.depth[0] * 1e3,
                st.depth[1] * 1e3
            );
        }
        assert!(worst < 0.1, "worst error {worst}");
    }
}
