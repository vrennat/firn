//! A plain ordered connection between two machines.
//! Two threads do all the waiting, so the game never does.
//!
//! On the wire each message has its length before it, two bytes. A length of
//! nothing means "still here".
//!
//! Local games use only the default network, and only if it has private
//! addresses. A game listens on its own address there and nowhere else,
//! and lets in or calls only its neighbours, see [`near`]. An explicit
//! [`tailscale`] session allows just one address on a pinned tunnel.

mod tailscale;
use tailscale::Route;

use std::{
    collections::VecDeque,
    io::{ErrorKind, Read, Write},
    net::{
        IpAddr, Ipv4Addr, Shutdown, SocketAddr, SocketAddrV4, TcpListener, TcpStream, UdpSocket,
    },
    sync::{
        Arc, Mutex, MutexGuard, PoisonError, TryLockError,
        atomic::{
            AtomicBool, AtomicU64,
            Ordering::{Acquire, Relaxed, Release},
        },
        mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use super::{
    Event, Link, OTHER_VERSION,
    wire::{LONGEST, Word, version},
};

pub const PORT: u16 = 47_811;

/// Messages that wait for the game, or for the network. Of older ones the first
/// is dropped, so what is there is always the latest.
const WAITING: usize = 256;
const UNSENT: usize = 64;
/// Something is said this often even if the game has nothing to say.
const BEAT: Duration = Duration::from_secs(1);
/// After so much silence the other side is gone.
const SILENCE: Duration = Duration::from_secs(5);
const AGAIN: Duration = Duration::from_secs(1);
/// How often a waiting thread looks whether the game is still there.
const GLANCE: Duration = Duration::from_millis(100);
/// How long whoever called may take to greet, and whoever was called, who may be
/// busy. After that a game greets every other second, and one that has not for so
/// long does not run.
const FIRST: Duration = Duration::from_secs(1);
const ANSWERED: Duration = Duration::from_secs(5);
const GREETED: Duration = Duration::from_secs(8);
/// Callers who have not come in yet, and how many of them from one address. When
/// there are more, the one who has waited longest goes: a game greets at once.
const ROOM: usize = 32;
const PLACES: usize = 8;
/// How long new callers are looked at in one go.
const KNOCKS: Duration = Duration::from_millis(20);
/// How long a call waits for an answer. The end of a game waits for it too.
const ANSWER: Duration = Duration::from_secs(1);
/// Messages one may send in a second, and how many more at once after a stall. A
/// game that plays sends 21, and nobody stays connected through a longer stall
/// than [`SILENCE`].
const FLOOD: f64 = 200.;
const BURST: f64 = 600.;
/// A packet is thrown away by the first router it comes to.
const HOPS: u32 = 1;

/// Whether both are on the same home network: their first 22 bits are the same. No
/// call of the standard library tells how large the network is. Most have 24 bits in
/// common, and some routers for homes give out 22. If it is smaller, a router is in
/// between, and [`HOPS`] stops it there.
fn near(own: Ipv4Addr, other: Ipv4Addr) -> bool {
    (own.to_bits() ^ other.to_bits()) >> 10 == 0
}

/// The address of this machine on the network it uses for everything that has no
/// way of its own, if that is a home network. Nothing is sent to find out.
fn own_address() -> Option<Ipv4Addr> {
    // An address for examples, which leads nowhere.
    from_here_to(SocketAddrV4::new(Ipv4Addr::new(192, 0, 2, 1), 9)).filter(Ipv4Addr::is_private)
}

/// The address of this machine that a call to `at` would leave from now. Nothing is
/// sent to find out.
fn from_here_to(at: SocketAddrV4) -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect(at).ok()?;
    match socket.local_addr().ok()?.ip() {
        IpAddr::V4(ip) => Some(ip),
        IpAddr::V6(_) => None,
    }
}

#[derive(Default)]
struct Shared {
    tunnel: Option<Route>,
    /// Either worker can revoke this pairing. Never cleared, even if the
    /// route returns before the other worker sees the socket close.
    route_lost: AtomicBool,
    #[cfg(test)]
    writer_probe: std::sync::OnceLock<usize>,
    /// The game is gone.
    over: AtomicBool,
    /// What happened, and in which conversation.
    inbox: Mutex<VecDeque<(u64, Event)>>,
    /// Of the conversation going on, if there is one.
    line: Mutex<Option<Line>>,
    sent: AtomicU64,
}

struct Line {
    talk: u64,
    unsent: SyncSender<Vec<u8>>,
    stream: TcpStream,
}

/// How many more messages may come. It lasts from one caller to the next, so
/// calling again gives nobody more.
struct Patience {
    left: f64,
    at: Instant,
}

impl Patience {
    fn new() -> Self {
        Self {
            left: BURST,
            at: Instant::now(),
        }
    }

    /// Whether one more may come at `now`.
    fn allows(&mut self, now: Instant) -> bool {
        let gone = now.saturating_duration_since(self.at).as_secs_f64();
        self.at = now;
        self.left = (self.left + gone * FLOOD).min(BURST) - 1.;
        if self.left < 0. {
            self.left = 0.;
            return false;
        }
        true
    }
}

fn hold<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    // A thread that panicked cannot have left a list half changed.
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shared {
    fn tell(&self, talk: u64, event: Event) {
        let event = (talk, event);
        let mut inbox = hold(&self.inbox);
        let message = |(_, e): &(u64, Event)| matches!(e, Event::Message(_));
        if message(&event) {
            if inbox.len() >= WAITING
                && let Some(oldest) = inbox.iter().position(message)
            {
                inbox.remove(oldest);
            }
        } else {
            // What came over the last connection is of no use any more. If the
            // game does not look for long, only the latest state is kept.
            inbox.clear();
        }
        inbox.push_back(event);
    }

    fn lost(&self) -> bool {
        self.route_lost.load(Acquire)
    }

    // Only the network workers probe a live session. The game thread
    // continues to post messages without doing any interface lookups.
    fn current(&self) -> bool {
        let Some(route) = self.tunnel else {
            return true;
        };
        if self.lost() {
            return false;
        }
        if !route.current() {
            self.route_lost.store(true, Release);
        }
        !self.lost()
    }

    fn note_unavailable(&self, error: &std::io::Error) {
        if self.tunnel.is_some() && error.kind() == ErrorKind::AddrNotAvailable {
            self.route_lost.store(true, Release);
        }
    }

    fn socket_error(&self, error: &std::io::Error) -> Failure {
        self.note_unavailable(error);
        if self.current() {
            Failure::Setup
        } else {
            Failure::RouteLost
        }
    }

    fn end_pairing(&self, number: u64) {
        self.route_lost.store(true, Release);
        self.tell(number, Event::Failed(tailscale::LOST));
    }

    fn over(&self) -> bool {
        self.over.load(Relaxed)
    }

    /// Ends the conversation going on, or only the one with the number `talk`.
    fn hang_up(&self, talk: Option<u64>) {
        let mut line = hold(&self.line);
        let ends = |l: &mut Line| talk.is_none_or(|t| t == l.talk);
        let line = line.take_if(ends);
        if let Some(line) = line
            && let Err(e) = line.stream.shutdown(Shutdown::Both)
        {
            // The reader checks the route on exit. Do not enumerate
            // interfaces here on the game thread.
            self.note_unavailable(&e);
        }
    }

    fn sleep(&self, time: Duration) {
        let end = Instant::now() + time;
        while !self.over() && Instant::now() < end {
            thread::sleep(GLANCE);
        }
    }
}

pub struct Tcp {
    shared: Arc<Shared>,
    worker: Option<JoinHandle<()>>,
    /// Taken from the inbox all at once, so that the threads never wait for the
    /// game nor the game for them.
    taken: VecDeque<(u64, Event)>,
    /// The conversation of the latest [`Event::Opened`] that the game has heard of.
    talk: u64,
}

impl Tcp {
    /// Opens `port` for one other player at a time. Whoever comes second waits.
    pub fn host(port: u16) -> Result<(Self, SocketAddr), String> {
        let own =
            own_address().ok_or("hosting needs a home network, and this computer is on none")?;
        Self::host_at(own, port)
    }

    fn host_at(own: Ipv4Addr, port: u16) -> Result<(Self, SocketAddr), String> {
        let cannot = |e: std::io::Error| match e.kind() {
            ErrorKind::AddrInUse => "another game on this machine is already hosting".into(),
            _ => format!("cannot host a game: {e}"),
        };
        let listener = TcpListener::bind((own, port)).map_err(cannot)?;
        Self::serve(listener, own, None)
    }

    fn serve(
        listener: TcpListener,
        own: Ipv4Addr,
        tunnel: Option<Route>,
    ) -> Result<(Self, SocketAddr), String> {
        let cannot = |e| {
            if tunnel.is_some_and(|route| route.binding_lost(&e)) {
                tailscale::LOST.to_owned()
            } else {
                format!("cannot configure the game listener: {e}")
            }
        };
        listener.set_nonblocking(true).map_err(cannot)?;
        // Callers behind a router get no answer, not even to their call.
        listener.set_ttl(HOPS).map_err(cannot)?;
        let at = listener.local_addr().map_err(cannot)?;
        let host = Self::start(tunnel, move |shared| listen(&listener, own, shared))?;
        Ok((host, at))
    }

    /// Calls `address`, numbers with or without a port, again and again until
    /// somebody answers. There are no names, because looking one up can take any
    /// time and asks others.
    pub fn join(address: &str) -> Result<Self, String> {
        Self::join_from(own_address, address)
    }

    fn join_from(own: fn() -> Option<Ipv4Addr>, address: &str) -> Result<Self, String> {
        let at = Self::local_peer(own, address)?;
        Self::start(None, move |shared| {
            call(|| reach(own, at).map_err(Failure::Retry), shared)
        })
    }

    fn local_peer(own: fn() -> Option<Ipv4Addr>, address: &str) -> Result<SocketAddrV4, String> {
        let address = address.trim();
        let at = (address.parse::<SocketAddrV4>())
            .or_else(|_| address.parse().map(|ip| SocketAddrV4::new(ip, PORT)))
            .map_err(|_| "--join needs the numbers the other game shows, like 192.168.1.20")?;
        if !own().is_some_and(|own| near(own, *at.ip())) {
            return Err(format!("{at} is not on the home network of this computer"));
        }
        if at.port() == 0 {
            return Err(format!("{at} has no port"));
        }
        Ok(at)
    }

    fn start(
        tunnel: Option<Route>,
        work: impl FnOnce(&Shared) + Send + 'static,
    ) -> Result<Self, String> {
        let shared = Arc::new(Shared {
            tunnel,
            ..Shared::default()
        });
        let own = shared.clone();
        let worker = thread::Builder::new()
            .name("network".into())
            .spawn(move || work(&own))
            .map_err(|e| {
                if tunnel.is_some_and(|route| route.binding_lost(&e)) {
                    tailscale::LOST.to_owned()
                } else {
                    format!("cannot start the network: {e}")
                }
            })?;
        Ok(Self {
            shared,
            worker: Some(worker),
            taken: VecDeque::new(),
            talk: 0,
        })
    }
}

impl Drop for Tcp {
    /// Waits for the threads, which takes [`ANSWER`] at most.
    fn drop(&mut self) {
        self.shared.over.store(true, Relaxed);
        self.shared.hang_up(None);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl Link for Tcp {
    fn send(&mut self, message: Vec<u8>) {
        let line = hold(&self.shared.line);
        if let Some(line) = line.as_ref().filter(|l| l.talk == self.talk) {
            // Full means the network is stuck. The next pose is worth more than
            // this one.
            let _ = line.unsent.try_send(message);
        }
    }

    fn next(&mut self) -> Option<Event> {
        if self.taken.is_empty() {
            let mut inbox = match self.shared.inbox.try_lock() {
                Ok(inbox) => inbox,
                Err(TryLockError::Poisoned(e)) => e.into_inner(),
                // In the next frame, then.
                Err(TryLockError::WouldBlock) => return None,
            };
            std::mem::swap(&mut *inbox, &mut self.taken);
        }
        let (talk, event) = self.taken.pop_front()?;
        if event == Event::Opened {
            self.talk = talk;
        }
        Some(event)
    }

    fn hang_up(&mut self) {
        self.shared.hang_up(Some(self.talk));
    }

    fn sent(&self) -> u64 {
        self.shared.sent.load(Relaxed)
    }
}

/// What a caller has said so far.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Said {
    Nothing,
    /// They play the same game and may come in.
    Hello,
    OtherVersion,
    /// They are gone or late, or talk nonsense.
    End,
}

/// Somebody who has not come in yet. The game does not know of them.
struct Caller {
    stream: TcpStream,
    from: Ipv4Addr,
    since: Instant,
    held: Vec<u8>,
    /// They have another version and know it. Nothing more is said.
    told: bool,
}

impl Caller {
    fn late(&self) -> bool {
        self.since.elapsed() > FIRST
    }

    fn hear(&mut self, shared: &Shared) -> Said {
        if shared.lost() {
            return Said::End;
        }
        if self.late() {
            shared.current();
            return Said::End;
        }
        let mut some = [0; 2 * LONGEST];
        while self.held.len() < some.len() {
            match self.stream.read(&mut some) {
                Ok(0) => {
                    shared.current();
                    return Said::End;
                }
                Ok(count) => self.held.extend_from_slice(&some[..count]),
                Err(e) => match e.kind() {
                    ErrorKind::WouldBlock => break,
                    ErrorKind::Interrupted => {}
                    _ => {
                        shared.socket_error(&e);
                        return Said::End;
                    }
                },
            }
        }
        if self.told {
            self.held.clear();
            return Said::Nothing;
        }
        let mut word = None;
        let whole = Cutter::default().cut(&self.held, |message| {
            let new = Word::of(message);
            if new == Word::Nonsense && !message.is_empty() {
                return Err(());
            }
            if word.is_none() && !message.is_empty() {
                word = Some(new);
            }
            Ok(())
        });
        match (whole, word) {
            (Ok(()), Some(Word::Greeting)) => Said::Hello,
            (Ok(()), Some(Word::Version)) => Said::OtherVersion,
            (Ok(()), None) => Said::Nothing,
            _ => {
                shared.current();
                Said::End
            }
        }
    }

    /// Tells a game of another version which one this is. It stays until it hangs
    /// up or is late, because closing at once could take the answer away again.
    fn turn_down(&mut self, shared: &Shared) {
        if !shared.current() {
            return;
        }
        self.told = true;
        let answer = version();
        let mut bytes = (answer.len() as u16).to_le_bytes().to_vec();
        bytes.extend(answer);
        // It does not wait, and a new connection has room for a few bytes.
        if let Err(e) = self.stream.write_all(&bytes) {
            shared.socket_error(&e);
        }
        if let Err(e) = self.stream.shutdown(Shutdown::Write) {
            shared.socket_error(&e);
        }
    }
}

// Only an explicit new pairing may resume after the selected route changes.
// Keep that outcome distinct from a dropped peer or a transient socket error.
enum Failure {
    RouteLost,
    Retry(&'static str),
    Setup,
}

const CLOSED: &str = "Nobody can connect to this computer";

/// All who call now. It ends even if they never stop.
fn knocks<'a>(
    listener: &'a TcpListener,
    shared: &'a Shared,
) -> impl Iterator<Item = std::io::Result<(TcpStream, SocketAddr)>> + 'a {
    let end = Instant::now() + KNOCKS;
    std::iter::from_fn(move || {
        if shared.lost() || Instant::now() >= end {
            return None;
        }
        let next = listener.accept();
        if let Err(e) = &next {
            if e.kind() == ErrorKind::WouldBlock {
                return None;
            }
            // This also runs while an active host turns away extra callers.
            shared.socket_error(e);
        }
        Some(next)
    })
}

fn listen(listener: &TcpListener, own: Ipv4Addr, shared: &Shared) {
    let mut patience = Patience::new();
    let mut waiting: Vec<Caller> = Vec::with_capacity(ROOM);
    let mut told = None;
    let mut number = 0;
    let mut checked = Instant::now();
    while !shared.over() {
        if checked.elapsed() >= BEAT {
            if !shared.current() {
                shared.end_pairing(number);
                return;
            }
            checked = Instant::now();
        }
        let mut trouble = None;
        for knock in knocks(listener, shared) {
            let (stream, from) = match knock {
                Ok((stream, SocketAddr::V4(from))) => (stream, *from.ip()),
                Ok(_) => continue,
                Err(e) => match e.kind() {
                    ErrorKind::Interrupted | ErrorKind::ConnectionAborted => continue,
                    _ => {
                        trouble = Some(CLOSED);
                        break;
                    }
                },
            };
            // Check the exact tunnel pair before reading even a greeting.
            if let Some(route) = shared.tunnel {
                if !route.permits(own, from) {
                    continue;
                }
                if !shared.current() {
                    shared.end_pairing(number);
                    return;
                }
                match route.matches(&stream) {
                    Ok(true) => {}
                    Ok(false) => {
                        shared.current();
                        continue;
                    }
                    Err(e) => {
                        // A peer can already have hung up. Recheck the route
                        // without mistaking every such hangup for loss.
                        shared.socket_error(&e);
                        continue;
                    }
                }
            } else if !near(own, from) {
                continue;
            }
            if let Err(e) = stream.set_nonblocking(true) {
                shared.socket_error(&e);
                continue;
            }
            let mut caller = Caller {
                stream,
                from,
                since: Instant::now(),
                held: vec![],
                told: false,
            };
            // Some are gone already, and take no place from anybody.
            match caller.hear(shared) {
                Said::End => continue,
                Said::OtherVersion => {
                    trouble = Some(OTHER_VERSION);
                    caller.turn_down(shared);
                }
                Said::Nothing | Said::Hello => {}
            }
            let others = waiting.iter().filter(|c| c.from == from).count();
            if others >= PLACES || waiting.len() >= ROOM {
                let same = |c: &Caller| others < PLACES || c.from == from;
                let goes = (waiting.iter().position(|c| c.told && same(c)))
                    .or_else(|| waiting.iter().position(same));
                goes.map(|i| waiting.remove(i));
            }
            waiting.push(caller);
        }
        let mut guest = None;
        waiting = (waiting.into_iter())
            .filter_map(|mut caller| match caller.hear(shared) {
                Said::Hello if guest.is_none() => {
                    guest = Some(caller);
                    None
                }
                Said::OtherVersion => {
                    trouble = Some(OTHER_VERSION);
                    caller.turn_down(shared);
                    Some(caller)
                }
                Said::End => None,
                Said::Hello | Said::Nothing => Some(caller),
            })
            .collect();
        if shared.lost() {
            shared.end_pairing(number);
            return;
        }
        if let Some(why) = trouble.filter(|_| trouble != told) {
            shared.tell(number, Event::Failed(why));
            told = trouble;
        }
        if let Some(guest) = guest {
            number += 1;
            // The place is taken. Whoever else comes is hung up on, and calls again
            // later. Those who wait already stay until they are late, and are next if
            // this one leaves before: a greeting that lay around for longer says
            // nothing about who is there.
            let mut turn_away = || {
                waiting.retain(|c| !c.late());
                knocks(listener, shared)
                    .take_while(Result::is_ok)
                    .for_each(drop);
            };
            let done = talk(
                &guest.stream,
                number,
                guest.held,
                FIRST,
                &mut patience,
                &mut turn_away,
                shared,
            );
            if matches!(done, Err(Failure::RouteLost)) {
                shared.end_pairing(number);
                return;
            }
            told = done.is_err().then_some(CLOSED);
            if let Some(why) = told {
                shared.tell(number, Event::Failed(why));
            }
        }
        thread::sleep(GLANCE / 2);
    }
}

fn call(connect: impl Fn() -> Result<TcpStream, Failure>, shared: &Shared) {
    let mut patience = Patience::new();
    let mut told = None;
    let mut number = 0;
    while !shared.over() {
        number += 1;
        let result = connect().and_then(|stream| {
            talk(
                &stream,
                number,
                vec![],
                ANSWERED,
                &mut patience,
                &mut || (),
                shared,
            )
        });
        let trouble = match result {
            Ok(()) => None,
            Err(Failure::RouteLost) => {
                shared.end_pairing(number);
                return;
            }
            Err(Failure::Setup) => Some("The connection to your friend could not be set up"),
            Err(Failure::Retry(why)) => Some(why),
        };
        if trouble != told
            && let Some(why) = trouble
        {
            shared.tell(number, Event::Failed(why));
        }
        told = trouble;
        shared.sleep(AGAIN);
    }
}

/// Calls `at` if it is on the home network now. This machine may have moved.
fn reach(own: fn() -> Option<Ipv4Addr>, at: SocketAddrV4) -> Result<TcpStream, &'static str> {
    const AWAY: &str = "That address is not on the home network of this computer";
    let own = own().filter(|own| near(*own, *at.ip())).ok_or(AWAY)?;
    // Another network may have a way of its own to that very address.
    if from_here_to(at) != Some(own) {
        return Err(AWAY);
    }
    let stream = TcpStream::connect_timeout(&at.into(), ANSWER).map_err(|e| match e.kind() {
        ErrorKind::ConnectionRefused => "Nobody is hosting a game at that address yet",
        _ => "Nothing answers at that address yet",
    })?;
    // The way changed in between. Nothing is said there.
    match stream.local_addr() {
        Ok(SocketAddr::V4(from)) if *from.ip() == own => Ok(stream),
        _ => Err(AWAY),
    }
}

/// One conversation, from the first word until either side is gone and both
/// threads are done with it. `held` is what came already, and `first` how long the
/// other side may take to greet. `meanwhile` is called every now and then.
fn talk(
    stream: &TcpStream,
    number: u64,
    held: Vec<u8>,
    first: Duration,
    patience: &mut Patience,
    meanwhile: &mut dyn FnMut(),
    shared: &Shared,
) -> Result<(), Failure> {
    if !shared.current() {
        return Err(Failure::RouteLost);
    }
    let configure = || -> std::io::Result<_> {
        stream.set_nonblocking(false)?;
        stream.set_nodelay(true)?;
        stream.set_ttl(HOPS)?;
        stream.set_read_timeout(Some(GLANCE))?;
        stream.set_write_timeout(Some(SILENCE))?;
        stream.try_clone()
    };
    let closing = configure().map_err(|e| shared.socket_error(&e))?;
    let (line, unsent) = sync_channel(UNSENT);
    let result = thread::scope(|threads| {
        thread::Builder::new()
            .name("network writer".into())
            .spawn_scoped(threads, move || write(stream, &unsent, shared))
            .map_err(|e| shared.socket_error(&e))?;
        *hold(&shared.line) = Some(Line {
            talk: number,
            unsent: line,
            stream: closing,
        });
        // The game may have ended in between, with nobody left to hang up.
        let result = if !shared.over() {
            shared.tell(number, Event::Opened);
            read(stream, number, held, first, patience, meanwhile, shared).map(Some)
        } else {
            Ok(None)
        };
        // No early return between starting the writer and releasing both
        // its socket and channel. Join before deciding which event to send.
        if let Err(e) = stream.shutdown(Shutdown::Both) {
            shared.socket_error(&e);
        }
        hold(&shared.line).take();
        result
    });
    if shared.lost() {
        return Err(Failure::RouteLost);
    }
    if let Some(end) = result? {
        shared.tell(number, end);
    }
    Ok(())
}

fn write(mut stream: &TcpStream, unsent: &Receiver<Vec<u8>>, shared: &Shared) {
    #[cfg(test)]
    if shared.tunnel == Some(Route::loopback()) {
        Route::fail_once(shared.writer_probe.get().copied().unwrap_or(usize::MAX));
    }
    loop {
        let message = match unsent.recv_timeout(BEAT) {
            Ok(message) => message,
            Err(RecvTimeoutError::Timeout) => vec![],
            Err(RecvTimeoutError::Disconnected) => break,
        };
        let mut bytes = (message.len() as u16).to_le_bytes().to_vec();
        bytes.extend(message);
        if !shared.current() {
            break;
        }
        if let Err(e) = stream.write_all(&bytes) {
            // Revoke before shutdown wakes the reader, even if a subsequent
            // lookup on that thread would already see a healthy tunnel.
            shared.socket_error(&e);
            break;
        }
        shared.sent.fetch_add(bytes.len() as u64, Relaxed);
    }
    if let Err(e) = stream.shutdown(Shutdown::Both) {
        shared.socket_error(&e);
    }
}

/// Listens until the end and says how it came. That they have another version is
/// part of the end, because a game that looks later finds nothing from before it.
fn read(
    mut stream: &TcpStream,
    talk: u64,
    mut held: Vec<u8>,
    first: Duration,
    patience: &mut Patience,
    meanwhile: &mut dyn FnMut(),
    shared: &Shared,
) -> Result<Event, Failure> {
    let mut glanced = Instant::now();
    let mut checked = glanced;
    let mut cutter = Cutter::default();
    let mut heard = Instant::now();
    // Anything can be said to stay, so only a greeting counts, and by this clock:
    // the game may not be drawing.
    let mut until = heard + first;
    let mut some = [0; 4096];
    let mut end = Event::Closed;
    loop {
        let whole = cutter.cut(&held, |message| {
            if !patience.allows(heard) {
                return Err(());
            }
            if message.is_empty() {
                return Ok(());
            }
            // Here and not in the game, which may not look for a while and then finds
            // only the latest.
            match Word::of(message) {
                Word::Greeting => until = heard + GREETED,
                Word::Other => {}
                Word::Version => {
                    end = Event::Failed(OTHER_VERSION);
                    return Err(());
                }
                Word::Nonsense => return Err(()),
            }
            shared.tell(talk, Event::Message(message.to_vec()));
            Ok(())
        });
        held.clear();
        let now = Instant::now();
        if whole.is_err() || shared.over() || now > until || now - heard > SILENCE {
            break;
        }
        if now - checked >= BEAT {
            if !shared.current() {
                return Err(Failure::RouteLost);
            }
            checked = now;
        }
        if now - glanced > GLANCE {
            glanced = now;
            meanwhile();
        }
        if shared.lost() {
            return Err(Failure::RouteLost);
        }
        match stream.read(&mut some) {
            Ok(0) => break,
            Ok(count) => {
                if !shared.current() {
                    return Err(Failure::RouteLost);
                }
                held.extend_from_slice(&some[..count]);
                heard = Instant::now();
            }
            Err(e) => match e.kind() {
                ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted => {}
                _ => {
                    shared.socket_error(&e);
                    break;
                }
            },
        }
    }
    // EOF, an invalid greeting and timeouts can all beat the heartbeat.
    if !shared.over() && !shared.current() {
        return Err(Failure::RouteLost);
    }
    Ok(end)
}

/// Cuts a stream of bytes into messages. Holds one unfinished message at most.
#[derive(Default)]
struct Cutter {
    held: Vec<u8>,
}

impl Cutter {
    /// An error if a message is announced that is longer than any can be, or if
    /// `each` does not want any more.
    fn cut(
        &mut self,
        bytes: &[u8],
        mut each: impl FnMut(&[u8]) -> Result<(), ()>,
    ) -> Result<(), ()> {
        self.held.extend_from_slice(bytes);
        let mut rest = &self.held[..];
        while let Some((length, after)) = rest.split_first_chunk() {
            let length = usize::from(u16::from_le_bytes(*length));
            if length > LONGEST {
                return Err(());
            }
            let Some((message, after)) = after.split_at_checked(length) else {
                break;
            };
            each(message)?;
            rest = after;
        }
        let done = self.held.len() - rest.len();
        self.held.drain(..done);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::wire::{Greeting, Message, tests::greeting};
    use firn_sim::math::Pcg32;

    fn wait(link: &mut Tcp, what: &str, mut is: impl FnMut(&Event) -> bool) {
        let end = Instant::now() + Duration::from_secs(12);
        while Instant::now() < end {
            match link.next() {
                Some(e) if is(&e) => return,
                Some(_) => {}
                None => thread::sleep(Duration::from_millis(2)),
            }
        }
        panic!("no {what}");
    }

    fn hello() -> Vec<u8> {
        word(0)
    }

    /// Greetings that can be told apart.
    fn word(n: u64) -> Vec<u8> {
        let world = n;
        let all = Greeting {
            world,
            ..greeting()
        };
        Message::Greeting(Box::new(all)).bytes()
    }

    fn framed(message: &[u8]) -> Vec<u8> {
        let mut out = (message.len() as u16).to_le_bytes().to_vec();
        out.extend(message);
        out
    }

    const HERE: Ipv4Addr = Ipv4Addr::LOCALHOST;

    fn join(at: &str) -> Tcp {
        Tcp::join_from(|| Some(HERE), at).unwrap()
    }

    /// A game that hosts on any free port.
    fn host() -> (Tcp, String) {
        let (host, at) = Tcp::host_at(HERE, 0).unwrap();
        (host, at.to_string())
    }

    /// Somebody who calls `host` and has greeted.
    fn meet(host: &mut Tcp, at: &str) -> Tcp {
        let mut guest = join(at);
        wait(&mut guest, "host", |e| *e == Event::Opened);
        guest.send(hello());
        wait(host, "guest", |e| *e == Event::Opened);
        host.send(hello());
        guest
    }

    fn assert_lost(mut tcp: Tcp) {
        let worker = tcp.worker.as_ref().unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        while !worker.is_finished() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(5));
        }
        let finished = worker.is_finished();
        assert_eq!(tcp.next(), Some(Event::Failed(tailscale::LOST)));
        assert!(finished, "a recovered route must not restart this pairing");
        assert!(tcp.next().is_none() && hold(&tcp.shared.line).is_none());
    }

    #[test]
    fn route_loss_while_dialing_ends_the_joiner() {
        // Before a dial, after it, after an ordinary retry, and when only
        // the platform's own bind-time interface check observed the loss.
        for (after, error) in [
            (0, ErrorKind::ConnectionRefused),
            (1, ErrorKind::ConnectionRefused),
            (2, ErrorKind::ConnectionRefused),
            (usize::MAX, ErrorKind::AddrNotAvailable),
        ] {
            let route = Route::loopback();
            let tcp = Tcp::start(Some(route), move |shared| {
                Route::fail_once(after);
                call(|| route.dial(|| Err(error.into())), shared);
            })
            .unwrap();
            assert_lost(tcp);
        }
    }

    #[test]
    fn route_loss_at_talk_entry_and_while_reading_ends_the_joiner() {
        for after in [0, 1] {
            let listener = TcpListener::bind((HERE, 0)).unwrap();
            let stream = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            let (_other, _) = listener.accept().unwrap();
            let tcp = Tcp::start(Some(Route::loopback()), move |shared| {
                Route::fail_once(after);
                call(|| Ok(stream.try_clone().unwrap()), shared);
            })
            .unwrap();
            assert_lost(tcp);
        }
    }

    #[test]
    fn route_loss_at_accept_talk_entry_and_reading_ends_the_host() {
        for after in [0, 1, 2] {
            let listener = TcpListener::bind((HERE, 0)).unwrap();
            listener.set_nonblocking(true).unwrap();
            let mut other = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            other.write_all(&framed(&hello())).unwrap();
            let tcp = Tcp::start(Some(Route::loopback()), move |shared| {
                Route::fail_once(after);
                listen(&listener, HERE, shared);
            })
            .unwrap();
            assert_lost(tcp);
        }
    }

    // Keep the other socket alive. An EOF or a failed write before the first
    // heartbeat must end the worker even if the next probe would succeed.
    fn active_tunnel(host: bool, writer: Option<usize>) -> (Tcp, TcpStream) {
        let listener = TcpListener::bind((HERE, 0)).unwrap();
        let mut peer = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let inject = move |shared: &Shared, probes_before_eof| {
            if let Some(after) = writer {
                shared.writer_probe.set(after).unwrap();
                Route::fail_once(usize::MAX);
            } else {
                Route::fail_once(probes_before_eof);
            }
        };
        let mut link = if host {
            listener.set_nonblocking(true).unwrap();
            peer.write_all(&framed(&hello())).unwrap();
            Tcp::start(Some(Route::loopback()), move |shared| {
                inject(shared, 2);
                listen(&listener, HERE, shared);
            })
            .unwrap()
        } else {
            let (other, _) = listener.accept().unwrap();
            let stream = std::mem::replace(&mut peer, other);
            Tcp::start(Some(Route::loopback()), move |shared| {
                inject(shared, 1);
                call(|| Ok(stream.try_clone().unwrap()), shared);
            })
            .unwrap()
        };
        wait(&mut link, "active tunnel", |e| *e == Event::Opened);
        (link, peer)
    }

    fn early_break(host: bool, writer: Option<usize>) {
        let (mut tcp, peer) = active_tunnel(host, writer);
        if let Some(after) = writer {
            if after == 1 {
                let line = hold(&tcp.shared.line);
                line.as_ref()
                    .unwrap()
                    .stream
                    .shutdown(Shutdown::Write)
                    .unwrap();
            }
            tcp.send(hello());
        } else {
            peer.shutdown(Shutdown::Write).unwrap();
        }
        let deadline = Instant::now() + BEAT / 2;
        while !tcp.worker.as_ref().unwrap().is_finished() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(2));
        }
        let mut last = None;
        while let Some(e) = tcp.next() {
            last = Some(e);
        }
        assert_eq!(last, Some(Event::Failed(tailscale::LOST)));
        assert!(tcp.worker.as_ref().unwrap().is_finished());
        assert!(hold(&tcp.shared.line).is_none());
        assert_eq!(tcp.sent(), 0);
    }

    #[test]
    fn early_tunnel_eof_ends_host() {
        early_break(true, None);
    }

    #[test]
    fn early_tunnel_eof_ends_joiner() {
        early_break(false, None);
    }

    #[test]
    fn early_tunnel_write_error_ends_host() {
        early_break(true, Some(1));
    }

    #[test]
    fn early_tunnel_write_error_ends_joiner() {
        early_break(false, Some(1));
    }

    #[test]
    fn early_tunnel_loss_prevents_a_send() {
        early_break(true, Some(0));
    }

    #[test]
    fn a_socket_error_revokes_only_a_changed_tunnel() {
        let setup = || Shared {
            tunnel: Some(Route::loopback()),
            ..Shared::default()
        };
        for kind in [
            ErrorKind::ConnectionAborted,
            ErrorKind::ConnectionReset,
            ErrorKind::NetworkDown,
            ErrorKind::Other,
        ] {
            let active = setup();
            Route::fail_once(usize::MAX);
            assert!(matches!(active.socket_error(&kind.into()), Failure::Setup));
            assert!(active.current());
            Route::fail_once(0);
            assert!(matches!(
                active.socket_error(&kind.into()),
                Failure::RouteLost
            ));
            assert!(Route::loopback().current(), "the next probe recovers");
            assert!(!active.current(), "the old pairing stays revoked");
        }
        let unavailable = ErrorKind::AddrNotAvailable.into();
        assert!(matches!(
            setup().socket_error(&unavailable),
            Failure::RouteLost
        ));
        assert!(matches!(
            Shared::default().socket_error(&unavailable),
            Failure::Setup
        ));
    }

    #[test]
    fn a_greeting_timeout_checks_the_tunnel_before_retrying() {
        let listener = TcpListener::bind((HERE, 0)).unwrap();
        let stream = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (_other, _) = listener.accept().unwrap();
        stream.set_read_timeout(Some(GLANCE)).unwrap();
        let shared = Shared {
            tunnel: Some(Route::loopback()),
            ..Shared::default()
        };
        Route::fail_once(0);
        let end = read(
            &stream,
            1,
            vec![],
            Duration::ZERO,
            &mut Patience::new(),
            &mut || {},
            &shared,
        );
        assert!(matches!(end, Err(Failure::RouteLost)));
        assert!(shared.lost());
    }

    #[test]
    fn a_trusted_tunnel_reconnects_after_an_ordinary_hangup() {
        let listener = TcpListener::bind((HERE, 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let at = listener.local_addr().unwrap();
        let route = Route::loopback();
        let mut host = Tcp::start(Some(route), move |shared| {
            Route::fail_once(usize::MAX);
            listen(&listener, HERE, shared);
        })
        .unwrap();
        let mut guest = Tcp::start(Some(route), move |shared| {
            Route::fail_once(usize::MAX);
            call(
                || route.dial(|| TcpStream::connect_timeout(&at, ANSWER)),
                shared,
            );
        })
        .unwrap();
        for round in 1..=2 {
            wait(&mut guest, "host", |e| *e == Event::Opened);
            guest.send(hello());
            wait(&mut host, "guest", |e| *e == Event::Opened);
            host.send(word(round));
            wait(&mut guest, "reply", |e| *e == Event::Message(word(round)));
            if round == 1 {
                guest.hang_up();
                for link in [&mut guest, &mut host] {
                    wait(link, "ordinary close", |e| *e == Event::Closed);
                    assert!(!link.shared.lost());
                }
            }
        }
    }

    #[test]
    fn gondola_round_trip_over_loopback() {
        crate::net::tests::ride_together(|| {
            let (server, at) = host();
            let guest = join(&at);
            Some([Box::new(server), Box::new(guest)])
        });
    }

    #[test]
    fn messages_go_both_ways_and_a_game_that_ends_is_noticed_and_may_come_back() {
        let (mut host, at) = host();
        for round in [100, 200] {
            let mut guest = meet(&mut host, &at);
            for i in 0..50 {
                host.send(word(round + i));
                guest.send(word(round + 1000 + i));
            }
            let last = |n| move |e: &Event| *e == Event::Message(word(n));
            wait(&mut guest, "word", last(round + 49));
            wait(&mut host, "word", last(round + 1049));
            drop(guest);
            wait(&mut host, "end", |e| *e == Event::Closed);
        }
        // And the other way round.
        let mut guest = meet(&mut host, &at);
        host.hang_up();
        wait(&mut guest, "end", |e| *e == Event::Closed);
        wait(&mut guest, "second call", |e| *e == Event::Opened);
    }

    #[test]
    fn noise_ends_a_conversation_and_not_the_game() {
        let (mut host, at) = host();
        let mut rng = Pcg32::new(3, 5);
        for i in 0..8 {
            let mut stream = TcpStream::connect(&at).unwrap();
            let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
            // Half of them say hello first.
            let known = i % 2 == 0;
            if known {
                stream.write_all(&framed(&hello())).unwrap();
                wait(&mut host, "guest", |e| *e == Event::Opened);
            }
            let noise: Vec<u8> = match i / 2 {
                // A message far too long, and more small ones than anybody sends.
                0 => [0xff; 70_000].into(),
                1 => [1, 0, 3].repeat(60_000),
                // Cut off in the middle.
                2 => vec![200, 0, 1, 2, 3],
                _ => (0..60_000).map(|_| rng.next_u32() as u8).collect(),
            };
            let _ = stream.write_all(&noise);
            if known {
                drop(stream);
                wait(&mut host, "end", |e| *e == Event::Closed);
            }
            assert!(hold(&host.shared.inbox).len() <= WAITING);
        }
        let _guest = meet(&mut host, &at);
    }

    fn other_version() -> Vec<u8> {
        let mut out = hello();
        out[5] ^= 0xff;
        out
    }

    /// Both hear of it, and the place stays free.
    #[test]
    fn another_version_gets_an_answer_and_no_place() {
        let (mut host, at) = host();
        let mut stream = TcpStream::connect(&at).unwrap();
        stream.write_all(&framed(&other_version())).unwrap();
        let mut answer = vec![];
        stream.read_to_end(&mut answer).unwrap();
        assert_eq!(answer, framed(&version()));
        // The other game reads it as we would read the one of the other game.
        let mut theirs = version();
        theirs[5] ^= 0xff;
        assert_eq!(Word::of(&theirs), Word::Version);
        let failed = |e: &Event| {
            assert_ne!(*e, Event::Opened);
            matches!(e, Event::Failed(why) if why.contains("another version"))
        };
        wait(&mut host, "word", failed);
        assert!(hold(&host.shared.line).is_none());
    }

    #[test]
    fn too_many_messages_are_not_even_kept_and_calling_again_does_not_help() {
        let mut patience = Patience::new();
        let start = Instant::now();
        let mut allowed = |seconds: f64, count: usize| {
            let now = start + Duration::from_secs_f64(seconds);
            (0..count).take_while(|_| patience.allows(now)).count() as f64
        };
        let burst = allowed(0., 10_000);
        assert!((BURST - 1. ..=BURST + 1.).contains(&burst));
        assert!(allowed(1., 10_000) <= FLOOD + 1.);
        // Nobody who plays comes near it, also not after a stall.
        assert_eq!(allowed(10., 150), 150.);
        assert!((0..600).all(|i| allowed(10. + f64::from(i) * 0.05, 2) == 2.));
    }

    #[test]
    fn a_message_may_come_in_any_pieces() {
        let mut stream = vec![];
        for i in 0..200_u16 {
            stream.extend((i % 7 * 50).to_le_bytes());
            stream.extend(vec![i as u8; usize::from(i % 7 * 50)]);
        }
        for size in [1, 2, 3, 77, 4096] {
            let (mut cutter, mut got) = (Cutter::default(), 0);
            for piece in stream.chunks(size) {
                let done = cutter.cut(piece, |m| {
                    assert_eq!(m.len(), got % 7 * 50);
                    assert!(m.iter().all(|b| *b == got as u8));
                    got += 1;
                    Ok(())
                });
                assert!(done.is_ok() && cutter.held.len() < LONGEST + 2);
            }
            assert_eq!(got, 200);
        }
    }

    #[test]
    fn only_the_own_network_counts() {
        let ip = |text: &str| text.parse::<Ipv4Addr>().unwrap();
        for (other, same) in [
            ("192.168.4.20", true),
            // One network of a router that gives out four times as many.
            ("192.168.7.1", true),
            ("192.168.8.1", false),
            ("192.168.1.20", false),
            ("10.1.2.3", false),
            ("127.0.0.1", false),
            ("100.71.1.5", false),
            ("8.8.8.8", false),
        ] {
            assert_eq!(near(ip("192.168.4.7"), ip(other)), same, "{other}");
            // Exercise the real LAN gate without calling a neighbour in this test.
            let join = Tcp::local_peer(|| Some(Ipv4Addr::new(192, 168, 4, 7)), other);
            assert_eq!(join.is_ok(), same, "{other}");
        }
        // No network at all, or one that is not private.
        assert!(Tcp::join_from(|| None, "192.168.4.20").is_err());
        assert!(reach(|| None, "192.168.4.20:9".parse().unwrap()).is_err());
        // Names, other kinds of addresses and slips of the hand.
        for not in [
            "",
            "some-mac.local",
            "example.com:47811",
            "127.0.0.1:99999",
            "127.0.0.1:0",
            "127.0.0",
            "fe80::1",
            "[::1]:47811",
            "::ffff:127.0.0.1",
        ] {
            assert!(Tcp::join_from(|| Some(HERE), not).is_err(), "{not}");
        }
    }

    #[test]
    fn nothing_is_said_through_another_network() {
        let listener = TcpListener::bind((HERE, 0)).unwrap();
        let SocketAddr::V4(at) = listener.local_addr().unwrap() else {
            panic!("not IPv4");
        };
        assert!(reach(|| Some(HERE), at).is_ok());
        listener.accept().unwrap();
        // The way there starts at another address than the one of the home network.
        // The other side does not even notice.
        assert!(reach(|| Some(Ipv4Addr::new(127, 0, 1, 1)), at).is_err());
        listener.set_nonblocking(true).unwrap();
        assert_eq!(listener.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
    }
}
