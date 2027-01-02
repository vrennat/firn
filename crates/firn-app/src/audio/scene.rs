//! Project weather and nearby scenery onto the camera's stereo field once per frame.
use super::{Ambience, SoundState};
use crate::{camera::View, ride::Ride};
use firn_sim::{
    glam::DVec3,
    snapshot::Snapshot,
    snow::Sluff,
    terrain::{Obstacle, ObstacleKind},
};

/// How far away wind in a tree is heard, m.
const EARSHOT: f64 = 32.;

impl SoundState {
    /// A skier can be heard approaching from behind before entering the
    /// picture. Use the delayed pose on screen even when the camera hides
    /// a close body. The listener skis with the player and turns with the lens.
    pub(crate) fn hear_skiers<'a>(
        &mut self,
        own: &Snapshot,
        others: impl IntoIterator<Item = (f64, &'a Snapshot)>,
    ) {
        let mut glide = [0_f64; 2];
        let mut scrape = [0_f64; 2];
        let mut ahead = [0_f64; 2];
        let (sin, cos) = f64::from(self.head_yaw).sin_cos();
        let right = DVec3::new(-cos, 0., sin);
        let forward = DVec3::new(sin, 0., cos);
        for (presence, s) in others {
            if presence <= 0. || s.mode != firn_sim::snapshot::SkierMode::Skiing || s.grind.on {
                continue;
            }
            let off = s.com - own.com;
            let d = off.length();
            if d >= 19. {
                continue;
            }
            let pan = off.dot(right) / d.max(1.2);
            let bearing = off.dot(forward) / d.max(1.2);
            let approaching = off.dot(own.velocity - s.velocity) / d.max(1.);
            let speed = (s.velocity.length() / 22.).min(1.25);
            // Distance rolls off gradually at arm's length. A closing
            // skier cuts through more clearly than one pulling away.
            let reach = presence * (1. - d / 19.) / (1. + d * d / 30.).sqrt();
            let gain = reach * (1. + (approaching / 34.).clamp(-0.22, 0.28));
            for k in &s.skis {
                if !k.attached || k.load <= 0. {
                    continue;
                }
                let load = (k.load / 820.).min(1.);
                // The network also carries these quantities. No assumption
                // that a peer sends the uncompressed slip measurement.
                let skid = (s.velocity.dot(k.pose.left()).abs() / 4.).min(1.);
                let rough = skid * k.hardness + 0.16 * k.edge_angle.abs().min(1.);
                let energy = gain * gain * speed * load;
                for (i, side) in [-1., 1.].into_iter().enumerate() {
                    let at = energy * (1. + 0.93 * side * pan);
                    glide[i] += at;
                    ahead[i] += at * bearing;
                    scrape[i] += at * rough * rough;
                }
            }
        }
        let level = |power: f64| power.max(0.).sqrt().min(1.) as f32;
        self.listener.glide = glide.map(level);
        self.listener.scrape = scrape.map(level);
        self.listener.ahead = std::array::from_fn(|i| (ahead[i] / glide[i].max(1e-6)) as f32);
    }

    pub(crate) fn on_hill(
        s: &Snapshot,
        ride: &Ride,
        flow: Option<&Sluff>,
        view: View,
        murk: f32,
    ) -> Self {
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
        if let Some(world) = ride.hill.world() {
            state.listener.lifts(world, s.com, right, s.time);
        }
        if let Some(flow) = flow {
            state.listener.sluff = passing_snow(flow, s.com, right);
        }
        if state.airborne {
            state.listener.clearance = above_snow(s, &*ride.hill);
        } else if state.crashed {
            (state.listener.body_contact, state.listener.body_hardness) =
                body_slide(s, &*ride.hill);
        }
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

/// Estimate how much of the skier is rubbing the ground from the
/// recorded pose. The replay can be far from the live simulation.
fn body_slide(s: &Snapshot, hill: &dyn firn_sim::terrain::Terrain) -> (f32, f32) {
    let mut area = 0.;
    let mut largest = 0.;
    let mut at = s.com;
    let radii = firn_sim::crash::CrashTuning::default().radii;
    for (part, radius) in s.ragdoll.iter().zip(radii) {
        let p = part.p;
        let surface = hill.surface(p.x, p.z);
        let height = (p.y - surface.height) * surface.normal().y - radius;
        // Leave room for a rolling sleeve and for the ends of a limb.
        let touch = 1. - firn_sim::math::smoothstep(0., 0.12, height);
        let patch = radius * radius * touch;
        area += patch;
        if patch > largest {
            at = p;
            largest = patch;
        }
    }
    if largest == 0. {
        return (0., 0.);
    }
    let contact = (area / 0.045).min(1.).sqrt() as f32;
    (contact, hill.appearance(at.x, at.z).hardness)
}

/// A moving nose near either ear matters more than a heavy pile far
/// below us. Add the energy of the separate streams before taking a
/// level, so two that join don't suddenly become twice as loud.
fn passing_snow(flow: &Sluff, at: DVec3, right: DVec3) -> [f32; 2] {
    let mut power = [0.; 2];
    for nose in &flow.fingers {
        if nose.mass <= 0. {
            continue;
        }
        let off = nose.position - at;
        let d = off.length();
        if d >= 24. {
            continue;
        }
        let pan = (off.dot(right) / d.max(1.)).clamp(-1., 1.);
        let attenuation = (1. - d / 24.).powi(2) / (1. + d * d / 12.);
        let energy = nose.mass * nose.velocity.length_squared() / (16. * 6. * 6.);
        for (ear, side) in power.iter_mut().zip([-1., 1.]) {
            *ear += energy * attenuation * (1. + side * 0.90 * pan);
        }
    }
    power.map(|p| p.max(0.).sqrt().min(1.) as f32)
}

/// Height above the local slope, with a short lead while coming down.
/// A hop across a roller keeps its hiss. A long flight opens up, then
/// the rush returns just ahead of contact, including on a steep landing.
fn above_snow(s: &Snapshot, hill: &dyn firn_sim::terrain::Terrain) -> f32 {
    let foot = (s.skis[0].pose.p + s.skis[1].pose.p) * 0.5;
    let bed = hill.surface(foot.x, foot.z);
    let n = bed.normal();
    let clearance = (foot.y - bed.height) * n.y;
    let approaching = s.velocity.dot(n).clamp(-15., 0.);
    (clearance + 0.085 * approaching).max(0.) as f32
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
    fn a_falling_skier_only_scrapes_on_contact_with_the_ground() {
        use firn_sim::snow::SnowPreset;
        use firn_sim::test_hill::Plane;
        let mut s = Snapshot::default();
        let hill = Plane::preset(50., SnowPreset::ColdPowder);
        let r = firn_sim::crash::CrashTuning::default().radii;
        for part in &mut s.ragdoll {
            part.p.y = 2.;
        }
        // Released skis still touch ice far down the mountain.
        for ski in &mut s.skis {
            ski.attached = false;
            ski.hardness = 1.;
            ski.load = 340.;
        }
        assert_eq!(body_slide(&s, &hill).0, 0.);
        let cosine = 50_f64.to_radians().cos();
        s.ragdoll[6].p.y = r[6] / cosine;
        let hand = body_slide(&s, &hill).0;
        assert!(hand > 0. && hand < 0.4);
        for i in [0, 2] {
            s.ragdoll[i].p.y = r[i] / cosine;
        }
        let (full, soft) = body_slide(&s, &hill);
        assert!(full > 0.95);
        let hard = body_slide(&s, &Plane::preset(50., SnowPreset::FirmGroomed)).1;
        assert!(hard > soft);
    }

    #[test]
    fn a_slide_is_local_to_the_listener_and_follows_the_lens() {
        let levels = |distance: f64, speed: f64, split: bool, right: DVec3| {
            let mut slide = Sluff::default();
            let f = &mut slide.fingers[0];
            f.position = DVec3::X * distance;
            f.velocity = DVec3::Z * speed;
            f.mass = if split { 3. } else { 6. };
            if split {
                slide.fingers[1] = slide.fingers[0];
            }
            passing_snow(&slide, DVec3::ZERO, right)
        };
        let [l, r] = levels(3., 5., false, DVec3::X);
        assert!(r > l * 2. && l > 0.);
        assert_eq!([l, r], levels(3., 5., true, DVec3::X));
        assert_eq!([r, l], levels(3., 5., false, -DVec3::X));
        assert!(levels(3., 2., false, DVec3::X)[1] < r);
        assert!(levels(12., 5., false, DVec3::X)[1] < r / 3.);
        assert_eq!(levels(25., 7., false, DVec3::X), [0.; 2]);
        assert_eq!(levels(2., 0., false, DVec3::X), [0.; 2]);
    }

    #[test]
    fn the_rush_comes_back_on_approach_to_the_slope() {
        use firn_sim::{snow::SnowPreset, terrain::Terrain, test_hill::Plane};
        let hill = Plane::preset(38., SnowPreset::ColdPowder);
        let ground = hill.surface(0., 0.);
        let normal = ground.normal();
        let mut s = Snapshot::default();
        for ski in &mut s.skis {
            ski.pose.p = DVec3::Y * (ground.height + 1. / normal.y);
        }
        // Falling downhill parallel to the slope still leaves a metre of air.
        s.velocity = (-DVec3::Y).reject_from(normal) * 22.;
        assert!((above_snow(&s, &hill) - 1.).abs() < 1e-4);
        s.velocity -= normal * 8.;
        assert!(above_snow(&s, &hill) < 0.4);
        s.velocity -= normal * 9.;
        assert_eq!(above_snow(&s, &hill), 0.);
    }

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
