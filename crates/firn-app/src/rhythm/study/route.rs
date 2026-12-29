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
    pub fn input(&mut self, s: &Snapshot, t: f64) -> InputFrame {
        let z = s.com.z;
        let input = |turn, forward, buttons| {
            let brake = if (2150. ..2190.).contains(&z) { 1. } else { 0. };
            InputFrame::from_axes(turn, forward, 0.15, brake, buttons)
        };
        let free = Buttons::default();
        if s.grind.on {
            let start = self.rail_start.get_or_insert(t);
            let turn = if t - *start < 0.37 { 0.99 } else { 0. };
            let remaining = (s.grind.end.z - s.grind.at.z) / s.grind.speed;
            let flick = if remaining > 0.18 { -1. } else { 1. };
            return input(turn, 0., free).with_body(flick, 0.);
        }
        if s.mode == SkierMode::Airborne {
            self.release |= s.trick.due;
            if self.release || z <= 1960. {
                return input(0., 0., free);
            }
            return if z < 2025. {
                input(1., 0., Buttons::AIR_SPIN).with_body(0., 1.)
            } else if z < 2175. {
                input(-1., 0., Buttons::AIR_SPIN).with_body(0., -1.)
            } else {
                input(0., -1., free).with_body(0., -1.)
            };
        }
        self.release = false;
        let mut turn = 0.;
        // Approach the Loading Dock, cross to the kickers after popping
        // off, then trim the line between jumps. Leave the lips alone.
        if t > 0.4 && (z < 1970. || (2006. ..2086.).contains(&z) || (2148. ..2224.).contains(&z)) {
            let (x, end, look) = if z < 1840. {
                (1858., 1838., 1.4)
            } else {
                (1885., 1950., 1.5)
            };
            let heading = (x - s.com.x) / (end - z).max(s.velocity.z * look).max(4.);
            turn = ((s.velocity.x / s.velocity.z.max(2.) - heading) * 1.5).clamp(-0.76, 0.76);
        }
        if (0.8..4.7).contains(&t) || (8.75..12.).contains(&t) {
            turn += 0.32 * ((t - 0.24) * std::f64::consts::PI).cos();
        }
        input(turn, 0., free)
    }
}
