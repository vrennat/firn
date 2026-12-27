//! A single worker owns the closet and fills the graphics buffers. The drawing
//! thread leaves one order, replacing it whenever the player changes their mind.

use super::{Closet, Device, Gpu, Mesh, Order, Sewing};
use crate::character::cloth::hem::{self, Hem};
use std::sync::{Arc, Condvar, Mutex};

#[derive(Default)]
struct State {
    wanted: Option<Order>,
    ready: Option<(Mesh, Box<Option<Hem>>)>,
    closed: bool,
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
                    if work.step(&mut closet) {
                        let hem = Box::new(Hem::make(&order.shape.look()));
                        let mesh = Mesh::new(&device, &work.mesh);
                        let mut state = lock.lock().unwrap();
                        if state.wanted == Some(order) {
                            state.ready = Some((mesh, hem));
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
        let (mesh, hem) = state.ready.take()?;
        state.wanted = None;
        drop(state);
        hem::deliver(&wanted?.shape.look(), *hem);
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
    }
}
