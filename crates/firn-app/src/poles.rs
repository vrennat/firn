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
const BASKET: f64 = 0.085;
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

#[derive(Default)]
pub struct Poles {
    time: f64,
    /// Where each tip last touched the snow. `None` in the air.
    last: [Option<DVec3>; 2],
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
        for (i, (tip, last)) in tips.into_iter().zip(&mut self.last).enumerate() {
            let snow = hill.surface(tip.x, tip.z);
            let depth = snow.height - tip.y;
            // The pose stops a pole on the snow to within a few mm.
            if !(-0.006..0.4).contains(&depth) {
                *last = None;
                continue;
            }
            let at = tip.with_y(snow.height);
            let mut before = last.unwrap_or(at);
            let mut step = at - before;
            if step.length() > 60. * dt {
                // Put back somewhere else.
                (step, before, *last) = (DVec3::ZERO, at, None);
            }
            let length = step.length();
            if last.is_some() && length < 0.004 {
                continue;
            }
            *last = Some(at);
            let look = hill.appearance(tip.x, tip.z);
            let soft = give(f64::from(look.hardness));
            let cut = lerp(0.003, depth.clamp(0.003, BASKET), soft);
            let wide = lerp(0.004, 0.027, cut / BASKET);
            let along = step.normalize_or(DVec3::Z);
            let across = snow.normal().cross(along).normalize_or(DVec3::X);
            marks.push(SkiMark {
                position: (at + before) * 0.5,
                along,
                across,
                half_width: wide as f32,
                length: length as f32,
                depth: [cut as f32; 2],
                slip: 0.,
                pressure: 0.,
                ski: FIRST + i as u8,
            });
            // A slow drag only parts the snow. A fast one throws some.
            let speed = length / dt.max(1e-3);
            let fast = smoothstep(3., 14., speed);
            if last.is_some() && fast > 0. {
                let half = across * wide;
                thrown.push((
                    time,
                    Thrown {
                        parcel: Parcel {
                            position: at,
                            velocity: along * speed * 0.35 + snow.normal() * (0.6 + 1.2 * fast),
                            mass: length * fast * lerp(0.03, 0.3, soft),
                            density: f64::from(look.density),
                            age: 0.,
                        },
                        edge: [at - half, at + half],
                        previous_edge: [before - half, before + half],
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
            assert_eq!(marks.len(), usize::from(frame < 20), "frame {frame}");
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
