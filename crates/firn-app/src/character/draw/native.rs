//! A single worker owns the closet and fills the graphics buffers. The drawing
//! thread leaves one order, replacing it whenever the player changes their mind.

use super::{Closet, Device, Gpu, Mesh, Order, Sewing};
use std::sync::{Arc, Condvar, Mutex};

#[derive(Default)]
struct State {
    wanted: Option<Order>,
    ready: Option<Mesh>,
    closed: bool,
    #[cfg(test)]
    fail: bool,
}

#[derive(Default)]
pub(super) struct Worker {
    shared: Option<Arc<(Mutex<State>, Condvar)>>,
    thread: Option<std::thread::JoinHandle<()>>,
    stills: Closet,
}

impl Worker {
    pub fn start(&mut self, device: Device) {
        if self.shared.is_some() {
            return;
        }
        let shared = Arc::new((Mutex::new(State::default()), Condvar::new()));
        let worker = shared.clone();
        self.thread = Some(std::thread::spawn(move || {
            let (lock, changed) = &*worker;
            let mut closet = Closet::default();
            loop {
                let order = {
                    let state = changed
                        .wait_while(lock.lock().unwrap(), |s| {
                            !s.closed && (s.wanted.is_none() || s.ready.is_some())
                        })
                        .unwrap();
                    if state.closed {
                        return;
                    }
                    state.wanted.unwrap()
                };
                let mut work = Sewing::new(order.shape, order.detail);
                while lock.lock().unwrap().wanted == Some(order) {
                    #[cfg(test)]
                    if lock.lock().unwrap().fail {
                        panic!("a piece failed");
                    }
                    if work.step(&mut closet) {
                        let mesh = Mesh::new(&device, &work.mesh);
                        let mut state = lock.lock().unwrap();
                        if state.wanted == Some(order) {
                            state.ready = Some(mesh);
                        }
                        break;
                    }
                }
            }
        }));
        self.shared = Some(shared);
    }

    pub fn request(&mut self, g: &Gpu, wanted: Option<Order>) -> Option<Mesh> {
        if self.thread.as_ref().is_some_and(|t| t.is_finished()) {
            let _ = self.thread.take().unwrap().join();
            self.shared = None;
            log::warn!("Skier worker stopped. Finishing outfits here.");
        }
        let Some((lock, changed)) = self.shared.as_deref() else {
            let order = wanted?;
            let mesh = Sewing::new(order.shape, order.detail).finish(&mut self.stills);
            return Some(Mesh::new(&g.device, &mesh));
        };
        let mut state = lock.lock().unwrap();
        if state.wanted != wanted {
            state.wanted = wanted;
            let old = state.ready.take();
            drop(state);
            changed.notify_one();
            drop(old);
            return None;
        }
        let mesh = state.ready.take()?;
        state.wanted = None;
        Some(mesh)
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let Some((lock, changed)) = self.shared.as_deref() else {
            return;
        };
        let mut state = lock.lock().unwrap();
        state.closed = true;
        state.wanted = None;
        changed.notify_one();
        drop(state);
        // Leave the worker to finish the piece in hand without delaying exit.
        drop(self.thread.take());
    }
}

#[test]
#[ignore = "requires a WebGPU adapter"]
fn live_outfits() {
    use super::{Look, people};
    use crate::{character::model::Model, render::Renderer};
    use glam::{DVec3, Mat4, Vec3};
    use std::time::{Duration, Instant};
    use wgpu::{Instance, TextureFormat};

    let g = pollster::block_on(Gpu::new(&Instance::default(), None));
    let mut skiers = Renderer::new(&g, TextureFormat::Rgba8UnormSrgb).skiers;
    let skis = firn_sim::ski::SkiPreset::AllMountain;
    let mut models = [(); 3].map(|_| Model::new(skis));
    let mut rng = firn_sim::math::Pcg32::new(7, 13);
    let mut closet = Closet::default();
    skiers.start(&g, &Look::default(), skis);
    let mut before = [None; 3];
    let eye = DVec3::Z * 5.;
    for (round, n) in [3, 1, 2, 3, 2, 3, 1, 3].into_iter().enumerate() {
        if round == 5 {
            let shared = skiers.worker.shared.as_ref().unwrap();
            shared.0.lock().unwrap().fail = true;
        }
        let mut wants = [Look::default(); 3];
        before[n..].fill(None);
        let start = Instant::now();
        for frame in 0.. {
            assert!(start.elapsed() < Duration::from_secs(10));
            if frame < 3 {
                wants = wants.map(|_| Look::random(rng.next_u32().into()));
            }
            let shown = std::array::from_fn::<_, 3, _>(|i| {
                models[i].show(skiers.fitting(i), &wants[i], 0.016, DVec3::ZERO, 0.)
            });
            skiers.place(&g, eye, Mat4::IDENTITY, Vec3::Y, &shown[..n]);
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
            if frame >= 2 && before[..n] == wants.map(Some)[..n] {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    assert!(skiers.worker.thread.is_none());
}
