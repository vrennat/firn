//! Falls against the walls of the slab on The Perch.
use super::*;
use crate::scenery::{Model, Thing};
use firn_sim::{
    crash::{CrashStart, Ragdoll},
    glam::DVec3,
    sim::{Sim, Spawn, TICK},
    snapshot::SimEvent,
    snow::{SnowTiles, Spray},
};

fn slab(w: &World) -> Thing {
    let mut slab = None;
    w.things(2691., 1724., 2., &mut |t| {
        if t.model == Model::PerchRock {
            slab = Some(*t);
        }
    });
    slab.expect("the slab on The Perch")
}

/// How deep a point is in the rock, m.
fn inside(w: &World, p: DVec3) -> f64 {
    let mut near = (1., 0.);
    w.rock_faces(p, 1., &mut |face| {
        let on = firn_sim::math::closest_on_face([p; 2], face);
        let out = (face[1] - face[0]).cross(face[2] - face[0]).normalize();
        let d = p - on;
        if d.length() < near.0 {
            near = (d.length(), -d.dot(out));
        }
    });
    near.1
}

fn fallen(w: &World, at: DVec3, heading: DVec3, speed: f64) -> Ragdoll {
    let (x, z) = (at.x, at.z);
    let spawn = Spawn {
        x,
        z,
        heading,
        speed,
    };
    let s = Sim::new(w, spawn, Default::default()).skier;
    Ragdoll::from_skier(&CrashStart {
        upper: s.upper,
        pelvis: s.pelvis,
        feet: s.feet,
        attached: [true; 2],
        seed: 7,
    })
}

#[test]
fn a_fall_stops_at_the_walls_of_the_slab() {
    let w = snow();
    let slab = slab(w);
    for (side, along, speed) in [-1., 1.]
        .into_iter()
        .flat_map(|side| [-1.1, -0.84, -0.5, 0.].map(|along| (side, along)))
        .flat_map(|(side, along)| [6., 14., 24.].map(|speed| (side, along, speed)))
    {
        let at = slab.point(DVec3::new(along, 0., side * 0.62));
        let wall = slab.point(DVec3::new(along, 0., 0.));
        let heading = (wall - at).with_y(0.).normalize();
        let mut fall = fallen(w, at, heading, speed);
        let (mut tiles, mut spray) = (SnowTiles::default(), Spray::default());
        let (mut hit, mut deepest, mut up, mut across) = (false, 0_f64, 0_f64, f64::MIN);
        for _ in 0..(3. / TICK) as usize {
            fall.step(w, &mut tiles, &mut spray, TICK, |e| {
                hit |= matches!(e, SimEvent::ObstacleHit { rock: true, .. });
            });
            for b in fall.bodies() {
                deepest = deepest.max(inside(w, b.com()));
            }
            let trunk = &fall.bodies()[2];
            up = up.max(trunk.velocity.y);
            across = across.max((trunk.com() - at).dot(heading));
        }
        let name = format!("side {side}, {along} along, {speed} m/s");
        assert!(deepest < 0.15, "{name}: {deepest:.2} m inside the rock");
        assert!(across < 4., "{name}: {across:.1} m on, through the slab");
        assert!(up < 1.5, "{name}: thrown up at {up:.1} m/s");
        assert!(hit || speed < 10., "{name}: no blow");
    }
}

#[test]
fn nobody_gets_up_inside_the_slab() {
    let w = snow();
    let slab = slab(w);
    for side in [-1., 1.] {
        for along in [-1.1, -0.84, -0.5, 0.] {
            for off in [0.37, 0.40, 0.45] {
                let at = slab.point(DVec3::new(along, 0., side * off));
                let wall = slab.point(DVec3::new(along, 0., 0.));
                let heading = (wall - at).with_y(0.).normalize();
                let fall = fallen(w, at, heading, 0.);
                let spot = fall.place(w, 0.).unwrap();
                let feet = DVec3::new(spot.x, w.height(spot.x, spot.z), spot.z);
                let mut room = 1_f64;
                for up in [0.22, 0.88, 1.54] {
                    let p = feet + DVec3::Y * up;
                    w.rock_faces(p, 1., &mut |face| {
                        room = room.min(firn_sim::math::closest_on_face([p; 2], face).distance(p));
                    });
                }
                assert!(
                    room > 0.5,
                    "{side}, {along}, {off}: {room:.2} m from the wall"
                );
            }
        }
    }
}
