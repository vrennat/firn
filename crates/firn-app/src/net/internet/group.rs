//! A private host keeps the call, but both game queues belong to one pairing.
//! Replacing the inbox drops even a completely full backlog in one step.
//! The game never waits for the worker and only observes the current peer.
use super::*;
use std::sync::Mutex;

const HOST_ENDED: &str = "Your invite ended. Disconnect to get a new code.";
const PROBE_AFTER: Duration = Duration::from_secs(2);
const PROBE_INTERVAL: Duration = Duration::from_millis(1500);
const PROBE_TIMEOUT: Duration = Duration::from_secs(2);
const RESUME_GRACE: Duration = Duration::from_secs(8);
const RESUME_DIAL: Duration = Duration::from_secs(3);
const RETRY_DELAY: Duration = Duration::from_millis(250);
const FAILED_DIAL_DELAY: Duration = Duration::from_millis(600);
const MAX_RETRIES: u8 = 2;

#[derive(Clone)]
pub(super) struct HostTicket([u8; 32]);

impl HostTicket {
    pub(super) fn parse(raw: &str) -> Option<Self> {
        let bytes: [u8; 32] = raw.as_bytes().try_into().ok()?;
        bytes
            .iter()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
            .then_some(Self(bytes))
    }

    pub(super) fn as_str(&self) -> &str {
        std::str::from_utf8(&self.0).expect("validated host ticket")
    }
}

struct Resume {
    code: Invite,
    ticket: HostTicket,
}

#[derive(Default)]
pub(super) struct Inbox {
    pub(super) pairing: Pairing,
    // A game that slept through reconnection still learns of the handoff
    // before the new pairing's Opened and first greeting. The game may
    // have slept through the first Opened too.
    pub(super) rejoining: bool,
}

#[derive(Default)]
pub(super) enum Pairing {
    #[default]
    Vacant,
    Matching,
    Ready {
        // Taken exactly once, when the game observes Opened.
        post: Option<SyncSender<Vec<u8>>>,
        receive: Receiver<Notice>,
    },
}

impl Inbox {
    pub(super) fn rejoin(&mut self) {
        if !matches!(self.pairing, Pairing::Matching) {
            self.pairing = Pairing::Matching;
            self.rejoining = true;
        }
    }

    pub(super) fn next(
        &mut self,
        open: &mut bool,
        sender: &mut SyncSender<Vec<u8>>,
    ) -> Option<Event> {
        if std::mem::take(&mut self.rejoining) {
            *open = false;
            return Some(Event::Rejoining);
        }
        // A whole vacancy (or several guests) may have passed between frames.
        // Close the peer the game actually saw before installing any new sender.
        if *open && !matches!(self.pairing, Pairing::Ready { post: None, .. }) {
            *open = false;
            return Some(Event::Closed);
        }
        let Pairing::Ready { post, receive } = &mut self.pairing else {
            return None;
        };
        let Notice::Game(event) = receive.try_recv().ok()? else {
            unreachable!("only paired game events enter this inbox")
        };
        if let Some(post) = post.take() {
            debug_assert!(matches!(event, Event::Opened));
            *sender = post;
            *open = true;
        }
        Some(event)
    }
}

struct Guest {
    notify: SyncSender<Notice>,
    outgoing: Receiver<Vec<u8>>,
    outbox: Outbox,
}

struct Host<'a> {
    state: &'a State,
    notify: &'a SyncSender<Notice>,
    inbox: &'a Mutex<Inbox>,
    // After BEGIN we expect the same PAIRED and gameplay as a joining pair.
    session: Session,
    expires: Instant,
    vacant_until: Instant,
    keep: Instant,
    relay_heard: Instant,
    probe_at: Instant,
    probe_sent: Option<Instant>,
    number: u16,
    guest: Option<Guest>,
    resume: Option<Resume>,
}

impl<'a> Host<'a> {
    fn new(now: Instant, state: &'a State, notify: &'a SyncSender<Notice>) -> Self {
        Self {
            state,
            notify,
            inbox: state.pair.get_or_init(|| Mutex::new(Inbox::default())),
            session: Session::new(false, now),
            expires: now + Duration::from_secs(3600),
            vacant_until: now + Duration::from_secs(900),
            keep: now,
            relay_heard: now,
            probe_at: now + PROBE_AFTER,
            probe_sent: None,
            number: 0,
            guest: None,
            resume: None,
        }
    }

    fn failure(&self) -> &'static str {
        match self.session.phase {
            Phase::Joining => LOST,
            _ => self.session.failure(),
        }
    }

    fn ended(&self) -> &'static str {
        if self.session.phase == Phase::Host {
            UNAVAILABLE
        } else {
            HOST_ENDED
        }
    }

    fn wait(&mut self, now: Instant) -> Result<(), &'static str> {
        if self.resume.is_none() || matches!(self.session.phase, Phase::Host | Phase::Paired) {
            self.vacant_until = now + Duration::from_secs(900);
        }
        self.guest = None;
        self.session.phase = Phase::Waiting;
        self.session.greeting = None;
        self.session.resync = false;
        self.session.until = self.vacant_until;
        self.keep = now + Duration::from_secs(3);
        self.inbox.lock().map_err(|_| LOST)?.pairing = Pairing::Vacant;
        Ok(())
    }

    fn interrupted(&mut self, now: Instant) -> Result<Instant, &'static str> {
        if self.session.phase == Phase::Paired {
            self.vacant_until = now + Duration::from_secs(900);
        }
        self.guest = None;
        // A pending MATCH also becomes a recovery, even if the game never
        // saw a peer open. The repeated dials leave this notification alone.
        let mut inbox = self.inbox.lock().map_err(|_| LOST)?;
        inbox.pairing = Pairing::Matching;
        inbox.rejoining = true;
        Ok(self.expires.min(self.vacant_until).min(now + RESUME_GRACE))
    }

    fn resumed(&mut self, packet: Packet, now: Instant) -> Result<(), &'static str> {
        let Packet::Text(text) = packet else {
            return Err(HOST_ENDED);
        };
        let Some(number) = text
            .strip_prefix("RESUMED ")
            .and_then(|text| text.parse::<u16>().ok())
        else {
            return Err(HOST_ENDED);
        };
        if number < self.number || text != format!("RESUMED {number}") {
            return Err(HOST_ENDED);
        }
        self.number = number;
        self.heard_relay(now);
        self.probe_at = now + PROBE_AFTER;
        // Resume starts vacant. A queued MATCH may follow immediately.
        self.session.phase = Phase::Waiting;
        self.wait(now)
    }

    fn heard_relay(&mut self, now: Instant) {
        self.relay_heard = now;
        self.probe_sent = None;
    }

    fn probe_expired(&self, now: Instant) -> bool {
        self.probe_sent
            .is_some_and(|sent| now.duration_since(sent) >= PROBE_TIMEOUT)
    }

    fn step(
        &mut self,
        packet: Option<Packet>,
        now: Instant,
        mut send: impl FnMut(Packet) -> Result<bool, ()>,
    ) -> Result<bool, &'static str> {
        if now >= self.expires {
            return Err(EXPIRED);
        }
        // The relay may report the guest's timeout on the very poll that
        // would expire that peer locally. The host's hour still wins above.
        if matches!(self.session.phase, Phase::Joining | Phase::Paired)
            && matches!(&packet, Some(Packet::Text(s)) if s == "VACANT")
        {
            self.heard_relay(now);
            self.wait(now)?;
            return Ok(true);
        }
        if !self.session.accepts(now) {
            return Err(self.failure());
        }
        let pending = packet.is_some();
        match (self.session.phase, packet) {
            (_, None) => {}
            (Phase::Waiting | Phase::Joining | Phase::Paired, Some(Packet::Text(s)))
                if self.resume.is_some() && s == "ALIVE" => {}
            (Phase::Host, Some(Packet::Text(s))) => {
                let raw = s.strip_prefix("GROUP ").ok_or(UNAVAILABLE)?;
                let code = if let Some((code, ticket)) = raw.split_once(' ') {
                    let code = issued(code)?;
                    let ticket = HostTicket::parse(ticket).ok_or(UNAVAILABLE)?;
                    self.resume = Some(Resume {
                        code: code.clone(),
                        ticket,
                    });
                    code
                } else {
                    issued(raw)?
                };
                self.notify
                    .try_send(Notice::Invitation(code))
                    .map_err(|_| LOST)?;
                self.wait(now)?;
            }
            (Phase::Waiting, Some(Packet::Text(s))) => {
                let next = self.number.checked_add(1).ok_or(LOST)?;
                if s != format!("MATCH {next}") {
                    return Err(LOST);
                }
                self.number = next;
                self.inbox.lock().map_err(|_| LOST)?.pairing = Pairing::Matching;
                // BEGIN is ordered after all old writes. Allow the relay's 8 s
                // reservation timeout plus time for VACANT to get back to us.
                send(Packet::Text(format!("BEGIN {next}"))).map_err(|_| LOST)?;
                self.session.phase = Phase::Joining;
                self.session.until = now + Duration::from_secs(15);
            }
            (Phase::Joining, Some(Packet::Text(s))) if s == "PAIRED" => {
                let (notify, receive) = sync_channel(RELAY_WINDOW);
                let (post, outgoing) = sync_channel(OUTBOX);
                self.session.accept(Packet::Text(s), now, &notify)?;
                self.guest = Some(Guest {
                    notify,
                    outgoing,
                    outbox: Outbox::default(),
                });
                self.inbox.lock().map_err(|_| LOST)?.pairing = Pairing::Ready {
                    post: Some(post),
                    receive,
                };
            }
            (Phase::Paired, Some(game @ Packet::Binary(_))) => {
                let guest = self.guest.as_ref().ok_or(LOST)?;
                self.session.accept(game, now, &guest.notify)?;
                send(Packet::Text("ACK".into())).map_err(|_| LOST)?;
            }
            _ => return Err(self.failure()),
        }
        if pending {
            self.heard_relay(now);
        }
        if self.resume.is_some()
            && now >= self.probe_at
            && now.duration_since(self.relay_heard) >= PROBE_AFTER
        {
            // Start the response deadline only after a probe enters the
            // transport queue. Already queued writes still own flow control.
            if send(Packet::Text("KEEP".into())).is_ok_and(|queued| queued) {
                self.probe_sent.get_or_insert(now);
            }
            self.probe_at = now + PROBE_INTERVAL;
        }
        if let Some(guest) = &mut self.guest {
            if guest
                .outbox
                .forward(&guest.outgoing, now, self.state, &mut send)?
            {
                return Ok(true);
            }
        } else if self.resume.is_none()
            && matches!(self.session.phase, Phase::Waiting | Phase::Joining)
            && now >= self.keep
        {
            send(Packet::Text("KEEP".into())).map_err(|_| LOST)?;
            self.keep = now + Duration::from_secs(3);
        }
        Ok(pending)
    }
}

pub(super) fn run(
    _outgoing: &Receiver<Vec<u8>>,
    notify: &SyncSender<Notice>,
    state: &State,
    worker: &Arc<Worker>,
) -> &'static str {
    run_connecting(notify, state, |destination| {
        Socket::connect(HOST, destination, Arc::clone(worker))
    })
}

pub(super) fn run_connecting(
    notify: &SyncSender<Notice>,
    state: &State,
    mut connect: impl FnMut(grpc::Destination) -> Result<Socket, ()>,
) -> &'static str {
    let host = Host::new(Instant::now(), state, notify);
    let Ok(socket) = connect(grpc::Destination::HostGroup) else {
        return UNAVAILABLE;
    };
    drive(host, socket, connect)
}

fn drive(
    mut host: Host<'_>,
    mut socket: Socket,
    mut connect: impl FnMut(grpc::Destination) -> Result<Socket, ()>,
) -> &'static str {
    let mut retries = 0;
    let mut recovering = None;
    let mut writable = true;
    while !host.state.stop.load(Relaxed) {
        let now = Instant::now();
        if now >= host.expires {
            return EXPIRED;
        }
        let packet = match socket.read() {
            Ok(packet) => packet,
            Err(()) => return host.ended(),
        };
        let interrupted = match recovering {
            Some((until, dial_by)) => {
                if now >= until {
                    return HOST_ENDED;
                }
                if now >= dial_by || matches!(packet, Some(Packet::Unavailable)) {
                    true
                } else if let Some(packet) = packet {
                    if let Err(reason) = host.resumed(packet, now) {
                        return reason;
                    }
                    recovering = None;
                    continue;
                } else {
                    thread::sleep(POLL);
                    continue;
                }
            }
            None => {
                matches!(packet, Some(Packet::Unavailable))
                    || (host.resume.is_some()
                        && writable
                        && packet.is_none()
                        && host.probe_expired(now))
            }
        };
        if interrupted {
            if host.resume.is_none() || retries == MAX_RETRIES {
                return host.ended();
            }
            let until = if let Some((until, _)) = recovering {
                until
            } else {
                match host.interrupted(now) {
                    Ok(until) => until,
                    Err(reason) => return reason,
                }
            };
            drop(socket);
            let delay = if recovering.is_some() {
                FAILED_DIAL_DELAY
            } else {
                RETRY_DELAY
            };
            let Some(replacement) = reopen(&host, &mut retries, until, delay, &mut connect) else {
                return HOST_ENDED;
            };
            socket = replacement;
            recovering = Some((until, (Instant::now() + RESUME_DIAL).min(until)));
            writable = true;
            continue;
        }
        match host.step(packet, now, |p| {
            if writable {
                writable = socket.join_send(p)?;
            }
            Ok(writable)
        }) {
            Ok(true) => {}
            Ok(false) => thread::sleep(POLL),
            Err(_) if host.state.stop.load(Relaxed) => break,
            Err(LOST) => return host.ended(),
            Err(reason) => return reason,
        }
    }
    if host.resume.is_some() {
        if let Some((until, dial_by)) = recovering {
            // The new call may have taken the seat just as Disconnect was
            // pressed. Wait briefly for its ordered admission before END.
            let until = until.min(dial_by).min(Instant::now() + RETRY_DELAY);
            while Instant::now() < until {
                match socket.read() {
                    Ok(Some(packet)) => {
                        if host.resumed(packet, Instant::now()).is_ok() {
                            socket.finish();
                        }
                        break;
                    }
                    Ok(None) => thread::sleep(POLL),
                    _ => break,
                }
            }
        } else {
            socket.finish();
        }
    }
    host.failure()
}

fn reopen(
    host: &Host<'_>,
    retries: &mut u8,
    until: Instant,
    mut delay: Duration,
    connect: &mut impl FnMut(grpc::Destination) -> Result<Socket, ()>,
) -> Option<Socket> {
    let resume = host.resume.as_ref()?;
    while *retries < MAX_RETRIES {
        let at = Instant::now() + delay;
        if at >= until {
            break;
        }
        while Instant::now() < at && !host.state.stop.load(Relaxed) {
            thread::sleep(POLL);
        }
        if host.state.stop.load(Relaxed) || Instant::now() >= until {
            break;
        }
        *retries += 1;
        if let Ok(socket) = connect(grpc::Destination::ResumeHostGroup {
            code: resume.code.0.clone(),
            ticket: resume.ticket.clone(),
        }) {
            return Some(socket);
        }
        delay = FAILED_DIAL_DELAY;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::wire;

    fn fixture() -> (Arc<State>, SyncSender<Notice>, Room) {
        let state = Arc::new(State::default());
        let (notify, receive) = sync_channel(2);
        let (post, _) = sync_channel(OUTBOX);
        let room = Room {
            state: state.clone(),
            receive,
            post,
            code: None,
            seat: None,
            open: false,
        };
        (state, notify, room)
    }

    fn text(s: &str) -> Packet {
        Packet::Text(s.into())
    }

    fn hello(world: u64) -> Vec<u8> {
        let mut greeting = wire::tests::greeting();
        greeting.world = world;
        Message::Greeting(Box::new(greeting)).bytes()
    }

    fn tick(
        host: &mut Host<'_>,
        now: Instant,
        packet: Option<Packet>,
    ) -> Result<Vec<Packet>, &'static str> {
        let mut sent = vec![];
        host.step(packet, now, |p| {
            sent.push(p);
            Ok(true)
        })?;
        Ok(sent)
    }

    fn group(host: &mut Host<'_>, now: Instant) {
        let line = format!("GROUP {}", "ab".repeat(16));
        assert_eq!(tick(host, now, Some(text(&line))), Ok(vec![]));
    }

    fn pair(host: &mut Host<'_>, now: Instant, n: u16) {
        assert_eq!(
            tick(host, now, Some(text(&format!("MATCH {n}")))),
            Ok(vec![text(&format!("BEGIN {n}"))])
        );
        assert_eq!(tick(host, now, Some(text("PAIRED"))), Ok(vec![]));
    }

    #[test]
    fn vacancy_during_begin_or_first_greeting_keeps_the_same_invite() {
        let (state, notify, mut room) = fixture();
        let start = Instant::now();
        let at = |s| start + Duration::from_secs(s);
        let mut host = Host::new(start, &state, &notify);
        assert_eq!(tick(&mut host, at(3), None), Ok(vec![]));
        group(&mut host, at(4));
        let code = "ab".repeat(16);
        assert_eq!(room.next(), None);
        assert_eq!(room.invitation(), Some(code.as_str()));
        room.send(hello(0));
        assert_eq!(tick(&mut host, at(6), None), Ok(vec![]));
        assert_eq!(tick(&mut host, at(7), None), Ok(vec![text("KEEP")]));
        assert_eq!(
            tick(&mut host, at(8), Some(text("MATCH 1"))),
            Ok(vec![text("BEGIN 1")])
        );
        assert_eq!(room.invitation(), None);
        assert_eq!(tick(&mut host, at(10), None), Ok(vec![text("KEEP")]));
        assert_eq!(tick(&mut host, at(16), Some(text("VACANT"))), Ok(vec![]));
        assert_eq!(room.next(), None);
        assert_eq!(room.invitation(), Some(code.as_str()));
        pair(&mut host, at(17), 2);
        assert_eq!(room.next(), Some(Event::Opened));
        assert_eq!(room.invitation(), None);
        assert_eq!(host.session.until, at(82));
        // The relay times out the first greeting at 60 s. Its VACANT
        // still fits in the host's 65 s deadline with four seconds in transit.
        assert_eq!(tick(&mut host, at(81), None), Ok(vec![]));
        assert_eq!(tick(&mut host, at(81), Some(text("VACANT"))), Ok(vec![]));
        assert_eq!(room.next(), Some(Event::Closed));
        assert_eq!(room.next(), None);
        assert_eq!(room.invitation(), Some(code.as_str()));
        assert!(!state.stop.load(Relaxed));
        pair(&mut host, at(82), 3);
        assert_eq!(room.next(), Some(Event::Opened));
        assert_eq!(
            tick(&mut host, at(123), Some(Packet::Binary(hello(3)))),
            Ok(vec![text("ACK")])
        );
        assert_eq!(room.next(), Some(Event::Message(hello(3))));
        assert_eq!(tick(&mut host, at(136), Some(text("VACANT"))), Ok(vec![]));
        assert_eq!(room.next(), Some(Event::Closed));
        assert_eq!(room.invitation(), Some(code.as_str()));
        room.hang_up();
        assert!(state.stop.load(Relaxed));
        assert_eq!(room.invitation(), None);
        assert_eq!(room.next(), None);
    }

    #[test]
    fn full_queues_and_hidden_switches_cannot_replay_either_side() {
        let (state, notify, mut room) = fixture();
        let now = Instant::now();
        let later = now + Duration::from_secs(3);
        let mut host = Host::new(now, &state, &notify);
        group(&mut host, now);
        pair(&mut host, now, 1);
        assert_eq!(room.next(), Some(Event::Opened));
        room.send(hello(1));
        assert_eq!(
            tick(&mut host, now, None),
            Ok(vec![Packet::Binary(hello(1))])
        );
        let snow = Message::Have(wire::Have { log: 1, count: 9 }).bytes();
        for i in 0..RELAY_WINDOW + 20 {
            let bytes = if i == 0 { hello(1) } else { snow.clone() };
            assert_eq!(
                tick(&mut host, now, Some(Packet::Binary(bytes))),
                Ok(vec![text("ACK")])
            );
        }
        for _ in 0..OUTBOX {
            room.send(snow.clone());
        }
        assert!(matches!(
            room.post.try_send(hello(1)),
            Err(TrySendError::Full(_))
        ));
        for n in 2..=4 {
            assert_eq!(tick(&mut host, now, Some(text("VACANT"))), Ok(vec![]));
            pair(&mut host, now, n);
            // The game still thinks it is sending to guest 1.
            room.send(hello(1));
            assert!(matches!(
                room.post.try_send(snow.clone()),
                Err(TrySendError::Disconnected(_))
            ));
            assert_eq!(
                tick(&mut host, now, Some(Packet::Binary(hello(n.into())))),
                Ok(vec![text("ACK")])
            );
        }
        assert_eq!(tick(&mut host, later, None), Ok(vec![]));
        assert_eq!(room.next(), Some(Event::Closed));
        room.send(hello(1));
        assert_eq!(room.next(), Some(Event::Opened));
        assert_eq!(room.next(), Some(Event::Message(hello(4))));
        assert_eq!(room.next(), None);
        room.send(snow);
        assert_eq!(tick(&mut host, later, None), Ok(vec![]));
        room.send(hello(4));
        assert_eq!(
            tick(&mut host, later, None),
            Ok(vec![Packet::Binary(hello(4))])
        );
        assert_eq!(
            tick(&mut host, later + Duration::from_secs(3), None),
            Ok(vec![
                Packet::Binary(hello(4)),
                Packet::Binary(Message::Away.bytes())
            ])
        );
        assert_eq!(
            room.sent(),
            (hello(1).len() + 2 * hello(4).len() + Message::Away.bytes().len()) as u64
        );
    }

    #[test]
    fn a_dead_host_stream_invalidates_its_invite_even_after_vacancy() {
        let (state, notify, mut room) = fixture();
        let group = text(&format!("GROUP {}", "ab".repeat(16)));
        let (socket, _writer) = Socket::scripted(vec![
            group,
            text("MATCH 1"),
            text("PAIRED"),
            Packet::Binary(hello(1)),
            text("VACANT"),
        ]);
        let reason = drive(Host::new(Instant::now(), &state, &notify), socket, |_| {
            panic!("a legacy host cannot resume")
        });
        assert_eq!(reason, HOST_ENDED);
        assert!(notify.try_send(Notice::Game(Event::Failed(reason))).is_ok());
        assert_eq!(room.next(), Some(Event::Failed(HOST_ENDED)));
        assert_eq!(room.invitation(), None);
        assert_eq!(room.next(), None);
    }

    #[test]
    fn resume_keeps_the_vacancy_budget_and_skips_cancelled_reservations() {
        let (state, notify, mut room) = fixture();
        let start = Instant::now();
        let mut host = Host::new(start, &state, &notify);
        let code = "ab".repeat(16);
        let token = "cd".repeat(16);
        for bad in [token.to_uppercase(), format!("{token} "), "c".repeat(31)] {
            assert_eq!(
                tick(&mut host, start, Some(text(&format!("GROUP {code} {bad}")))),
                Err(UNAVAILABLE)
            );
        }
        assert_eq!(
            tick(
                &mut host,
                start,
                Some(text(&format!("GROUP {code} {token}")))
            ),
            Ok(vec![])
        );
        assert_eq!(room.next(), None);
        assert_eq!(room.invitation(), Some(code.as_str()));
        assert_eq!(
            tick(&mut host, start + Duration::from_secs(895), None),
            Ok(vec![text("KEEP")])
        );
        assert_eq!(
            tick(
                &mut host,
                start + Duration::from_secs(896),
                Some(text("MATCH 1"))
            ),
            Ok(vec![text("BEGIN 1")])
        );
        let interrupted = start + Duration::from_secs(897);
        let vacancy = start + Duration::from_secs(900);
        assert_eq!(host.interrupted(interrupted), Ok(vacancy));
        assert_eq!(room.next(), Some(Event::Rejoining));
        assert_eq!(room.invitation(), None);
        for bad in ["RESUMED 0", "RESUMED +2", "RESUMED 03", "MATCH 2"] {
            assert!(host.resumed(text(bad), interrupted).is_err());
        }
        assert_eq!(host.resumed(text("RESUMED 3"), interrupted), Ok(()));
        assert_eq!(host.expires, start + Duration::from_secs(3600));
        assert_eq!(host.session.until, vacancy);
        assert_eq!(room.invitation(), Some(code.as_str()));
        assert_eq!(
            tick(&mut host, interrupted, Some(text("MATCH 4"))),
            Ok(vec![text("BEGIN 4")])
        );
    }

    #[test]
    fn alive_counts_only_as_relay_activity_for_an_opted_in_host() {
        let (state, notify, mut room) = fixture();
        let now = Instant::now();
        let mut host = Host::new(now, &state, &notify);
        let code = "ab".repeat(16);
        let ticket = "cd".repeat(16);
        assert_eq!(
            tick(
                &mut host,
                now,
                Some(text(&format!("GROUP {code} {ticket}")))
            ),
            Ok(vec![])
        );
        pair(&mut host, now, 1);
        assert_eq!(room.next(), Some(Event::Opened));
        let expires = host.session.until;
        let probe = now + Duration::from_millis(3950);
        let reply = probe + Duration::from_millis(100);
        assert!(!host.probe_expired(probe));
        assert_eq!(tick(&mut host, probe, None), Ok(vec![text("KEEP")]));
        assert!(!host.probe_expired(reply));
        assert_eq!(tick(&mut host, reply, Some(text("ALIVE"))), Ok(vec![]));
        assert_eq!(
            tick(&mut host, probe + Duration::from_secs(1), None),
            Ok(vec![])
        );
        assert_eq!(room.next(), None);
        assert_eq!(host.relay_heard, reply);
        assert_eq!(host.session.heard, now);
        assert_eq!(host.session.greeting, None);
        assert_eq!(host.session.until, expires);
        assert!(!host.probe_expired(reply + PROBE_TIMEOUT));

        let rejected_at = reply + PROBE_AFTER;
        assert_eq!(host.step(None, rejected_at, |_| Ok(false)), Ok(false));
        let sent_at = rejected_at + PROBE_INTERVAL;
        assert!(!host.probe_expired(sent_at));
        assert_eq!(tick(&mut host, sent_at, None), Ok(vec![text("KEEP")]));
        assert!(host.probe_expired(sent_at + PROBE_TIMEOUT));

        let (state, notify, _room) = fixture();
        let mut legacy = Host::new(now, &state, &notify);
        group(&mut legacy, now);
        assert!(tick(&mut legacy, probe, Some(text("ALIVE"))).is_err());
    }

    #[test]
    fn covered_window_cannot_hide_terminal_failure() {
        let (state, notify, mut room) = fixture();
        let now = Instant::now();
        let mut host = Host::new(now, &state, &notify);
        group(&mut host, now);
        pair(&mut host, now, 1);
        for _ in 0..RELAY_WINDOW + 1 {
            assert_eq!(
                tick(&mut host, now, Some(Packet::Binary(hello(1)))),
                Ok(vec![text("ACK")])
            );
        }
        assert!(notify.try_send(Notice::Game(Event::Failed(LOST))).is_ok());
        assert_eq!(room.next(), Some(Event::Failed(LOST)));
        assert_eq!(room.next(), None);
        assert_eq!(room.invitation(), None);
        assert!(state.stop.load(Relaxed));
    }

    #[test]
    fn exact_controls_and_a_new_greeting_are_required_for_every_guest() {
        let (state, notify, _room) = fixture();
        let now = Instant::now();
        let mut host = Host::new(now, &state, &notify);
        let code = "ab".repeat(16);
        for bad in [
            format!("INVITE {code}"),
            format!("GROUP {}", code.to_uppercase()),
            format!("GROUP  {code}"),
            format!("GROUP {code}\n"),
            format!("group {code}"),
            "PAIRED".into(),
        ] {
            assert_eq!(tick(&mut host, now, Some(text(&bad))), Err(UNAVAILABLE));
        }
        group(&mut host, now);
        for bad in [
            "MATCH 0", "MATCH +1", "MATCH 01", "MATCH 2", "MATCH  1", "MATCH 1 ", "match 1",
            "PAIRED", "VACANT",
        ] {
            assert!(tick(&mut host, now, Some(text(bad))).is_err());
        }
        let packet = || Some(Packet::Binary(hello(1)));
        assert!(tick(&mut host, now, packet()).is_err());
        assert_eq!(
            tick(&mut host, now, Some(text("MATCH 1"))),
            Ok(vec![text("BEGIN 1")])
        );
        assert!(tick(&mut host, now, packet()).is_err());
        assert!(tick(&mut host, now, Some(text("MATCH 2"))).is_err());
        assert_eq!(tick(&mut host, now, Some(text("PAIRED"))), Ok(vec![]));
        assert_eq!(tick(&mut host, now, packet()), Ok(vec![text("ACK")]));
        assert_eq!(tick(&mut host, now, Some(text("VACANT"))), Ok(vec![]));
        assert!(tick(&mut host, now, Some(text("MATCH 1"))).is_err());
        host.number = u16::MAX - 1;
        pair(&mut host, now, u16::MAX);
        assert_eq!(
            tick(&mut host, now, Some(Packet::Binary(Message::Away.bytes()))),
            Err(LOST)
        );
        assert_eq!(tick(&mut host, now, Some(text("VACANT"))), Ok(vec![]));
        assert_eq!(tick(&mut host, now, Some(text("MATCH 65536"))), Err(LOST));
    }

    #[test]
    fn waiting_and_matching_are_bounded_and_pairing_never_renews_the_hour() {
        let start = Instant::now();
        let at = |s| start + Duration::from_secs(s);
        let (state, notify, _room) = fixture();
        let mut host = Host::new(start, &state, &notify);
        assert!(!host.session.accepts(at(15)));
        group(&mut host, start);
        assert!(!host.session.accepts(at(900)));
        assert_eq!(tick(&mut host, at(898), None), Ok(vec![text("KEEP")]));
        assert_eq!(
            tick(&mut host, at(899), Some(text("MATCH 1"))),
            Ok(vec![text("BEGIN 1")])
        );
        assert!(!host.session.accepts(at(914)));
        assert_eq!(tick(&mut host, at(907), Some(text("VACANT"))), Ok(vec![]));
        assert!(!host.session.accepts(at(1807)));
        for (n, second) in [(2, 1800), (3, 2699), (4, 3598)] {
            assert_eq!(
                tick(&mut host, at(second - 1), None),
                Ok(vec![text("KEEP")])
            );
            pair(&mut host, at(second), n);
            if n < 4 {
                assert_eq!(
                    tick(&mut host, at(second), Some(text("VACANT"))),
                    Ok(vec![])
                );
            }
        }
        assert_eq!(
            tick(&mut host, at(3599), Some(Packet::Binary(hello(4)))),
            Ok(vec![text("ACK")])
        );
        assert_eq!(
            tick(&mut host, at(3600), Some(text("VACANT"))),
            Err(EXPIRED)
        );
    }
}
