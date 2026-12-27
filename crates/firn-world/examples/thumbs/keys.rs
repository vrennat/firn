//! A player with a keyboard: every key is all or nothing, pressed and let go some 80 ms
//! early or late. `KEYS=1` skis a table of tricks with one, and `KEYS=stick` with a thumb
//! on a stick that does the same.
//!
//! They know the jump: for each trick they first try out how much a turn slows once they
//! let go, and how long a tap has to be, and stay with what lands best. Then come the
//! flights that count. In the air they see everything 0.18 to 0.25 s late, let go when the
//! turn should come round by itself, and correct twice at most.

use std::collections::VecDeque;
use std::f64::consts::{PI, TAU};

use firn_sim::input::{Buttons, InputFrame};
use firn_sim::math::{Pcg32, smoothstep};
use firn_sim::sim::{Setup, Spawn, TICK};
use firn_sim::ski::SkiPreset;
use firn_sim::skier::Trick;
use firn_sim::snapshot::{SimEvent, SkierMode, Snapshot};
use firn_sim::terrain::Terrain;
use firn_sim::walls::Habits;
use firn_sim::walls::stunt::{Stunt, Stunter};
use firn_world::park::trial::share;
use glam::DVec3;

use super::{Site, mountain, sites, start, world};

/// How far off a key is, s.
const LATE: f64 = 0.08;
/// From here on they do something about a miss, rad.
const MINDS: f64 = 0.2;
/// Close enough at the touch, degrees.
const NEAR: f64 = 25.0;
const FLIGHTS: u64 = 40;

const TRICKS: [(&str, [f64; 2]); 8] = [
    ("180", [0.5, 0.0]),
    ("360", [1.0, 0.0]),
    ("540", [1.5, 0.0]),
    ("720", [2.0, 0.0]),
    ("1080", [3.0, 0.0]),
    ("backflip", [0.0, -1.0]),
    ("frontflip", [0.0, 1.0]),
    ("cork", [1.0, -1.0]),
];

/// What a player has learnt about a trick on this jump.
#[derive(Clone, Copy, Debug)]
struct Knows {
    /// The share of its speed that a turn keeps when they let go.
    keeps: f64,
    /// Length of a tap for a miss of one radian, s, and whether they make it longer the
    /// less time is left.
    dose: f64,
    hurries: bool,
    /// How often they correct.
    fixes: usize,
}

/// Turns to the right and forward. None: a straight air.
#[derive(Clone, Copy, Debug)]
struct Wish {
    turns: [f64; 2],
    stick: bool,
    /// Only one tap of this length, s, that long after the lip, to a side or forward.
    tap: Option<([f64; 2], f64, f64)>,
    /// Lets go for good that long after the lip.
    until: Option<f64>,
    /// Never lets go.
    holds: bool,
    /// Steers to the other side until just before the lip.
    leans: bool,
}

impl Wish {
    fn turns(turns: [f64; 2]) -> Self {
        Self {
            turns,
            stick: false,
            tap: None,
            until: None,
            holds: false,
            leans: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Went {
    pub fell: bool,
    trick: Option<Trick>,
    air: f64,
    /// At the touch: turned to the right and forward, how fast, and how far that is off
    /// what they wanted, rad.
    turned: [f64; 2],
    rate: [f64; 2],
    off: [f64; 2],
    /// Let go so long after the lip, and turned how far and how fast then.
    open: Option<(f64, [f64; 2], [f64; 2])>,
    /// How fast a quarter of a second later, and when they turned half as fast.
    quarter: Option<[f64; 2]>,
    half: Option<f64>,
    /// The furthest that the body stood off the way it stands in a straight air, rad.
    tip: f64,
    /// When the game first said to let go.
    due: Option<f64>,
    taps: usize,
}

/// A jump, and what every player knows about it from a straight air: how long it is, how
/// steep it comes down, rad, and how the body stands at each tick.
struct Known<'a> {
    site: &'a Site,
    air: f64,
    slope: f64,
    stands: Vec<DVec3>,
}

fn body_up(s: &Snapshot) -> DVec3 {
    let feet = (s.boots[0].p + s.boots[1].p) * 0.5;
    (s.upper.p - feet).normalize_or(DVec3::Y)
}

/// The player in the air.
struct Hands {
    wish: Wish,
    knows: Knows,
    /// When each key goes down, from the lip, how late they let go, and how late they see.
    press: [f64; 2],
    late: f64,
    sees: f64,
    pop: f64,
    memory: VecDeque<(f64, [f64; 2], [f64; 2], f64)>,
    let_go: Option<f64>,
    fixing: Option<(usize, f64, f64, f64)>,
    next: f64,
    fixes: usize,
    rng: Pcg32,
}

impl Hands {
    fn new(wish: Wish, knows: Knows, seed: u64) -> Self {
        let mut rng = Pcg32::new(seed, 57);
        let mut around = |middle: f64, by: f64| middle + by * rng.normal().clamp(-2.5, 2.5);
        // A or D is down before the lip. W and S mean something else on the snow.
        let press = [around(-0.12, 0.06), around(0.1, 0.05).max(0.02)];
        let (late, pop) = (around(0.0, LATE), around(0.0, 0.02));
        let sees = 0.18 + 0.07 * rng.unit();
        Self {
            wish,
            knows,
            press,
            late,
            sees,
            pop,
            memory: VecDeque::new(),
            let_go: None,
            fixing: None,
            next: 0.0,
            fixes: 0,
            rng,
        }
    }

    /// How far off they will come down if nothing more happens, as seen a moment ago.
    fn miss(&self, slope: f64, keeps: f64, ahead: f64) -> Option<[f64; 2]> {
        let &(_, turned, rate, left) = self.memory.front()?;
        let left = left - self.sees;
        // The ground they come down on is not level.
        let still = smoothstep(0.25, 0.7, left) * slope;
        Some([0, 1].map(|i| {
            let now = turned[i] + rate[i] * (self.sees + ahead);
            let end = now + rate[i] * keeps * (left - ahead).max(0.0);
            self.wish.turns[i] * TAU - end + if i == 1 { still } else { 0.0 }
        }))
    }

    /// The stick to the right and forward.
    fn move_to(&mut self, now: f64, s: &Snapshot, left: f64, slope: f64, stay: bool) -> [f64; 2] {
        let trick = &s.trick;
        self.memory.push_back((now, trick.turned, trick.rate, left));
        while self.memory.front().is_some_and(|m| m.0 < now - self.sees) {
            self.memory.pop_front();
        }
        if let Some((way, at, long)) = self.wish.tap
            && now >= at
        {
            let on = f64::from(u8::from(now < at + long));
            return way.map(|w| w * on);
        }
        let turns = self.wish.turns;
        let main = usize::from(turns[1] != 0.0);
        if turns == [0.0; 2] {
            return turns;
        }
        let Some(open) = self.let_go else {
            // They see it coming, and a finger moves early or late.
            const AHEAD: f64 = 0.2;
            let done = match self.wish.until {
                Some(until) => now >= until,
                None if self.wish.holds || stay => false,
                None => self
                    .miss(slope, self.knows.keeps, AHEAD)
                    .is_some_and(|m| m[main] * turns[main].signum() < 0.0),
            };
            if done && self.wish.until.is_some() {
                self.let_go = Some(now);
            } else if done {
                self.let_go = Some(now + (AHEAD + self.late).max(0.0));
                self.next = now + (AHEAD + self.late).max(0.0) + self.sees + 0.08;
            }
            return [0, 1].map(|i| {
                if now >= self.press[i] {
                    turns[i].signum() * f64::from(u8::from(turns[i] != 0.0))
                } else {
                    0.0
                }
            });
        };
        if now < open {
            return turns.map(|t| t.signum() * f64::from(u8::from(t != 0.0)));
        }
        if let Some((i, far, _, until)) = self.fixing {
            if now < until {
                let mut stick = [0.0; 2];
                stick[i] = far;
                return stick;
            }
            self.fixing = None;
            self.next = now + self.sees + 0.05;
        }
        if self.wish.until.is_none()
            && self.fixes < self.knows.fixes
            && now >= self.next
            && left > 0.12
            && let Some(miss) = self.miss(slope, 1.0, 0.0)
        {
            let worst = |i: usize| miss[i].abs() * f64::from(u8::from(turns[i] != 0.0));
            let i = usize::from(worst(1) > worst(0));
            if worst(i) > MINDS {
                self.fixes += 1;
                let hurry = if self.knows.hurries {
                    0.5 / left.max(0.2)
                } else {
                    1.0
                };
                let long = self.knows.dose * miss[i].abs() * hurry;
                let long = (long + 0.02 * self.rng.normal()).clamp(0.04, 0.6);
                // A thumb does not flick, it leans over for a moment.
                let (far, long) = if self.wish.stick {
                    let far = (0.25 + 1.5 * long).min(1.0);
                    (far, 0.15 + 0.3 * long)
                } else {
                    (1.0, long)
                };
                self.fixing = Some((i, far * miss[i].signum(), now, now + long));
            }
        }
        [0.0; 2]
    }
}

/// One flight off a jump, told by what the skier did.
fn fly(known: &Known, wish: Wish, knows: Knows, seed: u64, trace: bool) -> Went {
    let site = known.site;
    let mut sim = start(&site.world, site.spawn, site.setup, site.size);
    let mut hands = Hands::new(wish, knows, seed);
    let mut went = Went::default();
    let mut down: Option<f64> = None;
    for tick in 0..((site.lip + site.air + 5.0) / TICK) as usize {
        let now = tick as f64 * TICK - site.lip;
        let s = sim.snapshot();
        let left = sim.skier.control.flight.left;
        let mut stick = if down.is_some() || now < -0.4 {
            [0.0; 2]
        } else {
            hands.move_to(now, s, left, known.slope, now < 0.1)
        };
        if wish.leans && (-0.5..-0.14).contains(&now) {
            stick[0] = -wish.turns[0].signum();
        }
        let body = match now - hands.pop {
            -0.55..-0.03 => -1.0,
            -0.03..0.03 => 1.0,
            _ => 0.0,
        };
        let input = InputFrame::from_axes(stick[0], stick[1], 0.0, 0.0, Buttons::default())
            .with_body(body, 0.0);
        if now >= 0.0 && down.is_none() {
            watch(&mut went, s, now, &hands, known.stands.get(tick));
        }
        if trace && now > -0.2 && tick % 40 == 0 && down.is_none_or(|d| now < d + 0.3) {
            tell(s, now, left, stick, known, tick);
        }
        sim.step(&*site.world, &input);
        let s = sim.snapshot();
        for e in &s.events {
            match *e {
                SimEvent::Trick { trick, .. } if now > 0.0 => {
                    went.trick.get_or_insert(trick);
                }
                SimEvent::Landing { .. } if now > 0.3 && down.is_none() => {
                    down = Some(now);
                    went.air = now;
                }
                _ => {}
            }
        }
        if s.mode == SkierMode::Crashed {
            went.fell = true;
            if down.is_none() {
                went.air = now;
            }
            break;
        }
        if down.is_some_and(|d| now > d + 1.6) {
            break;
        }
    }
    finish(&mut went, wish, &hands);
    went
}

/// Notes what matters of one tick in the air. `plain` is how they would stand by now
/// without any trick.
fn watch(went: &mut Went, s: &Snapshot, now: f64, hands: &Hands, plain: Option<&DVec3>) {
    if s.trick.on {
        (went.turned, went.rate) = (s.trick.turned, s.trick.rate);
        if s.trick.due {
            went.due.get_or_insert(now);
        }
    }
    if let Some(up) = plain {
        went.tip = went.tip.max(body_up(s).angle_between(*up));
    }
    if hands.let_go.is_some_and(|at| now >= at) {
        let main = usize::from(hands.wish.turns[1] != 0.0);
        let (at, _, fast) = *went.open.get_or_insert((now, s.trick.turned, s.trick.rate));
        if now >= at + 0.25 && hands.fixes == 0 {
            went.quarter.get_or_insert(s.trick.rate);
        }
        if s.trick.rate[main].abs() < 0.5 * fast[main].abs() && hands.fixes == 0 {
            went.half.get_or_insert(now - at);
        }
    }
}

fn finish(went: &mut Went, wish: Wish, hands: &Hands) {
    went.off = [0, 1].map(|i| went.turned[i] - wish.turns[i] * TAU);
    went.taps = hands.fixes;
}

fn tell(s: &Snapshot, now: f64, left: f64, stick: [f64; 2], known: &Known, tick: usize) {
    let d = f64::to_degrees;
    let tip = known
        .stands
        .get(tick)
        .map_or(0.0, |up| body_up(s).angle_between(*up));
    let ski = (s.skis[0].pose.forward() + s.skis[1].pose.forward()).normalize();
    println!(
        "{now:5.2} left {left:4.2} stick {:4.1} {:4.1} | turned {:5.0} {:5.0} at {:5.0} {:5.0} | tuck {:4.2} tip {:3.0} skis up {:4.0} {} {:?}",
        stick[0],
        stick[1],
        d(s.trick.turned[0]),
        d(s.trick.turned[1]),
        d(s.trick.rate[0]),
        d(s.trick.rate[1]),
        s.trick.tuck,
        d(tip),
        d(ski.y.asin()),
        if s.trick.due { "DUE" } else { "   " },
        s.mode,
    );
}

/// The straight air first.
fn know(site: &Site) -> Known<'_> {
    let mut sim = start(&site.world, site.spawn, site.setup, site.size);
    let hands = Hands::new(Wish::turns([0.0; 2]), Knows::none(), 0);
    let mut stands = Vec::new();
    let (mut slope, mut air) = (0.0, site.air);
    for tick in 0..((site.lip + site.air + 2.0) / TICK) as usize {
        let now = tick as f64 * TICK - site.lip;
        let body = match now - hands.pop {
            -0.55..-0.03 => -1.0,
            -0.03..0.03 => 1.0,
            _ => 0.0,
        };
        let s = sim.snapshot();
        stands.push(body_up(s));
        let input = InputFrame::default().with_body(body, 0.0);
        sim.step(&*site.world, &input);
        let s = sim.snapshot();
        if s.events
            .iter()
            .any(|e| matches!(e, SimEvent::Landing { .. }))
            && now > 0.3
        {
            let n = site.world.surface(s.com.x, s.com.z).normal();
            let way = s.velocity.with_y(0.0).normalize();
            (slope, air) = (n.dot(way).atan2(n.y), now);
            break;
        }
    }
    Known {
        site,
        air,
        slope,
        stands,
    }
}

impl Knows {
    const fn none() -> Self {
        Self {
            keeps: 1.0,
            dose: 0.0,
            hurries: false,
            fixes: 0,
        }
    }
}

fn wanted(went: &Went, turns: [f64; 2]) -> bool {
    !went.fell
        && went
            .trick
            .is_some_and(|t| f64::from(t.spins) == 2.0 * turns[0] && f64::from(t.flips) == turns[1])
}

fn near(went: &Went) -> bool {
    went.off.iter().all(|off| off.to_degrees().abs() < NEAR)
}

/// Tries it out: first when to let go, and then what a tap does.
fn learn(turns: [f64; 2], fly: &(impl Fn(Knows, u64) -> Went + Sync)) -> Knows {
    let best = |tries: Vec<Knows>| {
        let jobs: Vec<(Knows, u64)> = (tries.iter())
            .flat_map(|k| (0..8).map(|seed| (*k, 900 + seed)))
            .collect();
        let went = share(&jobs, |(k, seed)| fly(*k, *seed));
        let score = |n: usize| -> f64 {
            (went[8 * n..8 * n + 8].iter())
                .map(|w| {
                    let miss = w.off[0].abs().max(w.off[1].abs()).min(PI);
                    f64::from(u8::from(wanted(w, turns))) + f64::from(u8::from(near(w)))
                        - 0.3 * miss
                })
                .sum()
        };
        (0..tries.len())
            .max_by(|a, b| score(*a).total_cmp(&score(*b)))
            .map(|n| tries[n])
            .expect("tries")
    };
    let open = best(
        // Above 1 they let go while the throw is still at work, for half a turn.
        (0..10)
            .map(|k| 0.2 + 0.1 * f64::from(k))
            .chain([1.4, 1.8, 2.4])
            .map(|keeps| Knows {
                keeps,
                ..Knows::none()
            })
            .collect(),
    );
    let mut taps = vec![open];
    for dose in [0.1, 0.2, 0.3, 0.45, 0.65] {
        for hurries in [false, true] {
            taps.push(Knows {
                dose,
                hurries,
                fixes: 2,
                ..open
            });
        }
    }
    best(taps)
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v.get(v.len() / 2).copied().unwrap_or(f64::NAN)
}

pub fn run(kind: &str) {
    let stick = kind == "stick";
    let only = std::env::var("ONLY").ok();
    let mut sites = sites(&[
        "Small table, tuck",
        "Medium table, tuck",
        "Large table",
        "Large table, tuck",
        "Big Bang, tuck",
        "Firn, natural lip",
        "The Cannonball, tuck",
    ]);
    // From small to big.
    sites.sort_by(|a, b| a.air.total_cmp(&b.air));
    let known: Vec<Known> = sites.iter().map(know).collect();
    for k in &known {
        println!(
            "{}: {:.2} s with a pop, down {:.0} degrees",
            k.site.name,
            k.air,
            k.slope.to_degrees()
        );
    }
    if let Ok(text) = std::env::var("TRACE") {
        // Turns to the right and forward, and when to let go, or the seed of a player.
        let n: Vec<f64> = text.split(',').map(|v| v.parse().unwrap()).collect();
        let wish = Wish {
            until: n.get(2).copied(),
            stick,
            leans: std::env::var("LEANS").is_ok(),
            ..Wish::turns([n[0], n[1]])
        };
        println!("{:?}", fly(&known[0], wish, Knows::none(), 1, true));
        return;
    }
    if std::env::var("TABLE").as_deref() != Ok("feel") {
        println!(
            "\njump                 air | trick      within 25  landed | lets go, slows after | tip | hint | learnt"
        );
        let mut sums: Vec<[f64; 3]> = vec![[0.0; 3]; TRICKS.len()];
        for k in &known {
            for (n, (name, turns)) in TRICKS.iter().enumerate() {
                if only.as_ref().is_some_and(|only| only != name) || !fits(k.air, *turns) {
                    continue;
                }
                let wish = Wish {
                    stick,
                    ..Wish::turns(*turns)
                };
                let one = |knows: Knows, seed: u64| fly(k, wish, knows, seed, false);
                let row = row(&k.site.name, k.air, name, *turns, &one);
                sums[n] = [sums[n][0] + row[0], sums[n][1] + row[1], sums[n][2] + 1.0];
            }
        }
        if std::env::var("SITE").is_err() || std::env::var("SITE").as_deref() == Ok("wall") {
            wall(stick, only.as_deref());
        }
        println!("\nmean over the jumps with the air for it");
        for ((name, _), [near, landed, n]) in TRICKS.iter().zip(sums) {
            if n > 0.0 {
                println!(
                    "{name:10} {n:2.0} jumps: within 25 {:3.0} %, landed {:3.0} %",
                    near / n,
                    landed / n
                );
            }
        }
    }
    feel(&known);
}

/// Whether the jump is long enough to ask for that.
fn fits(air: f64, [spin, flip]: [f64; 2]) -> bool {
    let turns = spin.abs() + 0.4 * flip.abs();
    let flips = flip != 0.0;
    air > 0.5 + 0.55 * turns.max(0.5) - 0.12 && (!flips || air > 1.0)
}

fn row(
    site: &str,
    air: f64,
    name: &str,
    turns: [f64; 2],
    fly: &(impl Fn(Knows, u64) -> Went + Sync),
) -> [f64; 2] {
    let knows = learn(turns, fly);
    let seeds: Vec<u64> = (0..FLIGHTS).collect();
    let went = share(&seeds, |seed| fly(knows, *seed));
    let percent = |good: &dyn Fn(&Went) -> bool| {
        100.0 * went.iter().filter(|w| good(w)).count() as f64 / went.len() as f64
    };
    let main = usize::from(turns[1] != 0.0);
    let d = f64::to_degrees;
    let of = |f: &dyn Fn(&Went) -> Option<f64>| median(went.iter().filter_map(f).collect());
    let shares = [percent(&near), percent(&|w| wanted(w, turns))];
    println!(
        "{site:20} {air:4.2} | {name:10} {:5.0} %  {:5.0} % | {:4.2} s, {:4.0} -> {:4.0} deg/s | {:3.0} | {} | keeps {:.1} tap {:.2}{} x{:.1}",
        shares[0],
        shares[1],
        of(&|w| w.open.map(|o| o.0)),
        d(of(&|w| w.open.map(|o| o.2[main].abs()))),
        d(of(&|w| w.quarter.map(|q| q[main].abs()))),
        d(of(&|w| Some(w.tip))),
        match of(&|w| w.due) {
            due if due.is_nan() => "none".into(),
            due => format!("{due:4.2}"),
        },
        knows.keeps,
        knows.dose,
        if knows.hurries { " late" } else { "" },
        of(&|w| Some(w.taps as f64)),
    );
    if std::env::var("DETAIL").is_ok() {
        for (seed, w) in went.iter().enumerate() {
            println!(
                "    {seed:2}: air {:.2} let go {:.2} off {:4.0} {:4.0} at {:4.0} {:4.0} taps {} {:?} {}",
                w.air,
                w.open.map_or(f64::NAN, |o| o.0),
                d(w.off[0]),
                d(w.off[1]),
                d(w.rate[0]),
                d(w.rate[1]),
                w.taps,
                w.trick,
                if w.fell { "fell" } else { "" }
            );
        }
    }
    shares
}

/// The numbers of the hands alone: what letting go does, one tap, and how flat a plain
/// spin is.
fn feel(known: &[Known]) {
    let d = f64::to_degrees;
    println!("\nlet go after 0.45 to 0.75 s and nothing more, mean of 7");
    for k in known {
        if k.air < 1.2 {
            continue;
        }
        for (name, turns) in [
            ("spin", [1.0, 0.0]),
            ("backflip", [0.0, -1.0]),
            ("frontflip", [0.0, 1.0]),
            ("cork", [1.0, -1.0]),
        ] {
            let main = usize::from(turns[1] != 0.0);
            let jobs: Vec<u64> = (0..7).collect();
            let went = share(&jobs, |seed| {
                let wish = Wish {
                    until: Some(0.45 + 0.05 * *seed as f64),
                    ..Wish::turns(turns)
                };
                fly(k, wish, Knows::none(), *seed, false)
            });
            let mean = |f: &dyn Fn(&Went) -> Option<f64>| {
                let v: Vec<f64> = went.iter().filter_map(f).collect();
                v.iter().sum::<f64>() / v.len() as f64
            };
            let slowed = went.iter().filter(|w| w.half.is_some()).count();
            println!(
                "{:20} {name:10} {:4.0} deg/s, a quarter later {:4.0}, at the touch {:4.0}; half as fast after {:4.2} s in {slowed} of 7; turned {:4.0} deg more in {:4.2} s; tip {:3.0}",
                k.site.name,
                mean(&|w| w.open.map(|o| d(o.2[main].abs()))),
                mean(&|w| w.quarter.map(|q| d(q[main].abs()))),
                mean(&|w| Some(d(w.rate[main].abs()))),
                mean(&|w| w.half),
                mean(&|w| w.open.map(|o| d((w.turned[main] - o.1[main]).abs()))),
                mean(&|w| w.open.map(|o| w.air - o.0)),
                mean(&|w| Some(d(w.tip))),
            );
        }
    }
    println!(
        "\na plain spin held for the whole flight, straight up to the lip and out of a turn: largest tip, degrees"
    );
    for k in known {
        let tip = |leans: bool| {
            let seeds: Vec<u64> = (0..6).collect();
            let went = share(&seeds, |seed| {
                let wish = Wish {
                    holds: true,
                    leans,
                    ..Wish::turns([if seed % 2 == 0 { 1.0 } else { -1.0 }, 0.0])
                };
                fly(k, wish, Knows::none(), *seed, false)
            });
            let v: Vec<f64> = went.iter().map(|w| d(w.tip)).collect();
            format!(
                "{:3.0} (most {:3.0})",
                median(v.clone()),
                v.iter().copied().fold(0.0, f64::max)
            )
        };
        println!(
            "{:20} straight {}  out of a turn {}",
            k.site.name,
            tip(false),
            tip(true)
        );
    }
    println!("\none tap of 80 ms: what it changes at the touch, degrees, round and over");
    for k in known {
        let mut text = String::new();
        for (name, turns, way) in [
            ("straight, D", [0.0; 2], [1.0, 0.0]),
            ("straight, W", [0.0; 2], [0.0, 1.0]),
            ("straight, S", [0.0; 2], [0.0, -1.0]),
            ("in a spin, with it", [1.0, 0.0], [1.0, 0.0]),
            ("in a spin, against", [1.0, 0.0], [-1.0, 0.0]),
            ("in a spin, W", [1.0, 0.0], [0.0, 1.0]),
            ("in a spin, S", [1.0, 0.0], [0.0, -1.0]),
            ("in a backflip, with it", [0.0, -1.0], [0.0, -1.0]),
            ("in a backflip, against", [0.0, -1.0], [0.0, 1.0]),
            ("in a backflip, D", [0.0, -1.0], [1.0, 0.0]),
        ] {
            let open = 0.5;
            for left in [0.8, 0.45] {
                let at = k.air - left;
                if at < open + 0.15 {
                    continue;
                }
                let one = |long: f64| {
                    let wish = Wish {
                        until: (turns != [0.0; 2]).then_some(open),
                        tap: None,
                        ..Wish::turns(turns)
                    };
                    tapped(k, wish, (way, at, long))
                };
                let (without, with) = (one(0.0), one(0.08));
                let [round, over] = [0, 1].map(|i| d(with.turned[i] - without.turned[i]));
                text += &format!(
                    "\n    {name:24} {left:.2} s before: {round:4.0} round, {over:4.0} over{}{}",
                    if without.fell { ", fell without" } else { "" },
                    if with.fell { ", fell with" } else { "" }
                );
            }
        }
        println!("{} ({:.2} s){text}", k.site.name, k.air);
    }
}

/// A turn that is let go of, and later one tap.
fn tapped(k: &Known, wish: Wish, tap: ([f64; 2], f64, f64)) -> Went {
    let wish = Wish {
        tap: Some(tap),
        ..wish
    };
    fly(k, wish, Knows::none(), 3, false)
}

/// Over the second wall of the superpipe, where a plain air is half a turn already.
fn wall(stick: bool, only: Option<&str>) {
    const TURNS: [(&str, [f64; 2]); 3] = [
        ("540", [1.5, 0.0]),
        ("900", [2.5, 0.0]),
        ("backflip", [0.0, -1.0]),
    ];
    let place = mountain("halfmoon").expect("a place");
    let world = world(place, 2);
    let drop = world.drop_points()[0].clone();
    for (name, turns) in TURNS {
        if only.is_some_and(|only| only != name) {
            continue;
        }
        let one = |knows: Knows, seed: u64| {
            let mut rng = Pcg32::new(seed, 91);
            let spawn = Spawn {
                x: drop.position.x,
                z: drop.position.z,
                heading: drop.facing.with_y(0.0).normalize_or(DVec3::Z),
                speed: 2.5 + rng.range(-1.0, 1.0),
            };
            let setup = Setup {
                ski: SkiPreset::Powder,
                ..Setup::default()
            };
            let mut sim = start(&world, spawn, setup, 87.0);
            let stunt = Stunt {
                wall: 2,
                spin: turns[0].signum() * f64::from(u8::from(turns[0] != 0.0)),
                flip: turns[1],
                push: 0.03 + 0.05 * rng.normal(),
                ..Stunt::default()
            };
            let habits = Habits {
                seed,
                ..Habits::default()
            };
            let mut robot = Stunter::new(stunt, habits);
            let mut went = Went::default();
            if !robot.ride_to_lip(&*world, &mut sim, |_, _| {}) {
                return Went { fell: true, ..went };
            }
            let wish = Wish {
                stick,
                ..Wish::turns(turns)
            };
            let mut hands = Hands::new(wish, knows, seed);
            hands.press = [-9.0; 2];
            let (mut now, mut down, mut way) = (0.0, None, 0.0);
            while now < 7.0 && down.is_none_or(|d| now < d + 1.6) {
                let s = sim.snapshot();
                let plain = robot.press(s, &*world);
                let flight = sim.skier.ride.flight();
                let left = flight.map_or(0.0, |f| f[1]);
                let mut input = plain;
                if down.is_none() {
                    // Right is right for the hands, whichever way the wall turns.
                    if way == 0.0 && s.trick.on {
                        way = if turns[0] != 0.0 {
                            plain.steer().signum()
                        } else {
                            1.0
                        };
                    }
                    let mut seen = s.clone();
                    for v in [&mut seen.trick.turned, &mut seen.trick.rate] {
                        v[0] *= if way == 0.0 { 1.0 } else { way };
                    }
                    let to = hands.move_to(now, &seen, left, 0.0, now < 0.25);
                    if hands.let_go.is_some_and(|at| now >= at) {
                        let to = [to[0] * way, to[1]];
                        input = InputFrame::from_axes(
                            to[0],
                            to[1],
                            plain.go(),
                            0.0,
                            Buttons::default(),
                        );
                    }
                    watch(&mut went, &seen, now, &hands, None);
                }
                sim.step(&*world, &input);
                let s = sim.snapshot();
                for e in &s.events {
                    if let SimEvent::Trick { trick, .. } = *e {
                        went.trick.get_or_insert(trick);
                    }
                }
                let touching = s.skis.iter().any(|k| k.load > 20.0);
                if down.is_none() && now > 0.4 && touching {
                    down = Some(now);
                    went.air = now;
                }
                if s.mode == SkierMode::Crashed {
                    went.fell = true;
                    break;
                }
                now += TICK;
            }
            // Both ways round are the same trick.
            went.trick = went.trick.map(|t| Trick {
                spins: t.spins.abs(),
                ..t
            });
            finish(&mut went, wish, &hands);
            if turns[0] == 0.0 {
                // The plain half turn goes on meanwhile.
                went.off[0] = 0.0;
            }
            went
        };
        row("Halfmoon, wall 2", f64::NAN, name, turns, &one);
    }
}
