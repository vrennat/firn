//! What has to be worked out about a hill before it can be drawn: the far ground, the
//! curved walls and the ground around the places a run starts from. That is seconds of
//! work for one core, so all of them share it, and a mountain brings it along when it
//! has loaded.
use crate::{clip, pipes, range, ride::Hill, shell::now};
use glam::{DVec2, Vec3};
use std::{
    ops::Range,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

pub struct Groundwork {
    /// Where the sun stands for `far` and `walls`.
    pub sun: Vec3,
    pub far: range::Far,
    pub walls: Vec<pipes::Woven>,
    /// Rings around places that the view will cut to.
    pub rings: Arc<Vec<clip::Sheet>>,
}

impl Groundwork {
    pub fn new(hill: &Hill, sun: Vec3, places: &[DVec2]) -> Self {
        let mut new = Self {
            sun,
            far: range::Far::new(hill),
            walls: pipes::woven(hill),
            rings: Arc::new(clip::sheets(hill, places)),
        };
        new.light(hill, Light::new(sun), f64::INFINITY);
        new
    }

    /// All that goes to the chip and depends on the sun.
    #[cfg(test)]
    fn bytes(&self) -> Vec<u8> {
        let walls = self.walls.iter().flat_map(|w| w.bytes());
        self.far.bytes().chain(walls).copied().collect()
    }

    /// Goes on with another `light` until `late`, and changes over once all of it is there.
    /// Gives back what is not done.
    pub fn light(&mut self, hill: &Hill, mut light: Light, late: f64) -> Option<Light> {
        light.slices += 1;
        if !light.go_on(self, hill, late) {
            return Some(light);
        }
        #[cfg(not(target_arch = "wasm32"))]
        if late.is_finite() {
            crate::logbook::relit((now() - light.began) * 1e3, light.slices);
        }
        self.sun = light.sun;
        self.far.light(light.far, light.map);
        let mut parts = light.walls.into_iter();
        for wall in &mut self.walls {
            wall.light(parts.by_ref().take(wall.parts()));
        }
        None
    }
}

/// All that changes on a hill when the sun moves, as far as it is worked out: rows of the
/// far ground and of the map of the mountain, and parts of all the walls.
pub struct Light {
    pub sun: Vec3,
    far: Vec<Vec<f32>>,
    map: Vec<Vec<u8>>,
    walls: Vec<Vec<f32>>,
    /// For the log, which a browser does not have.
    #[cfg(not(target_arch = "wasm32"))]
    began: f64,
    slices: u32,
}

impl Light {
    pub fn new(sun: Vec3) -> Self {
        Self {
            sun,
            far: vec![],
            map: vec![],
            walls: vec![],
            #[cfg(not(target_arch = "wasm32"))]
            began: now(),
            slices: 0,
        }
    }

    /// Returns whether all of it is done.
    fn go_on(&mut self, ground: &Groundwork, hill: &Hill, late: f64) -> bool {
        let (sun, far) = (self.sun, &ground.far);
        let walls: Vec<_> = (ground.walls.iter())
            .flat_map(|w| (0..w.parts()).map(move |k| (w, k)))
            .collect();
        more(&mut self.far, far.rows(), late, |j| far.horizon(sun, j))
            && more(&mut self.map, far.map_rows(), late, |j| {
                far.shade(hill, sun, j)
            })
            && more(&mut self.walls, walls.len(), late, |k| {
                let (wall, part) = walls[k];
                wall.clear(hill, sun, part)
            })
    }
}

/// Goes on with a list of `of` parts until `late`. Returns whether they are all there.
fn more<T: Send>(parts: &mut Vec<T>, of: usize, late: f64, f: impl Fn(usize) -> T + Sync) -> bool {
    let next = until(late, parts.len()..of, f);
    parts.extend(next);
    parts.len() == of
}

/// More would only wait for the slow cores of a laptop.
const MOST: usize = 8;

/// `f` of all numbers in `range`, in order, shared between the cores.
pub fn each<T: Send>(range: Range<usize>, f: impl Fn(usize) -> T + Sync) -> Vec<T> {
    until(f64::INFINITY, range, f)
}

/// The same, but begins none once [`now`] has reached `late`: a part from the front. The
/// first is always done, or a busy machine would never get on.
pub fn until<T: Send>(late: f64, range: Range<usize>, f: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let next = AtomicUsize::new(range.start);
    let work = || {
        let mut own = vec![];
        while now() < late || next.load(Ordering::Relaxed) == range.start {
            let i = next.fetch_add(1, Ordering::Relaxed);
            if i >= range.end {
                break;
            }
            own.push((i, f(i)));
        }
        own
    };
    // A browser has one.
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    let mut all = std::thread::scope(|threads| {
        let others = 1..cores.min(MOST).min(range.len());
        let others: Vec<_> = others.map(|_| threads.spawn(work)).collect();
        let mut all = work();
        for other in others {
            all.extend(other.join().expect("a part of the ground"));
        }
        all
    });
    all.sort_unstable_by_key(|part| part.0);
    all.into_iter().map(|part| part.1).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_hour_in_slices_is_the_one_made_at_once() {
        // It has walls.
        let world = firn_world::World::build(firn_world::mountain("halfmoon").unwrap()).unwrap();
        let hill = Hill::Mountain(Box::new(world));
        let [morning, evening] =
            [Vec3::new(0.7, 0.4, 0.6), Vec3::new(-0.92, 0.14, 0.36)].map(Vec3::normalize);
        let whole = Groundwork::new(&hill, evening, &[]);
        let mut ground = Groundwork::new(&hill, morning, &[]);
        let before = ground.bytes();
        assert_ne!(before, whole.bytes());
        assert!(!ground.walls.is_empty());
        // Even a slice that is late from the start gets on, and nothing changes until the last.
        let mut left = Some(Light::new(evening));
        let mut slices = 0;
        while let Some(light) = left {
            assert!(ground.sun == morning && (slices % 20 != 0 || ground.bytes() == before));
            let late = if slices < 3 { 0. } else { 0.005 };
            left = ground.light(&hill, light, now() + late);
            slices += 1;
        }
        assert!(slices > 3);
        assert_eq!(ground.sun, evening);
        assert_eq!(ground.bytes(), whole.bytes());
    }
}
