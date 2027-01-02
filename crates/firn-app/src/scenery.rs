//! Draws what stands on the mountain besides the forest and the loose rocks:
//! crags, huts, lifts and birds from `firn_world::scenery`. It shares the
//! pipelines and the instance layout of `objects.rs`.
use crate::{
    light::{Light, MAPS, first_map},
    models,
    objects::{Batch, Copies, Instance, Mesh, springy},
    render::*,
    ride::Ride,
    wisps::Wisps,
};
use firn_sim::{air::Air, math::Pcg32, terrain::Terrain};
use firn_world::scenery::{GRIP_TURN, Model, Rope, Thing};
use glam::{DVec2, DVec3, Vec3, Vec4};
use std::f64::consts::TAU;
use wgpu::*;

/// Cells that are looked through each frame, m.
const CELL: f64 = 128.;
/// From how many times its own size on a mesh is drawn once.
const FAR: f32 = 28.;
/// Beyond this only what [`shades`] adds casts a shadow, m.
const SHADOW: f32 = 245.;
/// Whether the shadow of something within `round` of `p` can reach the ground that shows
/// it, with `p` seen from the eye. Under a low sun that of a crag comes from far away.
fn shades(sun: Vec3, p: Vec3, round: f32) -> bool {
    let thrown = 2. * round * sun.x.hypot(sun.z) / sun.y.max(0.05);
    let far = round > 3. && p.dot(sun) > 0.;
    p.length() < SHADOW + round + if far { thrown } else { 0. }
}
#[derive(Default)]
struct Kind {
    /// Meshes of each shape, from fine to coarse.
    shapes: Vec<Vec<usize>>,
    /// Bottom of the mesh before placement, in model units.
    low: f32,
    /// A ball around it, in units of the model: height of its middle and radius.
    middle: f32,
    radius: f32,
}
/// Things that stand close together and are seen from about as far.
struct Cell {
    things: Vec<Thing>,
    middle: Vec3,
    /// Of a ball around everything in it.
    radius: f32,
    /// Of the farthest place from which anything in the cell is still seen.
    reach: f32,
}
struct Cable {
    rope: Rope,
    chairs: bool,
    line: Vec<DVec3>,
    mesh: Mesh,
    detail: Mesh,
    close: bool,
    start: DVec3,
}

/// A rope can run for kilometres. Test each chord, including both sides of
/// the lift, in light space even when its towers are behind the camera.
fn cable_map(line: &[DVec3], gauge: f64, eye: DVec3, sun: Vec3) -> usize {
    let mut map = MAPS.len();
    for &[a, b] in line.array_windows() {
        let p = (a.midpoint(b) - eye).as_vec3();
        let radius = (0.5 * a.distance(b) + gauge) as f32;
        if p.length_squared() < (SHADOW + radius).powi(2) {
            map = map.min(first_map(sun, p, radius));
            if map == 0 {
                break;
            }
        }
    }
    map
}

/// Under a wide lens a long triangle can pass in front of a grip even when it
/// runs through its centre. Split each chord in place.
fn fine_line(line: &[DVec3]) -> Vec<DVec3> {
    let mut points = Vec::with_capacity(4 * line.len());
    points.push(line[0]);
    for pair in line.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        points.extend([a.lerp(b, 0.25), a.midpoint(b), a.lerp(b, 0.75), b]);
    }
    points
}

/// Rise per metre of cable on each side of the tower, including the sag.
/// The foot and cable joint share their horizontal coordinates.
fn sheave_angles(line: &[DVec3], foot: DVec3) -> Option<DVec2> {
    let &[a, p, b] = line
        .array_windows()
        .find(|[_, p, _]| p.x == foot.x && p.z == foot.z)?;
    Some(DVec2::new(
        (p - a).normalize_or_zero().y,
        (b - p).normalize_or_zero().y,
    ))
}

/// Direction of the jaws and height above the roof. Cars ride the continuous
/// sag curve, while the visible cable runs in chords between samples.
fn grip_pose(line: &[DVec3], up: DVec2, car: &Thing) -> (DVec3, f64) {
    let along = DVec3::new(up.x, 0., up.y);
    let distance = |p: DVec3| (p - car.position).dot(along);
    let i = line
        .partition_point(|&p| distance(p) < 0.)
        .clamp(1, line.len() - 1);
    let (a, b) = (line[i - 1], line[i]);
    let t = (-distance(a) / (b - a).dot(along).max(1e-9)).clamp(0., 1.);
    let seat = a.lerp(b, t);
    // Turn over the length of the jaws instead of snapping at a join.
    let mut axis = (b - a).normalize_or(along);
    let from = (seat - a).dot(axis);
    let to = (b - seat).dot(axis);
    if from < GRIP_TURN * 0.5 && i > 1 {
        axis = axis.lerp((a - line[i - 2]).normalize_or(axis), 0.5 - from / GRIP_TURN);
    } else if to < GRIP_TURN * 0.5 && i + 1 < line.len() {
        axis = axis.lerp((line[i + 1] - b).normalize_or(axis), 0.5 - to / GRIP_TURN);
    }
    // The top of the hanger must face the same way as its foot on the return trip.
    let direction = axis.normalize_or(along) * up.dot(car.front).signum();
    (direction, 2. + seat.y - car.position.y)
}

struct Bird {
    middle: DVec3,
    radius: f64,
    phase: f64,
    pace: f64,
    /// How much higher than the middle to fly all around the circle, m, so that
    /// the hill beside it stays well below.
    rise: [f64; RING],
}

/// Places around a bird's circle where the hill is looked at.
const RING: usize = 32;
/// Room between a bird and the snow, m. Trees reach up to 20.
const ROOM: f64 = 24.;
/// How far they drift in and out while they circle, as a share of the radius, and
/// up and down, m.
const DRIFT: f64 = 0.28;
const FLOAT: f64 = 4.;

impl Bird {
    /// `ground` is the height of the snow.
    fn new(middle: DVec3, radius: f64, rng: &mut Pcg32, ground: impl Fn(f64, f64) -> f64) -> Self {
        let over: [f64; RING] = std::array::from_fn(|i| {
            let (s, c) = (TAU * i as f64 / RING as f64).sin_cos();
            let tops = [1. - DRIFT, 1., 1. + DRIFT].map(|share| {
                let r = radius * share;
                ground(middle.x + c * r, middle.z + s * r)
            });
            let top = tops.into_iter().fold(f64::MIN, f64::max);
            (top + ROOM + FLOAT - middle.y).max(0.)
        });
        // They see the hill coming, and climb and sink gently.
        let near = |i: usize, k: usize| (i + RING + k - 3) % RING;
        let most: [f64; RING] =
            std::array::from_fn(|i| (0..7).map(|k| over[near(i, k)]).fold(0., f64::max));
        let rise = std::array::from_fn(|i| (0..7).map(|k| most[near(i, k)]).sum::<f64>() / 7.);
        Self {
            middle,
            radius,
            phase: rng.range(0., TAU),
            pace: rng.range(8., 11.),
            rise,
        }
    }
    /// Where it is, and which way round the circle.
    fn at(&self, time: f64) -> (DVec3, f64) {
        let slow = 0.13 * time + self.phase;
        let r = self.radius * (1. + DRIFT * slow.sin());
        let a = self.phase + self.pace * time / self.radius;
        let ring = a.rem_euclid(TAU) / TAU * RING as f64;
        let (i, share) = (ring as usize % RING, ring.fract());
        let rise = self.rise[i] * (1. - share) + self.rise[(i + 1) % RING] * share;
        let y = rise + FLOAT * (0.23 * time + 2. * self.phase).sin();
        (self.middle + DVec3::new(a.cos() * r, y, a.sin() * r), a)
    }
}

pub struct Scenery {
    meshes: Vec<Mesh>,
    /// Whether each of them is for what stands so far off that shade in its corners does
    /// not show. It is drawn once, without a pass for its depth before.
    far: Vec<bool>,
    /// By the number of the model. Some numbers are not in use.
    kinds: Vec<Kind>,
    birds: usize,
    cells: Vec<Cell>,
    pub groomer: Option<Thing>,
    /// Drawn with the forest.
    saplings: Vec<Cell>,
    cables: Vec<Cable>,
    pub passengers: bool,
    flock: Vec<Bird>,
    wisps: Wisps,
    /// Instances of each mesh.
    lists: Vec<Copies>,
    data: Vec<Instance>,
    instances: Buffer,
    /// Mesh and its instances. A cable has a number after the last of the meshes.
    draws: Vec<(usize, Batch)>,
    /// Warm point lights (lanterns and lit mountain buildings) in world coordinates.
    lamps: Vec<(DVec3, f32)>,
    ground: Option<u64>,
}

/// How far off a thing is still worth drawing, m.
fn reach(model: Model, tall: f32) -> f32 {
    use Model::*;
    match model {
        // Their light shows from far away.
        Lantern | PaperLantern | Floodlight => 1100.,
        Hut | RimeHut | CrowbarHut | Refuge | Barn | Chalet | Church => 5000.,
        Mast | GondolaTower | Station | Cabin => 3200.,
        m if m.has_platforms() => 3200.,
        Bush | Straw | Sapling => 190. * tall.max(0.5),
        Lumps => 95.,
        Groomer => 760.,
        Crag | Fin | Needle | Chalk | PerchRock | Icefall | Serac => 170. * tall,
        _ => 240. * tall,
    }
}
fn plant(model: Model) -> bool {
    matches!(
        model,
        Model::Dwarf | Model::Bush | Model::Snag | Model::OldPine | Model::Birch
    )
}

/// A passed piste marker can fill a chase lens in one frame. Keep it
/// solid until it is closer to the camera than the skier, and leave a
/// pole under a high camera alone. Both positions are relative to the eye.
fn marker_visibility(foot: Vec3, height: f32, arm: Vec3, recoil: f32) -> f32 {
    let nearest = foot.with_y(foot.y + (-foot.y).clamp(0., height)).length();
    let passed = (arm.x.hypot(arm.z) - nearest).clamp(0., 1.);
    1. - passed * ((2.35 + height * recoil - nearest) / 1.75).clamp(0., 1.)
}

/// Leave a visible tuft at each brush contact. The open bowls extend well
/// beyond the groomed pistes, so let tall growth return with the forest.
/// Only the renderer's copy changes. Leave all trunk and marker sizes alone.
fn undergrowth(mut t: Thing, tree_density: impl FnOnce() -> f32) -> Thing {
    match t.model {
        Model::Bush | Model::Sapling => {
            let shelter = firn_sim::math::smoothstep(0.08, 0.48, f64::from(tree_density()));
            let low = (0.18 + 0.14 * t.size).min(0.52).min(t.size);
            t.size -= (t.size - low) * (1. - shelter);
        }
        Model::Straw => t.size = (0.67 * t.size).min(0.55),
        _ => {}
    }
    t
}

/// The camera fade deliberately leaves obstacles beside the skier visible.
/// Fade soft growth under the full length of a fallen rider.
fn brush_visibility(t: &Thing, rider: DVec3) -> f32 {
    let distance = (t.position - rider).with_y(0.).length_squared();
    let room = 1.05 + 0.42 * t.size;
    firn_sim::math::smoothstep(room * room, (room + 1.6).powi(2), distance) as f32
}

// Cable clearance can raise the tower by more than the buried part of its
// shaft. Extend only the vertices below the origin, leaving the sheaves fixed.
pub(crate) fn seat_tower(mut t: Thing, low: f32) -> Thing {
    if t.model == Model::GondolaTower {
        let bottom = f64::from(low) * t.size - t.sink;
        t.root = t.root.max(bottom + 1.);
    }
    t
}

/// Rise per metre east and south in one number, for `slopeOf` in `objects.wgsl`.
fn slope(tilt: DVec2) -> f32 {
    let step = |v: f64| (v * 256.).round().clamp(-1023., 1023.) as f32 + 1024.;
    step(tilt.x) * 2048. + step(tilt.y)
}

// The two detail levels share coverage across the changeover.
fn fine_share(dist: f32, edge: f32) -> f32 {
    ((edge * 1.08 - dist) / (edge * 0.16)).clamp(0., 1.)
}

// Use open chairs only when every gate in walking range of the upper
// terminal serves the park. Check the whole 105 m walk radius in plan so a
// change in snow height cannot switch the carriers on a shared line.
fn park_service(m: &firn_world::Mountain, top: DVec2) -> bool {
    let mut gates = m
        .drops
        .iter()
        .filter(|d| DVec2::from(d.at).distance_squared(top) <= 105. * 105.)
        .peekable();
    gates.peek().is_some() && gates.all(|d| d.freestyle)
}

// Rope::carriers alternates uphill and return slots.
fn uphill_party(lift: usize, carrier: usize, passengers: bool) -> Option<usize> {
    (passengers && carrier.is_multiple_of(2)).then(|| crate::net::local::aboard(lift, carrier / 2))
}

// The glass shader reserves -2 for an empty cabin and -4 down for parties.
fn cabin_tag(party: Option<usize>) -> f32 {
    party.map_or(-2., |i| -4. - i as f32)
}

// Floodlights only follow the clock. Lanterns also glow in a daytime storm.
fn lamp_glow(strength: f32, storm: f32, night: f32) -> f32 {
    if strength < 0. {
        night
    } else {
        storm.max(night)
    }
}

#[test]
fn dusk_lighting_does_not_switch_at_half_light() {
    for strength in [-1., 1.] {
        for storm in [0., 0.7, 1.] {
            let glow = |n| lamp_glow(strength, storm, n);
            assert_eq!(glow(0.), if strength < 0. { 0. } else { storm });
            assert_eq!(glow(1.), 1.);
            for i in 0..100 {
                let delta = glow((i + 1) as f32 / 100.) - glow(i as f32 / 100.);
                assert!((0. ..=0.01001).contains(&delta));
            }
        }
    }
}

impl Scenery {
    pub fn new(d: &Device, scene: &BindGroupLayout, light: &Light) -> Self {
        let mut meshes = vec![];
        let mut far = vec![];
        let mut kinds: Vec<Kind> = vec![];
        for model in Model::ALL {
            let (mut low, mut high, mut wide) = (0f32, 0f32, 0f32);
            let shapes = (0..models::shapes(model))
                .map(|shape| {
                    let lods = 0..=models::edges(model).len();
                    lods.map(|lod| {
                        let m = models::scenery(model, shape, lod);
                        for v in &m.vertices {
                            let [x, y, z] = v.position;
                            (low, high) = (low.min(y), high.max(y));
                            wide = wide.max(x.hypot(z));
                        }
                        far.push(lod > 0 && models::edges(model)[lod - 1] >= FAR);
                        meshes.push(Mesh::new(d, &m.vertices, &m.indices));
                        meshes.len() - 1
                    })
                    .collect()
                })
                .collect();
            kinds.resize_with(model as usize, Kind::default);
            kinds.push(Kind {
                shapes,
                low,
                middle: (low + high) * 0.5,
                radius: wide.hypot((high - low) * 0.5),
            });
        }
        let birds = meshes.len();
        for pose in 0..3 {
            let m = models::bird(pose);
            meshes.push(Mesh::new(d, &m.vertices, &m.indices));
        }
        Self {
            lists: meshes.iter().map(|_| Copies::default()).collect(),
            meshes,
            far,
            kinds,
            birds,
            cells: vec![],
            groomer: None,
            saplings: vec![],
            cables: vec![],
            passengers: !cfg!(target_arch = "wasm32"),
            flock: vec![],
            wisps: Wisps::new(d, scene, light),
            data: vec![],
            instances: buffer(d, 48, BufferUsages::VERTEX),
            draws: vec![],
            lamps: vec![],
            ground: None,
        }
    }
    /// Takes over what stands on another hill, or on new snow.
    pub fn place(&mut self, d: &Device, ride: &Ride) {
        if self.ground.replace(ride.ground()) == Some(ride.ground()) {
            return;
        }
        self.cells.clear();
        self.saplings.clear();
        self.cables.clear();
        self.flock.clear();
        self.lamps.clear();
        let Some(world) = ride.hill.world() else {
            self.wisps.place(d, None);
            return;
        };
        self.wisps.place(d, Some(world));
        let mut all = vec![];
        world.things(0., 0., 1e4, &mut |t| {
            let p = t.position;
            all.push(undergrowth(*t, || world.land(p.x, p.z).tree_density));
        });
        for rope in world.ropes() {
            let start = rope.posts[0];
            let line: Vec<_> = rope.cable(0.).collect();
            let mesh = |points: &[DVec3]| {
                let m = models::cable(rope, points);
                Mesh::new(d, &m.vertices, &m.indices)
            };
            self.cables.push(Cable {
                rope: rope.clone(),
                chairs: rope
                    .posts
                    .last()
                    .is_some_and(|p| park_service(world.mountain(), DVec2::new(p.x, p.z))),
                mesh: mesh(&line),
                detail: mesh(&fine_line(&line)),
                close: false,
                line,
                start,
            });
        }
        // Only the rendering copy needs the two pitches. Compute them once
        // when placing the lift, never as each cabin passes.
        for tower in all.iter_mut().filter(|t| t.model == Model::GondolaTower) {
            tower.tilt = self
                .cables
                .iter()
                .find_map(|c| sheave_angles(&c.line, tower.position))
                .unwrap_or_default();
        }
        self.show(&all);
        let mut rng = Pcg32::new(7, 3);
        for (flock, foot) in world.flocks() {
            for _ in 0..flock.birds {
                let spread = DVec3::new(rng.range(-7., 7.), rng.range(-5., 9.), rng.range(-7., 7.));
                let middle = foot + DVec3::Y * flock.height + spread;
                let radius = flock.radius * rng.range(0.7, 1.2);
                let ground = |x, z| Terrain::height(world, x, z);
                self.flock.push(Bird::new(middle, radius, &mut rng, ground));
            }
        }
    }
    /// Puts things down. Only a sheet of models calls this itself.
    pub fn show(&mut self, things: &[Thing]) {
        self.lamps.clear();
        for t in things {
            let s = t.size;
            let right = DVec2::new(t.front.y, -t.front.x);
            let lamp = match t.model {
                Model::Floodlight => Some((t.position + DVec3::Y * (9.6 * s), -(s as f32))),
                Model::Lantern => Some((
                    t.position + DVec3::new(right.x * 0.66, 2.24, right.y * 0.66) * s,
                    1.05 * s as f32,
                )),
                Model::PaperLantern => Some((
                    t.position + DVec3::new(right.x * 0.55, 1.80, right.y * 0.55) * s,
                    0.78 * s as f32,
                )),
                Model::CrowbarHut => Some((t.point(DVec3::new(1.08, 1.34, 1.78)), 0.46 * s as f32)),
                Model::Hut => Some((t.position + DVec3::Y * (1.75 * s), 1.45 * s as f32)),
                Model::Chalet => Some((t.position + DVec3::Y * (2.3 * s), 1.85 * s as f32)),
                Model::Refuge => Some((
                    t.position + DVec3::new(t.front.x * 2.4, 2.4, t.front.y * 2.4) * s,
                    2.45 * s as f32,
                )),
                Model::Church => Some((t.position + DVec3::Y * (2.8 * s), 1.75 * s as f32)),
                _ => None,
            };
            if let Some(entry) = lamp {
                self.lamps.push(entry);
            }
        }
        // The small things of a cell are looked through only close by, although
        // the hut among them is seen from the other end of the valley.
        let mut cells = std::collections::BTreeMap::<_, Vec<Thing>>::new();
        for t in things {
            let at = DVec2::new(t.position.x, t.position.z) / CELL;
            let class = reach(t.model, self.tall(t)).log2() as i32;
            let key = (at.floor().as_ivec2().to_array(), class);
            let sapling = t.model == Model::Sapling;
            let placed = seat_tower(*t, self.kinds[t.model as usize].low);
            cells.entry((sapling, key)).or_default().push(placed);
        }
        let (saplings, others): (Vec<_>, _) = cells.into_iter().partition(|(k, _)| k.0);
        let cell = |(_, things): (_, Vec<Thing>)| {
            let sum: DVec3 = things.iter().map(|t| t.position).sum();
            let middle = sum / things.len() as f64;
            let off = |t: &Thing| (t.position - middle).length() as f32;
            let most = |far: &dyn Fn(&Thing) -> f32| things.iter().map(far).fold(0., f32::max);
            Cell {
                radius: most(&|t| off(t) + 2. * self.tall(t)),
                reach: most(&|t| off(t) + reach(t.model, self.tall(t))),
                middle: middle.as_vec3(),
                things,
            }
        };
        let saplings = saplings.into_iter().map(cell).collect();
        self.cells = others.into_iter().map(cell).collect();
        self.saplings = saplings;
    }
    fn tall(&self, t: &Thing) -> f32 {
        let kind = &self.kinds[t.model as usize];
        // A sapling is drawn with the forest and is as high as its size.
        let unit = if kind.shapes.is_empty() {
            1.
        } else {
            kind.middle + kind.radius
        };
        unit * t.size as f32
    }
    /// Short spans of fresh corduroy from the moving tiller, in world space.
    pub fn comb(&self, time: f64) -> [Vec4; 6] {
        if self.groomer.is_none() {
            return [Vec4::ZERO; 6];
        }
        let path = firn_world::scenery::tiller_path(time);
        std::array::from_fn(|i| {
            let a = path[i].as_vec2();
            let b = path[i + 1].as_vec2();
            Vec4::new(a.x, a.y, b.x, b.y)
        })
    }

    /// Closest lights in camera space. Negative strength marks the downward
    /// floods along the pistes. Only the lanterns are on in a daytime storm.
    pub fn nearest_lamps(
        &self,
        eye: DVec3,
        storm: f32,
        night: f32,
        extra: &[(DVec3, f32)],
    ) -> [Vec4; 16] {
        if night <= 0. && storm <= 0. {
            return [Vec4::ZERO; 16];
        }
        const MAX_DIST_SQ: f64 = 145.0 * 145.0;
        let work = self.groomer.map(|t| {
            [
                (t.point(DVec3::new(0., 2.71, 2.35)), 1.35),
                (t.point(DVec3::new(0., 2.25, -2.6)), 0.76),
            ]
        });
        let mut candidates: Vec<(f32, Vec4)> = self
            .lamps
            .iter()
            .chain(extra.iter())
            .chain(work.iter().flatten())
            .filter_map(|&(pos, strength)| {
                let glow = lamp_glow(strength, storm, night);
                if glow <= 0. {
                    return None;
                }
                let rel = pos - eye;
                let d2 = rel.length_squared();
                (d2 <= MAX_DIST_SQ).then(|| (d2 as f32, rel.as_vec3().extend(strength * glow)))
            })
            .collect();
        candidates.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        let mut out = [Vec4::ZERO; 16];
        for (slot, (_, lamp)) in out.iter_mut().zip(candidates) {
            *slot = lamp;
        }
        out
    }
    /// Calls `visit` for the saplings near the eye, which are drawn with the forest.
    pub fn saplings(&self, eye: DVec3, rider: DVec3, visit: &mut dyn FnMut(&Thing, f32)) {
        for cell in &self.saplings {
            if cell.middle.distance(eye.as_vec3()) > cell.reach {
                continue;
            }
            for t in &cell.things {
                let far = reach(t.model, t.size as f32);
                let dist = (t.position - eye).length() as f32;
                let fade = ((far - dist) / (0.14 * far)).clamp(0., 1.) * brush_visibility(t, rider);
                if fade > 0. {
                    visit(t, fade);
                }
            }
        }
    }
    /// Sorts out what is seen. `planes` bound the view, `skier` is where the
    /// skier stands, `air` blows the smoke and `time` moves the lifts and the birds.
    pub fn update(
        &mut self,
        g: &Gpu,
        eye: DVec3,
        planes: &[Vec4; 5],
        sun: Vec3,
        skier: DVec3,
        branches: &crate::branches::Branches,
        air: &Air,
        time: f64,
    ) {
        self.wisps.update(&g.queue, eye, air, time);
        self.lists.iter_mut().for_each(Copies::clear);
        let hidden = |c: Vec3, r: f32| planes.iter().any(|p| p.truncate().dot(c) + p.w < -r);
        let arm = (skier - eye).as_vec3();
        let visible = self.cells.iter().filter_map(|cell| {
            let middle = cell.middle - eye.as_vec3();
            let dist = middle.length();
            let shades = shades(sun, middle, cell.radius);
            (dist <= cell.reach && (shades || !hidden(middle, cell.radius)))
                .then_some(cell.things.as_slice())
        });
        for group in visible.chain([self.groomer.as_slice()]) {
            for t in group {
                let kind = &self.kinds[t.model as usize];
                if kind.shapes.is_empty() {
                    continue;
                }
                let scale = t.size as f32;
                let lies = t.model.lies();
                let foot = t.sink + if lies { t.root } else { 0. };
                let p = (t.position - DVec3::Y * foot - eye).as_vec3();
                let dist = p.length();
                let far = reach(t.model, (kind.middle + kind.radius) * scale);
                let round = kind.radius * scale + t.root as f32;
                if dist > far {
                    continue;
                }
                let middle = p + Vec3::Y * kind.middle * scale;
                let map = if shades(sun, middle, round) {
                    first_map(sun, middle, round)
                } else {
                    MAPS.len()
                };
                let hidden = hidden(middle, round);
                if hidden && map == MAPS.len() {
                    continue;
                }
                let mut fade = ((far - dist) / (0.12 * far)).clamp(0., 1.);
                if matches!(t.model, Model::Bush | Model::Straw) {
                    fade *= brush_visibility(t, skier);
                }
                if plant(t.model) {
                    // Nothing hides the skier from the camera behind them. A narrow
                    // edge, or a bush beside a camera at rest hangs there half faded.
                    fade *= crate::objects::clear_of(p, arm, 0.3 * scale + 0.3, 0.15);
                } else if t.model == Model::Pole {
                    let h = 1.9 * scale;
                    let recoil = if dist < 2.35 + 1.4 * h {
                        branches.recoil_at(t.position)
                    } else {
                        0.
                    };
                    fade *= marker_visibility(p, h, arm, recoil);
                }
                let shape = &kind.shapes[t.variant as usize % kind.shapes.len()];
                let turn = [t.front.y as f32, -t.front.x as f32];
                let mut laid = if lies {
                    Vec4::new(-1., 0., 0., slope(t.tilt))
                } else if plant(t.model) {
                    let phase = (t.variant % 628) as f32 * 0.01;
                    Vec4::new(-1., 1., -t.root as f32, phase)
                } else {
                    Vec4::new(-1., 0., -t.root as f32, 0.)
                };
                match t.model {
                    Model::Groomer if t.variant == 1 => {
                        // A positive third component powers the lamps on the
                        // working machine. Two slow amber sweeps per second.
                        let sweep = (time * std::f64::consts::TAU * 2.).cos() as f32;
                        laid.z = 0.1 + 0.9 * sweep.max(0.).powi(4);
                    }
                    Model::GondolaTower => {
                        laid = Vec4::new(t.tilt.x as f32, -3., -t.root as f32, t.tilt.y as f32);
                    }
                    Model::Dwarf | Model::Straw => laid.x = springy(1.),
                    Model::Pole => laid.x = springy(1.9),
                    _ => {}
                }
                let edges = models::edges(t.model)
                    .iter()
                    .copied()
                    .chain([f32::INFINITY]);
                let mut low = 0.;
                // The scattered 3–9 m blocks are frost-split rock. Only
                // the large springs carry the close mesh with ice.
                let rock = t.model == Model::Serac && scale < 10.;
                for (lod, edge) in edges.enumerate().skip(usize::from(rock)) {
                    let edge = edge * scale;
                    let high = if edge.is_finite() {
                        fade * fine_share(dist, edge)
                    } else {
                        fade
                    };
                    if high > low {
                        self.lists[shape[lod]].of(!hidden, map).push([
                            p.extend(scale),
                            Vec4::new(turn[0], turn[1], low, high),
                            laid,
                        ]);
                    }
                    low = high;
                }
            }
        }
        self.hang(eye, &hidden, time);
        self.fly(eye, sun, time);
        self.data.clear();
        self.draws.clear();
        for (mesh, copies) in self.lists.iter().enumerate() {
            let batch = Batch::new(copies, &mut self.data);
            if !batch.is_empty() {
                self.draws.push((mesh, batch));
            }
        }
        for (k, cable) in self.cables.iter_mut().enumerate() {
            // Only pay for short chords on nearby lifts. Use the stationary
            // line, so a passing car cannot change the detail on the whole rope.
            let range = if cable.close { 240. } else { 200. };
            let near = |p: &DVec3| p.distance_squared(eye) < range * range;
            cable.close = cable.line.iter().any(near);
            let mut copies = Copies::default();
            let map = cable_map(&cable.line, Rope::GAUGE, eye, sun);
            copies.of(true, map).push([
                (cable.start - eye).as_vec3().extend(1.),
                Vec4::new(1., 0., 0., 1.),
                // Each span recedes with its towers, even on a long lift.
                Vec4::new(-1., -1., 0., reach(Model::GondolaTower, 1.)),
            ]);
            let batch = Batch::new(&copies, &mut self.data);
            self.draws.push((self.meshes.len() + k, batch));
        }
        let bytes: &[u8] = bytemuck::cast_slice(&self.data);
        if bytes.len() as u64 > self.instances.size() {
            let size = bytes.len().next_power_of_two();
            self.instances = buffer(&g.device, size, BufferUsages::VERTEX);
        }
        if !bytes.is_empty() {
            g.queue.write_buffer(&self.instances, 0, bytes);
        }
    }
    /// Chairs and cabins on their ropes.
    fn hang(&mut self, eye: DVec3, hidden: &dyn Fn(Vec3, f32) -> bool, time: f64) {
        for (
            lift,
            Cable {
                rope, line, chairs, ..
            },
        ) in self.cables.iter().enumerate()
        {
            let up = rope.along();
            for (k, t) in rope.carriers(time).enumerate() {
                let kind = &self.kinds[t.model as usize];
                let far = reach(t.model, 4.);
                let p = (t.position - eye).as_vec3();
                let dist = p.length();
                if dist > far || dist > SHADOW && hidden(p, 5.) {
                    continue;
                }
                let fade = ((far - dist) / (0.12 * far)).clamp(0., 1.);
                let turn = t.front;
                let map = if dist > SHADOW { MAPS.len() } else { 0 };
                let party = uphill_party(lift, k, self.passengers);
                let (placement, height) = if t.model == Model::Cabin {
                    // Only the grip follows the rope. The cabin can still swing.
                    let (d, height) = grip_pose(line, up, &t);
                    (
                        Vec4::new(d.x as f32, cabin_tag(party), d.y as f32, d.z as f32),
                        height as f32,
                    )
                } else {
                    (Vec4::new(-1., 0., 0., 0.), 1.)
                };
                let mut draw = |mesh: usize, low, high| {
                    if high > low {
                        self.lists[mesh].of(true, map).push([
                            p.extend(height),
                            Vec4::new(turn.y as f32, -turn.x as f32, low, high),
                            placement,
                        ]);
                    }
                };
                if *chairs {
                    let shape = party.map_or(0, |i| 1 + i);
                    let levels = &self.kinds[Model::Chair as usize].shapes[shape];
                    let split = fade * fine_share(dist, models::edges(Model::Chair)[0]);
                    draw(levels[0], 0., split);
                    draw(levels[1], split, fade);
                } else {
                    let levels = &kind.shapes[0];
                    let edges = models::edges(Model::Cabin);
                    let near = fade * fine_share(dist, edges[0]);
                    let middle = fade * fine_share(dist, edges[1]);
                    draw(levels[0], 0., near);
                    draw(levels[1], near, middle);
                    draw(levels[2], middle, fade);
                }
            }
        }
    }
    fn fly(&mut self, eye: DVec3, sun: Vec3, time: f64) {
        for (k, b) in self.flock.iter().enumerate() {
            let (p, a) = b.at(time);
            let p = (p - eye).as_vec3();
            let dist = p.length();
            if dist > 900. {
                continue;
            }
            let front = DVec2::new(-a.sin(), a.cos());
            // A few strokes, then a glide.
            let beat = time * 3.1 + b.phase * 5.;
            let pose = if (beat * 0.13).sin() > 0.1 {
                1
            } else {
                [0, 1, 2, 1][(beat * 4. / 1.4) as usize % 4]
            };
            let size = 1.25 + 0.3 * (k % 3) as f32;
            let map = if dist < SHADOW {
                first_map(sun, p, size)
            } else {
                MAPS.len()
            };
            self.lists[self.birds + pose].of(true, map).push([
                p.extend(size),
                Vec4::new(front.y as f32, -front.x as f32, 0., 1.),
                Vec4::new(-1., 0., 0., 0.),
            ]);
        }
    }
    /// The pipeline for props is set already. `stage` and `map` are as in `objects.rs`.
    /// Stage 3 draws what has no depth yet.
    pub fn draw(&self, p: &mut RenderPass, stage: usize, map: Option<usize>) {
        p.set_vertex_buffer(1, self.instances.slice(..));
        for (mesh, batch) in &self.draws {
            // Birds and ropes come last. Their thin silhouettes would break
            // up in the 31 cm texels of the shared far map.
            if map == Some(2) && *mesh >= self.birds {
                continue;
            }
            let range = batch.part(map);
            let far = self.far.get(*mesh) == Some(&true);
            if range.is_empty() || stage > 0 && far != (stage == 3) {
                continue;
            }
            let mesh = match mesh.checked_sub(self.meshes.len()) {
                Some(k) => {
                    let cable = &self.cables[k];
                    // Orthographic shadows need no lens subdivisions.
                    if cable.close && map.is_none() {
                        &cable.detail
                    } else {
                        &cable.mesh
                    }
                }
                None => &self.meshes[*mesh],
            };
            mesh.draw(p, range);
        }
        if stage == 3 {
            self.wisps.draw(p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use firn_world::scenery::gondola_line;

    #[test]
    fn a_crag_shades_from_afar_only_toward_a_low_sun() {
        let low = Vec3::new(0.98, 0.17, 0.).normalize();
        let high = Vec3::new(0.5, 0.86, 0.).normalize();
        let (near, far) = (Vec3::X * 300., Vec3::X * 2000.);
        assert!(shades(low, near, 15.));
        assert!(!shades(low, -near, 15.), "its shadow falls away");
        assert!(!shades(high, near, 15.), "its shadow is short");
        assert!(!shades(low, far, 15.), "its shadow ends before");
        assert!(!shades(low, near, 1.), "too small to show");
    }

    #[test]
    fn a_piste_marker_sweeps_aside_once_then_clears_the_chase_lens() {
        let mut poles = crate::branches::Branches::default();
        let foot = DVec3::ZERO;
        let mut s = firn_sim::snapshot::Snapshot {
            velocity: DVec3::Z * 19.,
            com: DVec3::new(-0.23, 1., -0.71),
            ..Default::default()
        };
        poles.slap(foot, 1., &s);
        let lean = |p: &mut crate::branches::Branches, time| {
            p.step(DVec3::X, DVec3::Z, [None; 2], time);
            let (way, angle) = p.lean_at(foot).unwrap_or_default();
            way * angle
        };
        let peak = lean(&mut poles, 0.054);
        assert!(peak.x > 0.7 && peak.y > 1.7 && peak.length() < 2.1);
        assert_eq!(peak, lean(&mut poles, 0.054));
        s.time = 0.087;
        poles.slap(foot, 1., &s);
        // At 179 ms the 3.04 m marker swings back within centimetres
        // of the eye. The upright foot alone would leave it visible.
        let rebound = lean(&mut poles, 0.179);
        assert!(rebound.y < -0.6 && rebound.length() < 0.85);
        let at = Vec3::new(-0.2, -2.66, 0.90);
        let arm = Vec3::new(-0.1, -3.3, 3.3);
        assert!(marker_visibility(at, 3.04, arm, 0.) > 0.15);
        assert_eq!(marker_visibility(at, 3.04, arm, poles.recoil_at(foot)), 0.);
        assert_eq!(poles.recoil_at(DVec3::X), 0.);
        assert!(lean(&mut poles, 1.).length() < 0.005);
        assert_eq!(lean(&mut poles, 0.), glam::Vec2::ZERO);
    }

    #[test]
    fn a_piste_marker_stays_visible_until_passed_then_clears_the_lens() {
        let arm = Vec3::new(0., -2.6, 2.85);
        let visible = |z| marker_visibility(Vec3::new(0., -1.7, z), 1.9, arm, 0.);
        let mut last = 1.;
        // Chase closing on the marker at 22.6 m/s, 16 ms per frame.
        for frame in 0..=10 {
            let z = 3.62 - frame as f32 * 0.362;
            let now = visible(z);
            assert!(now <= last && last - now < 0.3);
            last = now;
        }
        assert_eq!(last, 0.);
        assert_eq!(visible(2.85), 1.);
        let foot = Vec3::new(0., -1.9, 0.1);
        for recoil in [0., 0.4] {
            assert_eq!(marker_visibility(foot, 1.9, Vec3::ZERO, recoil), 1.);
            assert_eq!(marker_visibility(foot, 1.9, Vec3::Z * 0.1, recoil), 1.);
            assert_eq!(marker_visibility(foot - Vec3::Y * 4., 1.9, arm, recoil), 1.);
        }
    }

    #[test]
    fn park_chair_lines_match_their_destination_labels() {
        let check = |m: &firn_world::Mountain| {
            let mut lines = Vec::new();
            for (i, lift) in m.scenery.lifts.iter().enumerate() {
                let top = DVec2::from(lift.to);
                let chairs = park_service(m, top);
                if chairs {
                    lines.push(i);
                }
                for gate in &m.drops {
                    if DVec2::from(gate.at).distance(top) <= 105. {
                        assert_eq!(chairs, gate.freestyle, "{} line {i}", m.id);
                    }
                }
            }
            lines
        };
        assert_eq!(check(firn_world::home()), [2, 6, 19]);
    }

    #[test]
    fn only_uphill_cabins_take_the_scheduled_parties() {
        let order = [0, 1, 2, 3, 4, 5];
        assert_eq!(
            order.map(|k| cabin_tag(uphill_party(0, k, true))),
            [-4., -2., -5., -2., -4., -2.]
        );
        assert_eq!(
            order.map(|k| cabin_tag(uphill_party(0, k, false))),
            [-2.; 6]
        );
        assert_eq!(
            order.map(|k| uphill_party(0, k, true)),
            [Some(0), None, Some(1), None, Some(0), None]
        );
    }

    #[test]
    fn both_ropes_cast_even_with_the_towers_out_of_view() {
        let sun = Vec3::new(0., 0.6, 0.8);
        let eye = DVec3::new(1800., 1900., 2300.);
        // The endpoints project beyond the near map. One of the two
        // ropes still crosses it between them, beside the centre line.
        let above = eye + sun.as_dvec3() * 35.;
        let line = |x| [-30., 30.].map(|z| above + DVec3::new(x, 0., z));
        for side in [-1., 1.] {
            assert_eq!(cable_map(&line(side * 13.), 3.4, eye, sun), 0);
            let a = above + DVec3::X * side * 14.;
            let short = [a, a + DVec3::Z];
            assert_eq!(cable_map(&short, 0., eye, sun), 1);
            assert_eq!(cable_map(&short, 3.4, eye, sun), 0);
            assert_eq!(cable_map(&line(side * 55.), 3.4, eye, sun), 1);
            assert_eq!(cable_map(&line(side * 500.), 3.4, eye, sun), MAPS.len());
        }
    }

    #[test]
    fn undergrowth_stays_low_in_clearings_and_clear_of_a_fallen_rider() {
        let foot = DVec3::new(2., 15., 7.);
        for model in Model::ALL {
            let t = Thing::new(model, foot, DVec2::Y, 2.4, 3);
            let open = undergrowth(t, || 0.);
            if !matches!(model, Model::Bush | Model::Sapling | Model::Straw) {
                assert_eq!(t, open);
                continue;
            }
            assert_eq!(open.position, foot);
            assert!((0.2..=0.55).contains(&open.size));
            if model != Model::Straw {
                assert_eq!(t, undergrowth(t, || 0.6));
            }
            for plant in [open, t] {
                assert_eq!(brush_visibility(&plant, foot + DVec3::Y), 0.);
                assert_eq!(brush_visibility(&plant, foot + DVec3::X), 0.);
                assert_eq!(brush_visibility(&plant, foot + DVec3::Z * 4.), 1.);
            }
        }
    }

    #[test]
    fn both_gondola_meshes_carry_grips_over_the_station_towers() {
        // Short, steep station ramps with a much flatter span between them.
        let p = |z, y| DVec3::new(0., y, z);
        let posts = [p(0., 0.), p(2., 20.), p(38., 24.), p(40., 4.)];
        let samples = [
            posts[0],
            p(1., 10.),
            p(11., 21.),
            p(29., 23.),
            p(39., 14.),
            posts[3],
        ];
        let line = gondola_line(&posts, samples.into_iter());
        let fine = fine_line(&line);
        for sign in [-1., 1.] {
            for post in &posts[1..3] {
                let car = Thing::new(
                    Model::Cabin,
                    *post - DVec3::X * (3.4 * sign),
                    DVec2::Y * sign,
                    1.,
                    0,
                );
                assert!(grip_pose(&samples, DVec2::Y, &car).1 < 0.);
                for wire in [&line, &fine] {
                    assert!(wire.contains(post));
                    assert_eq!(grip_pose(wire, DVec2::Y, &car).1, 2.);
                }
            }
        }
    }

    #[test]
    fn a_tower_replaces_a_nearby_sample_without_a_short_segment() {
        let posts = [DVec3::ZERO, DVec3::Z * 10., DVec3::Z * 20.];
        for dz in [-0.001, 0., 0.001] {
            let samples = [posts[0], posts[1] + DVec3::Z * dz, posts[2]];
            assert_eq!(gondola_line(&posts, samples.into_iter()), posts);
        }
    }

    #[test]
    fn finer_lift_segments_stay_on_the_chord() {
        let chord = [DVec3::ZERO, DVec3::new(6., 4., 8.)];
        let fine = fine_line(&chord);
        assert_eq!(fine.len(), 5);
        for (i, p) in fine.into_iter().enumerate() {
            assert_eq!(p, chord[1] * (i as f64 / 4.));
        }
        let car = Thing::new(
            Model::Cabin,
            DVec3::new(3., 1.98, 4.),
            DVec2::new(0.6, 0.8),
            1.,
            0,
        );
        let (axis, height) = grip_pose(&chord, car.front, &car);
        assert!((height - 2.02).abs() < 1e-8);
        assert!(axis.distance(chord[1].normalize()) < 1e-8);
    }

    #[test]
    fn gondola_rollers_follow_the_cable_on_each_side_of_the_tower() {
        let post = DVec3::new(18., 125., 30.);
        let foot = post - DVec3::Y * 48.;
        let before = DVec3::new(-2.4, 3., 3.2);
        let after = DVec3::new(-3., 6., 4.);
        let line = [post - before, post, post + after];
        for wire in [line.to_vec(), fine_line(&line)] {
            let pitch = sheave_angles(&wire, foot).unwrap();
            assert!((pitch.x - 0.6).abs() < 1e-9);
            assert!((pitch.y - after.normalize().y).abs() < 1e-9);
            assert_eq!(sheave_angles(&wire, foot + DVec3::X), None);
        }
    }

    #[test]
    fn gondola_grip_tracks_the_span_in_both_directions() {
        let line = [DVec3::new(0., 1., -2.), DVec3::ZERO, DVec3::new(0., 1., 2.)];
        for sign in [-1., 1.] {
            let axis = |z: f64| {
                let at = DVec3::new(-3.4 * sign, z.abs() * 0.5, z);
                let front = DVec2::new(0.04, sign).normalize();
                let car = Thing::new(Model::Cabin, at, front, 1., 0);
                let (d, height) = grip_pose(&line, DVec2::Y, &car);
                assert!((height - 2.).abs() < 1e-8);
                d * sign
            };
            for z in [-2., -1., 1., 2.] {
                let expected = DVec3::new(0., 0.5 * f64::signum(z), 1.).normalize();
                assert!(axis(z).distance(expected) < 1e-8);
            }
            // No snap from one inclination to the other at the low point.
            assert!(axis(0.).distance(DVec3::Z) < 1e-8);
            assert!(axis(-0.001).distance(axis(0.001)) < 0.003);
        }
    }

    #[test]
    fn raised_towers_reach_the_snow_without_moving_the_cable() {
        // Above the rock face and in the Freight Yard.
        for rise in [30., 23.601608] {
            let mesh = models::scenery(Model::GondolaTower, 0, 0);
            let low = mesh
                .vertices
                .iter()
                .map(|v| v.position[1])
                .fold(0., f32::min);
            let mut t = Thing::new(Model::GondolaTower, DVec3::ZERO, DVec2::Y, 1., 0);
            assert_eq!(seat_tower(t, low), t);
            t.sink = -rise;
            let foot = DVec3::Y * f64::from(low);
            assert!(t.point(foot).y > 0.);
            let placed = seat_tower(t, low);
            assert!((placed.point(foot).y + 1.).abs() < 1e-6);
            for v in &mesh.vertices {
                let p = Vec3::from(v.position).as_dvec3();
                if p.y >= 0. {
                    assert_eq!(placed.point(p), t.point(p));
                } else {
                    // A loose ski can slide along the 75 cm contact post.
                    // Even on a raised tower there must be room for the
                    // shovel on the exposed part of the shaft.
                    let r = placed.point(p).with_y(0.).length();
                    assert!(r + 0.09 <= 0.75, "raised shaft radius {r:.3} m");
                }
            }
        }
    }

    /// Playtest, 2026-12-24: "the birds just fly into the mountiain".
    #[test]
    fn birds_stay_clear_of_the_mountain() {
        let ground = |x: f64, _: f64| 0.9 * x;
        let mut rng = Pcg32::new(1, 1);
        let bird = Bird::new(DVec3::Y * 26., 41., &mut rng, ground);
        for i in 0..4000 {
            let p = bird.at(f64::from(i) * 0.1).0;
            assert!(p.y - ground(p.x, p.z) > 15., "{p} is too close");
        }
    }
}
