//! White Arrow, the straight speed chute on the east flank of Freefall.

use super::{BUILT, CLEAR, GROOM, Grid, TRAIL, ease, lerp, tan};
use crate::Descent;
use glam::DVec2;

pub(crate) const DROP: usize = 25;
pub(crate) fn is_drop(drop: &Descent) -> bool {
    drop.name == "White Arrow"
}

// Horizontal distance in metres and downward pitch in degrees. The grade
// rises as the air grows denser, then opens out over a 570 m transition.
const PITCH: [(f64, f64); 8] = [
    (0., 33.),
    (110., 47.),
    (550., 49.),
    (990., 54.),
    (1380., 55.),
    (1690., 41.),
    // The integrated fall from 1690 to 2100 m must stay 130 * tan(41°)
    // so the upper course and its neighbouring lift keep their elevations.
    (1_914.072_576_369, 3.),
    (2100., 3.),
];
const RUNOUT: f64 = 1790.;

pub(super) fn sculpt(land: &mut Grid, drop: &Descent) {
    let start = DVec2::from(drop.at);
    let down = (DVec2::from(drop.line[0]) - start).normalize();
    let side = down.perp();
    let grade = PITCH.map(|(along, degrees)| (along, tan(degrees.to_radians())));
    let mut elevation = [RUNOUT; PITCH.len()];
    for i in (0..PITCH.len() - 1).rev() {
        let (a, g) = grade[i];
        let (b, next) = grade[i + 1];
        elevation[i] = elevation[i + 1] + (b - a) * (g + next) * 0.5;
    }
    let floor = |along: f64| {
        if along >= 2100. {
            return RUNOUT;
        }
        let i = grade[1..PITCH.len() - 1].partition_point(|&(d, _)| d <= along);
        let (a, g) = grade[i];
        let (b, next) = grade[i + 1];
        let t = ((along - a) / (b - a)).clamp(0., 1.);
        // Integrate the eased grade so neither the slope nor the curvature
        // jumps at a knot. The start continues uphill to the lift unload.
        elevation[i] - (g * (along - a) + (next - g) * (b - a) * t.powi(3) * (1. - t * 0.5))
    };

    let high = start - down * 110.;
    let low = start + down * 2160.;
    let posts = |a: f64, b: f64| {
        ((a.min(b) - 90.).max(0.) / 2.) as usize
            ..=(((a.max(b) + 90.) / 2.) as usize).min(land.n - 1)
    };
    for j in posts(high.y, low.y) {
        for i in posts(high.x, low.x) {
            let delta = DVec2::new((i * 2) as f64, (j * 2) as f64) - start;
            let along = delta.dot(down);
            let across = delta.dot(side);
            let ends = ease(-110., -28., along) * ease(2150., 2096., along);
            // The chute opens below the starting shelf. On the runout its
            // right shoulder returns to the terrain before the Fishhook rope.
            let opening = ease(-20., 175., along);
            let runout = ease(1910., 2110., along);
            let shoulder = if across > 0. {
                ease(2096., 2130., along)
            } else {
                ease(2120., 2150., along)
            };
            let width = lerp(24., 46., opening);
            let edge = lerp(54., 90., opening);
            let width = lerp(lerp(width, 29., runout), 12., shoulder);
            let edge = lerp(lerp(edge, 55., runout), 19., shoulder);
            let across = across.abs();
            let weight = ends * ease(edge, width, across);
            if weight == 0. {
                continue;
            }
            let h = &mut land.h[j * land.n + i];
            *h = lerp(f64::from(*h), floor(along), weight) as f32;

            if i % 2 == 0 && j % 2 == 0 {
                let flags = &mut land.mask[j / 2 * land.m + i / 2];
                if across < width + 8. {
                    *flags |= CLEAR;
                }
                if across < width {
                    *flags |= GROOM | TRAIL | BUILT;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{HOME, World, mountain};
    use firn_sim::{
        glam::DVec3,
        input::{Buttons, InputFrame},
        sim::{Setup, Sim, Spawn},
        snapshot::SkierMode,
        terrain::Terrain,
        weather::presets,
    };

    #[test]
    fn white_arrow_keeps_the_fast_lane_clear_of_existing_routes() {
        let mountain = mountain(HOME).unwrap();
        let drop = &mountain.drops[DROP];
        assert!(is_drop(drop));
        let start = DVec2::from(drop.at);
        let down = (DVec2::from(drop.line[0]) - start).normalize();
        for i in 0..DROP {
            for at in std::iter::once(mountain.drops[i].at).chain(mountain.route(i)) {
                let delta = DVec2::from(at) - start;
                let along = delta.dot(down).clamp(0., 2100.);
                assert!(
                    (delta - down * along).length() > 90.,
                    "drop {i} near {at:?}"
                );
            }
        }
    }

    #[test]
    fn white_arrow_reaches_race_speed_and_brakes_before_the_turn() {
        let mountain = mountain(HOME).unwrap();
        let mut world = World::build(mountain).unwrap();
        let weather = &presets()[0];
        world.apply_with_workers(weather, &Default::default(), 1);
        let drop = &world.drop_points()[DROP];
        let down = drop.facing.with_y(0.).normalize();
        let mut setup = Setup::in_weather(Default::default(), weather);
        setup.wind = DVec3::ZERO;
        setup.gusts = 0.;
        let spawn = Spawn {
            x: drop.position.x,
            z: drop.position.z,
            heading: down,
            speed: 2.5,
        };
        let mut sim = Sim::new(&world, spawn, setup);
        let tuck = InputFrame::from_axes(0., 0., 0., 0., Buttons::TUCK).with_body(-1., 0.);
        let mut peak = 0.0_f64;
        let mut braked = None;

        for _ in 0..80_000 {
            let along = (sim.snapshot().com - drop.position).dot(down);
            let input = if along < 1380. {
                tuck
            } else {
                let brake = ((along - 1760.) / 80.).clamp(0., 1.);
                InputFrame::from_axes(0., 0., 0., brake, Buttons::default())
            };
            sim.step(&world, &input);
            let snap = sim.snapshot();
            assert_eq!(snap.mode, SkierMode::Skiing, "at {along:.1} m");
            assert!(world.groomed(snap.com.x, snap.com.z), "at {along:.1} m");
            let speed = snap.velocity.length();
            peak = peak.max(speed);
            if along > 1760. && speed < 1. {
                braked = Some(along);
                break;
            }
        }
        assert!((73.5..74.3).contains(&peak), "peak speed {peak:.2} m/s");
        assert!((1950.0..2050.0).contains(&braked.expect("stops in the runout")));

        let goal = world
            .finishes()
            .iter()
            .find(|g| g.finishes_drop(DROP))
            .unwrap();
        assert_eq!(goal.label, "North Star");
        assert!(
            mountain
                .stations
                .iter()
                .any(|s| { s.name == goal.label && s.departures.contains(&DROP) })
        );
        assert!(world.ropes().iter().any(|rope| {
            let bottom = rope.posts[0];
            let top = *rope.posts.last().unwrap();
            let exit = top.with_y(world.height(top.x, top.z));
            (bottom - goal.center).with_y(0.).length() <= 110.
                && (world.height(bottom.x, bottom.z) - goal.center.y).abs() <= 32.
                && exit.distance(drop.position) <= 105.
        }));
    }
}
