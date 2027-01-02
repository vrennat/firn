//! At most three extra physics threads for a mixed group. A pilot never
//! runs ahead of the player's clock. Keep just one frame in flight and
//! give the hill back before the main thread can change the weather.

use std::{
    sync::{Arc, mpsc},
    thread,
};

use super::{Hill, Neighbour, Piste, Skier, SkierSlot};

struct Step {
    skier: Box<Skier>,
    hill: Hill,
    through: u64,
    others: [Neighbour; 3],
    count: usize,
}

pub(super) struct Worker {
    send: mpsc::SyncSender<Step>,
    done: mpsc::Receiver<Box<Skier>>,
    running: bool,
    pub waited: std::time::Duration,
}

impl Worker {
    pub fn for_group(count: usize, piste: &Arc<Piste>) -> Vec<Self> {
        if cfg!(target_arch = "wasm32") || count < 2 {
            return vec![];
        }
        let cores = thread::available_parallelism().map_or(1, |n| n.get());
        (1..=cores.saturating_sub(1).min(count))
            .filter_map(|_| Self::start(Arc::clone(piste)))
            .collect()
    }

    fn start(piste: Arc<Piste>) -> Option<Self> {
        let (send, jobs) = mpsc::sync_channel::<Step>(1);
        let (return_to, done) = mpsc::sync_channel(1);
        // Dropping the group's senders ends these threads. If no thread
        // can be started the main thread skis this slot as usual.
        thread::Builder::new()
            .name("firn-skier".into())
            .stack_size(4 << 20)
            .spawn(move || {
                while let Ok(Step {
                    mut skier,
                    hill,
                    through,
                    others,
                    count,
                }) = jobs.recv()
                {
                    skier.ski(through, &piste, &hill, &others[..count], true);
                    drop(hill);
                    if return_to.send(skier).is_err() {
                        break;
                    }
                }
            })
            .ok()?;
        Some(Self {
            send,
            done,
            running: false,
            waited: Default::default(),
        })
    }

    pub fn begin(
        &mut self,
        slot: &mut SkierSlot,
        hill: &Hill,
        through: u64,
        others: [Neighbour; 3],
        count: usize,
    ) {
        let Some(skier) = slot.skier.take() else {
            return;
        };
        let job = Step {
            skier,
            hill: hill.clone(),
            through,
            others,
            count,
        };
        match self.send.send(job) {
            Ok(()) => self.running = true,
            Err(e) => slot.skier = Some(e.0.skier),
        }
    }

    pub fn finish(&mut self, slot: &mut SkierSlot) {
        if std::mem::take(&mut self.running) {
            let start = std::time::Instant::now();
            slot.skier = self.done.recv().ok();
            self.waited += start.elapsed();
            if slot.skier.is_none() {
                slot.partner.leave();
            }
        }
    }
}
