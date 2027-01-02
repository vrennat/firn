//! What stands around the ridge. The seed of the hill picks one kind of each
//! part, then varies it a little, so two rides seldom look alike. Everything
//! here is drawn at infinity or beyond the banks, clear of gates and rails.
use firn_sim::math::Pcg32;
use glam::{Vec3, Vec4};

// Height to the left and right, width of the gap, spacing of the peaks,
// and how flat their tops are.
const WALLS: [[f64; 5]; 6] = [
    // Alps, needles, open plateau.
    [1.0, 1.0, 1.0, 1.0, 0.],
    [1.75, 1.55, 0.75, 1.9, 0.],
    [0.42, 0.46, 1.5, 0.75, 0.2],
    // One great wall, on either side.
    [2.05, 0.36, 0.9, 0.7, 0.25],
    [0.36, 2.05, 0.9, 0.7, 0.25],
    // Table mountains.
    [1.25, 1.15, 0.85, 0.62, 1.],
];

// Size, share on the left and right, and how much they stand in groups.
const CRYSTALS: [[f64; 4]; 5] = [
    [1.0, 1.0, 1.0, 0.],
    [1.7, 0.9, 0.9, 0.9],
    [0.55, 1.2, 1.2, 0.2],
    [1.5, 1.2, 0.12, 0.3],
    [1.5, 0.12, 1.2, 0.3],
];

// Cobalt, violet, sea green, rose and amber. These tint the sky, the walls
// and, less, the snow. The song still sets its own colours on top.
const MOODS: [Vec3; 5] = [
    Vec3::new(1.0, 1.0, 1.0),
    Vec3::new(2.3, 0.72, 1.12),
    Vec3::new(0.55, 1.42, 0.80),
    Vec3::new(3.1, 0.86, 0.66),
    Vec3::new(2.0, 1.25, 0.72),
];

/// Shifts the pattern of peaks, ice and light, from 0 to 1.
pub(super) fn grain(seed: u32) -> f32 {
    Pcg32::new(seed.into(), 19).unit() as f32
}

pub(super) fn scene(seed: u32) -> [Vec4; 4] {
    let part = |n: u64| Pcg32::new(seed.into(), 20 + n);
    fn pick<T: Copy>(rng: &mut Pcg32, from: &[T]) -> T {
        from[(rng.unit() * from.len() as f64) as usize]
    }
    let mut rng = part(0);
    let [left, right, gap, peaks, flat] = pick(&mut rng, &WALLS);
    let mut near = |v: f64| (v * rng.range(0.88, 1.12)) as f32;
    let walls = Vec4::new(near(left), near(right), near(gap), near(peaks));
    let mut rng = part(1);
    let [size, port, starboard, groups] = pick(&mut rng, &CRYSTALS).map(|v| v as f32);
    let mut rng = part(2);
    // Low over the gap, or high to one side.
    let across = rng.range(-0.62, 0.62);
    let height = rng.range(0.09, 0.15) + 0.06 * across.abs();
    let radius = pick(&mut rng, &[0.022, 0.038, 0.066]);
    [
        walls,
        Vec4::new(size, port, starboard, groups),
        Vec4::new(across as f32, height as f32, radius, flat as f32),
        pick(&mut part(3), &MOODS).extend(0.),
    ]
}

#[test]
fn neighbouring_seeds_rarely_share_a_scene() {
    assert_eq!(scene(9), scene(9));
    let look = |seed| {
        let [w, c, m, mood] = scene(seed);
        // Kinds that a player tells apart at a glance.
        [
            (w.x > 1.4) as u8 * 2 + (w.y > 1.4) as u8,
            (c.x * 10.) as u8,
            (m.x > 0.) as u8,
            (mood.x * 10.) as u8,
        ]
    };
    let mut alike = 0;
    for a in 0..80 {
        for b in 0..a {
            alike += usize::from(look(a) == look(b));
        }
    }
    assert!(alike < 80 * 79 / 2 / 25, "{alike} pairs look the same");
}
