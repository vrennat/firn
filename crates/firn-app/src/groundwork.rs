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
    /// Where the sun stood for `far` and `walls`.
    pub sun: Vec3,
    pub far: range::Far,
    pub walls: Vec<pipes::Woven>,
    /// Rings around places that the view will cut to.
    pub rings: Arc<Vec<clip::Sheet>>,
}

impl Groundwork {
    pub fn new(hill: &Hill, sun: Vec3, places: &[DVec2]) -> Self {
        Self {
            sun,
            far: range::Far::new(hill, sun),
            walls: pipes::woven(hill, sun),
            rings: Arc::new(clip::sheets(hill, places)),
        }
    }

    /// The same ground in another light.
    pub fn lit(&self, hill: &Hill, sun: Vec3) -> Self {
        Self {
            rings: self.rings.clone(),
            ..Self::new(hill, sun, &[])
        }
    }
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
