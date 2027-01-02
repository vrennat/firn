//! One uninterrupted line from the stock Freight Yard drop, at 60 Hz.
//! All we can change is the next pair of sticks, triggers and buttons.
use super::*;
use firn_sim::snapshot::Snapshot;

#[derive(Default)]
pub(super) struct Route {
    release: bool,
    rail_start: Option<f64>,
}

impl Route {
    pub fn input(&mut self, s: &Snapshot, t: f64, drop: Spawn) -> InputFrame {
        let z = s.com.z - drop.z;
        let input = |turn, forward, buttons| {
            // Slow down for the last jump, or the landing is too hard to ride out.
            let brake = if (362. ..418.).contains(&z) { 1. } else { 0. };
            InputFrame::from_axes(turn, forward, 0.15, brake, buttons)
        };
        let free = Buttons::default();
        if s.grind.on {
            let start = self.rail_start.get_or_insert(t);
            // Release in time to check the turn across the deck before the pop.
            let turn = if t - *start < 0.21 { 0.99 } else { 0. };
            let remaining = (s.grind.end.z - s.grind.at.z) / s.grind.speed;
            let flick = if remaining > 0.18 { -1. } else { 1. };
            return input(turn, 0., free).with_body(flick, 0.);
        }
        // Let the pop finish before steering towards the jumps.
        if self.rail_start.is_some() && z < 74. {
            return input(0., 0., free);
        }
        if s.mode == SkierMode::Airborne {
            // Open the left 180 over the hip just before halfway. The skier
            // carries the rest of the turn onto the angled landing.
            let hip = (245. ..395.).contains(&z);
            self.release |= s.trick.due || (hip && s.trick.turned[0].abs() >= 75_f64.to_radians());
            if self.release || z <= 180. {
                return input(0., 0., free);
            }
            return if z < 245. {
                input(1., 0., Buttons::AIR_SPIN).with_body(0., 1.)
            } else if z < 395. {
                input(-1., 0., Buttons::AIR_SPIN).with_body(0., -1.)
            } else {
                input(0., -1., free).with_body(0., -1.)
            };
        }
        self.release = false;
        // Wind up at the hip lip. Reach for the ski only once clear.
        if (315. ..320.).contains(&z) {
            return input(-1., 0., Buttons::AIR_SPIN);
        }
        let mut turn = 0.;
        // Approach the Loading Dock, cross to the kickers after popping
        // off, then trim the line between jumps.
        if t > 0.4 && (z < 190. || (226. ..306.).contains(&z) || (368. ..444.).contains(&z)) {
            let (x, end, look) = if z < 60. {
                (-14., 58., 1.4)
            } else {
                (13., 170., 1.5)
            };
            let heading = (drop.x + x - s.com.x) / (end - z).max(s.velocity.z * look).max(4.);
            turn = ((s.velocity.x / s.velocity.z.max(2.) - heading) * 1.5).clamp(-0.76, 0.76);
        }
        if (0.8..4.7).contains(&t) || (8.75..12.).contains(&t) {
            turn += 0.32 * ((t - 0.24) * std::f64::consts::PI).cos();
        }
        input(turn, 0., free)
    }
}
