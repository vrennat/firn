//! Outfits are made beside the game, one at a time, by a tailor who can be sent away.
//! One who does not answer in time, or breaks down over an outfit, is replaced, and the
//! outfit is tried once more. After that it is given up and never holds up another.

use super::{Order, Shape};
use std::sync::mpsc::TryRecvError;

/// A thread, or a Web Worker in the browser.
pub(super) trait Tailor {
    type Made;
    /// Begins with `order` and forgets the one before.
    fn begin(&mut self, order: Order);
    /// What was ordered last. `Empty` until it is ready, `Disconnected` if it never will be.
    fn finished(&mut self) -> Result<Self::Made, TryRecvError>;
    /// Whether it is made and only on its way, which takes a page some frames.
    fn coming(&self) -> bool {
        false
    }
    /// Sends this one away, whatever keeps it busy. The next order goes to another.
    fn dismiss(&mut self);
}

/// Time for one outfit, s. It takes a tenth of a second, but in a browser the tailor may
/// have to load the game first.
const PATIENCE: f64 = 10.;

pub(super) struct Orders<T> {
    pub tailor: T,
    /// What is being made, until when it has time, and whether it is the second try.
    out: Option<(Order, f64, bool)>,
    given_up: Vec<Shape>,
}

impl<T: Tailor> Orders<T> {
    pub fn new(tailor: T) -> Self {
        Self {
            tailor,
            out: None,
            given_up: vec![],
        }
    }

    /// Whether this outfit failed twice.
    pub fn gave_up(&self, shape: Shape) -> bool {
        self.given_up.contains(&shape)
    }

    /// The outfit, once it is there. Call it in every frame that needs one. If the same
    /// outfit is being made for another distance, that comes first: it can be worn as well,
    /// and a camera that goes back and forth would begin again and again.
    pub fn ask(&mut self, order: Order, now: f64) -> Option<(Order, T::Made)> {
        let Some((order, until, again)) = self.out.filter(|(out, ..)| out.shape == order.shape)
        else {
            self.begin(order, now, false);
            return None;
        };
        let why = match self.tailor.finished() {
            Ok(mesh) => {
                self.out = None;
                return Some((order, mesh));
            }
            Err(TryRecvError::Empty) if now < until || self.tailor.coming() => return None,
            Err(TryRecvError::Empty) => "late",
            Err(TryRecvError::Disconnected) => "broken",
        };
        self.tailor.dismiss();
        if again {
            self.out = None;
            self.given_up.push(order.shape);
            let Order { shape, detail } = order;
            let (skis, code) = (shape.skis, shape.look().code());
            super::worker::note(&format!(
                "why={why} detail={detail:?} skis={skis:?} look={code}"
            ));
        } else {
            self.begin(order, now, true);
        }
        None
    }

    fn begin(&mut self, order: Order, now: f64, again: bool) {
        self.out = Some((order, now + PATIENCE, again));
        self.tailor.begin(order);
    }
}
