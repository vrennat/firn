//! Private pairs and a separate public mountain. The game never waits
//! for a handshake or socket shutdown. The network thread keeps talking to
//! the room while a player switches windows to send the code.
#[cfg(all(not(feature = "grpc"), target_os = "macos"))]
mod macos;
#[cfg(all(not(feature = "grpc"), target_os = "windows"))]
mod windows;
#[cfg(all(not(feature = "grpc"), target_os = "macos"))]
use macos::Socket;
#[cfg(all(not(feature = "grpc"), target_os = "windows"))]
use windows::Socket;

#[cfg(feature = "grpc")]
mod group;
#[cfg(feature = "grpc")]
mod grpc;
#[cfg(feature = "grpc")]
mod guest;
#[cfg(feature = "grpc")]
mod mountain;
#[cfg(feature = "grpc")]
use grpc::Socket;

use super::{
    Event, Invite, Link, OTHER_VERSION,
    wire::{LONGEST, Message, Word},
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed},
        mpsc::{Receiver, SyncSender, TryRecvError, TrySendError, sync_channel},
    },
    thread,
    time::{Duration, Instant},
};

// Only the publisher chooses a server. The invitation cannot name one.
const HOST: &str = match option_env!("FIRN_RELAY_HOST") {
    Some(host) => host,
    None => "firn-play.vrennat.com",
};
const LOST: &str = "Online run ended. Disconnect to start a new one.";
const MISSED: &str = "Couldn’t join. Check the code or ask for a new one.";
const UNAVAILABLE: &str = "Can’t reach Firn online. Disconnect to try again.";
const EXPIRED: &str = "Invite expired. Disconnect to get a new code.";
const POLL: Duration = Duration::from_millis(3);
/// Outstanding packets on a private connection.
const RELAY_WINDOW: usize = 256;
/// Public room for 15 other skiers plus arrivals, leaves and PINGs.
#[cfg(feature = "grpc")]
const PUBLIC_WINDOW: usize = 512;
/// Frames the game can hand off while the network thread is busy.
const OUTBOX: usize = 64;
static WORKERS: AtomicUsize = AtomicUsize::new(0);

/// Only the headless host owns the entire process. After dropping its room,
/// let the worker send END and flush before the CLI exits. Never wait in Drop.
#[cfg(feature = "grpc")]
pub(super) fn drain_robot_host() {
    let until = Instant::now() + Duration::from_secs(3);
    while WORKERS.load(Relaxed) != 0 && Instant::now() < until {
        thread::sleep(POLL);
    }
}

#[cfg_attr(test, derive(Debug, PartialEq))]
enum Packet {
    Text(String),
    Binary(Vec<u8>),
    /// Local end marker. Never decoded from a relay control string.
    #[cfg(feature = "grpc")]
    Unavailable,
}

enum Notice {
    #[cfg(feature = "grpc")]
    Rejoining(SyncSender<Vec<u8>>),
    #[cfg(feature = "grpc")]
    Seat(u8),
    #[cfg(feature = "grpc")]
    Public(Vec<u8>),
    Invitation(Invite),
    Game(Event),
}

#[derive(Default)]
struct State {
    stop: AtomicBool,
    sent: AtomicU64,
    #[cfg(feature = "grpc")]
    pair: std::sync::OnceLock<std::sync::Mutex<group::Inbox>>,
    #[cfg(feature = "grpc")]
    public_pending: AtomicUsize,
    #[cfg(feature = "grpc")]
    discard_until_rejoin: AtomicBool,
}

pub(super) struct Room {
    state: Arc<State>,
    receive: Receiver<Notice>,
    post: SyncSender<Vec<u8>>,
    code: Option<Invite>,
    seat: Option<u8>,
    open: bool,
}

struct Worker;
impl Drop for Worker {
    fn drop(&mut self) {
        WORKERS.fetch_sub(1, Relaxed);
    }
}

impl Room {
    #[cfg(feature = "grpc")]
    pub(super) fn join(code: Invite) -> Result<Self, String> {
        Self::start(1, move |_, _, state, worker| {
            guest::run(&code, state, worker)
        })
    }

    #[cfg(not(feature = "grpc"))]
    pub(super) fn open(code: Option<Invite>) -> Result<Self, String> {
        Self::start(RELAY_WINDOW, move |outgoing, notify, state, worker| {
            run(code, outgoing, notify, state, worker)
        })
    }

    #[cfg(feature = "grpc")]
    pub(super) fn group() -> Result<Self, String> {
        // Only the invitation and terminal failure outlive a guest.
        Self::start(2, group::run)
    }

    #[cfg(feature = "grpc")]
    pub(super) fn shared() -> Result<Self, String> {
        Self::start(PUBLIC_WINDOW, mountain::run)
    }

    fn start(
        window: usize,
        connect: impl FnOnce(
            &Receiver<Vec<u8>>,
            &SyncSender<Notice>,
            &State,
            &Arc<Worker>,
        ) -> &'static str
        + Send
        + 'static,
    ) -> Result<Self, String> {
        // Cancellation never stalls a frame, even during DNS or a TLS handshake.
        // Bound the number of workers winding down across rapid menu actions.
        if WORKERS.fetch_add(1, Relaxed) >= 3 {
            WORKERS.fetch_sub(1, Relaxed);
            return Err("Finishing your last connection. Try again shortly.".into());
        }
        let worker = Arc::new(Worker);
        let (notify, receive) = sync_channel(window);
        let (post, outgoing) = sync_channel(OUTBOX);
        let state = Arc::new(State::default());
        let shared = state.clone();
        thread::Builder::new()
            .name("firn-room".into())
            .spawn(move || {
                let reason = connect(&outgoing, &notify, &shared, &worker);
                if !shared.stop.load(Relaxed) {
                    let _ = notify.try_send(Notice::Game(Event::Failed(reason)));
                }
            })
            .map_err(|_| UNAVAILABLE.to_owned())?;
        Ok(Self {
            state,
            receive,
            post,
            code: None,
            seat: None,
            open: false,
        })
    }

    fn end(&mut self) {
        self.open = false;
        self.code = None;
        self.seat = None;
        self.state.stop.store(true, Relaxed);
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        self.end();
    }
}

impl Link for Room {
    fn seat(&self) -> Option<u8> {
        self.seat
    }

    fn invitation(&self) -> Option<&str> {
        #[cfg(feature = "grpc")]
        if let Some(inbox) = self.state.pair.get()
            && (self.open
                || !inbox
                    .try_lock()
                    .is_ok_and(|inbox| matches!(inbox.pairing, group::Pairing::Vacant)))
        {
            return None;
        }
        self.code.as_ref().map(|c| c.0.as_str())
    }

    fn next(&mut self) -> Option<Event> {
        while !self.state.stop.load(Relaxed) {
            match self.receive.try_recv() {
                #[cfg(feature = "grpc")]
                Ok(Notice::Rejoining(post)) => {
                    self.state.discard_until_rejoin.store(false, Relaxed);
                    self.post = post;
                    self.seat = None;
                    self.open = false;
                    return Some(Event::Rejoining);
                }
                #[cfg(feature = "grpc")]
                Ok(Notice::Seat(seat)) => {
                    if self.state.discard_until_rejoin.load(Relaxed) {
                        continue;
                    }
                    self.seat = Some(seat);
                    self.open = true;
                    return Some(Event::Opened);
                }
                #[cfg(feature = "grpc")]
                Ok(Notice::Public(data)) => {
                    self.state.public_pending.fetch_sub(1, Relaxed);
                    if self.state.discard_until_rejoin.load(Relaxed) {
                        continue;
                    }
                    return Some(Event::Message(data));
                }
                Ok(Notice::Invitation(code)) => self.code = Some(code),
                Ok(Notice::Game(event)) => {
                    if matches!(event, Event::Opened) {
                        self.open = true;
                        self.code = None;
                    } else if matches!(event, Event::Failed(_) | Event::Closed) {
                        self.end();
                    }
                    return Some(event);
                }
                Err(TryRecvError::Empty) => {
                    #[cfg(feature = "grpc")]
                    if let Some(inbox) = self.state.pair.get() {
                        return inbox.try_lock().ok()?.next(&mut self.open, &mut self.post);
                    }
                    return None;
                }
                Err(TryRecvError::Disconnected) => {
                    self.end();
                    return Some(Event::Failed(LOST));
                }
            }
        }
        None
    }

    fn send(&mut self, message: Vec<u8>) {
        if self.open && message.len() <= LONGEST {
            let _ = self.post.try_send(message);
        }
    }

    fn hang_up(&mut self) {
        self.end();
    }
    fn sent(&self) -> u64 {
        self.state.sent.load(Relaxed)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Host,
    Waiting,
    Joining,
    Paired,
}

// Join accepts pasted codes. A relay must issue the exact canonical form.
fn issued(raw: &str) -> Result<Invite, &'static str> {
    let code = Invite::parse(raw).map_err(|_| UNAVAILABLE)?;
    (code.0 == raw).then_some(code).ok_or(UNAVAILABLE)
}

struct Session {
    phase: Phase,
    until: Instant,
    heard: Instant,
    greeting: Option<Instant>,
    allowance: f64,
    resync: bool,
}

impl Session {
    fn new(join: bool, now: Instant) -> Self {
        Self {
            phase: if join { Phase::Joining } else { Phase::Host },
            until: now + Duration::from_secs(15),
            heard: now,
            greeting: None,
            allowance: 600.,
            resync: false,
        }
    }

    fn failure(&self) -> &'static str {
        match self.phase {
            Phase::Host => UNAVAILABLE,
            Phase::Joining => MISSED,
            Phase::Waiting => EXPIRED,
            Phase::Paired => LOST,
        }
    }

    fn accepts(&self, now: Instant) -> bool {
        now < self.until
            && self.greeting.is_none_or(|t| {
                now.duration_since(t) < Duration::from_secs(18)
                    && now.duration_since(self.heard) < Duration::from_secs(13)
            })
    }

    // ACK means the network worker validated a delivery. The game can skip
    // frames, including while its window is completely covered.
    fn accept(
        &mut self,
        packet: Packet,
        now: Instant,
        notify: &SyncSender<Notice>,
    ) -> Result<bool, &'static str> {
        if !self.accepts(now) {
            return Err(self.failure());
        }
        let mut ack = false;
        let notice = match (self.phase, packet) {
            #[cfg(not(feature = "grpc"))]
            (Phase::Host, Packet::Text(s)) => {
                let raw = s.strip_prefix("INVITE ").ok_or(UNAVAILABLE)?;
                let code = issued(raw)?;
                self.phase = Phase::Waiting;
                self.until = now + Duration::from_secs(120);
                Notice::Invitation(code)
            }
            (Phase::Joining | Phase::Waiting, Packet::Text(s)) if s == "PAIRED" => {
                self.phase = Phase::Paired;
                self.until = now + Duration::from_secs(65);
                Notice::Game(Event::Opened)
            }
            (Phase::Paired, Packet::Binary(data)) if data.len() <= LONGEST => {
                // Count time spent waiting, but never grant a fresh burst on a switch.
                self.allowance = (self.allowance
                    + 200. * now.duration_since(self.heard).as_secs_f64())
                .min(600.)
                    - 1.;
                if self.allowance < 0. {
                    return Err(LOST);
                }
                self.heard = now;
                match Word::of(&data) {
                    Word::Greeting => {
                        if self.greeting.is_none() {
                            self.until = now + Duration::from_secs(3600);
                        }
                        self.greeting = Some(now);
                        self.resync = false;
                    }
                    Word::Other if self.greeting.is_some() => {
                        // Do not play a different world's poses or tracks against
                        // the previous greeting when the window reappears.
                        if self.resync {
                            return Ok(true);
                        }
                    }
                    Word::Version => return Err(OTHER_VERSION),
                    _ => return Err(LOST),
                }
                ack = true;
                Notice::Game(Event::Message(data))
            }
            _ => return Err(self.failure()),
        };
        match notify.try_send(notice) {
            Ok(()) => Ok(ack),
            Err(TrySendError::Full(Notice::Game(Event::Message(_)))) => {
                // Only gameplay is lossy. A fresh greeting comes every two
                // seconds and restores the correct context for later frames.
                self.resync = true;
                Ok(true)
            }
            Err(_) => Err(LOST),
        }
    }
}

/// Belongs to one pairing, including the greeting used while the window is covered.
#[derive(Default)]
struct Outbox {
    greeting: Option<(Vec<u8>, Instant)>,
}

impl Outbox {
    fn forward(
        &mut self,
        outgoing: &Receiver<Vec<u8>>,
        now: Instant,
        state: &State,
        mut send: impl FnMut(Packet) -> Result<bool, ()>,
    ) -> Result<bool, &'static str> {
        let mut write = |data: Vec<u8>| {
            let size = data.len() as u64;
            if send(Packet::Binary(data)).map_err(|_| LOST)? {
                state.sent.fetch_add(size, Relaxed);
            }
            Ok::<_, &'static str>(())
        };
        match outgoing.try_recv() {
            Ok(bytes) => {
                match Word::of(&bytes) {
                    Word::Greeting => self.greeting = Some((bytes.clone(), now)),
                    Word::Other => {
                        let Some((_, last)) = &mut self.greeting else {
                            return Ok(true);
                        };
                        *last = now;
                    }
                    _ => return Ok(true),
                }
                write(bytes)?;
                return Ok(true);
            }
            Err(TryRecvError::Disconnected) => return Err(LOST),
            Err(TryRecvError::Empty) => {}
        }
        // Stop drawing us on the other side, but preserve this pairing.
        if let Some((hello, last)) = &mut self.greeting
            && now.duration_since(*last) >= Duration::from_secs(3)
        {
            write(hello.clone())?;
            write(Message::Away.bytes())?;
            *last = now;
        }
        Ok(false)
    }
}

#[cfg(not(feature = "grpc"))]
fn run(
    code: Option<Invite>,
    outgoing: &Receiver<Vec<u8>>,
    notify: &SyncSender<Notice>,
    state: &State,
    _worker: &Arc<Worker>,
) -> &'static str {
    let mut session = Session::new(code.is_some(), Instant::now());
    let Ok(mut socket) = Socket::connect(HOST, code.as_ref().map(|s| s.0.as_str())) else {
        return session.failure();
    };
    drop(code);
    let mut outbox = Outbox::default();
    while !state.stop.load(Relaxed) && session.accepts(Instant::now()) {
        let pending = match socket.read() {
            Ok(Some(packet)) => {
                match session.accept(packet, Instant::now(), notify) {
                    Ok(true) => {
                        if socket.send(Packet::Text("ACK".into())).is_err() {
                            return LOST;
                        }
                    }
                    Ok(false) => {}
                    Err(reason) => return reason,
                }
                true
            }
            Ok(None) => false,
            Err(()) => return session.failure(),
        };
        if session.phase == Phase::Paired {
            match outbox.forward(outgoing, Instant::now(), state, |p| {
                socket.send(p).map(|()| true)
            }) {
                Ok(true) => continue,
                Ok(false) => {}
                Err(reason) => return reason,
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
    use crate::net::{Way, wire};

    fn hello() -> Vec<u8> {
        Message::Greeting(Box::new(wire::tests::greeting())).bytes()
    }

    #[test]
    fn code_is_bearer_metadata_only() {
        let code = "a1".repeat(16);
        let way = Way::internet_join(&format!(" {}\r\n", code.to_uppercase())).unwrap();
        assert!(way.guest());
        assert!(!format!("{way:?}").contains(&code));
        assert_eq!(Way::internet_join(&code), Ok(way));
        for bad in [
            "",
            &code[..31],
            "https://example.org/room",
            &format!("{code}\r\nx:1"),
            &"g".repeat(32),
        ] {
            assert!(Way::internet_join(bad).is_err());
        }
    }

    #[cfg(not(feature = "grpc"))]
    #[test]
    fn invite_clears_on_pair_and_closure_cannot_reconnect() {
        let (notify, receive) = sync_channel(8);
        let (post, _outgoing) = sync_channel(4);
        let mut room = Room {
            state: Arc::default(),
            receive,
            post,
            code: None,
            seat: None,
            open: false,
        };
        let now = Instant::now();
        let mut session = Session::new(false, now);
        let code = "b1".repeat(16);
        assert_eq!(
            session.accept(Packet::Text(format!("INVITE {code}")), now, &notify),
            Ok(false)
        );
        assert_eq!(room.next(), None);
        assert_eq!(room.invitation(), Some(code.as_str()));
        assert!(!session.accepts(now + Duration::from_secs(120)));
        assert_eq!(
            session.accept(Packet::Text("PAIRED".into()), now, &notify),
            Ok(false)
        );
        assert_eq!(room.next(), Some(Event::Opened));
        assert_eq!(room.invitation(), None);
        // While the host is switching back from a chat app the network still runs.
        let later = now + Duration::from_secs(45);
        assert_eq!(
            session.accept(Packet::Binary(hello()), later, &notify),
            Ok(true)
        );
        assert_eq!(room.next(), Some(Event::Message(hello())));
        assert!(session.accepts(later + Duration::from_secs(2)));
        assert!(!session.accepts(later + Duration::from_secs(13)));
        notify
            .try_send(Notice::Game(Event::Failed(LOST)))
            .ok()
            .unwrap();
        notify.try_send(Notice::Game(Event::Opened)).ok().unwrap();
        assert_eq!(room.next(), Some(Event::Failed(LOST)));
        assert_eq!(room.next(), None);
        assert!(!room.open);
    }

    #[test]
    fn online_needs_pair_then_greeting_before_acknowledging_poses() {
        let now = Instant::now();
        let (notify, receive) = sync_channel(1);
        let mut s = Session::new(true, now);
        assert!(s.accept(Packet::Binary(hello()), now, &notify).is_err());
        assert!(
            s.accept(
                Packet::Text(format!("INVITE {}", "c".repeat(32))),
                now,
                &notify
            )
            .is_err()
        );
        assert_eq!(
            s.accept(Packet::Text("PAIRED".into()), now, &notify),
            Ok(false)
        );
        assert!(matches!(
            receive.try_recv(),
            Ok(Notice::Game(Event::Opened))
        ));
        assert!(
            s.accept(Packet::Binary(Message::Away.bytes()), now, &notify)
                .is_err()
        );
        let mut old = wire::version();
        old[5] = old[5].wrapping_sub(1);
        assert_eq!(
            s.accept(Packet::Binary(old), now, &notify),
            Err(OTHER_VERSION)
        );
        assert!(
            s.accept(Packet::Binary(vec![0; 513]), now, &notify)
                .is_err()
        );
        assert_eq!(s.accept(Packet::Binary(hello()), now, &notify), Ok(true));
        assert_eq!(
            s.accept(Packet::Binary(Message::Away.bytes()), now, &notify),
            Ok(true)
        );
        assert_eq!(s.accept(Packet::Binary(vec![255]), now, &notify), Err(LOST));
        assert!(matches!(receive.try_recv(), Ok(Notice::Game(Event::Message(b))) if b == hello()));
    }

    #[test]
    fn covered_window_stays_paired_and_resumes_at_a_fresh_greeting() {
        let now = Instant::now();
        let (notify, receive) = sync_channel(RELAY_WINDOW);
        let mut s = Session::new(true, now);
        assert_eq!(
            s.accept(Packet::Text("PAIRED".into()), now, &notify),
            Ok(false)
        );
        // No game frames for 45 s. The peer keeps sending at 20 Hz.
        for i in 0..900 {
            let bytes = if i % 40 == 0 {
                hello()
            } else {
                Message::Away.bytes()
            };
            let at = now + Duration::from_millis(50 * i);
            assert_eq!(
                s.accept(Packet::Binary(bytes), at, &notify),
                Ok(true),
                "packet {i}"
            );
        }
        assert!(matches!(
            receive.try_recv(),
            Ok(Notice::Game(Event::Opened))
        ));
        assert_eq!(receive.try_iter().count(), 255);
        let later = now + Duration::from_secs(45);
        assert_eq!(
            s.accept(Packet::Binary(Message::Away.bytes()), later, &notify),
            Ok(true)
        );
        assert!(matches!(receive.try_recv(), Err(TryRecvError::Empty)));
        assert_eq!(s.accept(Packet::Binary(hello()), later, &notify), Ok(true));
        assert_eq!(
            s.accept(Packet::Binary(Message::Away.bytes()), later, &notify),
            Ok(true)
        );
        assert_eq!(receive.try_iter().count(), 2);
        drop(receive);
        assert_eq!(s.accept(Packet::Binary(hello()), later, &notify), Err(LOST));
    }
}
