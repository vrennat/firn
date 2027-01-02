//! Falls onto and against the granite where it stands on the mountain.
use super::*;
use crate::scenery::{Model, Thing, granite};
use firn_sim::{
    crash::CrashStart,
    input::{Buttons, InputFrame},
    math::{cos, sin},
    sim::{Setup, Sim},
    snapshot::{SimEvent, SkierMode},
};
use std::collections::BTreeMap;

/// How deep a point lies in the rock, m. Zero outside.
fn depth(w: &World, p: DVec3) -> f64 {
    let mut deep = 0_f64;
    w.rock_blocks(p.x, p.z, 0.5, &mut |block| {
        let off = block.iter().map(|f| (p - f.point).dot(f.normal));
        deep = deep.max(-off.fold(f64::MIN, f64::max));
    });
    deep
}

struct Fall {
    hit: bool,
    /// Longest time a limb was more than 5 cm below a face, and the most of it.
    stuck: f64,
    deepest: f64,
    up: Option<f64>,
    /// What the stance stood in, and whether the skier fell again within 2 s.
    stands_in: f64,
    again: bool,
    /// Speed and height over the snow at the end.
    speed: f64,
    high: f64,
    /// How high over the snow they stood up, and how far they skied in the 5 s after.
    stood: f64,
    went: f64,
    /// The longest time they lay still although the player asked to get up, s.
    lay: f64,
}

fn fall(w: &World, at: DVec3, lift: f64, velocity: DVec3) -> Fall {
    let heading = velocity.with_y(0.).normalize_or(DVec3::Z);
    let spawn = Spawn {
        x: at.x,
        z: at.z,
        heading,
        speed: 0.,
    };
    let mut sim = Sim::new(w, spawn, Setup::default());
    let s = &sim.skier;
    let mut start = CrashStart {
        upper: s.upper,
        pelvis: s.pelvis,
        feet: s.feet,
        attached: [true; 2],
        seed: 7,
    };
    let [left, right] = &mut start.feet;
    for b in [&mut start.upper, &mut start.pelvis, left, right] {
        b.pose.p.y += lift;
        b.velocity = velocity;
    }
    sim.topple(&start);
    let mut f = Fall {
        hit: false,
        stuck: 0.,
        deepest: 0.,
        up: None,
        stands_in: 0.,
        again: false,
        speed: 0.,
        high: 0.,
        stood: 0.,
        went: 0.,
        lay: 0.,
    };
    let mut still = 0.;
    let mut stood_at = DVec3::ZERO;
    let mut since = 0.;
    for tick in 0..16_000 {
        // Nobody gets up unasked. The player keeps tapping after a while.
        let t = f64::from(tick) * 1e-3;
        let asks = tick > 3000 && tick % 500 < 50;
        let held = if asks {
            Buttons::POLE_PUSH
        } else {
            Buttons::default()
        };
        sim.step(w, &InputFrame::from_axes(0., 0., 0., 0., held));
        let s = sim.snapshot();
        for e in &s.events {
            f.hit |= matches!(e, SimEvent::ObstacleHit { rock: true, .. });
            f.again |= f.up.is_some() && matches!(e, SimEvent::Crash { .. });
            if matches!(e, SimEvent::BackUp) && f.up.is_none() {
                f.up = Some(t);
                f.stands_in = depth(w, s.com);
                f.stood = s.com.y - w.height(s.com.x, s.com.z);
                stood_at = s.com;
            }
        }
        if let Some(fall) = sim
            .fall()
            .filter(|_| s.mode == SkierMode::Crashed && s.rise == 0.)
        {
            let bodies = fall.bodies().iter();
            let deep = bodies.map(|b| depth(w, b.pose.p)).fold(0., f64::max);
            since = if deep > 0.05 { since + 1e-3 } else { 0. };
            f.stuck = f.stuck.max(since);
            f.deepest = f.deepest.max(deep);
        }
        if f.up.is_some() {
            f.went = f.went.max((s.com - stood_at).with_y(0.).length());
        }
        f.speed = s.velocity.length();
        let lies = t > 3.5 && f.up.is_none() && f.speed < 0.8 && s.rise == 0.;
        still = if lies { still + 1e-3 } else { 0. };
        f.lay = f.lay.max(still);
        f.high = s.com.y - w.height(s.com.x, s.com.z);
        if f.again || f.up.is_some_and(|up| t > up + 5.) {
            break;
        }
    }
    f
}

#[test]
fn whoever_falls_on_the_granite_stays_out_of_it_and_stands_up_beside_it() {
    let w = world();
    let mut shapes: BTreeMap<(bool, usize), &Thing> = BTreeMap::new();
    for t in &w.props.things {
        let n = granite::shapes(t.model);
        if n > 0 {
            let key = (t.model == Model::Fin, t.variant as usize % n);
            shapes.entry(key).or_insert(t);
        }
    }
    assert_eq!(shapes.len(), 7, "every shape stands somewhere");
    let mut bad = vec![];
    let mut hits = 0;
    let mut falls = 0;
    for (shape, t) in shapes {
        let c = t.position;
        let top = (0..400)
            .map(|i| c.y + 20. - f64::from(i) * 0.1)
            .find(|&y| depth(w, c.with_y(y)) > 0.)
            .unwrap_or(c.y);
        let down = w
            .surface(c.x, c.z)
            .normal()
            .with_y(0.)
            .normalize_or(DVec3::Z);
        let across = down.cross(DVec3::Y);
        let mut one = |name: String, f: Fall| {
            falls += 1;
            hits += usize::from(f.hit);
            let line = format!(
                "{shape:?} size {:.1} {name}: hit {}, deepest {:.2} for {:.2} s, up {:?}, in rock {:.2}, again {}, at last {:.1} m/s {:.1} m up",
                t.size, f.hit, f.deepest, f.stuck, f.up, f.stands_in, f.again, f.speed, f.high
            );
            println!("{line}");
            if f.stuck > 0.1 || f.up.is_none() || f.stands_in > 0. {
                bad.push(line);
            }
        };
        for k in 0..8 {
            let a = f64::from(k) * std::f64::consts::FRAC_PI_4;
            let from = -down * cos(a) + across * sin(a);
            let Some(at) = (0..40)
                .map(|i| c + from * (t.size * 0.5 + f64::from(i) * 0.5))
                .find(|p| {
                    let p = p.with_y(w.height(p.x, p.z));
                    (0..5).all(|h| depth(w, p + DVec3::Y * (0.4 * f64::from(h))) == 0.)
                })
            else {
                continue;
            };
            let at = at + from * 2.;
            one(
                format!("from {k}/8"),
                fall(w, at, 0.3, -from * 12. + DVec3::Y),
            );
        }
        for (name, velocity) in [("on top", DVec3::ZERO), ("over it", down * 5.)] {
            let lift = (top - w.height(c.x, c.z)).max(0.) + 1.;
            one(name.into(), fall(w, c, lift, velocity));
        }
    }
    println!("{hits} of {falls} falls hit the rock");
    assert!(hits * 2 > falls, "only {hits} of {falls} met the rock");
    assert!(bad.is_empty(), "{} bad:\n{}", bad.len(), bad.join("\n"));
}

/// Whether a skier who stands at `foot` touches no rock.
fn stands_clear(w: &World, foot: DVec3) -> bool {
    (0..10).all(|h| {
        [(0., 0.), (0.3, 0.), (-0.3, 0.), (0., 0.3), (0., -0.3)]
            .iter()
            .all(|&(x, z)| depth(w, foot + DVec3::new(x, 0.2 * f64::from(h), z)) == 0.)
    })
}

#[test]
fn whoever_drops_into_the_notch_of_a_fin_gets_out_and_skis_off() {
    let w = world();
    let fins = w.props.things.iter().filter(|t| t.model == Model::Fin);
    let mut fins: Vec<_> = fins.collect();
    fins.sort_by(|a, b| a.size.total_cmp(&b.size));
    let (mut bad, mut falls) = (vec![], 0);
    for t in fins.iter().take(6) {
        for (dx, dz) in [(0., 0.), (-0.15, 0.), (0., 0.15), (0., -0.15)] {
            let at = t.position + DVec3::new(dx, 0., dz) * t.size;
            let Some(top) = (0..400)
                .map(|i| at.y + 1.5 * t.size - f64::from(i) * 0.1)
                .find(|&y| depth(w, at.with_y(y)) > 0.)
            else {
                continue;
            };
            if !stands_clear(w, at.with_y(top + 1.)) {
                continue;
            }
            falls += 1;
            let f = fall(w, at, top + 1. - w.height(at.x, at.z), DVec3::ZERO);
            let line = format!(
                "size {:.1} at {dx} {dz}: deepest {:.2}, lay {:.1} s, up {:?}, in rock {:.2}, went {:.1} m, again {}, at last {:.1} m/s",
                t.size, f.deepest, f.lay, f.up, f.stands_in, f.went, f.again, f.speed
            );
            println!("NOTCH {line}");
            if f.deepest > 0.1
                || f.stuck > 0.1
                || f.lay > 1.5
                || f.stands_in > 0.
                || (f.up.is_some() && !f.again && f.went < 3.)
            {
                bad.push(line);
            }
        }
    }
    assert!(falls > 10, "only {falls} clear starts");
    assert!(
        bad.is_empty(),
        "{} of {falls} bad:\n{}",
        bad.len(),
        bad.join("\n")
    );
}
