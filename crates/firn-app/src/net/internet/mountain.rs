//! One public call carries every skier, including when this one arrived first.
//! Only the relay may assign seats. Leave notices travel in the same ordered
//! queue as poses and can't be dropped or overtaken by a new occupant.
use super::*;
use crate::net::CAPACITY;

const JOIN: &str = "Couldn’t reach the mountain. Try again.";
const FULL: &str = "Mountain full. All 16 spots are taken.";
const ENDED: &str = "Offline. Disconnect to join the mountain again.";

// A suspended window still has to learn about every departure. Once the
// game queue is busy we stop admitting new greetings, so only one leave
// per announced seat plus the final error and initial Seat can follow.
const GAME_LIMIT: usize = PUBLIC_WINDOW - (CAPACITY - 1) - 2;

// Each sender can release 256 queued messages at once. The relay also
// permits a window already in transit. Budget their combined arrival
// without increasing the number of packets retained for rendering.
const RECEIVE_BURST: usize = (CAPACITY - 1) * 256 + PUBLIC_WINDOW;

struct Mountain<'a> {
    pending: &'a AtomicUsize,
    announced: [bool; CAPACITY],
    seat: Option<u8>,
    deadline: Instant,
    last: Instant,
    credit: f64,
    // If rendering was suspended, discard a seat's frames until we see
    // the next greeting. One player's backlog never re-labels another.
    waiting: [bool; CAPACITY],
}

impl<'a> Mountain<'a> {
    fn new(now: Instant, state: &'a State) -> Self {
        Self {
            pending: &state.public_pending,
            announced: [false; CAPACITY],
            seat: None,
            deadline: now + Duration::from_secs(15),
            last: now,
            credit: RECEIVE_BURST as f64,
            waiting: [true; CAPACITY],
        }
    }

    fn failure(&self) -> &'static str {
        if self.seat.is_some() { ENDED } else { JOIN }
    }

    fn accept(
        &mut self,
        packet: Packet,
        now: Instant,
        notify: &SyncSender<Notice>,
    ) -> Result<bool, &'static str> {
        if now >= self.deadline {
            return Err(self.failure());
        }
        let Some(me) = self.seat else {
            let Packet::Text(line) = packet else {
                return Err(JOIN);
            };
            if line == "FULL" {
                return Err(FULL);
            }
            let raw = line.strip_prefix("MOUNTAIN ").ok_or(JOIN)?;
            let seat = raw.parse::<u8>().map_err(|_| JOIN)?;
            if raw != seat.to_string() || !(1..=CAPACITY as u8).contains(&seat) {
                return Err(JOIN);
            }
            notify.try_send(Notice::Seat(seat)).map_err(|_| JOIN)?;
            self.seat = Some(seat);
            self.deadline = now + Duration::from_secs(13);
            return Ok(false);
        };
        // About 600/s normally, at most 15 × 64/s plus lifecycle traffic
        // after the initial burst. Bound decoding separately from storage.
        self.credit = (self.credit + now.duration_since(self.last).as_secs_f64() * 1600.)
            .min(RECEIVE_BURST as f64)
            - 1.;
        self.last = now;
        if self.credit < 0. {
            return Err(ENDED);
        }
        self.deadline = now + Duration::from_secs(13);
        match packet {
            Packet::Text(s) if s == "PING" => Ok(true),
            Packet::Text(_) => Err(ENDED),
            Packet::Binary(data) => {
                let (&seat, payload) = data.split_first().ok_or(ENDED)?;
                if seat == me || !(1..=CAPACITY as u8).contains(&seat) || data.len() > LONGEST {
                    return Err(ENDED);
                }
                let i = usize::from(seat - 1);
                if payload.is_empty() {
                    self.waiting[i] = true;
                    if !self.announced[i] {
                        return Ok(true);
                    }
                    self.announced[i] = false;
                } else {
                    if self.pending.load(Relaxed) >= GAME_LIMIT {
                        self.waiting[i] = true;
                        return Ok(true);
                    }
                    match Word::of(payload) {
                        Word::Greeting => {
                            self.waiting[i] = false;
                            self.announced[i] = true;
                        }
                        Word::Other if !self.waiting[i] => {}
                        // A malformed or out-of-date stranger cannot end our run.
                        _ => return Ok(true),
                    }
                }
                self.pending.fetch_add(1, Relaxed);
                if notify.try_send(Notice::Public(data)).is_err() {
                    self.pending.fetch_sub(1, Relaxed);
                    return Err(ENDED);
                }
                Ok(true)
            }
        }
    }
}

pub(super) fn run(
    outgoing: &Receiver<Vec<u8>>,
    notify: &SyncSender<Notice>,
    state: &State,
    worker: &Arc<Worker>,
) -> &'static str {
    let mut session = Mountain::new(Instant::now(), state);
    let Ok(mut socket) = Socket::connect(HOST, grpc::Destination::Mountain, Arc::clone(worker))
    else {
        return JOIN;
    };
    let mut last = Instant::now();
    let mut flush = last;
    let mut receipts = 0;
    let mut greeting: Option<Vec<u8>> = None;
    while !state.stop.load(Relaxed) && Instant::now() < session.deadline {
        let pending = match socket.read() {
            Ok(Some(packet)) => {
                match session.accept(packet, Instant::now(), notify) {
                    Ok(true) => receipts += 1,
                    Ok(false) => {}
                    Err(reason) => return reason,
                }
                true
            }
            Ok(None) => false,
            Err(()) => return session.failure(),
        };
        if session.seat.is_some() {
            // One game frame normally produces a pose, a strip and
            // occasionally a greeting. Drain them without delaying a pose.
            let mut gameplay = Vec::new();
            for _ in 0..3 {
                match outgoing.try_recv() {
                    Ok(data) if data.len() < LONGEST => {
                        match Word::of(&data) {
                            Word::Greeting => greeting = Some(data.clone()),
                            Word::Other if greeting.is_some() => {}
                            _ => continue,
                        }
                        gameplay.push(data);
                    }
                    Ok(_) => continue,
                    Err(TryRecvError::Disconnected) => return ENDED,
                    Err(TryRecvError::Empty) => break,
                }
            }
            let now = Instant::now();
            if gameplay.is_empty()
                && now.duration_since(last) >= Duration::from_secs(3)
                && let Some(hello) = &greeting
            {
                gameplay.push(hello.clone());
                gameplay.push(Message::Away.bytes());
            }
            if !gameplay.is_empty() || receipts >= 64 || (receipts > 0 && now >= flush) {
                let bytes = gameplay.iter().map(Vec::len).sum::<usize>();
                if socket.mountain_write(receipts, gameplay).is_err() {
                    return ENDED;
                }
                if bytes > 0 {
                    state.sent.fetch_add(bytes as u64, Relaxed);
                    last = now;
                }
                receipts = 0;
                flush = now + Duration::from_millis(25);
            }
        }
        if !pending {
            thread::sleep(POLL);
        }
    }
    session.failure()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_admission_is_explicit_and_never_an_invite() {
        let now = Instant::now();
        let state = State::default();
        let (tx, rx) = sync_channel(4);
        for text in [
            "PAIRED",
            "MOUNTAIN 0",
            "MOUNTAIN 01",
            "MOUNTAIN 17",
            "MOUNTAIN +3",
            "PING",
        ] {
            assert_eq!(
                Mountain::new(now, &state).accept(Packet::Text(text.into()), now, &tx),
                Err(JOIN)
            );
        }
        assert_eq!(
            Mountain::new(now, &state).accept(Packet::Text("FULL".into()), now, &tx),
            Err(FULL)
        );
        let mut session = Mountain::new(now, &state);
        assert_eq!(
            session.accept(Packet::Text("MOUNTAIN 16".into()), now, &tx),
            Ok(false)
        );
        assert!(matches!(rx.try_recv(), Ok(Notice::Seat(16))));
        assert_eq!(
            session.accept(Packet::Text("PING".into()), now, &tx),
            Ok(true)
        );
        assert!(rx.try_recv().is_err());
        assert_eq!(
            session.accept(Packet::Binary(vec![16, 3]), now, &tx),
            Err(ENDED)
        );
        assert_eq!(
            session.accept(Packet::Binary(vec![0]), now, &tx),
            Err(ENDED)
        );
        assert_eq!(
            session.accept(
                Packet::Text("PING".into()),
                now + Duration::from_secs(14),
                &tx
            ),
            Err(ENDED)
        );
    }

    #[test]
    fn independent_relay_bursts_do_not_end_a_healthy_connection() {
        let (tx, rx) = sync_channel(PUBLIC_WINDOW);
        let state = State::default();
        let now = Instant::now();
        let mut session = Mountain::new(now, &state);
        session
            .accept(Packet::Text("MOUNTAIN 1".into()), now, &tx)
            .unwrap();
        assert!(matches!(rx.try_recv(), Ok(Notice::Seat(1))));
        let greeting = Message::Greeting(Box::new(crate::net::wire::tests::greeting())).bytes();
        // Fifteen independent buckets, drained in chunks small enough for
        // receipts to return. The renderer is stopped for this burst.
        for round in 0..256 {
            for seat in 2..=16 {
                let data = if round == 0 {
                    [vec![seat], greeting.clone()].concat()
                } else {
                    vec![seat, 3]
                };
                let t = now + Duration::from_millis(round / 16 * 20);
                assert_eq!(session.accept(Packet::Binary(data), t, &tx), Ok(true));
            }
        }
        assert_eq!(state.public_pending.load(Relaxed), GAME_LIMIT);
        assert_eq!(rx.try_iter().count(), GAME_LIMIT);
        assert!((0..2_048).any(|_| {
            session.accept(
                Packet::Text("PING".into()),
                now + Duration::from_millis(300),
                &tx,
            ) == Err(ENDED)
        }));
    }

    #[test]
    fn a_delayed_renderer_must_see_departures_before_reusing_seats() {
        let now = Instant::now();
        let (tx, rx) = sync_channel(PUBLIC_WINDOW);
        let (post, _outgoing) = sync_channel(1);
        let state = Arc::new(State::default());
        let mut room = Room {
            receive: rx,
            post,
            state: state.clone(),
            code: None,
            seat: None,
            open: false,
        };
        let mut session = Mountain::new(now, &state);
        session
            .accept(Packet::Text("MOUNTAIN 1".into()), now, &tx)
            .unwrap();
        assert!(matches!(room.next(), Some(Event::Opened)));
        let greeting = Message::Greeting(Box::new(crate::net::wire::tests::greeting())).bytes();
        let hello = |seat| [vec![seat], greeting.clone()].concat();
        // A 500 Hz stream continues for two seconds while rendering is stalled.
        let mut step = 0;
        let mut accept = |data| {
            step += 1;
            session.accept(
                Packet::Binary(data),
                now + Duration::from_millis(step * 2),
                &tx,
            )
        };
        assert_eq!(accept(vec![2, 3]), Ok(true));
        assert!(room.next().is_none());
        for i in 2..=16 {
            assert_eq!(accept(hello(i)), Ok(true));
        }
        // The entire game window is obscured. A greeting can be delayed until
        // the next refresh, but all previously announced departures must fit.
        for i in 0..1024 {
            assert_eq!(accept(vec![2 + (i % 15) as u8, 3]), Ok(true));
        }
        for i in 2..=16 {
            assert_eq!(accept(vec![i]), Ok(true));
            assert_eq!(accept(hello(i)), Ok(true));
            assert_eq!(accept(vec![i]), Ok(true));
        }
        let mut gone = vec![];
        while let Some(event) = room.next() {
            let Event::Message(data) = event else {
                panic!("unexpected notice")
            };
            if data.len() == 1 {
                gone.push(data[0]);
            }
        }
        assert_eq!(gone, (2..=16).collect::<Vec<_>>());
        assert_eq!(accept(vec![2, 3]), Ok(true));
        assert!(room.next().is_none());
        assert_eq!(accept(hello(2)), Ok(true));
        assert_eq!(accept(vec![2, 3]), Ok(true));
        assert!(matches!(room.next(), Some(Event::Message(d)) if d == hello(2)));
        assert!(matches!(room.next(), Some(Event::Message(d)) if d == [2, 3]));
    }
}
