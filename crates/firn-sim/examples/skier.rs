//! Traces a skier through a scripted run:
//! `cargo run --release --example skier -- <script> [slope] [snow] [speed] [seconds] [scheme]`.

use firn_sim::glam::DVec3;
use firn_sim::input::{Buttons, ControlScheme, InputFrame};
use firn_sim::ski::{SkiPreset, SkiShape, SolverTuning};
use firn_sim::skier::{Assist, Scene, Skier, SkierTuning};
use firn_sim::snow::{Marks, SnowPreset, SnowTiles, SnowTuning, Spray};
use firn_sim::test_hill::Plane;

const DT: f64 = 1.0e-3;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |i: usize, d: f64| args.get(i).and_then(|a| a.parse().ok()).unwrap_or(d);
    let script = args.first().map_or("straight", String::as_str).to_owned();
    let slope = arg(1, 15.0);
    let snow = match args.get(2).map_or("firm", String::as_str) {
        "powder" => SnowPreset::ColdPowder,
        "soft" => SnowPreset::SoftGroomed,
        "hard" => SnowPreset::Hardpack,
        "ice" => SnowPreset::Ice,
        _ => SnowPreset::FirmGroomed,
    };
    let every = std::env::var("EVERY")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(200);
    let speed = arg(3, 10.0);
    let seconds = arg(4, 6.0);
    let plane = Plane::preset(slope, snow);
    let solver = SolverTuning::default();
    let shape = SkiShape::preset(if snow == SnowPreset::ColdPowder {
        SkiPreset::Powder
    } else {
        SkiPreset::AllMountain
    });
    let mut s = Skier::new(&shape, SkierTuning::default(), &solver);
    let across = script.starts_with("traverse") || script == "slip";
    let down = if firn_sim::terrain::Terrain::height(&plane, 0.0, 10.0) < 0.0 {
        1.0
    } else {
        -1.0
    };
    let heading = if across { DVec3::X } else { DVec3::Z * down };
    s.place(&plane, 0.0, 0.0, heading, speed);
    let (mut tiles, mut spray, mut marks) =
        (SnowTiles::default(), Spray::default(), Marks::default());
    let tuning = SnowTuning::default();
    println!(
        "  t   speed | turn edge* edgeL edgeR | lean* lean  skid yaw/s | loadL loadR sideL sideR | share x     y     z    leg | grip pitchU pitchP | effL effR | pos x,z drop"
    );
    let start = s.com();
    for i in 0..(seconds / DT) as usize {
        let t = i as f64 * DT;
        let (steer, stance, right, left) = match script.as_str() {
            "turn" => (if t > 1.0 { 0.6 } else { 0.0 }, 0.0, 0.0, 0.0),
            "gentle" => (if t > 1.0 { 0.25 } else { 0.0 }, 0.0, 0.0, 0.0),
            "full" => (if t > 1.0 { 1.0 } else { 0.0 }, 0.0, 0.0, 0.0),
            "links" => (
                0.65 * (if (t * 0.5).fract() < 0.5 { 1.0 } else { -1.0 }),
                0.0,
                0.0,
                0.0,
            ),
            "stop" => {
                if t < 0.5 {
                    (0.0, 0.0, 0.0, 0.0)
                } else if t < 1.0 {
                    (1.0, 0.0, 0.0, 1.0)
                } else {
                    (1.0, 0.0, 1.0, 0.0)
                }
            }
            "slip" => (
                0.0,
                0.0,
                0.0,
                if (1.0..3.0).contains(&t) { 1.0 } else { 0.0 },
            ),
            _ => (0.0, 0.0, 0.0, 0.0),
        };
        let input = InputFrame::from_axes(steer, stance, right, left, Buttons::default());
        let mut scene = Scene {
            terrain: &plane,
            tiles: &mut tiles,
            spray: &mut spray,
            marks: &mut marks,
            snow: &tuning,
            solver: &solver,
            wind: DVec3::ZERO,
        };
        s.step(
            &input,
            ControlScheme::ExtendFlex,
            Assist::SkilledLegs,
            &mut scene,
            DT,
        );
        spray.step(&plane, &mut tiles, DVec3::ZERO, DT);
        if i % every == 0 {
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
            if !com.is_finite() || f.lean.abs() > 1.4 {
                println!("fell");
                break;
            }
        }
    }
}
