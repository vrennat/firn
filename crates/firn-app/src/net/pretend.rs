//! A network inside one program, for tests and pictures: as slow and uneven as
//! wanted, and by a clock that is set by hand.

use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    rc::Rc,
};

use super::{Event, Link, wire::LONGEST};

/// How long a message takes that is sent at some time, s. For ever if it is lost.
pub type Delay = Rc<dyn Fn(f64) -> f64>;

#[derive(Default)]
struct Pipe {
    under_way: VecDeque<(f64, Event)>,
    last: f64,
}

/// One end of it. Like a real connection it keeps the order, so what is late holds
/// up all that follows.
pub struct Pretend {
    clock: Rc<Cell<f64>>,
    out: Rc<RefCell<Pipe>>,
    back: Rc<RefCell<Pipe>>,
    delay: Delay,
    sent: u64,
    /// How often this side hung up.
    pub hung_up: Rc<Cell<u32>>,
}

/// Both ends, already connected.
pub fn pair(clock: &Rc<Cell<f64>>, delay: &Delay) -> [Pretend; 2] {
    let pipes: [Rc<RefCell<Pipe>>; 2] = Default::default();
    for pipe in &pipes {
        let opened = (0., Event::Opened);
        pipe.borrow_mut().under_way.push_back(opened);
    }
    [0, 1].map(|i| Pretend {
        clock: clock.clone(),
        out: pipes[i].clone(),
        back: pipes[1 - i].clone(),
        delay: delay.clone(),
        sent: 0,
        hung_up: Default::default(),
    })
}

impl Pretend {
    /// Lets `event` happen at the other end.
    #[cfg(test)]
    pub fn happen(&self, event: Event) {
        let mut out = self.out.borrow_mut();
        let at = out.last;
        out.under_way.push_back((at, event));
    }
}

impl Link for Pretend {
    fn send(&mut self, message: Vec<u8>) {
        assert!(message.len() <= LONGEST);
        self.sent += message.len() as u64 + 2;
        let now = self.clock.get();
        let takes = (self.delay)(now);
        if takes.is_infinite() {
            return;
        }
        let mut out = self.out.borrow_mut();
        out.last = out.last.max(now + takes);
        let at = out.last;
        out.under_way.push_back((at, Event::Message(message)));
    }

    fn next(&mut self) -> Option<Event> {
        let mut back = self.back.borrow_mut();
        let due = back.under_way.front()?.0 <= self.clock.get();
        due.then(|| back.under_way.pop_front())?.map(|(_, e)| e)
    }

    fn hang_up(&mut self) {
        self.hung_up.set(self.hung_up.get() + 1);
    }

    fn sent(&self) -> u64 {
        self.sent
    }
}
