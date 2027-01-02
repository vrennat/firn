//! Find standing room and a short runout on the local hill. A remote pose
//! supplies neither the height nor the direction or speed of the restart.
use firn_sim::{sim::Spawn, snow::SurfaceKind, terrain::Terrain};
use glam::{DVec2, DVec3, Vec3Swizzles};

pub(super) fn valid_target(hill: &dyn Terrain, at: DVec3) -> bool {
    at.is_finite()
        && hill.bounds().contains(at.x, at.z)
        && (-1.5..=12.).contains(&(at.y - hill.height(at.x, at.z)))
}

pub(in crate::game) fn search(
    hill: &dyn Terrain,
    at: DVec3,
    others: &[DVec3],
    time: f64,
) -> Option<Spawn> {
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

#[test]
fn granite_keeps_starts_and_camera_arms_out() {
    use crate::camera::Camera;
    use firn_sim::test_hill::TestHill;
    use firn_world::scenery::Model;

    // The actual rocks may be on pitches that are too steep to start
    // on anyway. Place their avoidance volumes on a clear groomed lane.
    let clear = TestHill::with_obstacles(vec![]);
    let target = DVec3::new(20., clear.height(20., 100.) + 1., 100.);
    let first = search(&clear, target, &[target], 0.).unwrap();
    let p = DVec2::new(first.x, first.z);
    let y = clear.height(p.x, p.y);
    let start = |hill: &TestHill| clear_start(hill, p, y, &[], 0.);
    let camera = Camera::default();
    let arm = |hill: &TestHill| {
        let eye = DVec3::new(p.x, y + 1.5, p.y - 8.);
        camera.clear_arm(hill, eye, DVec3::Z * 12., false, 0.)
    };
    assert!(start(&clear).is_some());
    assert_eq!(arm(&clear), 1.);

    let world = firn_world::World::build(firn_world::home()).unwrap();
    for model in [Model::Crag, Model::Fin] {
        let mut rock = None;
        world.things(0., 0., 1e4, &mut |t| {
            if rock.is_none() && t.model == model {
                rock = Some(*t);
            }
        });
        let origin = rock.unwrap().position;
        let mut parts = vec![];
        world.obstacles(origin.x, origin.z, 0., &mut |o| {
            if o.has_blocks() {
                assert!(!o.is_whole());
                let mut part = *o;
                part.position += DVec3::new(p.x, y, p.y) - origin;
                parts.push(part);
            }
        });
        assert!(!parts.is_empty(), "missing avoidance volumes for {model:?}");
        let blocked = TestHill::with_obstacles(parts);
        assert!(start(&blocked).is_none(), "{model:?}");
        assert!(arm(&blocked) < 1., "{model:?}");
    }
}
