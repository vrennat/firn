//! A plain ordered connection between two machines on the same network, with
//! nothing but the standard library. Two threads do all the waiting, so the
//! game never does.
//!
//! On the wire each message has its length before it, two bytes. A length of
//! nothing means "still here".
//!
//! Only the network counts that this machine uses for everything else, and only if
//! it has private addresses. A game listens on its own address there and nowhere
//! else, and lets in or calls only its neighbours, see [`near`]. Anything farther
//! away is for the version with a server, which does not exist yet.

use std::{
    collections::VecDeque,
    io::{ErrorKind, Read, Write},
    net::{
        IpAddr, Ipv4Addr, Shutdown, SocketAddr, SocketAddrV4, TcpListener, TcpStream, UdpSocket,
    },
    sync::{
        Arc, Mutex, MutexGuard, PoisonError, TryLockError,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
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

    fn over(&self) -> bool {
        self.over.load(Relaxed)
    }

    /// Ends the conversation going on, or only the one with the number `talk`.
    fn hang_up(&self, talk: Option<u64>) {
        let mut line = hold(&self.line);
        let ends = |l: &mut Line| talk.is_none_or(|t| t == l.talk);
        let line = line.take_if(ends);
        if let Some(line) = line {
            let _ = line.stream.shutdown(Shutdown::Both);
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
        let own = own_address().ok_or("hosting needs a home network, and this Mac is on none")?;
        Self::host_at(own, port)
    }

    fn host_at(own: Ipv4Addr, port: u16) -> Result<(Self, SocketAddr), String> {
        let cannot = |e: std::io::Error| match e.kind() {
            ErrorKind::AddrInUse => "another game on this machine is already hosting".into(),
            _ => format!("cannot host a game: {e}"),
        };
        let listener = TcpListener::bind((own, port)).map_err(cannot)?;
        listener.set_nonblocking(true).map_err(cannot)?;
        // Callers behind a router get no answer, not even to their call.
        listener.set_ttl(HOPS).map_err(cannot)?;
        let at = listener.local_addr().map_err(cannot)?;
        let host = Self::start(move |shared| listen(&listener, own, shared))?;
        Ok((host, at))
    }

    /// Calls `address`, numbers with or without a port, again and again until
    /// somebody answers. There are no names, because looking one up can take any
    /// time and asks others.
    pub fn join(address: &str) -> Result<Self, String> {
        Self::join_from(own_address, address)
    }

    fn join_from(own: fn() -> Option<Ipv4Addr>, address: &str) -> Result<Self, String> {
        let address = address.trim();
        let at = (address.parse::<SocketAddrV4>())
            .or_else(|_| address.parse().map(|ip| SocketAddrV4::new(ip, PORT)))
            .map_err(|_| "--join needs the numbers the other game shows, like 192.168.1.20")?;
        if !own().is_some_and(|own| near(own, *at.ip())) {
            return Err(format!("{at} is not on the home network of this Mac"));
        }
        if at.port() == 0 {
            return Err(format!("{at} has no port"));
        }
        Self::start(move |shared| call(own, at, shared))
    }

    fn start(work: impl FnOnce(&Shared) + Send + 'static) -> Result<Self, String> {
        let shared = Arc::new(Shared::default());
        let own = shared.clone();
        let worker = thread::Builder::new()
            .name("network".into())
            .spawn(move || work(&own))
            .map_err(|e| format!("cannot start the network: {e}"))?;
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

    fn hear(&mut self) -> Said {
        if self.late() {
            return Said::End;
        }
        let mut some = [0; 2 * LONGEST];
        while self.held.len() < some.len() {
            match self.stream.read(&mut some) {
                Ok(0) => return Said::End,
                Ok(count) => self.held.extend_from_slice(&some[..count]),
                Err(e) => match e.kind() {
                    ErrorKind::WouldBlock => break,
                    ErrorKind::Interrupted => {}
                    _ => return Said::End,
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
        if whole.is_err() {
            return Said::End;
        }
        match word {
            Some(Word::Greeting) => Said::Hello,
            Some(Word::Version) => Said::OtherVersion,
            Some(_) => Said::End,
            None => Said::Nothing,
        }
    }

    /// Tells a game of another version which one this is. It stays until it hangs
    /// up or is late, because closing at once could take the answer away again.
    fn turn_down(&mut self) {
        self.told = true;
        let answer = version();
        let mut bytes = (answer.len() as u16).to_le_bytes().to_vec();
        bytes.extend(answer);
        // It does not wait, and a new connection has room for a few bytes.
        let _ = self.stream.write_all(&bytes);
        let _ = self.stream.shutdown(Shutdown::Write);
    }
}

const CLOSED: &str = "Nobody can connect to this Mac";

/// All who call now. It ends even if they never stop.
fn knocks(
    listener: &TcpListener,
) -> impl Iterator<Item = std::io::Result<(TcpStream, SocketAddr)>> {
    let end = Instant::now() + KNOCKS;
    std::iter::from_fn(move || {
        let next = listener.accept();
        let none = matches!(&next, Err(e) if e.kind() == ErrorKind::WouldBlock);
        (!none && Instant::now() < end).then_some(next)
    })
}

fn listen(listener: &TcpListener, own: Ipv4Addr, shared: &Shared) {
    let mut patience = Patience::new();
    let mut waiting: Vec<Caller> = Vec::with_capacity(ROOM);
    let mut told = None;
    let mut number = 0;
    while !shared.over() {
        let mut trouble = None;
        for knock in knocks(listener) {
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
            if !near(own, from) || stream.set_nonblocking(true).is_err() {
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
            match caller.hear() {
                Said::End => continue,
                Said::OtherVersion => {
                    trouble = Some(OTHER_VERSION);
                    caller.turn_down();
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
            .filter_map(|mut caller| match caller.hear() {
                Said::Hello if guest.is_none() => {
                    guest = Some(caller);
                    None
                }
                Said::OtherVersion => {
                    trouble = Some(OTHER_VERSION);
                    caller.turn_down();
                    Some(caller)
                }
                Said::End => None,
                Said::Hello | Said::Nothing => Some(caller),
            })
            .collect();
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
                knocks(listener).take_while(Result::is_ok).for_each(drop);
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
            told = done.is_err().then_some(CLOSED);
            if let Some(why) = told {
                shared.tell(number, Event::Failed(why));
            }
        }
        thread::sleep(GLANCE / 2);
    }
}

fn call(own: fn() -> Option<Ipv4Addr>, at: SocketAddrV4, shared: &Shared) {
    let mut patience = Patience::new();
    let mut told = None;
    let mut number = 0;
    while !shared.over() {
        number += 1;
        // A machine that is asleep now may be there later, so nothing here is final.
        let trouble = match reach(own, at) {
            Ok(stream) => match talk(
                &stream,
                number,
                vec![],
                ANSWERED,
                &mut patience,
                &mut || (),
                shared,
            ) {
                Ok(()) => None,
                Err(_) => Some("The connection to your friend could not be set up"),
            },
            Err(why) => Some(why),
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
    const AWAY: &str = "That address is not on the home network of this Mac";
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
) -> std::io::Result<()> {
    stream.set_nonblocking(false)?;
    stream.set_nodelay(true)?;
    stream.set_ttl(HOPS)?;
    stream.set_read_timeout(Some(GLANCE))?;
    stream.set_write_timeout(Some(SILENCE))?;
    let closing = stream.try_clone()?;
    let (line, unsent) = sync_channel(UNSENT);
    thread::scope(|threads| {
        thread::Builder::new()
            .name("network writer".into())
            .spawn_scoped(threads, move || write(stream, &unsent, shared))?;
        *hold(&shared.line) = Some(Line {
            talk: number,
            unsent: line,
            stream: closing,
        });
        // The game may have ended in between, with nobody left to hang up.
        if !shared.over() {
            shared.tell(number, Event::Opened);
            let end = read(stream, number, held, first, patience, meanwhile, shared);
            shared.tell(number, end);
        }
        // The writer notices either of these, and nothing goes on before it has.
        let _ = stream.shutdown(Shutdown::Both);
        hold(&shared.line).take();
        Ok(())
    })
}

fn write(mut stream: &TcpStream, unsent: &Receiver<Vec<u8>>, shared: &Shared) {
    loop {
        let message = match unsent.recv_timeout(BEAT) {
            Ok(message) => message,
            Err(RecvTimeoutError::Timeout) => vec![],
            Err(RecvTimeoutError::Disconnected) => break,
        };
        let mut bytes = (message.len() as u16).to_le_bytes().to_vec();
        bytes.extend(message);
        if stream.write_all(&bytes).is_err() {
            break;
        }
        shared.sent.fetch_add(bytes.len() as u64, Relaxed);
    }
    let _ = stream.shutdown(Shutdown::Both);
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
) -> Event {
    let mut glanced = Instant::now();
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
            return end;
        }
        if now - glanced > GLANCE {
            glanced = now;
            meanwhile();
        }
        match stream.read(&mut some) {
            Ok(0) => return end,
            Ok(count) => {
                held.extend_from_slice(&some[..count]);
                heard = Instant::now();
            }
            Err(e) => match e.kind() {
                ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted => {}
                _ => return end,
            },
        }
    }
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

    #[test]
    fn nothing_piles_up_when_one_side_does_not_look() {
        let (mut host, at) = host();
        let mut guest = join(&at);
        wait(&mut guest, "host", |e| *e == Event::Opened);
        guest.send(hello());
        for i in 0..590 {
            guest.send(word(i));
            thread::sleep(Duration::from_millis(1));
        }
        thread::sleep(Duration::from_millis(300));
        assert!(hold(&host.shared.inbox).len() <= WAITING);
        // The start is kept and the latest is there.
        assert_eq!(host.next(), Some(Event::Opened));
        wait(&mut host, "latest", |e| *e == Event::Message(word(589)));
    }

    /// Only a few of one address may wait, and here all have the same.
    #[test]
    fn a_friend_gets_in_past_silent_callers() {
        let (mut host, at) = host();
        let _crowd: Vec<_> = (0..12)
            .map(|i| {
                let mut stream = TcpStream::connect(&at).unwrap();
                // Nothing, signs of life, or the start of a message.
                let _ = stream.write_all([&[][..], &[0; 6], &[9, 0, 1]][i % 3]);
                stream
            })
            .collect();
        let since = Instant::now();
        let mut guest = join(&at);
        loop {
            if guest.next() == Some(Event::Opened) {
                guest.send(hello());
            }
            if host.next() == Some(Event::Opened) {
                break;
            }
            assert!(since.elapsed() < Duration::from_secs(5), "still outside");
            thread::sleep(Duration::from_millis(2));
        }
        println!("in after {:.2} s", since.elapsed().as_secs_f64());
    }

    /// Three who greet once and say nothing more, two of them while the first has the
    /// place, and then a friend.
    #[test]
    fn greetings_that_lay_around_earn_no_place() {
        let (mut host, at) = host();
        let call = || {
            let mut stream = TcpStream::connect(&at).unwrap();
            stream.write_all(&framed(&hello())).unwrap();
            stream
        };
        let _first = call();
        wait(&mut host, "caller", |e| *e == Event::Opened);
        let _others = [call(), call()];
        let took = welcome(&mut host, &at);
        println!("in after {:.2} s", took.as_secs_f64());
        assert!(took < SILENCE + AGAIN * 2, "{took:?}");
    }

    #[test]
    fn a_greeting_that_comes_too_late_opens_nothing() {
        let (mine, theirs) = {
            let listener = TcpListener::bind((HERE, 0)).unwrap();
            let theirs = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            (listener.accept().unwrap().0, theirs)
        };
        mine.set_nonblocking(true).unwrap();
        let mut caller = Caller {
            stream: mine,
            from: HERE,
            since: Instant::now(),
            held: vec![],
            told: false,
        };
        assert_eq!(caller.hear(), Said::Nothing);
        (&theirs).write_all(&framed(&hello())).unwrap();
        thread::sleep(FIRST + GLANCE);
        assert_eq!(caller.hear(), Said::End);
    }

    /// The game does not look, and what comes later would push it out of the list.
    #[test]
    fn nonsense_is_not_forgotten() {
        let (mut host, at) = host();
        let mut stream = TcpStream::connect(&at).unwrap();
        stream.write_all(&framed(&hello())).unwrap();
        wait(&mut host, "guest", |e| *e == Event::Opened);
        let mut all = framed(&[9]);
        (0..256).for_each(|_| all.extend(framed(&Message::Away.bytes())));
        all.extend(framed(&hello()));
        stream.write_all(&all).unwrap();
        thread::sleep(GLANCE * 5);
        assert!(hold(&host.shared.line).is_none());
        assert_eq!(
            std::iter::from_fn(|| host.next()).last(),
            Some(Event::Closed)
        );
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

    /// The player who joins sees why, all the time, and not only that the host is gone.
    #[test]
    fn a_guest_is_told_that_the_host_has_another_version() {
        let listener = TcpListener::bind((HERE, 0)).unwrap();
        let at = listener.local_addr().unwrap().to_string();
        thread::spawn(move || {
            // As a host of another version does.
            for stream in listener.incoming().map_while(Result::ok) {
                let mut caller = Caller {
                    stream,
                    from: HERE,
                    since: Instant::now(),
                    held: vec![],
                    told: false,
                };
                let mut answer = version();
                answer[5] ^= 0xff;
                let _ = caller.stream.read(&mut [0; 512]);
                let _ = caller.stream.write_all(&framed(&answer));
            }
        });
        let game = crate::net::tests::game(crate::net::tests::start(8.));
        let mut net = crate::net::Net::new(Box::new(join(&at)), "Calling".into());
        let since = Instant::now();
        let mut told = 0;
        while since.elapsed() < Duration::from_millis(3500) {
            let line = net.frame(&game, since.elapsed().as_secs_f64()).line;
            if line == OTHER_VERSION {
                told += 1;
            } else {
                assert_eq!(told, 0, "then: {line}");
            }
            thread::sleep(Duration::from_millis(17));
        }
        assert!(told > 100, "{told}");
    }

    /// Everybody but a friend, each calling again as soon as they are hung up on, for
    /// as long as the friend is outside. Not here: whoever greets well and stays, who
    /// is a guest like any other.
    #[test]
    fn a_friend_gets_in_past_every_kind_of_caller() {
        type Ways = &'static [fn(&mut TcpStream) -> std::io::Result<()>];
        fn hold_on(stream: &mut TcpStream) -> std::io::Result<()> {
            // Until the host hangs up.
            stream.read_to_end(&mut vec![]).map(|_| ())
        }
        /// Who does not even wait could call so often that this machine runs out of
        /// ports, and then nobody calls any more. This is still 200 times a second.
        fn pause() -> std::io::Result<()> {
            thread::sleep(GLANCE / 20);
            Ok(())
        }
        fn silent(stream: &mut TcpStream) -> std::io::Result<()> {
            hold_on(stream)
        }
        fn alive(stream: &mut TcpStream) -> std::io::Result<()> {
            loop {
                stream.write_all(&[0; 2])?;
                thread::sleep(GLANCE);
            }
        }
        fn slow(stream: &mut TcpStream) -> std::io::Result<()> {
            for byte in framed(&hello()) {
                stream.write_all(&[byte])?;
                thread::sleep(GLANCE);
            }
            hold_on(stream)
        }
        fn other(stream: &mut TcpStream) -> std::io::Result<()> {
            stream.write_all(&framed(&other_version()))?;
            hold_on(stream)
        }
        /// And does not even listen.
        fn other_and_away(stream: &mut TcpStream) -> std::io::Result<()> {
            stream.write_all(&framed(&other_version()))?;
            pause()
        }
        fn nonsense(stream: &mut TcpStream) -> std::io::Result<()> {
            stream.write_all(&framed(&[9, 9, 9]))?;
            hold_on(stream)
        }
        fn too_long(stream: &mut TcpStream) -> std::io::Result<()> {
            stream.write_all(&[0xff; 9000])?;
            hold_on(stream)
        }
        fn away(stream: &mut TcpStream) -> std::io::Result<()> {
            stream.write_all(&framed(&hello()))?;
            pause()
        }
        fn hello_and_nonsense(stream: &mut TcpStream) -> std::io::Result<()> {
            stream.write_all(&[framed(&hello()), framed(&[9])].concat())?;
            hold_on(stream)
        }
        fn flood(stream: &mut TcpStream) -> std::io::Result<()> {
            stream.write_all(&framed(&hello()).repeat(2000))?;
            hold_on(stream)
        }
        let table: [(&str, usize, Ways); 13] = [
            ("nobody", 0, &[]),
            ("silent", 2, &[silent]),
            ("silent, many of them", 12, &[silent]),
            ("only signs of life", 4, &[alive]),
            ("slow", 4, &[slow]),
            ("another version", 1, &[other]),
            ("another version, many", 12, &[other]),
            ("another version that leaves", 4, &[other_and_away]),
            ("nonsense", 4, &[nonsense, too_long]),
            ("greets and leaves", 1, &[away]),
            ("greets and talks nonsense", 1, &[hello_and_nonsense]),
            ("greets and floods", 1, &[flood]),
            (
                "one of each",
                9,
                &[
                    silent,
                    alive,
                    slow,
                    other,
                    other_and_away,
                    nonsense,
                    too_long,
                    away,
                    hello_and_nonsense,
                ],
            ),
        ];
        let mut late = vec![];
        for (name, count, ways) in table {
            for _ in 0..3 {
                let (mut host, at) = host();
                let over = AtomicBool::new(false);
                let took = thread::scope(|threads| {
                    for i in 0..count {
                        let (way, at, over) = (ways[i % ways.len()], &at, &over);
                        threads.spawn(move || {
                            while !over.load(Relaxed) {
                                let Ok(mut stream) = TcpStream::connect(at) else {
                                    thread::sleep(GLANCE / 10);
                                    continue;
                                };
                                let _ = stream.set_read_timeout(Some(BEAT * 2));
                                let _ = way(&mut stream);
                            }
                        });
                    }
                    thread::sleep(GLANCE * 3);
                    let took = welcome(&mut host, &at);
                    over.store(true, Relaxed);
                    // Those who hold on are hung up on.
                    drop(host);
                    took
                });
                println!("{name}: in after {:.2} s", took.as_secs_f64());
                if took > Duration::from_secs(2) {
                    late.push((name, took));
                }
            }
        }
        assert!(late.is_empty(), "{late:?}");
    }

    /// How long a friend takes to get in, who calls as a game does.
    fn welcome(host: &mut Tcp, at: &str) -> Duration {
        let since = Instant::now();
        let mut guest = join(at);
        while since.elapsed() < Duration::from_secs(20) {
            if guest.next() == Some(Event::Opened) {
                guest.send(word(5));
            }
            if host.next() == Some(Event::Message(word(5))) {
                break;
            }
            thread::sleep(Duration::from_millis(2));
        }
        since.elapsed()
    }

    #[test]
    fn only_a_greeting_keeps_the_place() {
        let (mut host, at) = host();
        let mut stream = TcpStream::connect(&at).unwrap();
        stream.write_all(&framed(&hello())).unwrap();
        wait(&mut host, "guest", |e| *e == Event::Opened);
        // The game looks at none of this, as if its window were hidden.
        let since = Instant::now();
        let mut kept = 0;
        while since.elapsed() < GREETED + BEAT * 5 {
            let gone = stream.write_all(&framed(&Message::Away.bytes())).is_err();
            if hold(&host.shared.line).is_none() || gone {
                break;
            }
            thread::sleep(GLANCE);
            kept += 1;
            if kept == 20 {
                stream.write_all(&framed(&hello())).unwrap();
            }
        }
        let gone = since.elapsed().as_secs_f64();
        let most = GREETED.as_secs_f64();
        assert!((most + 1.5..most + 3.).contains(&gone), "{gone} s");
    }

    /// The game heard of the first caller only, and the second one is there.
    #[test]
    fn what_is_meant_for_an_old_caller_does_not_reach_the_next() {
        let (mut host, at) = host();
        let call = || {
            let mut stream = TcpStream::connect(&at).unwrap();
            stream.write_all(&framed(&hello())).unwrap();
            stream
        };
        let first = call();
        wait(&mut host, "caller", |e| *e == Event::Opened);
        drop(first);
        let mut second = call();
        let end = Instant::now() + Duration::from_secs(5);
        let there = |host: &Tcp| {
            hold(&host.shared.line)
                .as_ref()
                .is_some_and(|l| l.talk == 2)
        };
        while !there(&host) {
            assert!(Instant::now() < end, "no second caller");
            thread::sleep(Duration::from_millis(5));
        }
        host.send(word(7));
        host.hang_up();
        second.set_read_timeout(Some(BEAT * 3)).unwrap();
        let mut some = [1; 2];
        second.read_exact(&mut some).unwrap();
        assert_eq!(some, [0; 2], "only a sign of life");
        // Once the game knows of the second one, both work again.
        wait(&mut host, "caller", |e| *e == Event::Opened);
        host.send(word(7));
        let mut some = vec![0; framed(&word(7)).len()];
        second.read_exact(&mut some).unwrap();
        assert_eq!(some, framed(&word(7)));
        host.hang_up();
        wait(&mut host, "end", |e| *e == Event::Closed);
    }

    #[test]
    fn a_game_that_ends_leaves_no_thread_and_no_port_behind() {
        for _ in 0..3 {
            let (mut host, at) = host();
            let guest = meet(&mut host, &at);
            for link in [guest, host] {
                let shared = link.shared.clone();
                let since = Instant::now();
                drop(link);
                assert!(since.elapsed() < ANSWER + Duration::from_millis(500));
                assert_eq!(Arc::strong_count(&shared), 1);
            }
            assert!(TcpStream::connect(&at).is_err());
        }
    }

    #[test]
    fn a_game_that_ends_does_not_call_once_more() {
        let listener = TcpListener::bind((HERE, 0)).unwrap();
        let guest = join(&listener.local_addr().unwrap().to_string());
        drop(listener.accept().unwrap());
        // It waits to call again.
        thread::sleep(AGAIN / 2);
        drop(guest);
        listener.set_nonblocking(true).unwrap();
        assert!(listener.accept().is_err());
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
    fn a_caller_learns_why_nobody_answers() {
        let (host, at) = host();
        drop(host);
        let mut guest = join(&at);
        wait(
            &mut guest,
            "reason",
            |e| matches!(e, Event::Failed(why) if why.contains("hosting")),
        );
        // Once is enough.
        thread::sleep(AGAIN * 2 + GLANCE * 3);
        assert_eq!(guest.next(), None);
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
    fn a_host_listens_on_one_address_and_its_answers_pass_no_router() {
        let listener = TcpListener::bind((HERE, 0)).unwrap();
        listener.set_ttl(HOPS).unwrap();
        let _caller = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        // So it is also in the answer to the call.
        assert_eq!(listener.accept().unwrap().0.ttl().unwrap(), HOPS);
        // A real host is on the home network, or there is none.
        if let Some(own) = own_address() {
            assert!(own.is_private());
            // Another test may have the same port here, but not every time.
            let elsewhere = (0..5).any(|_| {
                let (_host, at) = Tcp::host_at(own, 0).unwrap();
                assert_eq!(at.ip(), IpAddr::V4(own));
                TcpStream::connect((HERE, at.port())).is_err()
            });
            assert!(elsewhere);
        } else {
            assert!(Tcp::host(0).is_err());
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
            let join = Tcp::join_from(|| Some(Ipv4Addr::new(192, 168, 4, 7)), other);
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
