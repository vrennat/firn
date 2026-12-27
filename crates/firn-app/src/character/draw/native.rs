//! A single worker owns the closet and fills the graphics buffers. The drawing
//! thread leaves one order, replacing it whenever the player changes their mind.

use super::{Closet, Device, Mesh, Order, Sewing};
use crate::character::cloth::hem::{self, Hem};
use std::sync::{Arc, Condvar, Mutex};

#[derive(Default)]
struct State {
    wanted: Option<Order>,
    ready: Option<(Mesh, Box<Option<Hem>>)>,
    closed: bool,
}

pub(super) struct Worker(Arc<(Mutex<State>, Condvar)>);

impl Worker {
    pub fn new(device: Device) -> Self {
        hem::live();
        let shared = Arc::new((Mutex::new(State::default()), Condvar::new()));
        let worker = shared.clone();
        std::thread::spawn(move || {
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
        });
        Self(shared)
    }

    pub fn request(&self, wanted: Option<Order>) -> Option<Mesh> {
        let (lock, changed) = &*self.0;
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
        let (lock, changed) = &*self.0;
        let mut state = lock.lock().unwrap();
        state.closed = true;
        state.wanted = None;
        changed.notify_one();
    }
}
