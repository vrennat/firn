//! A plain ordered connection between two machines on the same network, with
//! nothing but the standard library. Two threads do all the waiting, so the
//! game never does.
//!
//! On the wire each message has its length before it, two bytes. A length of
//! nothing means "still here".
//!
//! Only private addresses are let in or called, given as numbers, and no packet is
//! passed on by a router. Anything farther away is for the version with a server,
//! which does not exist yet.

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

use super::{Event, Link, wire::LONGEST};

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
/// How long a call waits for an answer. The end of a game waits for it too.
const ANSWER: Duration = Duration::from_secs(1);
/// Messages one may send in a second, and how many more at once after a stall. A
/// game that plays sends 21, and nobody stays connected through a longer stall
/// than [`SILENCE`].
const FLOOD: f64 = 200.;
const BURST: f64 = 600.;
/// A packet is thrown away by the first router it comes to.
const HOPS: u32 = 1;

/// Whether an address belongs to this machine or is one for local networks.
fn is_local(ip: Ipv4Addr) -> bool {
    ip.is_private() || ip.is_loopback() || ip.is_link_local()
}

/// The address others on the network reach this machine by. Nothing is sent to
/// find out.
pub fn own_address() -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind(("0.0.0.0", 0)).ok()?;
    // An address for examples, which leads nowhere.
    socket.connect(("192.0.2.1", 9)).ok()?;
    let IpAddr::V4(ip) = socket.local_addr().ok()?.ip() else {
        return None;
    };
    (is_local(ip) && !ip.is_loopback()).then_some(ip)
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
        let cannot = |e: std::io::Error| match e.kind() {
            ErrorKind::AddrInUse => "another game on this machine is already hosting".into(),
            _ => format!("cannot host a game: {e}"),
        };
        let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, port)).map_err(cannot)?;
        listener.set_nonblocking(true).map_err(cannot)?;
        // Callers behind a router get no answer, not even to their call.
        listener.set_ttl(HOPS).map_err(cannot)?;
        let at = listener.local_addr().map_err(cannot)?;
        let host = Self::start(move |shared| listen(&listener, shared))?;
        Ok((host, at))
    }

    /// Calls `address`, numbers with or without a port, again and again until
    /// somebody answers. There are no names, because looking one up can take any
    /// time and asks others.
    pub fn join(address: &str) -> Result<Self, String> {
        let address = address.trim();
        let at = (address.parse::<SocketAddrV4>())
            .or_else(|_| address.parse().map(|ip| SocketAddrV4::new(ip, PORT)))
            .map_err(|_| "--join needs the numbers the other game shows, like 192.168.1.20")?;
        if !is_local(*at.ip()) {
            return Err(format!("{at} is not on this network"));
        }
        if at.port() == 0 {
            return Err(format!("{at} has no port"));
        }
        Self::start(move |shared| call(at, shared))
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

fn listen(listener: &TcpListener, shared: &Shared) {
    let mut patience = Patience::new();
    let mut talks = 1..;
    while !shared.over() {
        if let Ok((stream, SocketAddr::V4(from))) = listener.accept()
            && is_local(*from.ip())
            && let Some(number) = talks.next()
        {
            // One that cannot begin is over. Whoever called will call again.
            let _ = talk(&stream, number, &mut patience, shared);
        }
        // Nobody new more often than this.
        thread::sleep(GLANCE);
    }
}

fn call(at: SocketAddrV4, shared: &Shared) {
    let mut patience = Patience::new();
    let mut told = None;
    for number in 1.. {
        // A machine that is asleep now may be there later, so nothing here is final.
        let trouble = match TcpStream::connect_timeout(&at.into(), ANSWER) {
            Ok(stream) => match talk(&stream, number, &mut patience, shared) {
                Ok(()) => None,
                Err(_) => Some("The connection to your friend could not be set up"),
            },
            Err(e) if e.kind() == ErrorKind::ConnectionRefused => {
                Some("Nobody is hosting a game at that address yet")
            }
            Err(_) => Some("Nothing answers at that address yet"),
        };
        if shared.over() {
            return;
        }
        if trouble != told
            && let Some(why) = trouble
        {
            shared.tell(number, Event::Failed(why));
        }
        told = trouble;
        shared.sleep(AGAIN);
    }
}

/// One conversation, from the first word until either side is gone and both
/// threads are done with it.
fn talk(
    stream: &TcpStream,
    number: u64,
    patience: &mut Patience,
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
            read(stream, number, patience, shared);
            shared.tell(number, Event::Closed);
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

fn read(mut stream: &TcpStream, talk: u64, patience: &mut Patience, shared: &Shared) {
    let mut cutter = Cutter::default();
    let mut heard = Instant::now();
    let mut some = [0; 4096];
    while !shared.over() && heard.elapsed() < SILENCE {
        let count = match stream.read(&mut some) {
            Ok(0) => return,
            Ok(count) => count,
            Err(e) => match e.kind() {
                ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted => continue,
                _ => return,
            },
        };
        heard = Instant::now();
        let whole = cutter.cut(&some[..count], |message| {
            if !patience.allows(heard) {
                return Err(());
            }
            if !message.is_empty() {
                shared.tell(talk, Event::Message(message.to_vec()));
            }
            Ok(())
        });
        if whole.is_err() {
            return;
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

    /// A game that hosts on any free port.
    fn host() -> (Tcp, String) {
        let (host, at) = Tcp::host(0).unwrap();
        (host, format!("127.0.0.1:{}", at.port()))
    }

    #[test]
    fn messages_go_both_ways_and_a_game_that_ends_is_noticed_and_may_come_back() {
        let (mut host, at) = host();
        for round in 0..2 {
            let mut guest = Tcp::join(&at).unwrap();
            wait(&mut host, "guest", |e| *e == Event::Opened);
            wait(&mut guest, "host", |e| *e == Event::Opened);
            for i in 0..50 {
                host.send(vec![round, i]);
                guest.send(vec![i; LONGEST]);
            }
            wait(&mut guest, "word", |e| {
                *e == Event::Message(vec![round, 49])
            });
            wait(&mut host, "word", |e| {
                *e == Event::Message(vec![49; LONGEST])
            });
            drop(guest);
            wait(&mut host, "end", |e| *e == Event::Closed);
        }
        // And the other way round.
        let mut guest = Tcp::join(&at).unwrap();
        wait(&mut guest, "host", |e| *e == Event::Opened);
        wait(&mut host, "guest", |e| *e == Event::Opened);
        host.hang_up();
        wait(&mut guest, "end", |e| *e == Event::Closed);
        wait(&mut guest, "second call", |e| *e == Event::Opened);
    }

    #[test]
    fn noise_ends_a_conversation_and_not_the_game() {
        let (mut host, at) = host();
        let mut rng = Pcg32::new(3, 5);
        for i in 0..6 {
            let mut stream = TcpStream::connect(&at).unwrap();
            let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
            let noise: Vec<u8> = match i {
                // A message far too long, and more small ones than anybody sends.
                0 => [0xff; 70_000].into(),
                1 => [1, 0, 3].repeat(60_000),
                _ => (0..60_000).map(|_| rng.next_u32() as u8).collect(),
            };
            let _ = stream.write_all(&noise);
            wait(&mut host, "end", |e| *e == Event::Closed);
            assert!(hold(&host.shared.inbox).len() <= WAITING);
        }
        // Cut off in the middle of a message.
        let mut stream = TcpStream::connect(&at).unwrap();
        stream.write_all(&[200, 0, 1, 2, 3]).unwrap();
        drop(stream);
        wait(&mut host, "end", |e| *e == Event::Closed);
        let _guest = Tcp::join(&at).unwrap();
        wait(&mut host, "guest", |e| *e == Event::Opened);
    }

    #[test]
    fn nothing_piles_up_when_one_side_does_not_look() {
        let (mut host, at) = host();
        let mut guest = Tcp::join(&at).unwrap();
        wait(&mut guest, "host", |e| *e == Event::Opened);
        for i in 0..600_u16 {
            guest.send(i.to_le_bytes().into());
            thread::sleep(Duration::from_millis(1));
        }
        thread::sleep(Duration::from_millis(200));
        assert!(hold(&host.shared.inbox).len() <= WAITING);
        // The start is kept and the latest is there.
        assert_eq!(host.next(), Some(Event::Opened));
        wait(&mut host, "latest", |e| {
            *e == Event::Message(599_u16.to_le_bytes().into())
        });
    }

    #[test]
    fn a_silent_caller_is_let_go() {
        let (mut host, at) = host();
        let _silent = TcpStream::connect(&at).unwrap();
        wait(&mut host, "caller", |e| *e == Event::Opened);
        let since = Instant::now();
        wait(&mut host, "end", |e| *e == Event::Closed);
        assert!(since.elapsed() >= SILENCE - Duration::from_millis(500));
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

    /// The game heard of the first caller only, and the second one is there.
    #[test]
    fn what_is_meant_for_an_old_caller_does_not_reach_the_next() {
        let (mut host, at) = host();
        let first = TcpStream::connect(&at).unwrap();
        wait(&mut host, "caller", |e| *e == Event::Opened);
        drop(first);
        let mut second = TcpStream::connect(&at).unwrap();
        let end = Instant::now() + Duration::from_secs(5);
        while !hold(&host.shared.inbox)
            .iter()
            .any(|(_, e)| *e == Event::Opened)
        {
            assert!(Instant::now() < end, "no second caller");
            thread::sleep(Duration::from_millis(5));
        }
        host.send(vec![7; 9]);
        host.hang_up();
        second.set_read_timeout(Some(BEAT * 3)).unwrap();
        let mut some = [1; 2];
        second.read_exact(&mut some).unwrap();
        assert_eq!(some, [0; 2], "only a sign of life");
        // Once the game knows of the second one, both work again.
        wait(&mut host, "caller", |e| *e == Event::Opened);
        host.send(vec![7; 9]);
        let mut some = [0; 11];
        second.read_exact(&mut some).unwrap();
        assert_eq!(some[..3], [9, 0, 7]);
        host.hang_up();
        wait(&mut host, "end", |e| *e == Event::Closed);
    }

    #[test]
    fn a_game_that_ends_leaves_no_thread_and_no_port_behind() {
        for _ in 0..3 {
            let (mut host, at) = host();
            let mut guest = Tcp::join(&at).unwrap();
            wait(&mut host, "guest", |e| *e == Event::Opened);
            wait(&mut guest, "host", |e| *e == Event::Opened);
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

        let (host, at) = host();
        for _ in 0..3 {
            let mut stream = TcpStream::connect(&at).unwrap();
            let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
            let _ = stream.write_all(&[1, 0, 3].repeat(5_000));
            let mut rest = vec![];
            let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
            let _ = stream.read_to_end(&mut rest);
        }
        assert!(hold(&host.shared.inbox).len() <= WAITING);
    }

    #[test]
    fn a_caller_learns_why_nobody_answers() {
        let (host, at) = host();
        drop(host);
        let mut guest = Tcp::join(&at).unwrap();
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
    fn no_router_passes_a_packet_on() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_ttl(HOPS).unwrap();
        let _caller = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        // So it is also in the answer to the call.
        assert_eq!(listener.accept().unwrap().0.ttl().unwrap(), HOPS);
    }

    #[test]
    fn only_the_local_network_counts() {
        for (ip, local) in [
            ("127.0.0.1", true),
            ("192.168.1.20", true),
            ("10.1.2.3", true),
            ("169.254.7.7", true),
            ("8.8.8.8", false),
            ("100.71.1.5", false),
        ] {
            assert_eq!(is_local(ip.parse().unwrap()), local, "{ip}");
            assert!(local || Tcp::join(ip).is_err());
        }
        // Names, other kinds of addresses and slips of the hand.
        for not in [
            "8.8.8.8:47811",
            "",
            "some-mac.local",
            "example.com:47811",
            "192.168.1.20:99999",
            "192.168.1.20:0",
            "192.168.1",
            "fe80::1",
            "[::1]:47811",
            "::ffff:8.8.8.8",
        ] {
            assert!(Tcp::join(not).is_err(), "{not}");
        }
    }
}
