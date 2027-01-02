//! Contact sheets of the skier: one row for each pose, one column for each side.
//! `POSES=turn,crash VIEWS=front,chase firn-app --capture skier --out DIR --size 420x520`.
//! `--size` is one picture of the sheet. `LOOKS=all` or a list of places in
//! `data/looks.ron`, `Jacket` for all jackets, `random7` or text codes makes a
//! row for each look, and
//! `COLUMNS=5` puts so many pictures side by side.
use super::{Camera, Gpu, Renderer, Ride, read_pixels, save};
use crate::camera::View;
use crate::character::Animator;
use crate::character::look::{Body, DYES, Dye, Look, Part, Pattern, presets};
use firn_sim::{
    math::Pose,
    pilot::{Pilot, Plan},
    sim::{Setup, Spawn},
    ski::SkiPreset,
    skier::{Landed, SkierTuning},
    snapshot::{SimEvent, SkierMode, Snapshot},
    terrain::Terrain,
    test_hill::Lane,
};
use glam::DVec3;
use std::path::Path;

const DT: f64 = 1. / 60.;
const MOOD_TICK: u64 = 1_000_006;

pub(super) const POSES: [&str; 7] = ["stand", "glide", "turn", "tuck", "stop", "air", "crash"];
/// What a skier does after a fall, with the seconds since they are up behind it:
/// `brush0.9`, `shake1.2`, `hands0.8`.
const MOODS: [&str; 3] = ["brush", "shake", "hands"];
/// Two more: the middle of a long jump, and just before its landing.
const JUMP: [&str; 2] = ["flight", "reach"];
pub(super) const VIEWS: [&str; 6] = ["front", "quarter", "side", "back", "close", "chase"];

/// A moment of a real run, reached the same way every time.
pub(super) struct Scene {
    pub ride: Ride,
    pub snapshot: Snapshot,
    chase: View,
    camera: Camera,
    /// What the skier sees, by a camera of its own.
    first: View,
    helmet: Camera,
}

impl Scene {
    pub fn new(pose: &str, renderer: &mut Renderer) -> Result<Self, String> {
        let mood = MOODS.iter().find_map(|name| {
            let after = pose.strip_prefix(name)?.parse::<f64>().ok()?;
            Some((*name, after))
        });
        let (plan, seconds, speed) = match pose {
            _ if mood.is_some() => (Plan::Glide, 0.7, 0.),
            "stand" => (Plan::Glide, 0.7, 0.),
            "glide" | "air" | "flight" | "reach" => (Plan::Glide, 1.6, 9.),
            "turn" => (Plan::Hold(0.55), 2.6, 12.),
            "tuck" => (Plan::Schuss, 2., 13.),
            "carve" => (Plan::Hold(0.85), 3.0, 17.),
            "stop" => (Plan::Stop, 2.3, 10.),
            "crash" | "rise" => (Plan::Random, 30., 17.),
            _ => {
                return Err(format!(
                    "unknown pose {pose}, expected one of {POSES:?} or {JUMP:?}"
                ));
            }
        };
        let mut tune = SkierTuning::default();
        let falls = matches!(pose, "crash" | "rise");
        if falls {
            tune.balance = [0.; 2];
            tune.steady.side[1] = 0.;
            tune.steady.fore[1] = 0.;
            tune.steady.body = 0.;
            tune.steady.skis[2] = 0.;
            tune.steady.step[2] = 0.;
            tune.steady.hold[1] = 0.;
        }
        let mut ride = Ride::real_test_hill(Lane::Groomed, setup()?, tune, Default::default());
        ride.restart(Some(Spawn {
            x: Lane::Groomed.centre(),
            z: if falls { 194. } else { 45. },
            speed,
            heading: DVec3::Z,
        }));
        let mut pilot = Pilot::new(plan, 43);
        let Self {
            mut ride,
            mut snapshot,
            mut chase,
            mut camera,
            mut first,
            mut helmet,
        } = Self::of(ride);
        renderer.new_skier();
        let mut fell = None;
        for frame in 0..(seconds / DT) as usize {
            snapshot = ride.advance_driven(DT, |r| pilot.drive(r.sim().unwrap(), &*r.hill), |_| {});
            renderer.animate(&snapshot, &*ride.hill);
            chase = camera.update(
                &snapshot,
                &*ride.hill,
                DT,
                Default::default(),
                Default::default(),
            );
            first = helmet.update(
                &snapshot,
                &*ride.hill,
                DT,
                Default::default(),
                Default::default(),
            );
            if pose == "rise" {
                if snapshot.rise > 0.45 {
                    break;
                }
            } else if snapshot.mode == SkierMode::Crashed {
                let since = *fell.get_or_insert(frame);
                if frame - since > 34 {
                    break;
                }
            }
        }
        if let Some((name, after)) = mood {
            let still = snapshot.clone();
            let why = match name {
                "hands" => SimEvent::Trick {
                    trick: Default::default(),
                    landed: Landed::Clean,
                },
                _ => SimEvent::BodyImpact {
                    position: still.com,
                    speed: if name == "shake" { 13. } else { 3. },
                },
            };
            for i in 0..=(after / DT) as u64 {
                let mut s = still.clone();
                // A moment, and above blows, at which the skier is in the mood for it.
                s.tick = MOOD_TICK + i * 17;
                // Later than the last frame, or this one is taken for the same.
                s.time += (i + 1) as f64 * DT;
                s.velocity = DVec3::ZERO;
                s.control = Default::default();
                s.events = vec![];
                if i == 0 {
                    s.events = vec![why, SimEvent::BackUp];
                }
                renderer.animate(&s, &*ride.hill);
                snapshot = s;
            }
        }
        if pose == "air" || JUMP.contains(&pose) {
            // A clean jump off an edge that the Test Hill does not have.
            let (up_speed, frames, fold) = match pose {
                "air" => (5.4, 24, 0.14),
                "flight" => (8.2, 66, 0.),
                _ => (8.2, 300, 0.),
            };
            let start = snapshot.clone();
            for i in 1..=frames {
                let t = f64::from(i) * DT;
                let mut s = start.clone();
                s.mode = SkierMode::Airborne;
                s.time += t;
                s.tick += i as u64 * 17;
                let rise = DVec3::Y * (up_speed * t - 4.9 * t * t);
                let flat = start.velocity * DVec3::new(1., 0.3, 1.);
                let move_by = flat * t + rise;
                s.velocity = flat + DVec3::Y * (up_speed - 9.8 * t);
                let up = |p: &mut Pose, more: f64| p.p += move_by + DVec3::Y * more;
                let fold = fold * (t * 5.).min(1.);
                up(&mut s.pelvis, 0.);
                up(&mut s.upper, 0.);
                s.boots.iter_mut().for_each(|b| up(b, fold));
                s.skis.iter_mut().for_each(|k| {
                    up(&mut k.pose, fold);
                    k.load = 0.;
                });
                s.com += move_by;
                renderer.animate(&s, &*ride.hill);
                let still = Default::default();
                first = helmet.update(&s, &*ride.hill, DT, still, Default::default());
                let ski = s.skis[0].pose.p;
                let low = ski.y - ride.hill.height(ski.x, ski.z) < 0.5 && t > 0.5;
                chase.eye += (move_by - rise * 0.4) * f64::from(low || i == frames);
                snapshot = s;
                if low {
                    break;
                }
            }
        }
        Ok(Self {
            ride,
            snapshot,
            chase,
            camera,
            first,
            helmet,
        })
    }

    /// The first moment of a ride.
    pub fn of(ride: Ride) -> Self {
        let mut camera = Camera::default();
        let snapshot = ride.snapshot().clone();
        let still = Default::default();
        let chase = camera.update(&snapshot, &*ride.hill, 0., still, Default::default());
        let mut helmet = Camera::default();
        helmet.set_mode(crate::camera::Mode::Helmet);
        let first = helmet.update(&snapshot, &*ride.hill, 0., still, Default::default());
        Self {
            ride,
            snapshot,
            chase,
            camera,
            first,
            helmet,
        }
    }

    /// Goes on to the next moment, and the camera with it.
    pub fn follow(&mut self, snapshot: Snapshot, dt: f64) {
        let still = Default::default();
        let hill = &*self.ride.hill;
        self.chase = (self.camera).update(&snapshot, hill, dt, still, Default::default());
        self.first = (self.helmet).update(&snapshot, hill, dt, still, Default::default());
        self.snapshot = snapshot;
    }

    pub fn view(&self, name: &str) -> Result<View, String> {
        match name {
            "chase" => Ok(self.chase),
            "first" => Ok(self.first),
            _ => Self::looking(&self.snapshot, &*self.ride.hill, name),
        }
    }

    /// The skier of a snapshot from one of the fixed sides.
    pub fn looking(s: &Snapshot, hill: &dyn Terrain, name: &str) -> Result<View, String> {
        let fallen = s.mode == SkierMode::Crashed;
        let front = if fallen {
            s.velocity
        } else {
            s.pelvis.q * DVec3::Z
        };
        let front = (front * DVec3::new(1., 0., 1.)).normalize_or(DVec3::Z);
        let left = DVec3::Y.cross(front);
        let feet = (s.boots[0].p + s.boots[1].p) * 0.5;
        let middle = if fallen {
            s.pelvis.p
        } else {
            feet.lerp(s.upper.p, 0.62)
        };
        let from = |along: f64, side: f64, up: f64, fov: f64, at: DVec3| {
            let offset = front * along + left * side + DVec3::Y * up;
            let mut eye = at + offset;
            eye.y = eye.y.max(hill.height(eye.x, eye.z) + 0.25);
            View {
                eye,
                direction: (at - eye).normalize(),
                fov,
                ..Default::default()
            }
        };
        Ok(match name {
            "front" => from(4.6, 0.25, 0.55, 28., middle),
            "quarter" => from(3.4, -3.2, 0.7, 28., middle),
            "side" => from(0.1, -4.7, 0.45, 28., middle),
            "shafts" => from(-2.8, 0., 0.70, 38., middle - DVec3::Y * 0.17),
            "back" => from(-4.6, -0.4, 0.8, 28., middle),
            "close" => from(1.5, -0.95, 0.3, 32., s.upper.p + DVec3::Y * 0.17),
            "face" => from(1.0, -0.6, 0.12, 24., s.upper.p + DVec3::Y * 0.36),
            "nape" => from(-1.0, -0.8, 0.25, 26., s.upper.p + DVec3::Y * 0.3),
            "boot" | "boot3" | "boot8" | "heel" => {
                let d = match name {
                    "boot3" => 3.,
                    "boot8" => 8.,
                    _ => 0.6,
                };
                let at = s.boots[0].p + front * 0.040;
                let z = if name == "heel" { -0.48 } else { 0.48 };
                from(z * d, 0.8 * d, 0.36 * d, 32., at)
            }
            "feet" => from(1.7, -1.9, 1.5, 32., feet + front * 0.25),
            "calves" => from(-1.8, -0.7, 0.35, 24., feet + DVec3::Y * 0.2),
            "hands" => from(1.6, 1.6, 0.5, 20., middle + front * 0.42 + left * 0.33),
            "far" => from(-11., 5., 3., 28., middle),
            "rear" => from(-2.6, -0.45, 0.35, 28., s.pelvis.p - DVec3::Y * 0.02),
            "lap" => from(2.4, -0.7, 0.45, 28., s.pelvis.p - DVec3::Y * 0.05),
            "hip" => from(-0.5, -2.6, 0.35, 28., s.pelvis.p - DVec3::Y * 0.02),
            "shoulders" => from(-1.7, -0.5, 0.35, 28., s.upper.p + DVec3::Y * 0.05),
            "behind" => from(-4., 0.35, 1.05, 40., middle + DVec3::Y * 0.15),
            "head" => from(1.35, -0.75, 0.10, 24., s.upper.p + DVec3::Y * 0.24),
            "tail" => from(-1.15, -0.75, 0.30, 26., s.upper.p + DVec3::Y * 0.24),
            "grip" => from(1.25, 0.95, 0.25, 20., middle + front * 0.42 + left * 0.30),
            "cuffs" => from(
                1.45,
                -1.15,
                0.45,
                22.,
                feet + DVec3::Y * 0.16 + front * 0.06,
            ),
            _ => {
                return Err(format!(
                    "unknown view {name}, expected one of {VIEWS:?}, face, nape, feet, calves, hands, far, first, head:TURN:UP:FAR:FOV, or a glove as in {GLOVE:?}"
                ));
            }
        })
    }
}

/// Sides from which a view shows the right glove: as the skier sees it, on its back,
/// from ahead, and the fingertips from the inside.
const GLOVE: [&str; 4] = ["glove", "knuckles", "fist", "palm"];

/// One of them, 40 cm away as an arm would hold it.
fn glove(name: &str, renderer: &Renderer, s: &Snapshot) -> Option<View> {
    use crate::character::Bone;
    let grip = renderer.part(Bone::FistR);
    let ahead = (s.pelvis.q * DVec3::Z).with_y(0.).normalize_or(DVec3::Z);
    let right = ahead.cross(DVec3::Y);
    let way = match name {
        "glove" => renderer.part(Bone::Head) + ahead * 0.1 - grip,
        "knuckles" => right * 1.1 + DVec3::Y * 0.5 + ahead * 0.25,
        "fist" => ahead + DVec3::Y * 0.25 + right * 0.2,
        "palm" => ahead * 0.4 + DVec3::Y * 0.3 - right,
        _ => return None,
    };
    Some(View {
        eye: grip + way.normalize() * 0.4,
        direction: -way.normalize(),
        fov: 34.,
        ..Default::default()
    })
}

/// The head from any side: `head:30:0.1:1.5:20` is 30 degrees to the skier's right of
/// straight ahead, up by a tenth of the distance of 1.5 m, through a lens of 20 degrees.
fn portrait(name: &str, renderer: &Renderer, s: &Snapshot) -> Option<View> {
    use crate::character::Bone;
    let of = name.strip_prefix("head:")?.split(':');
    let of: Vec<f64> = of.filter_map(|v| v.parse().ok()).collect();
    let [turn, up, far, fov] = of.try_into().ok()?;
    let ahead = (s.pelvis.q * DVec3::Z).with_y(0.).normalize_or(DVec3::Z);
    let (sin, cos) = f64::to_radians(turn).sin_cos();
    let way = ahead * cos + ahead.cross(DVec3::Y) * sin + DVec3::Y * up;
    Some(View {
        eye: renderer.part(Bone::Head) + DVec3::Y * 0.07 + ahead * 0.02 + way * far,
        direction: -way.normalize(),
        fov,
        ..Default::default()
    })
}

/// Copy a single RGBA picture without changing the rest of the sheet.
/// Rails write straight into a fixed grid as each frame arrives.
pub(super) fn place_cell(
    sheet: &mut [u8],
    columns: usize,
    [w, h]: [usize; 2],
    i: usize,
    cell: &[u8],
) {
    let (left, top) = (i % columns * w, i / columns * h);
    for (y, row) in cell.chunks_exact(w * 4).enumerate() {
        let at = ((top + y) * w * columns + left) * 4;
        sheet[at..at + w * 4].copy_from_slice(row);
    }
}

/// Pictures of one size put together in rows.
pub(super) struct Sheet {
    cell: [usize; 2],
    columns: usize,
    cells: Vec<Vec<u8>>,
}

impl Sheet {
    pub fn new(cell: wgpu::Extent3d, columns: usize) -> Self {
        Self {
            cell: [cell.width as usize, cell.height as usize],
            columns: columns.max(1),
            cells: vec![],
        }
    }

    pub fn push(&mut self, pixels: Vec<u8>) {
        self.cells.push(pixels);
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let [w, h] = self.cell;
        let columns = self.columns.min(self.cells.len().max(1));
        let rows = self.cells.len().div_ceil(columns);
        let mut all = vec![255; w * columns * h * rows * 4];
        for (i, cell) in self.cells.iter().enumerate() {
            place_cell(&mut all, columns, self.cell, i, cell);
        }
        let extent = wgpu::Extent3d {
            width: (w * columns) as u32,
            height: (h * rows) as u32,
            depth_or_array_layers: 1,
        };
        save(path, extent, &all)
    }
}

/// The skis to stand on: `SKI=Carver` or `SKI=Powder`.
fn setup() -> Result<Setup, String> {
    let mut setup = Setup::default();
    if let Ok(name) = std::env::var("SKI") {
        let ski = SkiPreset::ALL
            .into_iter()
            .find(|s| format!("{s:?}") == name);
        setup.ski = ski.ok_or("unknown SKI")?;
    }
    Ok(setup)
}

/// A comma-separated list from the environment.
pub(super) fn list(name: &str, all: &[&str]) -> Vec<String> {
    match std::env::var(name) {
        Ok(v) => v.split(',').map(|s| s.trim().to_owned()).collect(),
        Err(_) => all.iter().map(|s| (*s).to_owned()).collect(),
    }
}

/// A place in the list of presets, the name of a part for all styles with a cut,
/// `random` with a seed, `bodies`, `patterns`, or a text code. Changes follow after
/// semicolons: `0;Backpack=None;Trousers=Slim/Silver/Slate;body=8.7.3`.
pub(super) fn look(name: &str) -> Result<Vec<Look>, String> {
    if let Some((name, change)) = name.rsplit_once(';') {
        let mut looks = look(name)?;
        let wrong = || format!("{change}: expected a part and one of its styles");
        let (what, to) = change.split_once('=').ok_or_else(wrong)?;
        let sizes: Vec<u8> = to.split('.').filter_map(|n| n.parse().ok()).collect();
        for look in &mut looks {
            if let ("body", &[height, build, shape]) = (what, &sizes[..]) {
                look.body = Body {
                    height,
                    build,
                    shape,
                    fine: [0; 3],
                };
                continue;
            }
            // `face=14:31.15:-20`: landmarks and where they stand.
            if what == "face" {
                for edit in to.split('.') {
                    let (i, at) = edit.split_once(':').ok_or_else(wrong)?;
                    let i = i.parse().ok().filter(|i| *i < 30 && *i != 12);
                    let at = at.parse().map_err(|_| wrong())?;
                    look.sculpt.set_place(i.ok_or_else(wrong)?, at);
                }
                continue;
            }
            let part = Part::ALL.into_iter().find(|p| p.label() == what);
            let part = part.ok_or_else(wrong)?;
            let mut names = to.split('/');
            let style = (names.next()).and_then(|n| part.styles().iter().position(|s| s.name == n));
            let choice = look.part_mut(part);
            choice.style = style.ok_or_else(wrong)? as u8;
            for (dye, name) in choice.dyes.iter_mut().zip(names) {
                let place = DYES.iter().position(|d| d.0 == name);
                *dye = Dye(place.ok_or_else(wrong)? as u8);
            }
        }
        return Ok(looks);
    }
    if let Some(seed) = name.strip_prefix("random") {
        return Ok(vec![Look::random(seed.parse().unwrap_or(0))]);
    }
    if name == "bodies" {
        // The corners of all bodies there can be.
        let most = Body::STEPS - 1;
        let body = |i: u8| Body {
            height: most * (i & 1),
            build: most * (i >> 1 & 1),
            shape: most * (i >> 2),
            fine: [0; 3],
        };
        let looks = (0..8).map(|i| Look {
            body: body(i),
            ..Look::default()
        });
        return Ok(looks.collect());
    }
    if name == "patterns" {
        let looks = Pattern::ALL.into_iter().enumerate().map(|(i, pattern)| {
            let mut look = presets()[i].look;
            for part in [Part::Jacket, Part::Trousers, Part::Headwear, Part::Skis] {
                look.part_mut(part).pattern = pattern;
            }
            look.part_mut(Part::Pack).style = 0;
            look
        });
        return Ok(looks.collect());
    }
    if name == "all" {
        return Ok(presets().iter().map(|p| p.look).collect());
    }
    if let Some(part) = Part::ALL.into_iter().find(|p| p.label() == name) {
        let with = |style| {
            let mut look = Look::default();
            // Nothing in front of what is to be seen.
            if matches!(part, Part::Hair | Part::Face | Part::Eyewear | Part::Jacket) {
                look.part_mut(Part::Scarf).style = 0;
            }
            if part == Part::Hair {
                for (part, style) in [
                    (Part::Headwear, 6),
                    (Part::Eyewear, 4),
                    (Part::Face, 0),
                    (Part::Jacket, 4),
                    (Part::Pack, 0),
                ] {
                    look.part_mut(part).style = style;
                }
            }
            look.part_mut(part).style = style as u8;
            look
        };
        let own = |i: &usize| usize::from(part.styles()[*i].like) == *i;
        return Ok((0..part.styles().len()).filter(own).map(with).collect());
    }
    let preset = name.parse().ok().and_then(|i: usize| presets().get(i));
    match preset {
        Some(preset) => Ok(vec![preset.look]),
        None => Look::from_code(name)
            .map(|l| vec![l])
            .map_err(|e| format!("{name}: {e}")),
    }
}

/// With `CROWD=15` in the environment, so many other skiers beside and before
/// the player's own, as far away as in a race. `FADE=0.5` makes them half there. `them` is
/// empty at first and keeps them from frame to frame: to dress takes a millisecond.
pub(super) fn crowd(
    them: &mut Vec<Animator>,
    renderer: &mut Renderer,
    view: View,
    hill: &dyn Terrain,
    s: &Snapshot,
) {
    let number = |name: &str| std::env::var(name).ok().and_then(|v| v.parse::<f64>().ok());
    let Some(count) = number("CROWD") else {
        return;
    };
    let own = renderer.own();
    let ahead = (view.direction * DVec3::new(1., 0., 1.)).normalize_or(DVec3::Z);
    let left = DVec3::Y.cross(ahead);
    let fade = number("FADE").unwrap_or(1.) as f32;
    for i in them.len()..count as usize {
        let mut animator = Animator::new(&Default::default());
        animator.requested = Look::random(i as u64 + 3);
        them.push(animator);
    }
    renderer.others = (them.iter_mut().enumerate())
        .map(|(i, animator)| {
            let (row, seat) = (i / 5, i % 5);
            let far = [2.2, 9., 24.][row.min(2)] + 1.3 * (seat % 2) as f64;
            let side = (seat as f64 - 2.) * (1.5 + far * 0.13);
            let pose = animator.update(
                s,
                &crate::character::AnimView {
                    ground: &|x, z| hill.height(x, z),
                    look_ahead: None,
                    dt: DT,
                },
            );
            let mut other = animator.shown(pose, fade, false);
            let at = other.pose.origin + ahead * far + left * side;
            let climb = hill.height(at.x, at.z) - hill.height(own.pose.origin.x, own.pose.origin.z);
            other.pose.origin = at + DVec3::Y * climb;
            other
        })
        .collect();
}

pub(super) fn run(
    out: &Path,
    gpu: &Gpu,
    texture: &wgpu::Texture,
    mut renderer: Renderer,
) -> Result<(), String> {
    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
    if std::env::var_os("SHADE").is_some() || std::env::var_os("TIME").is_some() {
        super::daylight(&mut renderer);
    }
    let views = list("VIEWS", &VIEWS);
    // The pose for the skier's own eyes is not the one for a camera behind.
    renderer.worn(views.iter().all(|v| v == "first"));
    let target = texture.create_view(&Default::default());
    let extent = texture.size();
    let looks = match std::env::var("LOOKS").as_deref() {
        Ok(_) => list("LOOKS", &[])
            .iter()
            .map(|n| look(n))
            .collect::<Result<Vec<_>, _>>()?
            .concat(),
        Err(_) => vec![Look::default()],
    };
    let columns = std::env::var("COLUMNS").ok().and_then(|v| v.parse().ok());
    let mut sheet = Sheet::new(extent, columns.unwrap_or(views.len()));
    let poses = list("POSES", &POSES);
    let rows = (poses.iter()).flat_map(|p| looks.iter().map(move |l| (p, l)));
    for (pose, look) in rows {
        renderer.wear(look);
        let mut scene = Scene::new(pose, &mut renderer)?;
        for name in &views {
            let near = glove(name, &renderer, &scene.snapshot);
            let view = match near.or_else(|| portrait(name, &renderer, &scene.snapshot)) {
                Some(view) => view,
                None => scene.view(name)?,
            };
            crowd(
                &mut Vec::new(),
                &mut renderer,
                view,
                &*scene.ride.hill,
                &scene.snapshot,
            );
            // Let light and shadows settle.
            for _ in 0..2 {
                renderer.camera_cut();
                renderer.draw(
                    gpu,
                    &target,
                    [extent.width, extent.height],
                    &mut scene.ride,
                    &scene.snapshot,
                    view,
                );
            }
            sheet.push(read_pixels(gpu, texture, extent));
        }
    }
    let path = out.join("skier.png");
    sheet.save(&path)?;
    println!("{}", path.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_cell_leaves_the_other_pictures_and_padding_alone() {
        let picture = [1; 8].into_iter().chain([2; 8]).collect::<Vec<_>>();
        for pad in [0, 255] {
            let mut grid = [pad; 96];
            place_cell(&mut grid, 3, [2, 2], 4, &picture);
            let mut expected = [pad; 96];
            expected[56..64].fill(1);
            expected[80..88].fill(2);
            assert_eq!(grid, expected);
        }
    }

    const SIZE: [u32; 2] = [800, 800];
    /// Pixels from one sample of a patch to the next, and samples each way.
    const PATCH: [u32; 2] = [4, 6];

    /// Burnt-out snow in full sun measured 0. Pixels of 300 on the edge of a ski,
    /// where white is about 1, measured 41 to 140, and pixels of 3000 up to 254.
    const FLARE: u32 = 30;

    /// How far a patch of the picture is white only because of the glow: 0 for
    /// snow in the sun, which is white by itself, up to 255 for a white ball
    /// over something black. `None` where the patch is not all pure white.
    fn flare(shown: &[u8], plain: &[u8], [x, y]: [u32; 2]) -> Option<u32> {
        let [step, n] = PATCH;
        let mut sum = 0;
        for k in 0..n * n {
            let at = (((y + k / n * step) * SIZE[0] + x + k % n * step) * 4) as usize;
            if shown[at..at + 3].iter().any(|v| *v < 252) {
                return None;
            }
            sum += 255 - u32::from(*plain[at..at + 3].iter().min().unwrap());
        }
        Some(sum / (n * n))
    }

    /// The worst patch 20 pixels wide in the part of the picture that has the
    /// skier in it.
    fn worst(shown: &[u8], plain: &[u8]) -> Option<(u32, [u32; 2])> {
        let places = (200..SIZE[1] - 80)
            .step_by(4)
            .flat_map(|y| (80..SIZE[0] - 80).step_by(4).map(move |x| [x, y]));
        places
            .filter_map(|p| flare(shown, plain, p).map(|f| (f, p)))
            .max()
    }

    /// Without this the test below could pass because it sees nothing.
    #[test]
    fn a_flare_is_told_from_snow_in_the_sun() {
        let of = |v: u8| vec![v; (SIZE[0] * SIZE[1] * 4) as usize];
        // Both pictures white: snow. White over dark cloth: a ball.
        assert_eq!(worst(&of(255), &of(255)).unwrap().0, 0);
        assert!(worst(&of(255), &of(90)).unwrap().0 > FLARE);
        assert_eq!(worst(&of(240), &of(90)), None);
        // A ball no wider than the patch, in snow that is nearly white.
        let (mut shown, mut plain) = (of(240), of(240));
        for (x, y) in (400..424).flat_map(|x| (400..424).map(move |y| (x, y))) {
            let at = ((y * SIZE[0] + x) * 4) as usize;
            shown[at..at + 3].fill(255);
            plain[at..at + 3].fill(120);
        }
        let (glow, [x, y]) = worst(&shown, &plain).unwrap();
        assert!(glow > FLARE && (400..404).contains(&x) && (400..404).contains(&y));
    }

    /// One far too bright pixel on a thin edge of a ski or helmet grows into a
    /// white ball as wide as the skier, because bright things bloom.
    #[test]
    #[ignore = "requires a WebGPU adapter"]
    fn no_part_of_a_skier_flares_into_a_white_ball() {
        let gpu = pollster::block_on(Gpu::new(&wgpu::Instance::default(), None));
        let [width, height] = SIZE;
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            mip_level_count: 1,
            sample_count: 1,
            view_formats: &[],
        });
        let target = texture.create_view(&Default::default());
        let mut renderer = Renderer::new(&gpu, texture.format());
        let white = Look {
            // The brightest skier there can be.
            parts: Look::default().parts.map(|mut c| {
                c.dyes = [crate::character::look::Dye(0); 3];
                c
            }),
            ..Look::default()
        };
        for look in [Look::default(), white, Look::random(5), Look::random(12)] {
            renderer.wear(&look);
            for pose in ["turn", "tuck", "stop", "flight", "crash"] {
                let mut scene = Scene::new(pose, &mut renderer).unwrap();
                for name in ["quarter", "side", "back", "chase"] {
                    let view = scene.view(name).unwrap();
                    for i in 0..6 {
                        // Thin edges fall on other samples every time.
                        let mut view = view;
                        view.eye += DVec3::new(0.0031, 0.0017, 0.0023) * f64::from(i);
                        renderer.camera_cut();
                        let mut draw = |renderer: &mut Renderer| {
                            let s = &scene.snapshot;
                            renderer.draw(&gpu, &target, SIZE, &mut scene.ride, s, view);
                            read_pixels(&gpu, &texture, texture.size())
                        };
                        let shown = draw(&mut renderer);
                        if worst(&shown, &shown).is_none() {
                            continue;
                        }
                        let cfg = &mut renderer.cfg;
                        let glow = [&mut cfg.bloom, &mut cfg.streak].map(std::mem::take);
                        renderer.camera_cut();
                        let plain = draw(&mut renderer);
                        [renderer.cfg.bloom, renderer.cfg.streak] = glow;
                        let found = worst(&shown, &plain);
                        assert!(
                            found.is_none_or(|(glow, _)| glow < FLARE),
                            "{pose} {name} {i}: glow of {found:?} in {}",
                            look.code()
                        );
                    }
                }
            }
        }
    }
}
