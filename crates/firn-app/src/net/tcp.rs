//! A plain ordered connection between two machines on the same network, with
//! nothing but the standard library. Two threads do all the waiting, so the
//! game never does.
//!
//! On the wire each message has its length before it, two bytes. A length of
//! nothing means "still here".
//!
//! Only addresses of a local network are let in or called. Anything farther
//! away is for the version with a server, which does not exist yet.

use std::{
    collections::VecDeque,
    io::{ErrorKind, Read, Write},
    net::{
        IpAddr, Ipv6Addr, Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs, UdpSocket,
    },
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
        mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel},
    },
    thread,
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
/// Nobody who plays sends more messages in a second. A stall of a minute that
/// comes in at once does not reach it.
const FLOOD: u32 = 2000;

/// Whether an address belongs to this machine or its local network.
pub fn is_local(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => ip.is_private() || ip.is_loopback() || ip.is_link_local(),
        IpAddr::V6(ip) => match ip.to_ipv4_mapped() {
            Some(ip) => is_local(ip.into()),
            None => ip == Ipv6Addr::LOCALHOST || ip.is_unique_local() || ip.is_unicast_link_local(),
        },
    }
}

/// The address others on the network reach this machine by. Nothing is sent to
/// find out.
pub fn own_address() -> Option<IpAddr> {
    let socket = UdpSocket::bind(("0.0.0.0", 0)).ok()?;
    // An address for examples, which leads nowhere.
    socket.connect(("192.0.2.1", 9)).ok()?;
    let ip = socket.local_addr().ok()?.ip();
    (is_local(ip) && !ip.is_loopback()).then_some(ip)
}

#[derive(Default)]
struct Shared {
    /// The game is gone.
    over: AtomicBool,
    inbox: Mutex<VecDeque<Event>>,
    /// Of the conversation going on, if there is one.
    line: Mutex<Option<(SyncSender<Vec<u8>>, TcpStream)>>,
    sent: AtomicU64,
}

fn hold<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    // A thread that panicked cannot have left a list half changed.
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shared {
    fn tell(&self, event: Event) {
        let mut inbox = hold(&self.inbox);
        let message = |e: &Event| matches!(e, Event::Message(_));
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

    fn sleep(&self, time: Duration) {
        let end = Instant::now() + time;
        while !self.over() && Instant::now() < end {
            thread::sleep(GLANCE);
        }
    }
}

pub struct Tcp {
    shared: Arc<Shared>,
}

impl Tcp {
    /// Opens `port` for one other player at a time. Whoever comes second waits.
    pub fn host(port: u16) -> Result<(Self, SocketAddr), String> {
        let cannot = |e: std::io::Error| match e.kind() {
            ErrorKind::AddrInUse => "another game on this machine is already hosting".into(),
            _ => format!("cannot host a game: {e}"),
        };
        let listener = TcpListener::bind(("0.0.0.0", port)).map_err(cannot)?;
        listener.set_nonblocking(true).map_err(cannot)?;
        let at = listener.local_addr().map_err(cannot)?;
        Ok((Self::start(move |shared| listen(&listener, shared)), at))
    }

    /// Calls `address`, a name or numbers with or without a port, again and again
    /// until somebody answers.
    pub fn join(address: &str) -> Result<Self, String> {
        let address = address.trim().to_owned();
        if address.is_empty() || address.len() > 255 {
            return Err("--join needs the address of the other machine".into());
        }
        if let Some(ip) = numbers(&address)
            && !is_local(ip)
        {
            return Err(format!("{address} is not on this network"));
        }
        Ok(Self::start(move |shared| call(&address, shared)))
    }

    fn start(work: impl FnOnce(&Arc<Shared>) + Send + 'static) -> Self {
        let shared = Arc::new(Shared::default());
        let own = shared.clone();
        thread::spawn(move || work(&own));
        Self { shared }
    }
}

impl Drop for Tcp {
    fn drop(&mut self) {
        self.shared.over.store(true, Relaxed);
        self.hang_up();
    }
}

impl Link for Tcp {
    fn send(&mut self, message: Vec<u8>) {
        if let Some((line, _)) = &*hold(&self.shared.line) {
            // Full means the network is stuck. The next pose is worth more than
            // this one.
            let _ = line.try_send(message);
        }
    }

    fn next(&mut self) -> Option<Event> {
        hold(&self.shared.inbox).pop_front()
    }

    fn hang_up(&mut self) {
        if let Some((_, stream)) = hold(&self.shared.line).take() {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }

    fn sent(&self) -> u64 {
        self.shared.sent.load(Relaxed)
    }
}

fn numbers(address: &str) -> Option<IpAddr> {
    let with_port = address.parse::<SocketAddr>().map(|a| a.ip());
    with_port.or_else(|_| address.parse()).ok()
}

fn listen(listener: &TcpListener, shared: &Arc<Shared>) {
    while !shared.over() {
        match listener.accept() {
            Ok((stream, from)) if is_local(from.ip()) => talk(stream, shared),
            Ok(_) => {}
            Err(_) => thread::sleep(GLANCE),
        }
    }
}

fn call(address: &str, shared: &Arc<Shared>) {
    while !shared.over() {
        // A machine that is asleep now may be there later, so nothing here is final
        // but an address from outside.
        let found: Vec<SocketAddr> = match numbers(address) {
            Some(ip) => vec![address.parse().unwrap_or(SocketAddr::new(ip, PORT))],
            None => {
                let named = match address.rsplit_once(':') {
                    Some((name, port)) => (port.parse()).map(|port| (name, port)).ok(),
                    None => Some((address, PORT)),
                };
                (named.and_then(|n| n.to_socket_addrs().ok()))
                    .map(Iterator::collect)
                    .unwrap_or_default()
            }
        };
        let near: Vec<_> = found.iter().filter(|a| is_local(a.ip())).collect();
        if near.is_empty() && !found.is_empty() {
            shared.tell(Event::Barred);
        }
        for at in near.into_iter().take(8) {
            if shared.over() {
                return;
            }
            if let Ok(stream) = TcpStream::connect_timeout(at, Duration::from_secs(3)) {
                talk(stream, shared);
                break;
            }
        }
        shared.sleep(AGAIN);
    }
}

/// One conversation, from the first word until either side is gone.
fn talk(stream: TcpStream, shared: &Arc<Shared>) {
    let set_up = || {
        stream.set_nonblocking(false)?;
        stream.set_nodelay(true)?;
        stream.set_read_timeout(Some(GLANCE))?;
        stream.set_write_timeout(Some(SILENCE))?;
        Ok::<_, std::io::Error>((stream.try_clone()?, stream.try_clone()?))
    };
    let Ok((writing, closing)) = set_up() else {
        return;
    };
    let (line, unsent) = sync_channel(UNSENT);
    *hold(&shared.line) = Some((line, closing));
    // The game may have ended in between, with nobody left to hang up.
    if !shared.over() {
        shared.tell(Event::Opened);
        let own = shared.clone();
        thread::spawn(move || write(writing, &unsent, &own));
        read(stream, shared);
        shared.tell(Event::Closed);
    }
    if let Some((_, stream)) = hold(&shared.line).take() {
        let _ = stream.shutdown(Shutdown::Both);
    }
}

fn write(mut stream: TcpStream, unsent: &Receiver<Vec<u8>>, shared: &Shared) {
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

fn read(mut stream: TcpStream, shared: &Shared) {
    let mut cutter = Cutter::default();
    let mut heard = Instant::now();
    let mut second = (Instant::now(), 0);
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
        if second.0.elapsed() > Duration::from_secs(1) {
            second = (heard, 0);
        }
        let whole = cutter.cut(&some[..count], |message| {
            second.1 += 1;
            if !message.is_empty() {
                shared.tell(Event::Message(message.to_vec()));
            }
        });
        if whole.is_err() || second.1 > FLOOD {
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
    /// An error if a message is announced that is longer than any can be.
    fn cut(&mut self, bytes: &[u8], mut each: impl FnMut(&[u8])) -> Result<(), ()> {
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
            each(message);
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
                });
                assert!(done.is_ok() && cutter.held.len() < LONGEST + 2);
            }
            assert_eq!(got, 200);
        }
    }

    #[test]
    fn only_the_local_network_counts() {
        for (ip, local) in [
            ("127.0.0.1", true),
            ("192.168.1.20", true),
            ("10.1.2.3", true),
            ("169.254.7.7", true),
            ("fe80::1", true),
            ("fd12::1", true),
            ("::ffff:192.168.1.20", true),
            ("8.8.8.8", false),
            ("100.71.1.5", false),
            ("::ffff:8.8.8.8", false),
            ("2606:4700::1111", false),
        ] {
            assert_eq!(is_local(ip.parse().unwrap()), local, "{ip}");
        }
        assert!(Tcp::join("8.8.8.8").is_err());
        assert!(Tcp::join("8.8.8.8:47811").is_err());
        assert!(Tcp::join("").is_err());
    }
}
