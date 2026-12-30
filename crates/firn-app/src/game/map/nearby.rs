//! Find standing room and a short runout on the local hill. A remote pose
//! supplies neither the height nor the direction or speed of the restart.
use firn_sim::{sim::Spawn, snow::SurfaceKind, terrain::Terrain};
use glam::{DVec2, DVec3, Vec3Swizzles};

pub(super) fn valid_target(hill: &dyn Terrain, at: DVec3) -> bool {
    at.is_finite()
        && hill.bounds().contains(at.x, at.z)
        && (-1.5..=12.).contains(&(at.y - hill.height(at.x, at.z)))
}

pub(super) fn search(hill: &dyn Terrain, at: DVec3, others: &[DVec3], time: f64) -> Option<Spawn> {
    if !valid_target(hill, at) {
        return None;
    }
    let ground = hill.surface(at.x, at.z);
    let up = DVec2::new(ground.dhdx, ground.dhdz).normalize_or(-DVec2::Y);
    // Stagger the starts across the slope so we don't point straight
    // into the other skier. Try both shoulders before moving farther up.
    for (rise, side) in [(6., 4.), (2., 6.), (9., 5.), (6., 9.), (0., 10.), (13., 6.)] {
        for across in [side, -side] {
            let p = at.xz() + up * rise + up.perp() * across;
            if let Some(start) = clear_start(hill, p, ground.height, others, time) {
                return Some(start);
            }
        }
    }
    None
}

fn clear_start(
    hill: &dyn Terrain,
    p: DVec2,
    target_height: f64,
    others: &[DVec3],
    time: f64,
) -> Option<Spawn> {
    let bounds = hill.bounds();
    let inside =
        |q: DVec2| bounds.contains(q.x - 3., q.y - 3.) && bounds.contains(q.x + 3., q.y + 3.);
    if !inside(p) {
        return None;
    }
    let snow = hill.surface(p.x, p.y);
    let fall = -DVec2::new(snow.dhdx, snow.dhdz);
    let pitch = fall.length();
    // Avoid flats, exposed pitches over 35 degrees and the far side of a ridge.
    if !(0.025..=0.70).contains(&pitch) || snow.height < target_height - 0.25 {
        return None;
    }
    let down = fall / pitch;
    let end = p + down * 6.;
    if !inside(end)
        || hill.rails().iter().any(|rail| {
            let (centre, reach) = rail.ball();
            centre.xz().distance(p.midpoint(end)) <= reach + 6.
        })
    {
        return None;
    }
    // Overlapping discs cover both skis, the tails and the first turn.
    for metres in [0., 2., 4., 6.] {
        let q = p + down * metres;
        if others.iter().any(|v| v.xz().distance(q) < 3.5) {
            return None;
        }
        let mut blocked = hill
            .shapes()
            .is_some_and(|shapes| shapes.list.iter().any(|wall| wall.covers(q.x, q.y, 2.5)));
        hill.obstacles(q.x, q.y, 2.5, &mut |_| blocked = true);
        hill.contacts(q.x, q.y, 2.5, time, &mut |_| blocked = true);
        if blocked {
            return None;
        }
    }
    // A smooth centre sample can still be the lip of a wall, jump or
    // gully. Check the ski bed and both sides of the exit against its plane.
    for metres in [-1., 0., 1., 2., 3., 4., 5., 6.] {
        for side in [0., -1., 1.] {
            let q = p + down * metres + down.perp() * side;
            let s = hill.surface(q.x, q.y);
            let grade = DVec2::new(s.dhdx, s.dhdz);
            let error = (s.height - (snow.height - metres * pitch)).abs();
            let cover = hill.appearance(q.x, q.y);
            if !s.height.is_finite()
                || !grade.is_finite()
                || grade.length() > 0.78
                || grade.dot(down) > 0.02
                || error > 0.16 + 0.025 * metres * metres
                || cover.depth < 0.04
                || cover.weight(SurfaceKind::Rock) > 0.2
            {
                return None;
            }
        }
    }
    Some(Spawn {
        x: p.x,
        z: p.y,
        heading: DVec3::new(down.x, 0., down.y),
        speed: 0.,
    })
}
