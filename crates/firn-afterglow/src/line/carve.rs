//! Read a turn from the loaded edges and the path of the centre of mass.
//! A spin of the skis or a steering correction from the hill is not a carve.
use firn_sim::snapshot::{SkierMode, Snapshot};
use glam::{DVec2, Vec3Swizzles};

#[derive(Default)]
pub(super) struct Carves {
    edge: Option<Edge>,
    last: Option<(bool, f64)>,
    // Signed edge pressure for the tail drawing the turn.
    pub(super) pressure: f32,
}

struct Edge {
    right: bool,
    heading: DVec2,
    since: f64,
    at: f64,
}

impl Carves {
    pub(super) fn read(&mut self, now: f64, s: &Snapshot, hand: f64) -> Option<bool> {
        self.pressure = 0.;
        let [l, r] = s.skis;
        let load = l.load + r.load;
        let angle = (l.load * l.edge_angle + r.load * r.edge_angle) / load.max(1.);
        let slip = (l.load * l.slip_angle.abs() + r.load * r.slip_angle.abs()) / load.max(1.);
        let right = hand > 0.;
        let sign = hand.signum();
        // The edge angles are in the skis' frame. When the tails lead,
        // the opposite edge supports the same turn in the direction of travel.
        let tips = l.pose.forward() * l.load + r.pose.forward() * r.load;
        let edge_sign = if tips.dot(s.velocity) < 0. {
            -sign
        } else {
            sign
        };
        if s.mode != SkierMode::Skiing
            || s.grind.on
            || load < 90.
            || hand.abs() < 0.12
            || angle * edge_sign < 0.06
            || s.control.edge_target * edge_sign <= 0.
            || slip > 0.32
        {
            self.edge = None;
            return None;
        }

        let heading = s.velocity.xz().normalize_or_zero();
        if self
            .edge
            .as_ref()
            .is_some_and(|e| e.right != right || now - e.at > 0.10)
        {
            self.edge = None;
        }
        let edge = self.edge.get_or_insert(Edge {
            right,
            heading,
            since: now,
            at: now,
        });
        edge.at = now;
        // Positive lateral travel is to the left in world coordinates.
        // Look for a net heading change of about three degrees. Summing
        // unsigned yaw here would turn chatter into a string of links.
        let sweep = edge.heading.perp_dot(heading) * sign;
        let hold = (now - edge.since) / 0.16;
        let pressure = (load / 650.).min(1.) * (angle.abs() / 0.24).min(1.);
        self.pressure = (sign * hold.clamp(0., 1.) * pressure) as f32;
        if hold < 1. || sweep < 0.05 {
            return None;
        }
        // Only a full opposite carve rearms this side. Going flat or
        // feathering the same edge retains the line.
        let previous = self.last.replace((right, now));
        previous
            .is_none_or(|(side, _)| side != right)
            .then_some(right)
    }

    pub(super) fn direction(&self, now: f64) -> Option<f64> {
        // A rider can flatten the skis just before the lip. Don't
        // carry an old edge through a long neutral traverse.
        self.last
            .filter(|&(_, at)| now - at < 0.45)
            .map(|(right, _)| if right { 1. } else { -1. })
    }
}
