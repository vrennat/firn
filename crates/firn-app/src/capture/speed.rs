//! How fast a ride looks: how the snow moves across the picture, from every view.
//! `firn --capture speed --out dir` slides a skier down an even slope at steady speeds,
//! `RUN=run.csv FROM=40 TO=52 firn --capture speed --out dir` measures a stretch of a log.
//!
//! | Variable | Meaning |
//! | --- | --- |
//! | `EYE` | Camera views by name, with commas between them. `action` if not set |
//! | `HZ` | Frames a second, 60 if not set |
//! | `SPEEDS` | Of the glide, m/s |
//! | `RUN`, `NOW`, `SUN` | As for `--capture run`. `FROM` and `TO` are in seconds |
//! | `FOV`, `REDUCED` | The player's field of view, and Reduced Motion if set |
//! | `FRAMES` | A file or a pipe for the pictures of the first view, as raw RGBA |
//!
//! Every view gets a table with one line for each frame, and prints one line for each
//! range of speeds. Places on the picture are its lower edge, the two lower corners,
//! the left and right edge halfway up, and the middle. `deg` is how fast the snow there
//! turns round the eye, in degrees a second, and `wide` how fast it crosses the picture,
//! in widths of the picture a second. `all` is the mean over all snow in the picture.
//! For a run a second table, `-threats`, has how much he hides of every tree and rock that
//! he is about to pass closely.
use super::{Camera, Gpu, Renderer, Ride, read_pixels};
use crate::{
    camera::{Mode, View, lens},
    runlog::Run,
};
use firn_sim::{
    sim::TICK,
    snapshot::{SimEvent, SkierMode, Snapshot},
    snow::SnowPreset,
    terrain::{ObstacleKind, Terrain},
    test_hill::{Lane, Plane},
};
use glam::{DVec2, DVec3, DVec4};
use std::{fmt::Write as _, io::Write as _, path::Path};

/// Where the snow is timed: across from the left and down from the top, 0 to 1.
const PLACES: [(&str, [f64; 2]); 6] = [
    ("low", [0.5, 0.98]),
    ("low_l", [0.02, 0.98]),
    ("low_r", [0.98, 0.98]),
    ("left", [0.02, 0.5]),
    ("right", [0.98, 0.5]),
    ("mid", [0.5, 0.5]),
];
/// Ranges of speed that a run is summed up by, m/s.
const BANDS: [f64; 8] = [0., 4., 8., 13., 20., 27., 34., 80.];
/// Drawn before the first picture, s, so that the snow holds all it would in play.
const LEAD: f64 = 6.;

/// A frame, as the camera saw it.
struct Shot {
    s: Snapshot,
    view: View,
    dt: f64,
}

/// The place on the snow under a spot of the picture.
fn under(view: &View, aspect: f64, at: [f64; 2], hill: &dyn Terrain) -> Option<DVec3> {
    // The straight picture that the lens bends to this one.
    let bent = DVec2::new(at[0] * 2. - 1., 1. - at[1] * 2.);
    let lens = view.lens(aspect as f32);
    let mut flat = bent;
    for _ in 0..40 {
        flat += bent - lens::place(flat, lens);
    }
    let into = view.matrix(aspect as f32).as_dmat4().inverse();
    let way = (into * DVec4::new(flat.x, flat.y, 0.06, 1.)).truncate();
    let way = way.normalize();
    let over = |t: f64| {
        let p = view.eye + way * t;
        p.y - hill.height(p.x, p.z)
    };
    let mut last = 0.;
    let mut t = 0.4;
    while t < 400. {
        if over(t) < 0. {
            let mut far = t;
            for _ in 0..24 {
                let mid = 0.5 * (last + far);
                if over(mid) < 0. {
                    far = mid;
                } else {
                    last = mid;
                }
            }
            return Some(view.eye + way * far);
        }
        last = t;
        t *= 1.03;
    }
    None
}

/// The way to a place as the camera sees it: right, up and ahead.
fn seen(view: &View, p: DVec3) -> DVec3 {
    let m = view.matrix(1.).as_dmat4();
    let axis = |i| m.row(i).truncate().normalize();
    let off = p - view.eye;
    DVec3::new(axis(0).dot(off), axis(1).dot(off), axis(3).dot(off)).normalize()
}

/// How fast a place on the snow moves: degrees and widths of the picture a second.
fn rush(last: &View, now: &View, aspect: f64, p: DVec3, dt: f64) -> Option<[f64; 2]> {
    let turn = seen(last, p).angle_between(seen(now, p)).to_degrees();
    let at = |v: &View| v.project_uv(p, aspect as f32);
    let (a, b) = (at(last)?, at(now)?);
    let wide = f64::from(b.0 - a.0).hypot(f64::from(b.1 - a.1) / aspect);
    Some([turn, wide].map(|v| v / dt))
}

/// Whether the skier stands before a place on the way ahead, and where that is.
fn hidden(shot: &Shot, aspect: f64, p: DVec3) -> Option<(bool, [f64; 2])> {
    let on = |p| {
        let at = shot.view.project_uv(p, aspect as f32);
        at.map(|(x, y)| [f64::from(x), f64::from(y)])
    };
    let s = &shot.s;
    let at = on(p)?;
    let head = on(s.upper.point(DVec3::Y * 0.54))?;
    let feet = on((s.boots[0].p + s.boots[1].p) * 0.5)?;
    // As wide on the picture as something 27 cm to his side.
    let side = shot.view.direction.cross(DVec3::Y).normalize_or_zero();
    let half = (on(s.com + side * 0.27)?[0] - on(s.com)?[0]).abs();
    let t = ((at[1] - head[1]) / (feet[1] - head[1])).clamp(0., 1.);
    let mid = head[0] + (feet[0] - head[0]) * t;
    let inside = at[1] > head[1] && at[1] < feet[1] && (at[0] - mid).abs() < half;
    Some((inside, at))
}

fn columns() -> String {
    let mut line = String::from("time,speed,mode,fov,eye,away,skier,middle");
    for unit in ["deg", "wide"] {
        for (name, _) in PLACES {
            write!(line, ",{name}_{unit}").unwrap();
        }
    }
    line + ",all_wide,ahead1_x,ahead1_y,ahead1_hidden,ahead2_x,ahead2_y,ahead2_hidden,lateral,back,yaw,pitch,roll"
}

/// One line of numbers for the frame `shots[1]`, after the frame `shots[0]`.
fn measure(
    shots: [&Shot; 2],
    ahead: [Option<DVec3>; 2],
    aspect: f64,
    hill: &dyn Terrain,
) -> Vec<f64> {
    let [last, now] = shots;
    let (s, view) = (&now.s, &now.view);
    let eye = view.eye.y - hill.height(view.eye.x, view.eye.z);
    let on = |p| (view.project_uv(p, aspect as f32)).map_or(f64::NAN, |(_, y)| f64::from(y));
    let (head, feet) = (
        on(s.upper.point(DVec3::Y * 0.54)),
        on((s.boots[0].p + s.boots[1].p) * 0.5),
    );
    let mut row = vec![
        s.time,
        s.velocity.length(),
        f64::from(s.mode as u8),
        view.fov,
        eye,
        view.eye.distance(s.com),
        feet - head,
        on(s.com),
    ];
    let speeds = PLACES.map(|(_, at)| {
        under(view, aspect, at, hill)
            .and_then(|p| rush(&last.view, view, aspect, p, now.dt))
            .unwrap_or([f64::NAN; 2])
    });
    for unit in 0..2 {
        row.extend(speeds.map(|v| v[unit]));
    }
    let (mut sum, mut n) = (0., 0.);
    for i in 0..16 * 10 {
        let at = [
            (f64::from(i % 16) + 0.5) / 16.,
            (f64::from(i / 16) + 0.5) / 10.,
        ];
        let p = under(view, aspect, at, hill);
        if let Some([_, wide]) = p.and_then(|p| rush(&last.view, view, aspect, p, now.dt)) {
            sum += wide;
            n += 1.;
        }
    }
    row.push(sum / f64::max(n, 1.));
    for p in ahead {
        let seen = p.and_then(|p| hidden(now, aspect, p));
        let (inside, [x, y]) = seen.unwrap_or((false, [f64::NAN; 2]));
        row.extend([x, y, f64::from(u8::from(inside))]);
    }
    let way = s.velocity.with_y(0.).normalize_or(DVec3::Z);
    let off = view.eye - s.com;
    row.extend([
        off.dot(way.cross(DVec3::Y)),
        -off.dot(s.velocity.normalize_or(way)),
        view.direction.x.atan2(view.direction.z).to_degrees(),
        view.direction.y.asin().to_degrees(),
        view.roll.to_degrees(),
    ]);
    row
}

/// Every tree and rock that he passes within a metre in the next seconds, 20 times a
/// second: when, how far from its edge at the closest, and how much of it he hides.
fn threats(shots: &[Shot], hz: f64, aspect: f64, hill: &dyn Terrain) -> String {
    let mut text = String::from("time,speed,mode,to,kind,radius,off,hidden\n");
    for k in (0..shots.len()).step_by((hz / 20.) as usize) {
        let now = &shots[k];
        if now.s.mode == SkierMode::Crashed {
            continue;
        }
        let ahead = &shots[k..(k + (2.6 * hz) as usize).min(shots.len())];
        hill.obstacles(now.s.com.x, now.s.com.z, 110., &mut |o| {
            let gap = |s: &Shot| (s.s.com - o.position).with_y(0.).length();
            let gaps = ahead.iter().map(gap).enumerate();
            let Some((n, off)) = gaps.min_by(|a, b| a.1.total_cmp(&b.1)) else {
                return;
            };
            if off > o.radius + 1. || n == 0 || n + 1 == ahead.len() {
                return;
            }
            let side = now.view.direction.cross(DVec3::Y).normalize_or_zero();
            let rock = o.kind == ObstacleKind::Rock;
            let tall = if rock { o.radius } else { o.height.min(4.) };
            let (mut all, mut lost) = (0., 0.);
            for i in 0..25 {
                let up = tall * (0.1 + 0.2 * f64::from(i / 5));
                let across = o.radius * 0.4 * f64::from(i % 5 - 2);
                let p = o.position + DVec3::Y * up + side * across;
                if !rock || hill.height(p.x, p.z) < p.y {
                    all += 1.;
                    lost += f64::from(u8::from(hidden(now, aspect, p).is_some_and(|h| h.0)));
                }
            }
            if all > 0. {
                let (time, speed) = (now.s.time, now.s.velocity.length());
                let (mode, kind) = (now.s.mode as u8, u8::from(rock));
                let (to, r, share) = (n as f64 / hz, o.radius, lost / all);
                writeln!(
                    text,
                    "{time:.3},{speed:.3},{mode},{to:.3},{kind},{r:.3},{off:.3},{share:.3}"
                )
                .unwrap();
            }
        });
    }
    text
}

/// The middle value of a column, without the frames that had no such snow.
fn middle(rows: &[&Vec<f64>], column: usize) -> f64 {
    let mut all: Vec<_> = rows
        .iter()
        .map(|r| r[column])
        .filter(|v| v.is_finite())
        .collect();
    all.sort_by(f64::total_cmp);
    all.get(all.len() / 2).copied().unwrap_or(f64::NAN)
}

fn summary(name: &str, rows: &[Vec<f64>]) {
    let header = columns();
    let at = |name: &str| header.split(',').position(|c| c == name).unwrap();
    println!(
        "{name}\n m/s    n   fov  eye   away skier |  deg/s low  low_l low_r  left right   mid | widths/s low  low_l low_r  left right   mid   all | hidden 1s  2s"
    );
    for band in BANDS.windows(2) {
        let rows: Vec<_> = rows
            .iter()
            .filter(|r| {
                (band[0]..band[1]).contains(&r[1]) && r[2] == f64::from(SkierMode::Skiing as u8)
            })
            .collect();
        if rows.is_empty() {
            continue;
        }
        let m = |name: &str| middle(&rows, at(name));
        let share =
            |name: &str| 100. * rows.iter().map(|r| r[at(name)]).sum::<f64>() / rows.len() as f64;
        print!(
            "{:4.1} {:4} {:5.1} {:4.2} {:6.2} {:5.2} | ",
            m("speed"),
            rows.len(),
            m("fov"),
            m("eye"),
            m("away"),
            m("skier")
        );
        PLACES
            .iter()
            .for_each(|(p, _)| print!(" {:5.0}", m(&format!("{p}_deg"))));
        print!(" |    ");
        PLACES
            .iter()
            .for_each(|(p, _)| print!(" {:5.2}", m(&format!("{p}_wide"))));
        println!(
            " {:5.2} | {:4.1} {:4.1} %",
            m("all_wide"),
            share("ahead1_hidden"),
            share("ahead2_hidden")
        );
    }
}

fn table(rows: &[Vec<f64>]) -> String {
    let mut text = columns() + "\n";
    for row in rows {
        let line: Vec<_> = row.iter().map(|v| format!("{v:.4}")).collect();
        text += &(line.join(",") + "\n");
    }
    text
}

fn views() -> Result<Vec<Camera>, String> {
    let names = std::env::var("EYE").unwrap_or("action".into());
    let mut cfg = crate::camera::Settings::default();
    crate::settings::Reload::default().update("camera.ron", &mut cfg);
    (names.split(','))
        .map(|name| {
            let mut camera = Camera::default();
            camera.cfg = cfg;
            camera.reduced_motion = std::env::var_os("REDUCED").is_some();
            camera.user_fov = std::env::var("FOV").ok().and_then(|v| v.parse().ok());
            camera.set_mode(Mode::named(name).ok_or(format!("no view {name}"))?);
            Ok(camera)
        })
        .collect()
}

fn number(name: &str, or: f64) -> Result<f64, String> {
    match std::env::var(name) {
        Ok(text) => text.parse().map_err(|_| format!("{name} is a number")),
        Err(_) => Ok(or),
    }
}

/// A skier who stands as he glides, slid down an even slope.
fn glide(out: &Path, aspect: f64, hz: f64) -> Result<(), String> {
    let speeds = std::env::var("SPEEDS").unwrap_or("5,10,16,24,32,42".into());
    let speeds: Vec<f64> = speeds.split(',').filter_map(|v| v.parse().ok()).collect();
    let hill = Plane::preset(18., SnowPreset::FirmGroomed);
    let mut ride = Ride::new(Lane::Groomed);
    let mut still = ride.advance(0., Default::default());
    for _ in 0..180 {
        still = ride.advance(1. / 60., Default::default());
    }
    let foot = (still.boots[0].p + still.boots[1].p) * 0.5;
    let down = DVec3::new(0., -hill.slope.sin(), hill.slope.cos());
    let dt = 1. / hz;
    for camera in views()? {
        let mut rows = Vec::new();
        for &speed in &speeds {
            let mut camera = camera.clone();
            let mut last: Option<Shot> = None;
            // Long enough for everything slow in a camera to come to rest.
            for i in 0..(12. * hz) as usize {
                let t = i as f64 * dt;
                let to = down * (speed * t) - foot + DVec3::Y * 0.02;
                let mut s = still.clone();
                s.time = t;
                s.events.clear();
                s.velocity = down * speed;
                s.com += to;
                for pose in [&mut s.pelvis, &mut s.upper] {
                    pose.p += to;
                }
                s.boots.iter_mut().for_each(|b| b.p += to);
                s.skis.iter_mut().for_each(|k| k.pose.p += to);
                let view = camera.update(&s, &hill, dt, Default::default(), DVec2::ZERO);
                let shot = Shot { s, view, dt };
                if let Some(last) = last.filter(|_| i + 1 == (12. * hz) as usize) {
                    let ahead = [1., 2.].map(|t| Some(shot.s.com + down * speed * t));
                    rows.push(measure([&last, &shot], ahead, aspect, &hill));
                }
                last = Some(shot);
            }
        }
        let name = format!("glide-{:?}-{hz:.0}", camera.mode).to_lowercase();
        summary(&name, &rows);
        std::fs::write(out.join(name + ".csv"), table(&rows)).map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub(super) fn run(
    out: &Path,
    gpu: &Gpu,
    texture: &wgpu::Texture,
    mut renderer: Renderer,
) -> Result<(), String> {
    let extent = texture.size();
    let size = [extent.width, extent.height];
    let aspect = f64::from(size[0]) / f64::from(size[1]);
    let hz = number("HZ", 60.)?;
    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
    let Ok(path) = std::env::var("RUN") else {
        return glide(out, aspect, hz);
    };
    if let Ok(name) = std::env::var("SUN") {
        super::logged::daylight(&mut renderer, &name)?;
    }
    let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
    let run = Run::parse(&text)?;
    let mut ride = run.ride(&super::gains(&run))?;
    let tape = run.tape();
    let end = tape.inputs.len() as f64 * TICK;
    let (from, to) = (number("FROM", 0.)?, number("TO", end)?.min(end));
    if from >= to {
        return Err("FROM is after the end".into());
    }
    let mut pipe = match std::env::var("FRAMES") {
        Ok(name) => Some(std::fs::File::create(name).map_err(|e| e.to_string())?),
        Err(_) => None,
    };
    let target = texture.create_view(&Default::default());
    let mut cameras = views()?;
    let mut shots: Vec<Vec<Shot>> = cameras.iter().map(|_| Vec::new()).collect();
    let mut tick = 0;
    let begin = (from - LEAD).max(0.);
    while (tick as f64) < begin / TICK {
        tape.step(&mut ride, tick);
        tick += 1;
    }
    for frame in 1..=((to - begin) * hz) as usize {
        let end = ((begin + frame as f64 / hz) / TICK).round() as usize;
        let dt = (end - tick) as f64 * TICK;
        let mut events = Vec::new();
        while tick < end {
            tape.step(&mut ride, tick);
            events.extend(ride.snapshot().events.iter().cloned());
            tick += 1;
        }
        let mut s = ride.snapshot().clone();
        s.events = events;
        let again = (s.events.iter()).any(|e| matches!(e, SimEvent::Restart));
        for (camera, shots) in cameras.iter_mut().zip(&mut shots) {
            if again {
                camera.reset_cut();
            }
            let view = camera.update(&s, &*ride.hill, dt, Default::default(), DVec2::ZERO);
            let s = s.clone();
            shots.push(Shot { s, view, dt });
        }
        if let Some(pipe) = &mut pipe {
            let view = shots[0].last().unwrap().view;
            renderer.draw(gpu, &target, size, &mut ride, &s, view);
            if s.time >= from {
                pipe.write_all(&read_pixels(gpu, texture, extent))
                    .map_err(|e| e.to_string())?;
            } else {
                (gpu.device.poll(wgpu::PollType::wait_indefinitely()))
                    .map_err(|e| e.to_string())?;
            }
        }
    }
    let stem = Path::new(&path)
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy();
    for (camera, shots) in cameras.iter().zip(&shots) {
        let later = |k: usize, t: f64| {
            let shot = shots.get(k + (t * hz) as usize)?;
            Some(shot.s.com - DVec3::Y * 0.5)
        };
        let rows: Vec<_> = (1..shots.len())
            .filter(|&k| shots[k].s.time >= from)
            .map(|k| {
                let ahead = [later(k, 1.), later(k, 2.)];
                measure([&shots[k - 1], &shots[k]], ahead, aspect, &*ride.hill)
            })
            .collect();
        let name = format!("{stem}-{from:.0}-{:?}-{hz:.0}", camera.mode).to_lowercase();
        summary(&name, &rows);
        let near = threats(shots, hz, aspect, &*ride.hill);
        std::fs::write(out.join(format!("{name}-threats.csv")), near).map_err(|e| e.to_string())?;
        std::fs::write(out.join(name + ".csv"), table(&rows)).map_err(|e| e.to_string())?;
    }
    Ok(())
}
