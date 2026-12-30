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
const TICKET: &str = "b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2";
const HOST_PEER: u32 = 1 << 31;
const RESEAT: Duration = Duration::from_secs(5);
// Five seconds of unacknowledged deliveries plus 100 ms to reach the modeled
// watchdog tick. This fault deliberately cannot reseat in five seconds.
const OCCUPIED: Duration = Duration::from_millis(5100);
static TEST: Mutex<()> = Mutex::new(());

#[derive(Clone, Copy)]
enum Fault {
    Reset,
    Dial,
    Stall,
    Occupied,
    Flow,
    Trailers(&'static str),
    HostReset,
    HostStall,
    HostFlow,
    HostPaused(&'static str),
    HostTrailers(&'static str),
    HostHalfClose,
}

enum Output {
    Packet(Packet),
    Reset,
    Trailers(&'static str),
    HalfClose,
}

enum Method {
    Host,
    Resume,
    Join,
}

type RelaySender = mpsc::UnboundedSender<Output>;

#[derive(Default)]
struct Relay {
    host: Option<RelaySender>,
    guest: Option<RelaySender>,
    hosts: u32,
    joins: u32,
    reservation: u32,
    rejected: u32,
    resumable: bool,
    resumes: u32,
    resume_requests: u32,
    paused: Option<Instant>,
    ended: bool,
    end_controls: u32,
    stale: u32,
    paired: bool,
    silent: bool,
    guest_quiet: bool,
    alive: u32,
    flow_blocked: bool,
    host_flow_blocked: bool,
    hold_host_cancel: bool,
    occupied_until: Option<Instant>,
    suppressed: [u32; 2],
    departed: Option<h2::Reason>,
}

impl Relay {
    fn admit(&mut self, method: Method, output: RelaySender) -> Option<u32> {
        match method {
            Method::Host => {
                assert_eq!(self.hosts, 0, "the host must keep the original room");
                self.hosts += 1;
                let group = if self.resumable {
                    format!("GROUP {CODE} {TICKET}")
                } else {
                    format!("GROUP {CODE}")
                };
                Self::control(&output, group);
                self.host = Some(output);
                Some(HOST_PEER)
            }
            Method::Resume => {
                self.resume_requests += 1;
                if !self.resumable
                    || self.ended
                    || self.resumes >= 2
                    || self.paused.is_some_and(|until| Instant::now() >= until)
                {
                    return None;
                }
                if self.host.is_some() {
                    self.pause("9");
                }
                self.resumes += 1;
                self.paused = None;
                self.silent = false;
                self.host_flow_blocked = false;
                self.hold_host_cancel = false;
                Self::control(&output, format!("RESUMED {}", self.reservation));
                self.host = Some(output);
                self.match_guest();
                Some(HOST_PEER + self.resumes)
            }
            Method::Join => {
                if self.occupied_until.is_some_and(|at| Instant::now() >= at) {
                    self.occupied_until = None;
                    self.end(self.joins, self.departed);
                }
                if self.ended
                    || (self.host.is_none() && self.paused.is_none())
                    || self.guest.is_some()
                {
                    self.rejected += 1;
                    return None;
                }
                self.joins += 1;
                self.guest = Some(output);
                self.match_guest();
                Some(self.joins)
            }
        }
    }

    fn match_guest(&mut self) {
        if let Some(host) = &self.host
            && self.guest.is_some()
        {
            self.reservation += 1;
            if !self.hold_host_cancel {
                Self::control(host, format!("MATCH {}", self.reservation));
            }
        }
    }

    fn pause(&mut self, status: &'static str) {
        self.paused = Some(Instant::now() + Duration::from_secs(8));
        self.paired = false;
        Self::close(self.host.take(), status);
        Self::close(self.guest.take(), "8");
    }

    fn close(socket: Option<RelaySender>, status: &'static str) {
        if let Some(socket) = socket {
            let _ = socket.send(Output::Trailers(status));
        }
    }

    fn current(&self, peer: u32) -> bool {
        if peer >= HOST_PEER {
            self.host.is_some() && peer == HOST_PEER + self.resumes
        } else {
            self.guest.is_some() && peer == self.joins
        }
    }

    fn input(&mut self, peer: u32, packet: Packet) {
        if !self.current(peer) {
            self.stale += 1;
            return;
        }
        let host = peer >= HOST_PEER;
        match packet {
            Packet::Text(s) if s == "ACK" => {}
            Packet::Text(s) if host && s == "KEEP" => {
                if self.resumable && !self.hold_host_cancel {
                    self.alive += 1;
                    Self::control(self.host.as_ref().unwrap(), "ALIVE");
                }
            }
            Packet::Text(s) if host && s == "END" => {
                assert!(self.resumable);
                self.end_controls += 1;
                self.ended = true;
                Self::close(self.host.take(), "0");
                Self::close(self.guest.take(), "14");
            }
            Packet::Text(s) if host => {
                assert_eq!(s, format!("BEGIN {}", self.reservation));
                self.paired = true;
                Self::control(self.host.as_ref().unwrap(), "PAIRED");
                Self::control(self.guest.as_ref().unwrap(), "PAIRED");
            }
            Packet::Binary(data) if self.paired => {
                if self.silent || (!host && self.guest_quiet) {
                    self.suppressed[usize::from(!host)] += 1;
                } else if let Some(recipient) = if host { &self.guest } else { &self.host } {
                    let _ = recipient.send(Output::Packet(Packet::Binary(data)));
                }
            }
            Packet::Binary(_) if host => {} // Host can still have an old write pending.
            _ => panic!("unexpected game control"),
        }
    }

    fn end(&mut self, peer: u32, reason: Option<h2::Reason>) {
        if !self.current(peer) {
            self.stale += 1;
            return;
        }
        if peer >= HOST_PEER {
            if self.hold_host_cancel && reason == Some(h2::Reason::CANCEL) {
                return;
            }
            if self.resumable && reason.is_some() && self.resumes < 2 {
                self.pause("8");
            } else {
                self.ended = true;
                self.host = None;
                Self::close(self.guest.take(), "14");
            }
        } else {
            self.departed = reason;
            if self.occupied_until.is_some() {
                return;
            }
            self.guest = None;
            self.paired = false;
            if self.hold_host_cancel {
                return;
            }
            self.silent = false;
            self.flow_blocked = false;
            if let Some(host) = &self.host {
                Self::control(host, "VACANT");
            }
        }
    }

    fn control(out: &RelaySender, line: impl Into<String>) {
        let _ = out.send(Output::Packet(Packet::Text(line.into())));
    }
}

async fn serve(io: TcpStream, relay: Arc<Mutex<Relay>>) {
    let mut connection = h2::server::Builder::new()
        .initial_window_size(1024)
        .handshake(io)
        .await
        .unwrap();
    let (req, mut reply) = connection.accept().await.unwrap().unwrap();
    tokio::spawn(async move { while let Some(Ok(_)) = connection.accept().await {} });
    let method = match req.uri().path() {
        "/firn.v1.Pair/HostGroup" => {
            assert!(!req.headers().contains_key(header::AUTHORIZATION));
            assert_eq!(req.headers()["x-firn-resume"], "1");
            Method::Host
        }
        "/firn.v1.Pair/ResumeHostGroup" => {
            assert!(!req.headers().contains_key("x-firn-resume"));
            assert!(req.headers()[header::AUTHORIZATION] == format!("Bearer {CODE}.{TICKET}"));
            Method::Resume
        }
        "/firn.v1.Pair/Join" => {
            assert_eq!(
                req.headers()[header::AUTHORIZATION],
                format!("Bearer {CODE}")
            );
            Method::Join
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
    let peer = relay.lock().unwrap().admit(method, out);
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
            let blocked = {
                let relay = relay.lock().unwrap();
                if peer >= HOST_PEER {
                    relay.host_flow_blocked
                } else {
                    relay.flow_blocked
                }
            };
            if !blocked {
                body.flow_control().release_capacity(chunk.len()).unwrap();
            }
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
                Output::Trailers(status) => {
                    let mut trailers = HeaderMap::new();
                    trailers.insert("grpc-status", HeaderValue::from_static(status));
                    let _ = send.send_trailers(trailers);
                    return None;
                }
                Output::HalfClose => {
                    let _ = send.send_data(Bytes::new(), true);
                    return None;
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
    fn start(resumable: bool) -> Self {
        let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();
        let state = Arc::new(Mutex::new(Relay {
            resumable,
            ..Relay::default()
        }));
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
            Fault::Reset | Fault::Dial => {
                state.guest.as_ref().unwrap().send(Output::Reset).unwrap()
            }
            Fault::Trailers(status) => state
                .guest
                .as_ref()
                .unwrap()
                .send(Output::Trailers(status))
                .unwrap(),
            Fault::Stall => state.silent = true,
            Fault::Occupied => {
                state.silent = true;
                state.occupied_until = Some(at + OCCUPIED);
            }
            Fault::Flow => {
                state.silent = true;
                state.flow_blocked = true;
            }
            Fault::HostReset => state.host.as_ref().unwrap().send(Output::Reset).unwrap(),
            Fault::HostStall | Fault::HostFlow => {
                state.silent = true;
                // Model cancellation reaching the old stream too late to
                // release it. The same owner's Resume must fence it.
                state.hold_host_cancel = true;
                state.host_flow_blocked = matches!(fault, Fault::HostFlow);
            }
            Fault::HostPaused(status) => state.pause(status),
            Fault::HostTrailers(status) => state
                .host
                .as_ref()
                .unwrap()
                .send(Output::Trailers(status))
                .unwrap(),
            Fault::HostHalfClose => state
                .host
                .as_ref()
                .unwrap()
                .send(Output::HalfClose)
                .unwrap(),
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
            let io = TcpStream::connect(addr)
                .await
                .map_err(|_| OpenError::Interrupted)?;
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
                    assert!(self.open || matches!(event, Event::Rejoining));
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
    let host_fault = matches!(fault, Fault::HostReset | Fault::HostStall | Fault::HostFlow);
    let relay = Server::start(host_fault);
    let addr = relay.addr;
    let started = Instant::now();
    let mut host = Skier::new(
        Room::start(2, move |_, notify, state, worker| {
            group::run_connecting(notify, state, |destination| {
                connect(addr, destination, worker)
            })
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
            let mut dials = 0;
            guest::run_connecting(&code, state, |code| {
                dials += 1;
                if matches!(fault, Fault::Dial) && dials == 2 {
                    return Socket::start(
                        HOST.into(),
                        Destination::Join(code.0.clone()),
                        worker.clone(),
                        || async { Err::<TcpStream, _>(OpenError::Interrupted) },
                    );
                }
                connect(addr, Destination::Join(code.0.clone()), worker)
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
    if matches!(fault, Fault::Trailers(_)) {
        until(at + RESEAT, || guest.frame(1337).is_err());
        assert_eq!((guest.opened, guest.handoffs), (1, 0));
        let state = relay.state.lock().unwrap();
        assert_eq!((state.hosts, state.joins, state.rejected), (1, 1, 0));
        return;
    }
    let limit = match fault {
        Fault::Occupied => Duration::from_secs(6),
        Fault::Dial => Duration::from_secs(2),
        Fault::Flow | Fault::HostFlow => Duration::from_millis(3900),
        _ => RESEAT,
    };
    until(at + limit, || frame(2));
    if matches!(fault, Fault::Occupied) {
        assert!(at.elapsed() >= OCCUPIED);
    }
    eprintln!(
        "private loopback reseated in {} ms",
        at.elapsed().as_millis()
    );
    assert_eq!(host.handoffs, 1);
    assert_eq!(guest.handoffs, 1);
    assert_eq!(guest.room.invitation(), None);
    let state = relay.state.lock().unwrap();
    assert!(state.host.is_some());
    if !host_fault {
        assert_eq!(
            (state.hosts, state.joins, state.rejected),
            (1, 2, u32::from(matches!(fault, Fault::Occupied)))
        );
    }
    match fault {
        Fault::Reset | Fault::Dial => assert_eq!(state.departed, Some(h2::Reason::INTERNAL_ERROR)),
        Fault::Stall | Fault::Occupied | Fault::Flow => {
            assert_eq!(state.departed, Some(h2::Reason::CANCEL));
            assert!(state.suppressed.iter().all(|count| *count > 0));
        }
        Fault::HostReset | Fault::HostStall | Fault::HostFlow => {
            assert_eq!(
                (state.hosts, state.resumes, state.resume_requests),
                (1, 1, 1)
            );
            assert!((2..=3).contains(&state.reservation));
            if !matches!(fault, Fault::HostReset) {
                assert!(state.suppressed.iter().all(|count| *count > 0));
            }
        }
        Fault::Trailers(_)
        | Fault::HostPaused(_)
        | Fault::HostTrailers(_)
        | Fault::HostHalfClose => unreachable!(),
    }
    if host_fault {
        drop(state);
        let mut state = relay.state.lock().unwrap();
        let stale = state.stale;
        state.input(HOST_PEER, Packet::Text("END".into()));
        state.end(HOST_PEER, Some(h2::Reason::CANCEL));
        assert_eq!(state.stale, stale + 2);
        assert!(state.host.is_some() && !state.ended);
    } else {
        drop(state);
    }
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

#[test]
fn a_replacement_waits_for_the_old_relay_seat_to_clear() {
    loopback(Fault::Occupied, false);
}

#[test]
fn a_stalled_http2_write_recovers_before_the_game_silence_watchdog() {
    loopback(Fault::Flow, false);
}

#[test]
fn a_failed_http2_replacement_dial_can_reseat_on_the_second_attempt() {
    loopback(Fault::Dial, false);
}

#[test]
fn clean_deliberate_forbidden_and_invalid_ends_do_not_rejoin() {
    for status in ["0", "14", "7", "3"] {
        loopback(Fault::Trailers(status), false);
    }
}

#[test]
fn a_matched_host_resumes_over_real_http2() {
    loopback(Fault::HostReset, false);
}

#[test]
fn a_matched_host_resumes_after_bidirectional_silence() {
    loopback(Fault::HostStall, false);
}

#[test]
fn a_matched_host_resumes_when_its_http2_upload_window_stalls() {
    loopback(Fault::HostFlow, false);
}

fn vacant_host(relay: &Server) -> Skier {
    vacant_host_with(relay, |_| {})
}

fn vacant_host_with(
    relay: &Server,
    mut configure: impl FnMut(&mut Socket) + Send + 'static,
) -> Skier {
    until(Instant::now() + RESEAT, || {
        super::super::WORKERS.load(std::sync::atomic::Ordering::Relaxed) == 0
    });
    let addr = relay.addr;
    let mut host = Skier::new(
        Room::start(2, move |_, notify, state, worker| {
            group::run_connecting(notify, state, |destination| {
                let mut socket = connect(addr, destination, worker)?;
                configure(&mut socket);
                Ok(socket)
            })
        })
        .unwrap(),
        1337,
    );
    until(Instant::now() + RESEAT, || {
        host.frame(42).unwrap();
        host.room.invitation() == Some(CODE)
    });
    host
}

fn pair_with_host(host: &mut Skier, relay: &Server) -> Skier {
    let addr = relay.addr;
    let invite = Invite::parse(CODE).unwrap();
    let mut guest = Skier::new(
        Room::start(1, move |_, _, state, worker| {
            guest::run_connecting(&invite, state, |code| {
                connect(addr, Destination::Join(code.0.clone()), worker)
            })
        })
        .unwrap(),
        42,
    );
    until(Instant::now() + RESEAT, || {
        host.frame(42).unwrap();
        guest.frame(1337).unwrap();
        host.heard && guest.heard
    });
    guest
}

#[test]
fn a_vacant_host_resumes_when_the_relay_stops_answering_keep() {
    let _test = TEST.lock().unwrap_or_else(|p| p.into_inner());
    let relay = Server::start(true);
    let mut host = vacant_host(&relay);
    until(Instant::now() + RESEAT, || {
        relay.state.lock().unwrap().alive >= 1
    });
    // The previous ALIVE must have reached the client before losing both directions.
    thread::sleep(Duration::from_millis(20));
    let at = relay.inject(Fault::HostStall);
    until(at + RESEAT, || {
        host.frame(42).unwrap();
        host.handoffs == 1 && host.room.invitation() == Some(CODE)
    });
    eprintln!(
        "vacant silent host resumed in {} ms",
        at.elapsed().as_millis()
    );
}

#[test]
fn a_failed_host_dial_leaves_time_for_the_remaining_attempt() {
    let _test = TEST.lock().unwrap_or_else(|p| p.into_inner());
    let relay = Server::start(true);
    until(Instant::now() + RESEAT, || {
        super::super::WORKERS.load(std::sync::atomic::Ordering::Relaxed) == 0
    });
    let addr = relay.addr;
    let dials = Arc::new(Mutex::new(Vec::new()));
    let mut host = Skier::new(
        Room::start(2, {
            let dials = dials.clone();
            move |_, notify, state, worker| {
                group::run_connecting(notify, state, |destination| {
                    if matches!(destination, Destination::ResumeHostGroup { .. }) {
                        let mut dials = dials.lock().unwrap();
                        dials.push(Instant::now());
                        if dials.len() == 1 {
                            return Socket::start(
                                HOST.into(),
                                destination,
                                worker.clone(),
                                || async { Err::<TcpStream, _>(OpenError::Interrupted) },
                            );
                        }
                    }
                    connect(addr, destination, worker)
                })
            }
        })
        .unwrap(),
        1337,
    );
    until(Instant::now() + RESEAT, || {
        host.frame(42).unwrap();
        host.room.invitation() == Some(CODE)
    });
    let at = relay.inject(Fault::HostReset);
    until(at + Duration::from_secs(2), || {
        host.frame(42).unwrap();
        host.handoffs == 1 && host.room.invitation() == Some(CODE)
    });
    let dials = dials.lock().unwrap();
    assert_eq!(dials.len(), 2);
    assert!(dials[1].duration_since(dials[0]) >= Duration::from_millis(600));
    assert_eq!(relay.state.lock().unwrap().resumes, 1);
}

#[test]
fn a_quiet_guest_does_not_spend_host_retries_or_end_an_exhausted_host() {
    let _test = TEST.lock().unwrap_or_else(|p| p.into_inner());
    let relay = Server::start(true);
    let mut host = vacant_host(&relay);
    for n in 1..=2 {
        let at = relay.inject(Fault::HostReset);
        until(at + RESEAT, || {
            host.frame(42).unwrap();
            host.handoffs == n && host.room.invitation() == Some(CODE)
        });
    }
    let mut guest = pair_with_host(&mut host, &relay);
    relay.state.lock().unwrap().guest_quiet = true;
    let at = Instant::now();
    until(at + RESEAT, || {
        host.frame(42).unwrap();
        guest.frame(1337).unwrap();
        at.elapsed() >= Duration::from_millis(4500)
    });
    assert!(host.open);
    guest.room.hang_up();
    until(Instant::now() + RESEAT, || {
        host.frame(42).unwrap();
        host.room.invitation() == Some(CODE)
    });
    let state = relay.state.lock().unwrap();
    assert_eq!(
        (state.hosts, state.resumes, state.resume_requests),
        (1, 2, 2)
    );
    assert!(state.alive >= 2 && !state.ended);
}

#[test]
fn a_finished_host_robot_drains_end_before_process_exit() {
    let _test = TEST.lock().unwrap_or_else(|p| p.into_inner());
    let relay = Server::start(true);
    drop(vacant_host(&relay));
    super::super::drain_robot_host();
    let state = relay.state.lock().unwrap();
    assert_eq!(state.end_controls, 1);
    assert!(state.ended);
}

#[test]
fn dropping_a_paired_room_during_an_ack_still_sends_end() {
    use std::sync::{
        atomic::{AtomicBool, Ordering::Relaxed},
        mpsc::sync_channel,
    };

    let _test = TEST.lock().unwrap_or_else(|p| p.into_inner());
    let relay = Server::start(true);
    let armed = Arc::new(AtomicBool::new(false));
    let (observed, arrived) = sync_channel(1);
    let (resume, released) = sync_channel(1);
    let mut released = Some(released);
    let mut host = vacant_host_with(&relay, {
        let armed = armed.clone();
        move |socket| {
            let armed = armed.clone();
            let observed = observed.clone();
            let released = released.take().unwrap();
            socket.before_send = Some(Box::new(move |packet| {
                if matches!(packet, Packet::Text(s) if s == "ACK") && armed.swap(false, Relaxed) {
                    observed.send(()).unwrap();
                    released.recv_timeout(RESEAT).unwrap();
                }
            }));
        }
    });
    let mut guest = pair_with_host(&mut host, &relay);
    armed.store(true, Relaxed);
    until(Instant::now() + RESEAT, || {
        guest.frame(1337).unwrap();
        arrived.try_recv().is_ok()
    });
    drop(host);
    resume.send(()).unwrap();
    until(Instant::now() + RESEAT, || {
        relay.state.lock().unwrap().end_controls == 1
    });
    let state = relay.state.lock().unwrap();
    assert!(state.ended);
    assert_eq!(state.resume_requests, 0);
}

#[test]
fn a_vacant_host_keeps_its_invite_through_two_resumes_then_ends() {
    let _test = TEST.lock().unwrap_or_else(|p| p.into_inner());
    let relay = Server::start(true);
    let mut host = vacant_host(&relay);
    for n in 1..=2 {
        let at = relay.inject(Fault::HostReset);
        until(at + RESEAT, || {
            host.frame(42).unwrap();
            host.handoffs == n && host.room.invitation() == Some(CODE)
        });
        eprintln!("vacant host resumed in {} ms", at.elapsed().as_millis());
    }
    let at = relay.inject(Fault::HostReset);
    until(at + RESEAT, || host.frame(42).is_err());
    let state = relay.state.lock().unwrap();
    assert_eq!(
        (state.hosts, state.resumes, state.resume_requests),
        (1, 2, 2)
    );
    assert_eq!(host.room.invitation(), None);
}

#[test]
fn host_departure_half_close_and_terminal_statuses_end_the_invite() {
    let _test = TEST.lock().unwrap_or_else(|p| p.into_inner());
    for fault in [
        None,
        Some(Fault::HostHalfClose),
        Some(Fault::HostTrailers("0")),
        Some(Fault::HostTrailers("9")),
        Some(Fault::HostTrailers("7")),
        Some(Fault::HostTrailers("3")),
    ] {
        let relay = Server::start(true);
        let mut host = vacant_host(&relay);
        if let Some(fault) = fault {
            let at = relay.inject(fault);
            until(at + RESEAT, || host.frame(42).is_err());
        } else {
            host.room.hang_up();
            until(Instant::now() + RESEAT, || {
                relay.state.lock().unwrap().end_controls == 1
            });
        }
        let state = relay.state.lock().unwrap();
        assert!(state.ended);
        assert_eq!(state.resume_requests, 0);
        assert_eq!(host.room.invitation(), None);
    }
}

#[test]
fn relay_cancellation_body_error_and_watchdog_allow_the_same_host_to_resume() {
    let _test = TEST.lock().unwrap_or_else(|p| p.into_inner());
    for status in ["1", "14", "8"] {
        let relay = Server::start(true);
        let mut host = vacant_host(&relay);
        let at = relay.inject(Fault::HostPaused(status));
        until(at + RESEAT, || {
            host.frame(42).unwrap();
            host.handoffs == 1 && host.room.invitation() == Some(CODE)
        });
        host.room.hang_up();
        until(Instant::now() + RESEAT, || {
            relay.state.lock().unwrap().end_controls == 1
        });
        let state = relay.state.lock().unwrap();
        assert!(state.ended);
        assert_eq!(
            (state.hosts, state.resumes, state.resume_requests),
            (1, 1, 1)
        );
    }
}
