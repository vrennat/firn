//! Traces one run from `firn_sim::trials`:
//! `cargo run --release --example skier -- <trial> [seconds] [seed]`.
//! `EVERY` sets the milliseconds between lines, `FROM` the first time shown;
//! `BAL=1`, `YAW=1`, `HOP=1` and `POSE=1` add forces, steering, bouncing and
//! posture, `JITTER=1.2,-0.05` nudges the
//! start as `tune` does, and `SET` changes gains.

mod knobs;

use firn_sim::pilot::Pilot;
use firn_sim::sim::TICK;
use firn_sim::trials::{TRIALS, Trial};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |i: usize| args.get(i).and_then(|a| a.parse::<f64>().ok());
    let env = |name: &str, d: usize| {
        std::env::var(name)
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(d)
    };
    let Some(trial) = args.first().and_then(|a| Trial::named(a)) else {
        for t in TRIALS {
            println!("{}", t.name);
        }
        return;
    };
    let (every, from) = (env("EVERY", 200), env("FROM", 0));
    let jitter: Vec<f64> = std::env::var("JITTER")
        .unwrap_or_default()
        .split(',')
        .filter_map(|v| v.parse().ok())
        .collect();
    let nudge = |i: usize| jitter.get(i).copied().unwrap_or(0.0);
    let plane = trial.hill(nudge(0));
    let mut sim = trial.sim(&plane, nudge(1), &knobs::tuned());
    let mut pilot = Pilot::new(trial.plan, arg(2).unwrap_or(2.0) as u64);
    println!(
        "  t   speed | turn edge* edgeL edgeR | lean* lean  skid yaw/s | loadL loadR sideL sideR | share x     y     z    leg | grip pitchU pitchP | effL effR | pos x,z drop"
    );
    let start = sim.skier.com();
    for i in 0..(arg(1).unwrap_or(trial.seconds) / TICK) as usize {
        let t = i as f64 * TICK;
        let input = pilot.drive(&sim, &plane);
        sim.step(&plane, &input);
        let s = &sim.skier;
        if i % every == 0 && i >= from {
            let c = &s.control;
            let f = &c.sense;
            let r = [s.skis[0].report, s.skis[1].report];
            let deg = f64::to_degrees;
            let com = s.com();
            println!(
                "{t:5.2} {:6.2} | {:5.2} {:5.1} {:5.1} {:5.1} | {:5.1} {:5.1} {:5.1} {:5.2} | {:5.0} {:5.0} {:5.0} {:5.0} | {:4.2} {:5.2} {:5.2} {:5.2} {:4.2} | {:4.2} {:5.1} {:5.1} | {:4.2} {:4.2} | {:6.1} {:6.1} {:5.1}",
                s.velocity().length(),
                c.turn,
                deg(c.edge),
                deg(f.edge[0]),
                deg(f.edge[1]),
                deg(c.lean),
                deg(f.lean),
                deg(f.skid),
                f.yaw_rate,
                r[0].load,
                r[1].load,
                r[0].side,
                r[1].side,
                c.share,
                f.offset.y,
                f.offset.x,
                f.offset.z,
                s.legs[0].length,
                f.grip,
                deg(s.upper.pose.up().dot(f.heading).asin()),
                deg(s.pelvis.pose.up().dot(f.heading).asin()),
                s.legs[0].effort,
                s.legs[1].effort,
                com.x,
                com.z,
                com.y - start.y,
            );
            if std::env::var("YAW").is_ok() {
                let n = f.normal;
                let (chest, h) = (s.upper.pose.forward(), s.feet[0].pose.forward());
                let ahead = chest.dot(s.feet[0].pose.left()).atan2(chest.dot(h));
                println!(
                    "      turning momentum {:.1} N m s, chest {:.0} deg into the turn",
                    s.yaw_momentum(n),
                    -ahead.to_degrees()
                );
                // What the snow does to it: push along the skis, push across
                // them, and twist about each boot.
                let (h, right) = (f.heading, f.right);
                let mut turn = [0.0; 3];
                for (foot, r) in s.feet.iter().zip(&r) {
                    let arm = foot.pose.p - com;
                    turn[0] -= arm.cross(h * r.force.dot(h)).dot(n);
                    turn[1] -= arm.cross(right * r.force.dot(right)).dot(n);
                    turn[2] -= r.torque.dot(n);
                }
                println!(
                    "      snow turns it by push along {:.0}, across {:.0}, boot twist {:.0} N m; along {:.0} N",
                    turn[0],
                    turn[1],
                    turn[2],
                    (r[0].force + r[1].force).dot(h)
                );
            }
            if std::env::var("BAL").is_ok() {
                let (rt, n) = (f.right, f.normal);
                let want = s.drive.force[0] + s.drive.force[1];
                let got = s.legs[0].force + s.legs[1].force;
                let gap = s.ankle(0) - s.ankle(1);
                println!(
                    "      want side {:5.0} up {:5.0} | got side {:5.0} up {:5.0} | snow side {:5.0} up {:5.0} | leg {:4.2} {:4.2} | gap across {:4.2} along {:5.2} up {:5.2} | y' {:5.2} z' {:5.2} feet a {:5.1} | used {:4.2} {:4.2}",
                    want.dot(rt),
                    want.dot(n),
                    got.dot(rt),
                    got.dot(n),
                    (r[0].force + r[1].force).dot(rt),
                    (r[0].force + r[1].force).dot(n),
                    s.legs[0].length,
                    s.legs[1].length,
                    gap.dot(-rt),
                    gap.dot(f.heading),
                    gap.dot(n),
                    f.offset_rate.x,
                    f.offset_rate.z,
                    f.feet.dot(rt),
                    r[0].grip_used,
                    r[1].grip_used,
                );
            }
            if std::env::var("HOP").is_ok() {
                for k in 0..2 {
                    let foot = &s.feet[k];
                    println!(
                        "      ski {k}: up {:6.2} m/s spin roll {:6.1} pitch {:6.1} | boot roll {:6.1} snow roll {:6.1} | leg up {:5.0} snow up {:5.0} | edge {:5.1} depth {:4.1}/{:4.1}/{:4.1} mm",
                        foot.velocity.dot(f.normal),
                        foot.spin.dot(f.heading),
                        foot.spin.dot(-f.right),
                        s.legs[k].boot_torque.dot(f.heading),
                        r[k].torque.dot(f.heading),
                        s.legs[k].force.dot(f.normal),
                        r[k].force.dot(f.normal),
                        deg(f.edge[k]),
                        r[k].depth_front * 1e3,
                        r[k].depth_mid * 1e3,
                        r[k].depth_back * 1e3,
                    );
                }
            }
            if std::env::var("POSE").is_ok() {
                let roll = |b: &firn_sim::math::Pose| {
                    let up = b.up();
                    deg(up.dot(f.right).atan2(up.dot(f.normal)))
                };
                let yaw = |b: &firn_sim::math::Pose| {
                    let to = b.forward();
                    deg(to.dot(f.right).atan2(to.dot(f.heading)))
                };
                let mid = (s.ankle(0) + s.ankle(1)) * 0.5;
                let hips = (s.hip(0) + s.hip(1)) * 0.5 - mid;
                let chest = s.upper.com() - mid;
                let line = [0, 1].map(|k| {
                    let leg = s.hip(k) - s.ankle(k);
                    deg(leg.dot(f.right).atan2(leg.dot(f.normal)))
                });
                println!(
                    "      pelvis roll {:6.1} yaw {:6.1} upper roll {:6.1} yaw {:6.1} | hips y {:5.2} z {:4.2} chest y {:5.2} z {:4.2} | leg lines {:5.1} {:5.1} | lengths {:4.2} {:4.2}",
                    roll(&s.pelvis.pose),
                    yaw(&s.pelvis.pose),
                    roll(&s.upper.pose),
                    yaw(&s.upper.pose),
                    hips.dot(f.right),
                    hips.dot(f.normal),
                    chest.dot(f.right),
                    chest.dot(f.normal),
                    line[0],
                    line[1],
                    s.legs[0].length,
                    s.legs[1].length,
                );
            }
            if std::env::var("YAW").is_ok() {
                for k in 0..2 {
                    let foot = &s.feet[k];
                    let n = f.normal;
                    let v = foot.velocity;
                    let fw = foot.pose.forward();
                    println!(
                        "      ski {k}: slip {:5.2} m/s yaw {:5.2} | snow yaw {:6.1} leg yaw {:6.1} | snow pitch {:6.1} leg flex {:6.1} | depth f/m/b {:4.1}/{:4.1}/{:4.1} mm used {:4.2} | press {:5.2} legF {:5.0} | v lat {:5.2} its {} unb {:.1}",
                        r[k].slip_speed,
                        -foot.spin.dot(n),
                        -r[k].torque.dot(n),
                        -s.legs[k].boot_torque.dot(n),
                        r[k].torque.dot(-f.right),
                        s.legs[k].boot_torque.dot(-f.right),
                        r[k].depth_front * 1e3,
                        r[k].depth_mid * 1e3,
                        r[k].depth_back * 1e3,
                        r[k].grip_used,
                        c.press,
                        s.legs[k].force.length(),
                        v.dot(f.normal.cross(fw)),
                        r[k].iterations,
                        r[k].unbalanced,
                    );
                }
            }
        }
        if let Some(fall) = sim.fall() {
            println!("fell at {t:.2} s: {fall:?} {:?}", sim.snapshot().events);
            break;
        }
    }
}
