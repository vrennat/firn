//! A private relay on an ephemeral loopback TCP port. The game workers use
//! the real HTTP/2 call and queues. This fixture stands in for TLS and the
//! Worker, and holds a guest seat until that stream really closes.
//!
//! For the on-demand headless hour soak, run only the stall case:
//! ```sh
//! FIRN_PRIVATE_LOOPBACK_SOAK=1 cargo test --locked --offline -p firn-app \
//!   --features rhythm --lib silent_both_directions_reseat_without_moving_the_host \
//!   -- --nocapture
//! ```
use super::super::{Event, Invite, Link, Message, POLL, Room, Worker, group, guest};
use super::*;
use crate::net::wire;
use std::{net::Ipv4Addr, sync::Mutex, time::Instant};
use tokio::{net::TcpListener, sync::oneshot};

const HOST: &str = "ski.example.test";
const CODE: &str = "a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1";
const RESEAT: Duration = Duration::from_secs(5);
static TEST: Mutex<()> = Mutex::new(());

#[derive(Clone, Copy)]
enum Fault {
    Reset,
    Stall,
}

enum Output {
    Packet(Packet),
    Reset,
}

type Send = mpsc::UnboundedSender<Output>;

#[derive(Default)]
struct Relay {
    host: Option<Send>,
    guest: Option<Send>,
    hosts: u32,
    joins: u32,
    rejected: u32,
    paired: bool,
    silent: bool,
    suppressed: [u32; 2],
    departed: Option<h2::Reason>,
}

impl Relay {
    // Use 0 for the single host and the reservation number for each guest.
    fn admit(&mut self, host: bool, output: Send) -> Option<u32> {
        if host {
            assert_eq!(self.hosts, 0, "a guest must never replace the host");
            self.hosts += 1;
            Self::control(&output, format!("GROUP {CODE}"));
            self.host = Some(output);
            Some(0)
        } else {
            if self.host.is_none() || self.guest.is_some() {
                self.rejected += 1;
                return None;
            }
            let host = self.host.as_ref().unwrap();
            self.joins += 1;
            self.guest = Some(output);
            Self::control(host, format!("MATCH {}", self.joins));
            Some(self.joins)
        }
    }

    fn input(&mut self, peer: u32, packet: Packet) {
        if peer != 0 && peer != self.joins {
            return;
        }
        match packet {
            Packet::Text(s) if s == "ACK" || (peer == 0 && s == "KEEP") => {}
            Packet::Text(s) if peer == 0 => {
                assert_eq!(s, format!("BEGIN {}", self.joins));
                self.paired = true;
                Self::control(self.host.as_ref().unwrap(), "PAIRED");
                Self::control(self.guest.as_ref().unwrap(), "PAIRED");
            }
            Packet::Binary(data) if self.paired => {
                if self.silent {
                    self.suppressed[usize::from(peer != 0)] += 1;
                } else if let Some(recipient) = if peer == 0 { &self.guest } else { &self.host } {
                    let _ = recipient.send(Output::Packet(Packet::Binary(data)));
                }
            }
            Packet::Binary(_) if peer == 0 => {} // Host can still have an old write pending.
            _ => panic!("unexpected game control"),
        }
    }

    fn end(&mut self, peer: u32, reason: Option<h2::Reason>) {
        if peer == 0 {
            self.host = None;
        } else if peer == self.joins {
            self.departed = reason;
            self.guest = None;
            self.paired = false;
            self.silent = false;
            if let Some(host) = &self.host {
                Self::control(host, "VACANT");
            }
        }
    }

    fn control(out: &Send, line: impl Into<String>) {
        let _ = out.send(Output::Packet(Packet::Text(line.into())));
    }
}

async fn serve(io: TcpStream, relay: Arc<Mutex<Relay>>) {
    let mut connection = h2::server::handshake(io).await.unwrap();
    let (req, mut reply) = connection.accept().await.unwrap().unwrap();
    tokio::spawn(async move { while let Some(Ok(_)) = connection.accept().await {} });
    let host = match req.uri().path() {
        "/firn.v1.Pair/HostGroup" => {
            assert!(!req.headers().contains_key(header::AUTHORIZATION));
            true
        }
        "/firn.v1.Pair/Join" => {
            assert_eq!(
                req.headers()[header::AUTHORIZATION],
                format!("Bearer {CODE}")
            );
            false
        }
        _ => panic!("unexpected fallback"),
    };
    let mut body = req.into_body();
    let mut decoder = Decoder::default();
    let mut chunk = body.data().await.unwrap().unwrap();
    body.flow_control().release_capacity(chunk.len()).unwrap();
    assert_eq!(
        decoder.take(&mut chunk).unwrap(),
        Some(Packet::Text("READY".into()))
    );
    assert!(chunk.is_empty());
    let response = http::Response::builder()
        .header(header::CONTENT_TYPE, "application/grpc")
        .body(())
        .unwrap();
    let mut send = reply.send_response(response, false).unwrap();
    let (out, mut incoming) = mpsc::unbounded_channel();
    let peer = relay.lock().unwrap().admit(host, out);
    let Some(peer) = peer else {
        let mut trailers = HeaderMap::new();
        trailers.insert("grpc-status", HeaderValue::from_static("5"));
        send.send_trailers(trailers).unwrap();
        return;
    };
    let receive = async {
        while let Some(chunk) = body.data().await {
            let mut chunk = match chunk {
                Ok(chunk) => chunk,
                Err(err) => return err.reason(),
            };
            body.flow_control().release_capacity(chunk.len()).unwrap();
            while let Some(packet) = decoder.take(&mut chunk).unwrap() {
                relay.lock().unwrap().input(peer, packet);
            }
        }
        None
    };
    let sending = async {
        while let Some(message) = incoming.recv().await {
            match message {
                Output::Packet(packet) => {
                    if write(&mut send, encode(packet).unwrap()).await.is_err() {
                        return None;
                    }
                }
                Output::Reset => {
                    send.send_reset(h2::Reason::INTERNAL_ERROR);
                    return Some(h2::Reason::INTERNAL_ERROR);
                }
            }
        }
        None
    };
    let reason = race(receive, sending).await;
    relay.lock().unwrap().end(peer, reason);
}

struct Server {
    addr: SocketAddr,
    state: Arc<Mutex<Relay>>,
    stop: Option<oneshot::Sender<()>>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Server {
    fn start() -> Self {
        let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();
        let state = Arc::new(Mutex::new(Relay::default()));
        let relay = state.clone();
        let (stop, stopped) = oneshot::channel();
        let thread = thread::spawn(move || {
            runtime().unwrap().block_on(async move {
                let listener = TcpListener::from_std(listener).unwrap();
                let accept = async {
                    while let Ok((io, _)) = listener.accept().await {
                        io.set_nodelay(true).unwrap();
                        tokio::spawn(serve(io, relay.clone()));
                    }
                };
                race(accept, async {
                    let _ = stopped.await;
                })
                .await;
            })
        });
        Self {
            addr,
            state,
            stop: Some(stop),
            thread: Some(thread),
        }
    }

    fn inject(&self, fault: Fault) -> Instant {
        let mut state = self.state.lock().unwrap();
        let at = Instant::now();
        match fault {
            Fault::Reset => state.guest.as_ref().unwrap().send(Output::Reset).unwrap(),
            Fault::Stall => state.silent = true,
        }
        at
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.stop.take().unwrap().send(());
        self.thread.take().unwrap().join().unwrap();
    }
}

fn connect(addr: SocketAddr, destination: Destination, worker: &Arc<Worker>) -> Result<Socket, ()> {
    assert!(addr.ip().is_loopback());
    Socket::start(
        HOST.into(),
        destination,
        worker.clone(),
        move || async move {
            let io = TcpStream::connect(addr).await.map_err(drop)?;
            io.set_nodelay(true).map_err(drop)?;
            Ok(io)
        },
    )
}

struct Skier {
    room: Room,
    world: u64,
    opened: u32,
    handoffs: u32,
    open: bool,
    heard: bool,
    next: Instant,
}

impl Skier {
    fn new(room: Room, world: u64) -> Self {
        Self {
            room,
            world,
            opened: 0,
            handoffs: 0,
            open: false,
            heard: false,
            next: Instant::now(),
        }
    }

    fn frame(&mut self, other: u64) -> Result<(), &'static str> {
        while let Some(event) = self.room.next() {
            match event {
                Event::Opened => {
                    assert!(!self.open, "two concurrent skiers");
                    self.open = true;
                    self.opened += 1;
                    self.next = Instant::now();
                }
                Event::Closed | Event::Rejoining => {
                    assert!(self.open);
                    self.open = false;
                    self.heard = false;
                    self.handoffs += 1;
                }
                Event::Message(data) => match Message::read(&data).unwrap() {
                    Message::Greeting(hello) => assert_eq!(hello.world, other),
                    Message::Have(have) => {
                        assert_eq!(have.log, self.opened, "stale data crossed a pairing");
                        self.heard = true;
                    }
                    _ => panic!("unexpected gameplay"),
                },
                Event::Failed(reason) => return Err(reason),
            }
        }
        let now = Instant::now();
        if self.open && now >= self.next {
            let mut hello = wire::tests::greeting();
            hello.world = self.world;
            self.room.send(Message::Greeting(Box::new(hello)).bytes());
            self.room.send(
                Message::Have(wire::Have {
                    log: self.opened,
                    count: 0,
                })
                .bytes(),
            );
            self.next = now + Duration::from_millis(50);
        }
        Ok(())
    }
}

fn until(deadline: Instant, mut check: impl FnMut() -> bool) {
    loop {
        if check() {
            assert!(
                Instant::now() <= deadline,
                "condition arrived after deadline"
            );
            return;
        }
        assert!(
            Instant::now() < deadline,
            "private pair did not reseat in time"
        );
        thread::sleep(POLL);
    }
}

fn loopback(fault: Fault, soak: bool) {
    let _test = TEST.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    until(Instant::now() + RESEAT, || {
        super::super::WORKERS.load(std::sync::atomic::Ordering::Relaxed) == 0
    });
    let relay = Server::start();
    let addr = relay.addr;
    let started = Instant::now();
    let mut host = Skier::new(
        Room::start(2, move |_, notify, state, worker| {
            let socket = connect(addr, Destination::HostGroup, worker).unwrap();
            group::run_on_socket(notify, state, socket)
        })
        .unwrap(),
        1337,
    );
    until(Instant::now() + RESEAT, || {
        host.frame(42).unwrap();
        host.room.invitation() == Some(CODE)
    });
    let code = Invite::parse(CODE).unwrap();
    let mut guest = Skier::new(
        Room::start(1, move |_, _, state, worker| {
            guest::run_connecting(&code, state, |code| {
                connect(addr, Destination::Pair(Some(code.0.clone())), worker)
            })
        })
        .unwrap(),
        42,
    );
    let mut frame = |pairing| {
        host.frame(42).unwrap();
        guest.frame(1337).unwrap();
        host.opened == pairing && guest.opened == pairing && host.heard && guest.heard
    };
    until(Instant::now() + RESEAT, || frame(1));
    let at = relay.inject(fault);
    until(at + RESEAT, || frame(2));
    eprintln!(
        "private loopback reseated in {} ms",
        at.elapsed().as_millis()
    );
    assert_eq!(host.handoffs, 1);
    assert_eq!(guest.handoffs, 1);
    assert_eq!(guest.room.invitation(), None);
    let state = relay.state.lock().unwrap();
    assert!(state.host.is_some());
    assert_eq!((state.hosts, state.joins, state.rejected), (1, 2, 0));
    match fault {
        Fault::Reset => assert_eq!(state.departed, Some(h2::Reason::INTERNAL_ERROR)),
        Fault::Stall => {
            assert_eq!(state.departed, Some(h2::Reason::CANCEL));
            assert!(state.suppressed.iter().all(|count| *count > 0));
        }
    }
    drop(state);
    if soak {
        // Exercise the same real loopback path through the host's original
        // deadline after a reseat. Keep this out of ordinary focused runs.
        let hour = started + Duration::from_secs(3600);
        until(hour + RESEAT, || match host.frame(42) {
            Ok(()) => {
                guest.frame(1337).unwrap();
                assert_eq!((host.opened, guest.opened), (2, 2));
                false
            }
            Err(reason) => {
                assert_eq!(reason, super::super::EXPIRED);
                assert!(Instant::now() >= hour);
                true
            }
        });
    }
}

#[test]
fn guest_http2_reset_reseats_on_the_same_host() {
    loopback(Fault::Reset, false);
}

#[test]
fn silent_both_directions_reseat_without_moving_the_host() {
    // Run this exact test with FIRN_PRIVATE_LOOPBACK_SOAK=1 to opt in.
    let soak = std::env::var("FIRN_PRIVATE_LOOPBACK_SOAK").as_deref() == Ok("1");
    loopback(Fault::Stall, soak);
}
