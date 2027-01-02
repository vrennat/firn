//! One thread owns the closet and fills the graphics buffers. It looks for another order
//! between two pieces, so whoever changes their mind waits for the piece in hand at most.

use super::orders::{News, Tailor};
use super::{Closet, Gpu, Mesh, Order, Sewing, SkinMesh};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvError, Sender, TryRecvError, channel};

/// An order, and where to say that it is in hand, with nothing, and to bring what is made of it.
type Errand<M> = (Order, Sender<Option<M>>);
/// Nothing comes of it if the graphics card is gone.
type Upload<M> = dyn Fn(&SkinMesh) -> Option<M> + Send + Sync;

pub(super) struct Worker<M = Mesh> {
    upload: Arc<Upload<M>>,
    step: fn(&mut Sewing, &mut Closet) -> bool,
    line: Option<Sender<Errand<M>>>,
    made: Receiver<Option<M>>,
    /// Whether the thread has taken up the last order, or any at all.
    in_hand: bool,
    here: bool,
    /// Held by every thread that has not ended. One that is stuck in a piece never does.
    alive: Arc<()>,
}

/// Nobody can end a thread from outside. While so many have not ended, no more are begun.
const MOST: usize = 4;

impl Worker {
    pub fn new(g: &Gpu) -> Self {
        let device = g.device.clone();
        Self::with(move |mesh| Mesh::new(&device, mesh))
    }
}

impl<M: Send + 'static> Worker<M> {
    fn with(upload: impl Fn(&SkinMesh) -> Option<M> + Send + Sync + 'static) -> Self {
        Self {
            upload: Arc::new(upload),
            step: Sewing::step,
            line: None,
            made: channel().1,
            in_hand: false,
            here: false,
            alive: Arc::default(),
        }
    }

    fn hire(&self) -> Option<Sender<Errand<M>>> {
        if Arc::strong_count(&self.alive) > MOST {
            return None;
        }
        let (line, errands) = channel();
        let (upload, step, alive) = (self.upload.clone(), self.step, self.alive.clone());
        std::thread::Builder::new()
            .name("outfits".into())
            .spawn(move || {
                let _alive = alive;
                work(&errands, step, &*upload);
            })
            .ok()?;
        Some(line)
    }
}

pub(super) fn note(outfit: &str) {
    crate::logbook::no_outfit(outfit);
}

/// Goes on until nobody can send another order.
fn work<M>(
    errands: &Receiver<Errand<M>>,
    step: fn(&mut Sewing, &mut Closet) -> bool,
    upload: &Upload<M>,
) {
    let mut closet = Closet::default();
    let mut next = errands.recv();
    while let Ok((order, bring)) = next {
        // Nobody listens any more if the order was withdrawn just now. The same below.
        let _ = bring.send(None);
        let mut work = Sewing::new(order.shape, order.detail);
        next = loop {
            match errands.try_recv() {
                Err(TryRecvError::Empty) => {}
                other => break other.map_err(|_| RecvError),
            }
            if step(&mut work, &mut closet) {
                let Some(mesh) = upload(&work.mesh) else {
                    return;
                };
                let _ = bring.send(Some(mesh));
                break errands.recv();
            }
        };
    }
}

impl<M: Send + 'static> Tailor for Worker<M> {
    type Made = M;

    fn begin(&mut self, order: Order) {
        let (bring, made) = channel();
        (self.made, self.in_hand) = (made, false);
        if self.line.is_none() {
            (self.line, self.here) = (self.hire(), false);
        }
        // A thread that has ended drops `bring`, and `news` tells.
        if let Some(line) = &self.line {
            let _ = line.send((order, bring));
        }
    }

    fn news(&mut self) -> News<M> {
        if self.line.is_none() {
            return News::Nobody;
        }
        loop {
            return match self.made.try_recv() {
                Ok(Some(mesh)) => News::Made(mesh),
                Ok(None) => {
                    (self.in_hand, self.here) = (true, true);
                    continue;
                }
                Err(TryRecvError::Empty) if self.in_hand => News::InHand,
                Err(TryRecvError::Empty) if self.here => News::Later,
                Err(TryRecvError::Empty) => News::Expected,
                Err(TryRecvError::Disconnected) => News::Broken { this: self.in_hand },
            };
        }
    }

    fn dismiss(&mut self) {
        self.line = None;
    }

    /// Half of the threads are kept for outfits that have never held one.
    fn spare(&self) -> bool {
        let stuck = Arc::strong_count(&self.alive) - 1;
        stuck.saturating_sub(self.line.is_some().into()) < MOST / 2
    }
}

#[cfg(test)]
mod tests {
    use super::super::orders::Orders;
    use super::super::{Detail, Look, Shape, SkiPreset, Skiers, people};
    use super::*;
    use crate::{character::model::Model, render::Renderer};
    use glam::{DVec3, Mat4, Vec3};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
    use std::time::Duration;
    use wgpu::{Instance, TextureFormat};

    /// On these skis the first few heights put the thread to sleep, and the next break it.
    const FAULTY: SkiPreset = SkiPreset::Powder;
    const SLEEPS: usize = 3;
    const FAULTS: usize = 5;

    static TRIES: [AtomicUsize; FAULTS] = [const { AtomicUsize::new(0) }; FAULTS];
    static AWAKE: AtomicBool = AtomicBool::new(false);
    /// Breaks whatever comes next on other skis, once.
    static TRIPS: AtomicBool = AtomicBool::new(false);

    fn faulty(work: &mut Sewing, closet: &mut Closet) -> bool {
        let height = usize::from(work.shape.look().body.height);
        if work.shape.skis != FAULTY {
            assert!(!TRIPS.swap(false, SeqCst), "a piece failed");
        } else if height < FAULTS {
            TRIES[height].fetch_add(1, SeqCst);
            assert!(height < SLEEPS, "a piece that cannot be made");
            while !AWAKE.load(SeqCst) {
                std::thread::sleep(Duration::from_millis(1));
            }
            return true;
        }
        work.step(closet)
    }

    fn tall(height: usize) -> Look {
        let mut look = Look::default();
        look.body.height = height as u8;
        look
    }

    fn wait(mut done: impl FnMut() -> bool) {
        for _ in 0..10_000 {
            if done() {
                return;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("nothing after ten seconds");
    }

    /// An outfit that breaks or holds a thread is tried once more and then given up. Everybody
    /// else gets their clothes, and threads that never end do not become more and more.
    #[test]
    fn a_thread_that_sleeps_or_breaks_holds_up_nobody() {
        let mut worker = Worker::with(|mesh| Some(mesh.indices.len()));
        worker.step = faulty;
        let alive = Arc::downgrade(&worker.alive);
        let mut orders = Orders::new(worker);
        let mut now = 0.;
        let order = |height| Order {
            shape: Shape::new(&tall(height), FAULTY),
            detail: Detail::Far,
        };
        // The second and the third that hold a thread are not worth another.
        for (height, tries) in [(0, 2), (8, 0), (3, 2), (9, 0), (1, 1), (10, 0), (2, 1)] {
            let order = order(height);
            let tried = || TRIES.get(height).map_or(0, |n| n.load(SeqCst));
            let mut seen = 0;
            wait(|| {
                if height < SLEEPS && tried() > seen {
                    seen = tried();
                    orders.ask(order, false, now);
                    now += 11.;
                }
                let made = orders.ask(order, false, now);
                assert!(made.is_none() || height >= FAULTS);
                made.is_some() || orders.possible(order, now).is_none()
            });
            assert_eq!(orders.possible(order, now).is_none(), height < FAULTS);
            assert_eq!(tried(), tries, "{height}");
            assert!(alive.strong_count() <= 1 + MOST);
        }
        // Now none is left. A good one waits until they wake up at last.
        let last = order(11);
        for _ in 0..100 {
            assert!(orders.ask(last, false, now).is_none());
            now += 1.;
        }
        assert_eq!(alive.strong_count(), 1 + MOST);
        assert_eq!(orders.possible(last, now), Some(last));
        AWAKE.store(true, SeqCst);
        wait(|| {
            now += 0.1;
            orders
                .ask(last, false, now)
                .is_some_and(|(made, _)| made == last)
        });
        wait(|| alive.strong_count() == 2);
        assert!(orders.possible(order(0), now).is_some());
    }

    /// Neither a camera that goes back and forth between two distances nor the first one of
    /// a run throws away what is nearly there.
    #[test]
    fn another_distance_waits_for_what_is_being_made() {
        let mut orders = Orders::new(Worker::with(|mesh| Some(mesh.indices.len())));
        let shape = Shape::new(&tall(8), FAULTY);
        let at = |detail| Order { shape, detail };
        orders.ask(at(Detail::Near), false, 0.);
        let mut away = false;
        wait(|| {
            away = !away;
            let detail = if away { Detail::Far } else { Detail::Close };
            let made = orders.ask(at(detail), false, 0.);
            assert!(made.is_none_or(|(order, _)| order == at(Detail::Near)));
            made.is_some()
        });
    }

    fn live(first: &Look, skis: SkiPreset) -> (Gpu, Skiers) {
        let g = pollster::block_on(Gpu::new(&Instance::default(), None));
        let mut skiers = Renderer::new(&g, TextureFormat::Rgba8UnormSrgb).skiers;
        skiers.start(&g, first, skis);
        let mut worker = Worker::new(&g);
        worker.step = faulty;
        skiers.orders = Some(Orders::new(worker));
        (g, skiers)
    }

    #[test]
    #[ignore = "requires a WebGPU adapter"]
    fn live_outfits() {
        let skis = SkiPreset::AllMountain;
        let (g, mut skiers) = live(&Look::default(), skis);
        let mut models = [(); 3].map(|_| Model::new(skis));
        let mut rng = firn_sim::math::Pcg32::new(7, 13);
        let mut closet = Closet::default();
        let mut before = [None; 3];
        let eye = DVec3::Z * 5.;
        for (round, n) in [3, 1, 2, 3, 2, 3, 1, 3].into_iter().enumerate() {
            TRIPS.store(round == 5, SeqCst);
            let mut wants = [Look::default(); 3];
            before[n..].fill(None);
            let mut frame = 0;
            wait(|| {
                if frame < 3 {
                    wants = wants.map(|_| Look::random(rng.next_u32().into()));
                }
                frame += 1;
                let shown = std::array::from_fn::<_, 3, _>(|i| {
                    models[i].show(skiers.fitting(i), &wants[i], 0.016, DVec3::ZERO, 0.)
                });
                skiers.place(
                    &g,
                    eye,
                    Mat4::IDENTITY,
                    Vec3::Y,
                    crate::character::draw::LINES,
                    &shown[..n],
                );
                for (i, place) in skiers.places[..n].iter().enumerate() {
                    let Some((shape, worn)) = place.made else {
                        assert_eq!(before[i], None);
                        continue;
                    };
                    assert_eq!(shape, shown[i].posed);
                    if before[i] != Some(worn) {
                        assert_eq!(worn, wants[i]);
                        assert_eq!(place.table, people::table(&worn, skis));
                        let whole = people::build(&worn, skis, place.detail, &mut closet);
                        let mesh = place.meshes[place.detail as usize].as_ref().unwrap();
                        assert_eq!(mesh.count as usize, whole.indices.len());
                        before[i] = Some(worn);
                    }
                }
                frame > 2 && before[..n] == wants.map(Some)[..n]
            });
        }
    }

    /// An outfit that cannot be made leaves the old one on, or the one of a new player. The
    /// same without a graphics card, though nothing can be drawn then.
    #[test]
    #[ignore = "requires a WebGPU adapter"]
    fn there_is_always_a_skier() {
        let broken = tall(4);
        let (g, mut skiers) = live(&broken, FAULTY);
        g.device.on_uncaptured_error(Arc::new(|_| {}));
        let mut model = Model::new(FAULTY);
        let mut dressed = false;
        let mut play = |look: &Look, away: f64, done: &dyn Fn(&Skiers) -> bool| {
            wait(|| {
                let shown = model.show(skiers.fitting(0), look, 0.016, DVec3::ZERO, 0.);
                skiers.place(
                    &g,
                    DVec3::Z * away,
                    Mat4::IDENTITY,
                    Vec3::Y,
                    crate::character::draw::LINES,
                    [&shown],
                );
                let place = &skiers.places[0];
                let there = place.seen && place.meshes[place.detail as usize].is_some();
                assert!(there || !dressed);
                dressed |= there;
                there && done(&skiers)
            });
            (skiers.worn(), skiers.gave_up())
        };
        let plain = Some(Look::default());
        assert_eq!(play(&broken, 5., &|_| true), (plain, true));
        // What stays on has all its levels all the same.
        let close = |s: &Skiers| s.places[0].detail == Detail::Close;
        assert_eq!(play(&broken, 0.5, &close), (plain, true));
        let good = tall(9);
        let worn = |s: &Skiers| s.worn() == Some(good);
        assert_eq!(play(&good, 5., &worn), (Some(good), false));
        assert_eq!(play(&broken, 5., &Skiers::gave_up), (Some(good), true));
        assert_eq!(play(&broken, 0.5, &close), (Some(good), true));
        g.device.destroy();
        assert_eq!(play(&tall(10), 5., &Skiers::gave_up), (Some(good), true));
    }
}
