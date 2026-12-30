//! A guest can rejoin its original invitation after an established call fails.
//! The old stream and both of its game queues end before another Join starts.
use super::{group::Pairing, grpc::JoinReadError, *};
use std::sync::Mutex;

const GUEST_ENDED: &str = "Connection to your host ended. Check their invitation.";
const REJOIN_FAILED: &str = "Couldn’t reconnect. Ask your host for their current code.";
// A covered host sends a greeting and Away every three seconds. Leave
// a second for ordinary lag before cancelling the stuck call.
const SILENCE: Duration = Duration::from_secs(4);
const RETRY_DELAY: Duration = Duration::from_millis(250);
// If cancellation is lost and the relay rejects the next Join, use the last
// valid traffic to estimate when its five-second ACK timeout can clear the
// seat. Allow a watchdog tick for outstanding deliveries.
const SEAT_RELEASE: Duration = Duration::from_millis(5250);
// Rejoins keep the original lifetime (at most an hour).
const MAX_RETRIES: usize = 2;
const REJOIN_BY: Duration = Duration::from_secs(20);

pub(super) fn run(code: &Invite, state: &State, worker: &Arc<Worker>) -> &'static str {
    run_connecting(code, state, |code| {
        Socket::connect(
            HOST,
            grpc::Destination::Pair(Some(code.0.clone())),
            worker.clone(),
        )
    })
}

pub(super) fn run_connecting(
    code: &Invite,
    state: &State,
    connect: impl FnMut(&Invite) -> Result<Socket, ()>,
) -> &'static str {
    run_with(code, state, connect, |retry_at| {
        while !state.stop.load(Relaxed) && Instant::now() < retry_at {
            thread::sleep(POLL);
        }
    })
}

fn run_with(
    code: &Invite,
    state: &State,
    mut connect: impl FnMut(&Invite) -> Result<Socket, ()>,
    mut wait: impl FnMut(Instant),
) -> &'static str {
    let inbox = state
        .pair
        .get_or_init(|| Mutex::new(group::Inbox::default()));
    let mut lifetime = None;
    let mut seat_release = None;
    let mut retries = 0;
    loop {
        let retry = match Attempt::run(state, inbox, lifetime, || connect(code)) {
            Ok(retry) => retry,
            Err(reason) => return reason,
        };
        let mut retry_at = Instant::now() + RETRY_DELAY;
        let failure = match retry {
            Retry::Interrupted { until, heard } => {
                lifetime.get_or_insert(until);
                seat_release = Some(heard + SEAT_RELEASE);
                GUEST_ENDED
            }
            Retry::Unavailable => REJOIN_FAILED,
            Retry::SeatRejected => {
                if let Some(seat_release) = seat_release {
                    retry_at = retry_at.max(seat_release);
                }
                REJOIN_FAILED
            }
        };
        let Some(until) = lifetime else { return MISSED };
        if retries == MAX_RETRIES || retry_at >= until || state.stop.load(Relaxed) {
            return failure;
        }
        match inbox.lock() {
            Ok(mut handoff) => handoff.rejoin(),
            Err(_) => return GUEST_ENDED,
        }
        retries += 1;
        wait(retry_at);
    }
}

enum Retry {
    Interrupted { until: Instant, heard: Instant },
    Unavailable,
    SeatRejected,
}

#[cfg_attr(test, derive(Debug, PartialEq, Eq))]
enum Progress {
    Idle,
    Busy,
    Interrupted,
    SeatRejected,
}

struct Attempt<'a> {
    state: &'a State,
    inbox: &'a Mutex<group::Inbox>,
    session: Session,
    previous_lifetime: Option<Instant>,
    greet_by: Instant,
    unpublished: Option<Pairing>,
    notify: SyncSender<Notice>,
    outgoing: Receiver<Vec<u8>>,
    outbox: Outbox,
    writable: bool,
}

impl<'a> Attempt<'a> {
    fn new(
        now: Instant,
        state: &'a State,
        inbox: &'a Mutex<group::Inbox>,
        previous_lifetime: Option<Instant>,
    ) -> Self {
        let (notify, receive) = sync_channel(RELAY_WINDOW);
        let (post, outgoing) = sync_channel(OUTBOX);
        Self {
            state,
            inbox,
            session: Session::new(true, now),
            previous_lifetime,
            greet_by: now + REJOIN_BY,
            unpublished: Some(Pairing::Ready {
                post: Some(post),
                receive,
            }),
            notify,
            outgoing,
            outbox: Outbox::default(),
            writable: true,
        }
    }

    fn failure(&self) -> &'static str {
        if self.previous_lifetime.is_some() && self.session.greeting.is_none() {
            REJOIN_FAILED
        } else if self.session.phase == Phase::Joining {
            MISSED
        } else {
            GUEST_ENDED
        }
    }

    fn active(&self, now: Instant) -> bool {
        !self.state.stop.load(Relaxed)
            && self.session.accepts(now)
            && self.previous_lifetime.is_none_or(|until| {
                now < until && (now < self.greet_by || self.session.greeting.is_some())
            })
    }

    fn run(
        state: &'a State,
        inbox: &'a Mutex<group::Inbox>,
        previous_lifetime: Option<Instant>,
        connect: impl FnOnce() -> Result<Socket, ()>,
    ) -> Result<Retry, &'static str> {
        let now = Instant::now();
        let mut attempt = Self::new(now, state, inbox, previous_lifetime);
        if !attempt.active(now) {
            return Err(attempt.failure());
        }
        let mut socket = match connect() {
            Ok(socket) => socket,
            Err(()) if previous_lifetime.is_some() => return Ok(Retry::Unavailable),
            Err(()) => return Err(attempt.failure()),
        };
        loop {
            match attempt.step(&mut socket, Instant::now())? {
                Progress::Idle => thread::sleep(POLL),
                Progress::Busy => {}
                Progress::Interrupted => {
                    return Ok(if attempt.session.greeting.is_some() {
                        Retry::Interrupted {
                            until: attempt.session.until,
                            heard: attempt.session.heard,
                        }
                    } else {
                        Retry::Unavailable
                    });
                }
                Progress::SeatRejected => return Ok(Retry::SeatRejected),
            }
        }
    }

    fn step(&mut self, socket: &mut Socket, now: Instant) -> Result<Progress, &'static str> {
        if !self.active(now) {
            return Err(self.failure());
        }
        let packet = match socket.join_read() {
            Ok(packet) => packet,
            Err(JoinReadError::SeatRejected) if self.previous_lifetime.is_some() => {
                return Ok(Progress::SeatRejected);
            }
            Err(_) => return Err(self.failure()),
        };
        // A scheduled delay alone is harmless if valid data is already queued.
        if packet.is_none()
            && self.writable
            && self.session.greeting.is_some()
            && now.duration_since(self.session.heard) >= SILENCE
        {
            return Ok(Progress::Interrupted);
        }
        let pending = packet.is_some();
        if let Some(packet) = packet {
            if matches!(packet, Packet::Unavailable) {
                return if self.session.greeting.is_some() || self.previous_lifetime.is_some() {
                    Ok(Progress::Interrupted)
                } else {
                    Err(self.failure())
                };
            }
            let ack = self
                .session
                .accept(packet, now, &self.notify)
                .map_err(|reason| {
                    if reason == OTHER_VERSION {
                        reason
                    } else {
                        self.failure()
                    }
                })?;
            if ack && self.writable {
                self.writable = socket
                    .join_send(Packet::Text("ACK".into()))
                    .map_err(|_| self.failure())?;
            }
        }
        if self.session.phase == Phase::Paired {
            if let Some(ready) = self.unpublished.take() {
                self.inbox.lock().map_err(|_| self.failure())?.pairing = ready;
            }
            if self.writable
                && self
                    .outbox
                    .forward(&self.outgoing, now, self.state, |packet| {
                        self.writable = socket.join_send(packet)?;
                        Ok(self.writable)
                    })?
            {
                return Ok(Progress::Busy);
            }
        }
        Ok(if pending {
            Progress::Busy
        } else {
            Progress::Idle
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::wire;

    fn fixture() -> (Arc<State>, SyncSender<Notice>, Room) {
        let state = Arc::new(State::default());
        let (notify, receive) = sync_channel(1);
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

    fn invite() -> Invite {
        Invite::parse(&"a1".repeat(16)).unwrap()
    }

    fn paired() -> Packet {
        Packet::Text("PAIRED".into())
    }

    fn hello(world: u64) -> Vec<u8> {
        let mut hello = wire::tests::greeting();
        hello.world = world;
        Message::Greeting(Box::new(hello)).bytes()
    }

    #[test]
    fn repeated_interruptions_spend_at_most_two_rejoins_and_keep_only_the_latest_hello() {
        let (state, _notify, mut room) = fixture();
        let code = invite();
        let mut calls = (1..=3).map(|world| {
            Socket::scripted(vec![
                paired(),
                Packet::Binary(hello(world)),
                Packet::Unavailable,
            ])
            .0
        });
        assert_eq!(
            run_with(
                &code,
                &state,
                |retry| {
                    assert_eq!(*retry, code);
                    Ok(calls
                        .next()
                        .expect("only the original Join and two replacements"))
                },
                |_| {}
            ),
            GUEST_ENDED
        );
        assert!(calls.next().is_none());
        assert_eq!(room.next(), Some(Event::Rejoining));
        assert_eq!(room.next(), Some(Event::Opened));
        assert_eq!(room.next(), Some(Event::Message(hello(3))));
        assert_eq!(room.next(), None);
        assert_eq!(room.invitation(), None);
    }

    #[test]
    fn a_failed_replacement_dial_can_use_the_remaining_attempt() {
        let (state, _notify, mut room) = fixture();
        let code = invite();
        let stream = |world| {
            Socket::scripted(vec![
                paired(),
                Packet::Binary(hello(world)),
                Packet::Unavailable,
            ])
            .0
        };
        let mut calls = [Ok(stream(1)), Err(()), Ok(stream(2))].into_iter();
        let mut waits = Vec::new();
        assert_eq!(
            run_with(
                &code,
                &state,
                |retry| {
                    assert_eq!(*retry, code);
                    calls.next().expect("only two replacement calls")
                },
                |at| waits.push(at),
            ),
            GUEST_ENDED
        );
        assert!(calls.next().is_none());
        assert_eq!(waits.len(), 2);
        assert!(waits[1].duration_since(waits[0]) < RETRY_DELAY * 2);
        assert_eq!(room.next(), Some(Event::Rejoining));
        assert_eq!(room.next(), Some(Event::Opened));
        assert_eq!(room.next(), Some(Event::Message(hello(2))));
    }

    #[test]
    fn a_covered_host_and_buffered_packets_do_not_trip_the_silence_watchdog() {
        let (state, _notify, _room) = fixture();
        let inbox = Mutex::new(group::Inbox::default());
        let now = Instant::now();
        let (mut socket, relay, _writer) =
            Socket::scripted_open(vec![paired(), Packet::Binary(hello(1))]);
        let mut attempt = Attempt::new(now, &state, &inbox, None);
        assert_eq!(attempt.step(&mut socket, now), Ok(Progress::Busy));
        assert_eq!(attempt.step(&mut socket, now), Ok(Progress::Busy));
        assert_eq!(
            attempt.step(&mut socket, now + Duration::from_millis(3900)),
            Ok(Progress::Idle)
        );
        assert!(
            relay
                .try_send(Ok(Packet::Binary(Message::Away.bytes())))
                .is_ok()
        );
        assert_eq!(attempt.step(&mut socket, now + SILENCE), Ok(Progress::Busy));
        assert_eq!(
            attempt.step(&mut socket, now + SILENCE * 2),
            Ok(Progress::Interrupted)
        );
    }

    #[test]
    fn rejection_normal_end_away_and_invalid_game_do_not_retry() {
        let mut old = wire::version();
        old[5] = old[5].wrapping_sub(1);
        let cases = [
            (vec![], MISSED),
            (vec![Packet::Unavailable], MISSED),
            (vec![paired(), Packet::Unavailable], GUEST_ENDED),
            (vec![paired(), Packet::Binary(hello(1))], GUEST_ENDED),
            (
                vec![
                    paired(),
                    Packet::Binary(hello(1)),
                    Packet::Binary(Message::Away.bytes()),
                ],
                GUEST_ENDED,
            ),
            (
                vec![paired(), Packet::Binary(vec![255]), Packet::Unavailable],
                GUEST_ENDED,
            ),
            (
                vec![paired(), Packet::Binary(old), Packet::Unavailable],
                OTHER_VERSION,
            ),
        ];
        for (packets, expected) in cases {
            let (state, _notify, _room) = fixture();
            let mut call = Some(Socket::scripted(packets).0);
            assert_eq!(
                run_with(
                    &invite(),
                    &state,
                    |_| Ok(call.take().unwrap()),
                    |_| panic!("unexpected retry")
                ),
                expected
            );
            assert!(call.is_none());
        }
    }

    #[test]
    fn an_initial_seat_rejection_does_not_retry() {
        let (state, _notify, _room) = fixture();
        let (socket, received, _writer) = Socket::scripted_open(vec![]);
        received.try_send(Err(JoinReadError::SeatRejected)).unwrap();
        let mut call = Some(socket);
        assert_eq!(
            run_with(
                &invite(),
                &state,
                |_| Ok(call.take().unwrap()),
                |_| panic!("unexpected retry"),
            ),
            MISSED
        );
    }

    #[test]
    fn intentional_disconnect_cancels_a_pending_retry() {
        let (state, _notify, mut room) = fixture();
        let mut first = Some(
            Socket::scripted(vec![
                paired(),
                Packet::Binary(hello(1)),
                Packet::Unavailable,
            ])
            .0,
        );
        assert_eq!(
            run_with(
                &invite(),
                &state,
                |_| Ok(first.take().unwrap()),
                |_| {
                    assert_eq!(room.next(), Some(Event::Rejoining));
                    room.hang_up();
                }
            ),
            REJOIN_FAILED
        );
        assert!(state.stop.load(Relaxed));
        assert_eq!(room.next(), None);
    }

    #[test]
    fn full_queues_and_a_covered_window_cannot_carry_gameplay_across_rejoin() {
        let (state, _notify, mut room) = fixture();
        let inbox = state
            .pair
            .get_or_init(|| Mutex::new(group::Inbox::default()));
        let now = Instant::now();
        let snow = Message::Have(wire::Have { log: 7, count: 5 }).bytes();
        let (mut old_stream, mut old_writer) = Socket::scripted(
            [paired(), Packet::Binary(hello(1))]
                .into_iter()
                .chain((0..RELAY_WINDOW).map(|_| Packet::Binary(snow.clone())))
                .chain([Packet::Unavailable])
                .collect(),
        );
        let mut old = Attempt::new(now, &state, inbox, None);
        assert_eq!(old.step(&mut old_stream, now), Ok(Progress::Busy));
        assert_eq!(room.next(), Some(Event::Opened));
        room.send(hello(1));
        for _ in 0..=RELAY_WINDOW {
            assert_eq!(old.step(&mut old_stream, now), Ok(Progress::Busy));
        }
        assert_eq!(old_writer.len(), RELAY_WINDOW + 2);
        assert!(old_writer.try_recv().unwrap().ends_with(b"ACK"));
        assert!(old_writer.try_recv().unwrap().ends_with(&hello(1)));
        for _ in 0..OUTBOX {
            room.send(snow.clone());
        }
        assert!(matches!(
            room.post.try_send(snow.clone()),
            Err(TrySendError::Full(_))
        ));
        assert_eq!(old.step(&mut old_stream, now), Ok(Progress::Interrupted));
        drop(old_stream);
        drop(old);
        inbox.lock().unwrap().rejoin();
        assert!(matches!(
            room.post.try_send(snow.clone()),
            Err(TrySendError::Disconnected(_))
        ));

        let (mut fresh_stream, mut writer) =
            Socket::scripted(vec![paired(), Packet::Binary(hello(2))]);
        let mut fresh = Attempt::new(now, &state, inbox, Some(now + Duration::from_secs(60)));
        assert_eq!(fresh.step(&mut fresh_stream, now), Ok(Progress::Busy));
        assert_eq!(fresh.step(&mut fresh_stream, now), Ok(Progress::Busy));
        assert!(writer.try_recv().unwrap().ends_with(b"ACK"));
        assert!(
            writer.try_recv().is_err(),
            "the old greeting must never be written to the new stream"
        );
        assert_eq!(room.next(), Some(Event::Rejoining));
        assert_eq!(room.next(), Some(Event::Opened));
        assert_eq!(room.next(), Some(Event::Message(hello(2))));
        assert_eq!(room.next(), None);
        assert_eq!(room.sent(), hello(1).len() as u64);
    }

    #[test]
    fn the_game_waits_for_a_fresh_host_without_ending_the_current_run() {
        game_rejoins(true);
    }

    #[test]
    fn the_game_handles_rejoining_when_it_slept_through_opened() {
        game_rejoins(false);
    }

    fn game_rejoins(observed_open: bool) {
        use crate::{
            game::{GameSession, Screen, UiCommand, lobby::Action},
            net::Net,
            settings::{TEST_HILL, UserSettings},
        };

        let mut settings = UserSettings::default();
        settings.choose_place(TEST_HILL);
        let mut game = GameSession::new_sync(settings, false).unwrap();
        game.apply_command(UiCommand::OpenTogether);
        game.apply_command(UiCommand::Together(Action::InternetJoin));
        game.lobby.enter_invite(&invite().0, true);
        game.apply_command(UiCommand::Together(Action::Join));
        let (state, _notify, room) = fixture();
        let mut net = None;
        assert!(game.lobby.update(&mut net, |_| {
            Ok(Net::new(
                Box::new(room),
                "Joining your friend online…".into(),
            ))
        }));
        let mut net = net.unwrap();
        game.drop_in_sync().unwrap();
        let start = game.ride.start().0;
        let position = game.ride.snapshot().com;
        let mut greeting = wire::tests::greeting();
        greeting.place = TEST_HILL.into();
        greeting.weather = 0;
        greeting.world = game.preset_grounds(TEST_HILL, 0).unwrap().world;
        let hello = Message::Greeting(Box::new(greeting)).bytes();
        let inbox = state
            .pair
            .get_or_init(|| Mutex::new(group::Inbox::default()));
        let now = Instant::now();
        let (mut stream, _writer) = Socket::scripted(vec![paired(), Packet::Binary(hello.clone())]);
        let mut original = Attempt::new(now, &state, inbox, None);
        assert_eq!(original.step(&mut stream, now), Ok(Progress::Busy));
        assert_eq!(original.step(&mut stream, now), Ok(Progress::Busy));
        if observed_open {
            game.company = Some(net.frame(&game, 0.));
            assert!(net.group_host().is_some());
        }
        drop(original);
        inbox.lock().unwrap().rejoin();

        let (mut stream, _writer) = Socket::scripted(vec![paired(), Packet::Binary(hello)]);
        let mut replacement = Attempt::new(now, &state, inbox, Some(now + Duration::from_secs(90)));
        for time in [1., 2.] {
            game.company = Some(net.frame(&game, time));
            game.group_arrival(&net, true);
            assert_eq!(
                game.company.as_ref().unwrap().line,
                "Rejoining your friend…"
            );
            assert!(!net.group_departed());
            assert!(net.group_host().is_none());
            assert_eq!(replacement.step(&mut stream, now), Ok(Progress::Busy));
        }
        game.company = Some(net.frame(&game, 3.));
        game.group_arrival(&net, true);
        assert!(net.group_host().is_some());
        assert_eq!(game.screen, Screen::Skiing);
        assert_eq!(game.ride.start().0, start);
        assert_eq!(game.ride.snapshot().com, position);
    }

    #[test]
    fn a_replacement_must_greet_fresh_and_never_renews_the_invite_lifetime() {
        let (state, _notify, _room) = fixture();
        let inbox = Mutex::new(group::Inbox::default());
        let now = Instant::now();
        let lifetime = now + Duration::from_secs(30);
        for (last, at, expected) in [
            (Message::Away.bytes(), now, Err(REJOIN_FAILED)),
            (hello(2), now + REJOIN_BY, Err(REJOIN_FAILED)),
            (hello(2), now, Ok(Progress::Busy)),
        ] {
            let (mut socket, mut writer) = Socket::scripted(vec![paired(), Packet::Binary(last)]);
            let mut attempt = Attempt::new(now, &state, &inbox, Some(lifetime));
            assert_eq!(attempt.step(&mut socket, now), Ok(Progress::Busy));
            assert_eq!(attempt.step(&mut socket, at), expected);
            if expected.is_ok() {
                assert!(writer.try_recv().unwrap().ends_with(b"ACK"));
                assert!(!attempt.active(lifetime));
            } else {
                assert!(writer.try_recv().is_err());
            }
        }
    }
}
