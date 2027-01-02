//! The reference rides.

use super::meter::{
    KMH, Links, Meter, Thumb, Way, is_up, number as n, off, skier, sticks, stop, weave,
};
use super::{Hills, Number, Ride, Try};
use crate::leaps::{self, Leap, leaps};
use crate::rails::trial::{self, Entry, Trick, attempt_with};
use firn_sim::input::{Buttons, InputFrame};
use firn_sim::math::{atan2, clamp, fmax, wrap_angle};
use firn_sim::sim::{Sim, Spawn, TICK};
use firn_sim::skier::Grab;
use firn_sim::snapshot::SkierMode;
use firn_sim::terrain::Terrain;
use firn_sim::test_hill::Lane;
use firn_sim::walls::{Keys, Rider, ride_with};
use glam::DVec3;

pub const RIDES: &[Ride] = &[
    Ride {
        name: "straight tuck",
        about: "White Arrow from a standstill, in a tuck for 900 m",
        ski: tuck,
    },
    Ride {
        name: "pushing off",
        about: "Go held on the flat at the foot of the Test Hill, from a standstill",
        ski: push,
    },
    Ride {
        name: "first turn",
        about: "The stick goes all the way over at 50 km/h on the groomer, and then all the way back",
        ski: first_turn,
    },
    Ride {
        name: "linked carves",
        about: "Bell Run with the stick held three quarters over from turn to turn",
        ski: carves,
    },
    Ride {
        name: "short turns",
        about: "The whole stick from side to side as soon as the skis come round, with a little brake",
        ski: short_turns,
    },
    Ride {
        name: "hard stop on a groomer",
        about: "The brake and the whole stick at 80 km/h",
        ski: |h, t| hard_stop(h, t, Lane::Groomed, 80.),
    },
    Ride {
        name: "hard stop on ice",
        about: "The brake and the whole stick at 50 km/h",
        ski: |h, t| hard_stop(h, t, Lane::Ice, 50.),
    },
    Ride {
        name: "wedge",
        about: "The brake alone at 40 km/h on the groomer, for six seconds",
        ski: wedge,
    },
    Ride {
        name: "powder turns",
        about: "Round turns in 40 cm of cold powder",
        ski: powder,
    },
    Ride {
        name: "switch",
        about: "Turns the skis round on the groomer, links turns backward and stops",
        ski: switch,
    },
    Ride {
        name: "hop",
        about: "A pop on the open groomer at 40 km/h, with no jump",
        ski: hop,
    },
    Ride {
        name: "park jump",
        about: "The fourth jump of Freight Yard, once rolled over and once with a pop",
        ski: jump,
    },
    Ride {
        name: "spin with a grab",
        about: "A pop off the fifth jump of Freight Yard, one turn and a mute grab",
        ski: spin,
    },
    Ride {
        name: "box",
        about: "Low Bridge in Freight Yard, a 0.10 s tap aims for a 45 degree turn",
        ski: |h, t| rail(h, t, "Low Bridge", Trick::Taps(1)),
    },
    Ride {
        name: "rail",
        about: "Signal in Freight Yard, eight straight starts with one ski on the steel",
        ski: |h, t| rail(h, t, "Signal", Trick::Glide),
    },
    Ride {
        name: "superpipe",
        about: "Spillway from wall to wall for 26 seconds, with one thumb",
        ski: pipe,
    },
    Ride {
        name: "bumps",
        about: "Round turns over the mogul lane, with a little brake",
        ski: bumps,
    },
    Ride {
        name: "fall",
        about: "A backflip off the fourth jump of Freight Yard, held until the snow, and up again",
        ski: fall,
    },
];

/// The start of the lane at `z`, at a speed in km/h.
fn lane(lane: Lane, z: usize, t: &Try, kmh: f64) -> (Way, Spawn) {
    let way = Way::lane(lane.centre());
    let spawn = way.spawn(z, t.aside, kmh / KMH * t.pace);
    (way, spawn)
}

fn tuck(h: &Hills, t: &Try) -> Vec<Number> {
    const WHITE_ARROW: usize = 25;
    let mut way = Way::drop(h, WHITE_ARROW);
    let mut sim = skier(h, &h.home, way.spawn(0, t.aside, t.pace));
    let mut thumb = Thumb::new(t.late);
    let mut meter = Meter::default();
    let mut at = [0.; 2];
    while meter.path < 900. && meter.time < 90. && !meter.fell {
        let s = sim.snapshot();
        let line = way.look(s.com, 60.);
        // Small corrections, as nobody goes quite straight.
        let steer = if meter.speed > 8. {
            thumb.follow(clamp(-2. * off(s.velocity, line), -0.4, 0.4))
        } else {
            0.
        };
        sim.step(&h.home, &sticks(steer, 1., 0.));
        meter.look(&sim, line);
        for (at, kmh) in at.iter_mut().zip([50., 100.]) {
            if *at == 0. && meter.speed * KMH > kmh {
                *at = meter.time;
            }
        }
    }
    vec![
        n("time to 50 km/h", "s", 0.2, at[0]),
        n("time to 100 km/h", "s", 0.3, at[1]),
        n("top speed", "km/h", 3., meter.top * KMH),
        falls(meter.fell),
    ]
}

/// Falls in ten rides.
fn falls(fell: bool) -> Number {
    n(
        "falls in ten rides",
        "",
        0.5,
        10. * f64::from(u8::from(fell)),
    )
}

fn push(h: &Hills, t: &Try) -> Vec<Number> {
    let (_, spawn) = lane(Lane::Groomed, 575, t, 0.);
    let mut sim = skier(h, &h.hill, spawn);
    let mut meter = Meter::default();
    let mut at = 0.;
    while meter.time < 6. {
        let go = f64::from(u8::from(meter.time > t.late));
        sim.step(&h.hill, &sticks(0., go, 0.));
        meter.look(&sim, DVec3::Z);
        if at == 0. && meter.speed * KMH > 15. {
            at = meter.time;
        }
    }
    vec![
        n("time to 15 km/h", "s", 0.15, at),
        n("speed after 6 s", "km/h", 1., meter.speed * KMH),
    ]
}

fn first_turn(h: &Hills, t: &Try) -> Vec<Number> {
    let (_, spawn) = lane(Lane::Groomed, 60, t, 50.);
    let mut sim = skier(h, &h.hill, spawn);
    for _ in 0..1000 {
        sim.step(&h.hill, &sticks(0., 0., 0.));
    }
    // Every time counts from when the thumb moves.
    let hold = |sim: &mut Sim, side: f64, seconds: f64| {
        let mut thumb = Thumb::new(0.);
        let start = sim.snapshot().velocity;
        let (mut edges, mut path) = (Vec::new(), Vec::new());
        for _ in 0..(seconds / TICK) as usize {
            sim.step(&h.hill, &sticks(thumb.follow(side), 0., 0.));
            let s = sim.snapshot();
            let edge = 0.5 * (s.skis[0].edge_angle + s.skis[1].edge_angle) * side;
            edges.push(edge.to_degrees());
            path.push((off(s.velocity, start) * side).to_degrees());
        }
        (edges, path)
    };
    let first = |all: &[f64], least: f64| {
        let at = all.iter().position(|v| *v > least).unwrap_or(all.len());
        at as f64 * TICK
    };
    let (edges, path) = hold(&mut sim, t.side, 1.6);
    let most = edges.iter().copied().fold(0., fmax);
    let (back, _) = hold(&mut sim, -t.side, 1.2);
    vec![
        n("skis tip after", "s", 0.02, first(&edges, 5.)),
        n("skis bite after", "s", 0.03, first(&edges, 30.)),
        n("most edge", "deg", 2., most),
        n("path has turned 10 deg after", "s", 0.03, first(&path, 10.)),
        n("path has turned 45 deg after", "s", 0.05, first(&path, 45.)),
        n(
            "over to the other edges after",
            "s",
            0.03,
            first(&back, 20.),
        ),
    ]
}

/// What a skier feels of linked turns.
fn turns(m: &Meter) -> Vec<Number> {
    let [width, length, pull] = m.turns();
    vec![
        n("turn width", "m", 0.04 * fmax(width, 1.), width),
        n("turn length", "m", 0.03 * fmax(length, 1.), length),
        n("sideways pull", "g", 0.03, pull),
        n("skis across the path", "deg", 0.8, m.across()),
    ]
}

fn carves(h: &Hills, t: &Try) -> Vec<Number> {
    const BELL_RUN: usize = 0;
    let mut way = Way::drop(h, BELL_RUN);
    let mut sim = skier(h, &h.home, way.spawn(120, t.aside, 45. / KMH * t.pace));
    let mut links = Links {
        stick: 0.75,
        across: 0.6,
        side: t.side,
    };
    let m = weave(&mut sim, &h.home, &mut way, &mut links, 0., t.late, 17.);
    let mut all = turns(&m);
    all.push(n("average speed", "km/h", 1.5, m.path / m.time * KMH));
    all.push(falls(m.fell));
    all
}

fn short_turns(h: &Hills, t: &Try) -> Vec<Number> {
    let (mut way, spawn) = lane(Lane::Groomed, 165, t, 35.);
    let mut sim = skier(h, &h.hill, spawn);
    let mut links = Links {
        stick: 1.,
        across: 0.05,
        side: t.side,
    };
    let m = weave(&mut sim, &h.hill, &mut way, &mut links, 0.3, t.late, 9.);
    let mut all = turns(&m);
    all.push(n("speed at the end", "km/h", 1.5, m.speed * KMH));
    all.push(falls(m.fell));
    all
}

fn hard_stop(h: &Hills, t: &Try, on: Lane, kmh: f64) -> Vec<Number> {
    let (_, spawn) = lane(on, 190, t, kmh);
    let mut sim = skier(h, &h.hill, spawn);
    for _ in 0..400 {
        sim.step(&h.hill, &sticks(0., 0., 0.));
    }
    let [path, time, fell] = stop(&mut sim, &h.hill, t);
    vec![
        n("stopping distance", "m", fmax(0.03 * path, 0.5), path),
        n("stopping time", "s", 0.15, time),
        falls(fell > 0.),
    ]
}

fn wedge(h: &Hills, t: &Try) -> Vec<Number> {
    let (_, spawn) = lane(Lane::Groomed, 190, t, 40.);
    let mut sim = skier(h, &h.hill, spawn);
    let mut meter = Meter::default();
    let mut after = 0.;
    while meter.time < 6. {
        let slow = f64::from(u8::from(meter.time > t.late));
        sim.step(&h.hill, &sticks(0., 0., slow));
        meter.look(&sim, DVec3::Z);
        if meter.time < 2. {
            after = meter.speed;
        }
    }
    vec![
        n("speed after 2 s", "km/h", 1., after * KMH),
        n("speed after 6 s", "km/h", 1., meter.speed * KMH),
        n("distance", "m", fmax(0.03 * meter.path, 0.5), meter.path),
        falls(meter.fell),
    ]
}

fn powder(h: &Hills, t: &Try) -> Vec<Number> {
    let (mut way, spawn) = lane(Lane::Powder, 150, t, 40.);
    let mut sim = skier(h, &h.hill, spawn);
    let mut links = Links {
        stick: 0.8,
        across: 0.55,
        side: t.side,
    };
    let m = weave(&mut sim, &h.hill, &mut way, &mut links, 0., t.late, 13.);
    let mut all = turns(&m);
    all.push(n("average speed", "km/h", 1.5, m.path / m.time * KMH));
    all.push(falls(m.fell));
    all
}

fn switch(h: &Hills, t: &Try) -> Vec<Number> {
    let (mut way, spawn) = lane(Lane::Groomed, 90, t, 30.);
    let mut sim = skier(h, &h.hill, spawn);
    let mut round = 0.;
    for ms in 0..1800 {
        let button = if (300..380).contains(&ms) {
            Buttons::SWITCH
        } else {
            Buttons::default()
        };
        let input = InputFrame::from_axes(0., 0., 0., 0., button);
        sim.step(&h.hill, &input);
        let s = sim.snapshot();
        let tips = s.skis[0].pose.forward().dot(s.velocity.normalize_or_zero());
        if round == 0. && tips < -0.95 {
            round = f64::from(ms - 300) * TICK;
        }
    }
    let mut links = Links {
        stick: 0.8,
        across: 0.45,
        side: t.side,
    };
    let m = weave(&mut sim, &h.hill, &mut way, &mut links, 0., t.late, 9.);
    let [width, length, pull] = m.turns();
    let speed = m.speed * KMH;
    let [path, _, fell] = stop(&mut sim, &h.hill, t);
    vec![
        n("skis round after", "s", 0.05, round),
        n("turn width", "m", 0.3, width),
        n("turn length", "m", 1., length),
        n("sideways pull", "g", 0.03, pull),
        n("speed after the turns", "km/h", 1.5, speed),
        n("stopping distance", "m", 1., path),
        falls(m.fell || fell > 0.),
    ]
}

fn hop(h: &Hills, t: &Try) -> Vec<Number> {
    let (_, spawn) = lane(Lane::Groomed, 60, t, 40.);
    let mut sim = skier(h, &h.hill, spawn);
    let (mut air, mut high, mut fell) = (0., 0., false);
    for ms in 0..2500 {
        let body = pop(f64::from(ms) * TICK - 1., t);
        sim.step(&h.hill, &sticks(0., 0., 0.).with_body(body, 0.));
        let s = sim.snapshot();
        fell |= s.mode == SkierMode::Crashed;
        if s.mode == SkierMode::Airborne {
            air += TICK;
            let foot = (s.boots[0].p + s.boots[1].p) * 0.5;
            high = fmax(high, foot.y - h.hill.height(foot.x, foot.z));
        }
    }
    vec![
        n("air time", "s", 0.03, air),
        n("boots above the snow", "cm", 3., 100. * high),
        falls(fell),
    ]
}

/// The jumps on the left of Freight Yard, from the smallest on.
fn freight(h: &Hills, index: usize) -> Leap {
    const FREIGHT_YARD: usize = 7;
    let mut all = leaps(&h.home).into_iter();
    let mut all = all.by_ref().filter(|l| l.line == FREIGHT_YARD);
    all.nth(index).expect("a jump of Freight Yard")
}

/// Comes in to a jump on the straight line through its lip. `hands` gives the left stick
/// and the body from the seconds since the lip, less than nothing before it.
fn over(
    h: &Hills,
    leap: &Leap,
    t: &Try,
    kmh: f64,
    mut look: impl FnMut(&Sim),
    hands: impl Fn(f64) -> ([f64; 2], [f64; 2]),
) -> leaps::Told {
    let mut from = leap.from;
    from.speed = kmh / KMH * t.pace;
    from.x += leap.ahead.z * t.aside;
    from.z -= leap.ahead.x * t.aside;
    let mut sim = skier(h, &h.home, from);
    let mut thumb = Thumb::new(t.late);
    let mut lip = None;
    leaps::ride(&h.home, leap, &mut sim, |sim, past| {
        look(sim);
        let s = sim.snapshot();
        let speed = fmax(s.velocity.with_y(0.).length(), 1.);
        if past >= 0. {
            lip.get_or_insert(s.time);
        }
        let since = lip.map_or(past / speed, |lip| s.time - lip);
        let ([side, ahead], [body, grab]) = hands(since);
        let steer = if since < -0.5 {
            let to = leap.lip + leap.ahead * (past + clamp(0.75 * speed, 5., 14.)) - s.com;
            let turn = wrap_angle(atan2(to.x, to.z) - atan2(s.velocity.x, s.velocity.z));
            thumb.follow(clamp(-3. * turn, -1., 1.))
        } else {
            side
        };
        InputFrame::from_axes(steer, ahead, 0., 0., Buttons::default()).with_body(body, grab)
    })
}

/// Crouches before the lip and flicks up at it, as late as this thumb is.
fn pop(since: f64, t: &Try) -> f64 {
    let since = since + 0.18 - t.late;
    match since {
        -0.45..-0.05 => -1.,
        -0.05..0.08 => 1.,
        _ => 0.,
    }
}

fn jump(h: &Hills, t: &Try) -> Vec<Number> {
    let leap = freight(h, 3);
    let go = |pops: bool| {
        over(
            h,
            &leap,
            t,
            68.,
            |_| {},
            |since| {
                let body = if pops { pop(since, t) } else { 0. };
                ([0.; 2], [body, 0.])
            },
        )
    };
    let [plain, popped] = [false, true].map(go);
    vec![
        n("air time without a pop", "s", 0.05, plain.air),
        n("air time with a pop", "s", 0.05, popped.air),
        n("height with a pop", "m", 0.15, popped.high),
        n("distance with a pop", "m", 0.8, popped.far),
        n("speed into the snow", "km/h", 1., popped.into * KMH),
        n("share of the hardest landing", "%", 3., 100. * popped.share),
        falls(plain.fell || popped.fell),
    ]
}

fn spin(h: &Hills, t: &Try) -> Vec<Number> {
    let leap = freight(h, 4);
    let (mut rate, mut lip, mut hand, mut grabbed) = (0., None, None, 0.);
    let from = t.late - 0.13;
    let told = over(
        h,
        &leap,
        t,
        78.,
        |sim| {
            let s = sim.snapshot();
            if s.mode == SkierMode::Airborne && s.trick.on {
                lip.get_or_insert(s.time);
            }
            rate = fmax(rate, s.trick.rate[0].abs().to_degrees());
            if s.trick.grab == Some(Grab::Mute) {
                hand.get_or_insert(s.time);
                grabbed += TICK;
            }
        },
        |since| {
            let spin = if (from..from + 0.85).contains(&since) {
                t.side
            } else {
                0.
            };
            let grab = if (0.3..0.95).contains(&since) {
                -1.
            } else {
                0.
            };
            ([spin, 0.], [pop(since, t), grab])
        },
    );
    let reach = hand.zip(lip).map_or(9., |(hand, lip)| hand - lip);
    vec![
        n("air time", "s", 0.05, told.air),
        n("fastest spin", "deg/s", 15., rate),
        n("turned by the landing", "deg", 15., told.turned[0].abs()),
        n("hand on the ski after", "s", 0.05, reach),
        n("hand on the ski for", "s", 0.05, grabbed),
        falls(told.fell),
    ]
}

fn rail(h: &Hills, t: &Try, name: &str, trick: Trick) -> Vec<Number> {
    let mut rails = h.home.rails().iter();
    let index = rails.position(|r| r.plan.name == name).expect("a rail");
    let entry = Entry {
        // Robots at the rails come in at 36 km/h.
        pace: 1.1 * t.pace,
        aside: 0.4 * t.aside,
        aim: 20. * (t.late - 0.18),
        side: t.side,
        trick,
        ..Entry::default()
    };
    let told: trial::Told = attempt_with(&h.home, index, &entry, &h.tune, |_, _| {});
    let gained = (told.speed[1] - told.speed[0]) * KMH;
    let mut all = vec![
        n(
            "gets on in ten rides",
            "",
            0.5,
            10. * f64::from(u8::from(told.on.is_some())),
        ),
        n("slides for", "m", 0.4, told.slid),
        n("speed gained on it", "km/h", 0.5, gained),
        n("hardest push", "x weight", 0.1, told.load),
        n("furthest off balance", "%", 4., 100. * told.sway),
    ];
    if trick != Trick::Glide {
        let across = fmax(told.across[1], -told.across[0]);
        all.push(n("skis across it", "deg", 5., across));
    }
    all.push(falls(told.fell.is_some()));
    all
}

fn pipe(h: &Hills, t: &Try) -> Vec<Number> {
    const SPILLWAY: usize = 8;
    let way = Way::drop(h, SPILLWAY);
    let mut sim = skier(h, &h.home, way.spawn(60, t.aside, 30. / KMH * t.pace));
    let mut rider = Rider::new(Keys {
        first: t.side,
        from: 0.6 + 3. * t.late,
        ..Keys::default()
    });
    sim.step(&h.home, &InputFrame::default());
    let mut most = 0.;
    let ride = ride_with(
        &h.home,
        sim,
        |s, terrain| rider.press(s, terrain),
        26.,
        false,
        |sim, _| most = fmax(most, sim.snapshot().velocity.length()),
    );
    // The first wall only builds speed.
    let hits = ride.hits.get(1..).unwrap_or_default();
    let count = fmax(hits.len() as f64, 1.);
    let mean = |of: fn(&firn_sim::walls::Hit) -> f64| hits.iter().map(of).sum::<f64>() / count;
    vec![
        n("walls ridden", "", 0.5, ride.hits.len() as f64),
        n("height over the lip", "m", 0.2, mean(|h| h.over)),
        n("air time", "s", 0.05, mean(|h| h.air)),
        n(
            "speed at the foot of the wall",
            "km/h",
            1.5,
            mean(|h| h.speed[0]) * KMH,
        ),
        n("top speed", "km/h", 2., most * KMH),
        falls(ride.fall.is_some()),
    ]
}

fn bumps(h: &Hills, t: &Try) -> Vec<Number> {
    let (mut way, spawn) = lane(Lane::Moguls, 70, t, 15.);
    let mut sim = skier(h, &h.hill, spawn);
    let mut links = Links {
        stick: 0.6,
        across: 0.4,
        side: t.side,
    };
    let m = weave(&mut sim, &h.hill, &mut way, &mut links, 0.3, t.late, 14.);
    vec![
        n("average speed", "km/h", 1.5, m.path / m.time * KMH),
        n("time off the snow", "%", 1.5, 100. * m.air / m.time),
        n("hardest bump", "x weight", 0.15, m.load),
        falls(m.fell),
    ]
}

fn fall(h: &Hills, t: &Try) -> Vec<Number> {
    let leap = freight(h, 3);
    let mut from = leap.from;
    from.speed = 68. / KMH * t.pace;
    let mut sim = skier(h, &h.home, from);
    let mut lip = None;
    let (mut down, mut up): (Option<f64>, Option<f64>) = (None, None);
    let (mut slid, mut hardest) = (0., 0.);
    for _ in 0..(25. / TICK) as usize {
        let s = sim.snapshot();
        let feet = (s.boots[0].p + s.boots[1].p) * 0.5;
        let past = (feet.with_y(0.) - leap.lip).dot(leap.ahead);
        if past >= 0. {
            lip.get_or_insert(s.time);
        }
        let speed = fmax(s.velocity.with_y(0.).length(), 1.);
        let since = lip.map_or(past / speed, |lip| s.time - lip);
        let input = match down {
            // Asks to get up twice a second, once they know that they are down.
            Some(at) => {
                let tap = s.time - at > 0.5 && (s.time - at) % 0.5 < 0.08;
                let button = if tap { Buttons::POLE_PUSH } else { Buttons(0) };
                InputFrame::from_axes(0., 0., 0., 0., button)
            }
            None => {
                let back = if since > t.late - 0.13 { -1. } else { 0. };
                InputFrame::from_axes(0., back, 0., 0., Buttons::default())
                    .with_body(pop(since, t), 0.)
            }
        };
        sim.step(&h.home, &input);
        let s = sim.snapshot();
        if s.mode == SkierMode::Crashed {
            down.get_or_insert(s.time);
            slid += s.velocity.length() * TICK;
            for e in &s.events {
                if let firn_sim::snapshot::SimEvent::BodyImpact { speed, .. } = e {
                    hardest = fmax(hardest, *speed);
                }
            }
        }
        if is_up(s) {
            up = Some(s.time);
            break;
        }
    }
    let time = down.map_or(0., |down| up.unwrap_or(99.) - down);
    vec![
        falls(down.is_some()),
        n("down for", "s", 0.2, time),
        n("slides for", "m", 1.5, slid),
        n("hardest blow", "km/h", 1.5, hardest * KMH),
    ]
}
