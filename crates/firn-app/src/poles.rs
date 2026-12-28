//! The drawn pole tips mark the snow: a scratch where it is firm, a groove as
//! wide as the basket in powder, and a hole where a pole is planted. Only for
//! show. The simulation never hears of it.
use firn_sim::{
    math::{lerp, smoothstep},
    snow::{Parcel, SkiMark, Thrown},
    terrain::Terrain,
};
use glam::DVec3;

/// Tip to basket, m. A pole goes in this far where the snow is bottomless.
pub(crate) const BASKET: f64 = 0.085;
/// [`SkiMark::ski`] of the left pole. The skis are 0 and 1.
pub const FIRST: u8 = 2;

/// How soft snow of this hardness is to a pole. 1 takes the whole tip in.
pub fn give(hardness: f64) -> f64 {
    1. - smoothstep(0.1, 0.4, hardness)
}

/// How far the tip goes in, m. A pole that trails at speed only skims.
pub fn sink(hardness: f64, speed: f64) -> f64 {
    BASKET * give(hardness) * lerp(1., 0.35, smoothstep(1., 6., speed))
}

/// The pose stops a pole on the snow to within a few mm.
const SLACK: f64 = 0.006;
/// Longest piece of a mark, m. A tip that dips in at speed makes a groove that
/// gets deeper and shallower again, and not a slot with square ends.
const PIECE: f64 = 0.05;

/// A pole tip, seen from above.
#[derive(Clone, Copy)]
struct Tip {
    /// On the surface.
    at: DVec3,
    /// How far the tip is below it, and [`SLACK`] more, m. Negative in the air.
    under: f64,
}

#[derive(Default)]
pub struct Poles {
    time: f64,
    /// The tips when they last moved.
    last: [Option<Tip>; 2],
}

impl Poles {
    /// Follows both tips to `time`. Returns the snow they pressed and threw.
    pub fn follow(
        &mut self,
        tips: [DVec3; 2],
        time: f64,
        hill: &dyn Terrain,
    ) -> (Vec<SkiMark>, Vec<(f64, Thrown)>) {
        let dt = time - std::mem::replace(&mut self.time, time);
        if !(0. ..0.1).contains(&dt) {
            self.last = [None; 2];
        }
        let (mut marks, mut thrown) = (Vec::new(), Vec::new());
        for (pole, (tip, last)) in tips.into_iter().zip(&mut self.last).enumerate() {
            let snow = hill.surface(tip.x, tip.z);
            let at = tip.with_y(snow.height);
            let under = snow.height - tip.y + SLACK;
            if under > 0.4 {
                *last = None;
                continue;
            }
            // Further than any skier goes, it was put back somewhere else.
            let old = last.filter(|o| o.at.distance(at) <= 60. * dt);
            let before = old.unwrap_or(Tip { at, under });
            let (step, touched) = (at - before.at, before.under > 0.);
            let length = step.length();
            if old.is_some() && touched && length < 0.004 && under < before.under + 0.01 {
                // Planted.
                continue;
            }
            *last = Some(Tip { at, under });
            if !touched && under <= 0. {
                continue;
            }
            let look = hill.appearance(tip.x, tip.z);
            let soft = give(f64::from(look.hardness));
            let along = step.normalize_or(DVec3::Z);
            let across = snow.normal().cross(along).normalize_or(DVec3::X);
            // The part of the way that the tip spent in the snow.
            let meets = before.under / (before.under - under);
            let from = if touched { 0. } else { meets };
            let to = if under > 0. { 1. } else { meets };
            let pieces = ((to - from) * length / PIECE).ceil().max(1.);
            let mut wide = 0.;
            for i in 0..pieces as u32 {
                let ends = [0., 1.].map(|k| lerp(from, to, (f64::from(i) + k) / pieces));
                let deep = ends.map(|t| lerp(before.under, under, t));
                let depth = deep[0].max(deep[1]) - SLACK;
                let cut = lerp(0.003, depth.clamp(0.003, BASKET), soft);
                wide = lerp(0.004, 0.027, cut / BASKET);
                marks.push(SkiMark {
                    weather: 0.,
                    position: before.at + step * (ends[0] + ends[1]) * 0.5,
                    along,
                    across,
                    half_width: wide as f32,
                    length: (length * (ends[1] - ends[0])) as f32,
                    depth: [cut as f32; 2],
                    slip: 0.,
                    pressure: 0.,
                    hardness: look.hardness,
                    ski: FIRST + pole as u8,
                });
            }
            // A slow drag only parts the snow. A fast one throws some.
            let speed = length / dt.max(1e-3);
            let fast = smoothstep(3., 14., speed);
            if old.is_some() && touched && under > 0. && fast > 0. {
                let half = across * wide;
                thrown.push((
                    time,
                    Thrown {
                        parcel: Parcel {
                            position: at,
                            velocity: along * speed * 0.35 + snow.normal() * (0.6 + 1.2 * fast),
                            mass: length * fast * lerp(0.03, 0.07, soft),
                            density: f64::from(look.density),
                            age: 0.,
                        },
                        edge: [at - half, at + half],
                        previous_edge: [before.at - half, before.at + half],
                        span: dt,
                    },
                ));
            }
        }
        (marks, thrown)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use firn_sim::test_hill::{Lane, TestHill};

    fn middle() -> DVec3 {
        DVec3::new(Lane::Groomed.centre(), 0., 200.)
    }

    #[test]
    fn a_dragged_tip_leaves_an_unbroken_mark_and_a_lifted_one_none() {
        let hill = TestHill::default();
        let mut poles = Poles::default();
        let start = middle();
        let mut line = Vec::new();
        for frame in 0..40 {
            let x = start.x;
            let z = start.z + f64::from(frame) * 0.15;
            // Dragged for 20 frames, then lifted 5 cm. The other never lands.
            let lift = if frame < 20 { 0. } else { 0.05 };
            let on = |x: f64, up: f64| DVec3::new(x, hill.height(x, z) + up, z);
            let tips = [on(x, lift), on(x + 1., 0.05)];
            let (marks, thrown) = poles.follow(tips, f64::from(frame) / 60., &hill);
            // It leaves the snow on the way to the first lifted place.
            assert_eq!(marks.is_empty(), frame > 20, "frame {frame}");
            assert_eq!(thrown.len(), usize::from((1..20).contains(&frame)));
            line.extend(marks);
        }
        assert!(line.iter().all(|m| m.ski == FIRST));
        for pair in line.windows(2) {
            let end = pair[0].position + pair[0].along * f64::from(pair[0].length) * 0.5;
            let next = pair[1].position - pair[1].along * f64::from(pair[1].length) * 0.5;
            assert!((end - next).length() < 1e-3, "{end} {next}");
        }
    }

    #[test]
    fn a_tip_that_dips_in_at_speed_leaves_a_groove_with_tapered_ends() {
        let hill = TestHill::default();
        let mut poles = Poles::default();
        let start = DVec3::new(Lane::Powder.centre(), 0., 200.);
        let mut depths = Vec::new();
        // At 20 m/s, 6 cm deep in one frame only.
        for (frame, lift) in [0.1, 0.06, -0.06, 0.06, 0.1].into_iter().enumerate() {
            let z = start.z + frame as f64 / 3.;
            let tip = DVec3::new(start.x, hill.height(start.x, z) + lift, z);
            let (marks, _) = poles.follow([tip, tip + DVec3::Y], frame as f64 / 60., &hill);
            depths.extend(marks.iter().map(|m| m.depth[0]));
        }
        let most = depths.iter().copied().fold(0., f32::max);
        let ends = depths[0].max(depths[depths.len() - 1]);
        assert!(most > 0.03 && ends < 0.4 * most, "{depths:?}");
        let jump = depths.windows(2).map(|d| (d[1] - d[0]).abs());
        assert!(jump.fold(0., f32::max) < 0.4 * most, "{depths:?}");
    }

    #[test]
    fn a_planted_tip_makes_one_hole_and_no_spray() {
        let hill = TestHill::default();
        let mut poles = Poles::default();
        let p = middle();
        let tip = DVec3::new(p.x, hill.height(p.x, p.z), p.z);
        let count = |poles: &mut Poles, n: i32| {
            let (marks, thrown) = poles.follow([tip, tip + DVec3::Y], f64::from(n) / 60., &hill);
            assert!(thrown.is_empty());
            marks.len()
        };
        let holes: usize = (0..30).map(|n| count(&mut poles, n)).sum();
        assert_eq!(holes, 1);
        // After a jump in time, as in a replay, nothing joins up with it.
        assert_eq!(count(&mut poles, 500), 1);
    }
}
