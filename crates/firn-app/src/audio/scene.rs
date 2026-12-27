//! Project weather and nearby scenery onto the camera's stereo field once per frame.
use super::{Ambience, SoundState};
use crate::{camera::View, ride::Ride};
use firn_sim::{
    glam::DVec3,
    snapshot::Snapshot,
    terrain::{Obstacle, ObstacleKind},
};

/// How far away wind in a tree is heard, m.
const EARSHOT: f64 = 32.;

impl SoundState {
    pub(crate) fn on_hill(s: &Snapshot, ride: &Ride, view: View, murk: f32) -> Self {
        let wind = ride.wind(s.com, s.time);
        let (low, high) = ride.hill.world().map_or((0., 1.), |w| w.mountain().heights);
        let mut env = Ambience {
            wind_speed: wind.length() as f32,
            murk,
            altitude: ((s.com.y - low) / (high - low).max(1.)) as f32,
            trees_nearby: 0.,
        };
        // The image stays oriented down the line even when the skier is
        // spinning. Torso yaw would take the entire stereo field with it.
        let look = view.direction;
        let yaw = look.x.atan2(look.z);
        let right = DVec3::new(-yaw.cos(), 0., yaw.sin());
        let mut passing = [0_f32; 2];
        // A gust is heard in the trees it goes through before and after it is felt.
        let (air, mut rustle) = (ride.air(), [0_f32; 2]);
        ride.hill.forest(s.com.x, s.com.z, EARSHOT, &mut |o| {
            if o.kind != ObstacleKind::Tree {
                return;
            }
            let off = o.position - s.com;
            let d = off.length();
            let near = (1. - d / EARSHOT).max(0.);
            let blows = ((air.at(o.position, s.time).length() - 3.) / 14.).clamp(0., 1.);
            let loud = 0.16 * near * near * blows * blows * (o.height / 9.).min(1.5);
            let side = off.dot(right) / d.max(1.);
            rustle[0] += (loud * (1. - 0.8 * side.max(0.))) as f32;
            rustle[1] += (loud * (1. + 0.8 * side.min(0.))) as f32;
        });
        ride.hill.obstacles(s.com.x, s.com.z, 18., &mut |o| {
            if o.is_whole() && o.kind == ObstacleKind::Tree {
                env.trees_nearby += 1. / 24.;
            }
            let (ear, near) = encounter(o, s.com, right);
            passing[ear] = passing[ear].max(near);
        });
        let mut state = Self::from_flow(s, env, yaw as f32, s.velocity - wind);
        state.listener.worn = view.shot.worn as f32;
        state.listener.passing = passing;
        state.listener.rustle = rustle;
        // Use the drawn supports even in replays, where the live simulation
        // can be on an entirely different part of the hill.
        if s.grind.on
            && let Some(rail) = ride
                .hill
                .rails()
                .iter()
                .find(|r| r.at(r.length()).p.distance_squared(s.grind.end) < 0.01)
        {
            let along = rail.nearest(s.grind.at, None);
            state.listener.support = rail.posts.iter().any(|(at, _)| (along - at).abs() < 0.36);
        }
        state
    }
}

/// A close pass should swell and recede over a few metres. Measure from
/// trunk or rock surface in 3D so flying above it doesn't sound like a hit.
fn encounter(o: &Obstacle, at: DVec3, right: DVec3) -> (usize, f32) {
    let mut off = o.position - at;
    if o.kind == ObstacleKind::Tree {
        off.y += (-off.y).clamp(0., o.height.max(0.));
    }
    let d = (off.length() - o.radius).max(0.);
    let side = off.dot(right);
    let close = (1. - d / 8.).max(0.);
    let beside = (side.abs() / off.length().max(0.1)).min(1.);
    (usize::from(side > 0.), (close * close * beside) as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_close_pass_uses_the_listeners_side_and_distance_to_the_surface() {
        let tree = Obstacle {
            kind: ObstacleKind::Tree,
            position: DVec3::new(10., 20., 30.),
            radius: 0.5,
            height: 9.,
            variant: 0,
        };
        let beside = tree.position + DVec3::Y * 5.;
        let pass = |offset| encounter(&tree, beside + offset, DVec3::X);

        let (ear, loud) = pass(DVec3::X);
        assert_eq!(ear, 0, "the tree is to the left of the listener");
        assert_eq!(pass(-DVec3::X), (1, loud));
        assert!(loud > 0. && loud <= 1.);
        let further = pass(DVec3::X * 5.).1;
        let oblique = pass(DVec3::new(3., 0., 4.)).1;
        assert!(loud > further && further > oblique && oblique > 0.);
        assert_eq!(pass(DVec3::Z).1, 0.);
        assert_eq!(pass(DVec3::X + 15. * DVec3::Y).1, 0.);

        // Twice as far from the centre, still half a metre from the surface.
        let rock = Obstacle {
            kind: ObstacleKind::Rock,
            position: beside - 2. * DVec3::X,
            radius: 1.5,
            height: 0.,
            variant: 0,
        };
        assert_eq!(encounter(&rock, beside, DVec3::X), (ear, loud));
    }

    #[test]
    fn travel_and_wind_are_relative_to_the_lens() {
        let mut s = Snapshot::default();
        for facing in [DVec3::X, DVec3::Z, -DVec3::X, -DVec3::Z] {
            let yaw = facing.x.atan2(facing.z) as f32;
            let right = facing.cross(DVec3::Y);
            s.velocity = facing * 20.;
            let wind =
                |from| SoundState::from_flow(&s, Ambience::default(), yaw, s.velocity + from);
            let head_on = wind(facing * 4.);
            assert!(head_on.wind_azimuth.abs() < 1e-5);
            assert_eq!(head_on.airspeed, 24.);
            assert_eq!(wind(-facing * 4.).airspeed, 16.);
            assert!(wind(right * 6.).wind_azimuth > 0.28);
            assert!(wind(-right * 6.).wind_azimuth < -0.28);
        }
    }
}
