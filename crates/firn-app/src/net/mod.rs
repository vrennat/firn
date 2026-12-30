//! Skiing with one other person. Each machine simulates its own skier.
//! The other skier arrives as poses and a separate stream of snow cuts.
//!
//! - [`wire`]: what is said, as bytes. Nothing in it knows how they travel.
//! - [`Link`]: local and Tailscale TCP, or an opt-in internet invitation.
//! - [`partner`]: the other skier as drawn here.
//! - [`Net`]: puts them together once a frame. The other skier's tracks change the snow.
//!
//! See `docs/multiplayer.md`.

#[cfg(any(
    all(feature = "grpc", not(target_arch = "wasm32")),
    target_os = "macos",
    target_os = "windows"
))]
mod internet;
pub mod local;
mod partner;
#[cfg(not(target_arch = "wasm32"))]
pub mod pretend;
#[cfg(not(target_arch = "wasm32"))]
pub mod robot;
mod spray;
#[cfg(not(target_arch = "wasm32"))]
pub mod tcp;
mod tracks;
pub mod wire;

use firn_sim::{ski::SkiPreset, skier::Landed, snapshot::SimEvent, snow::Thrown};
use glam::DVec3;

use crate::{
    camera::Mode,
    character::{Look, draw::Shown},
    game::{GameSession, Screen},
    ride::Ride,
};
use partner::Partner;
use tracks::{Trace, Tracks};
use wire::{Bad, Greeting, Knocks, Message, Moment};

/// Poses sent in a second.
pub const RATE: f64 = 20.;
/// Everything but poses is said again this often, s, so that losing one of them
/// does not matter.
const AGAIN: f64 = 2.;
const AWAY_AGAIN: f64 = 0.5;
/// Other clothes or skis take a few milliseconds to make, so not more often than
/// this, s, whoever comes and goes.
const CHANGE: f64 = 5.;
/// Events looked at in one frame, enough for a stall of three seconds. The rest
/// waits for the next frame.
const BATCH: usize = 64;

/// What a [`Link`] reports, in the order it happened.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// Somebody new is there.
    Opened,
    Message(Vec<u8>),
    Closed,
    /// Nobody could be reached, and why. It is tried again.
    Failed(&'static str),
}

/// Carries messages to one other game and back. It finds and keeps the
/// connection by itself, and no call ever waits. It lets go by itself of whoever
/// does not greet in time, or not every few seconds.
///
/// [`Link::send`] and [`Link::hang_up`] are for the one of whom the latest
/// [`Event::Opened`] told. If somebody else has come since, they do nothing.
pub trait Link {
    /// Sends `message` if somebody is there. It may be lost if the network is full.
    fn send(&mut self, message: Vec<u8>);
    fn next(&mut self) -> Option<Event>;
    /// Ends the conversation. Another may follow.
    fn hang_up(&mut self);
    /// Bytes sent so far.
    fn sent(&self) -> u64;
    /// Only a waiting online host has a code. Never put this in Company or a log.
    fn invitation(&self) -> Option<&str> {
        None
    }
}

pub const HAS_INTERNET: bool = cfg!(any(
    all(feature = "grpc", not(target_arch = "wasm32")),
    target_os = "macos",
    target_os = "windows"
));
pub const HAS_TAILSCALE: bool = cfg!(any(target_os = "macos", target_os = "windows"));

/// How to find the other game from the title screen or command line.
#[derive(Clone, Debug, PartialEq)]
pub enum Way {
    Host,
    Join(String),
    Tailscale(Role, std::net::Ipv4Addr),
    InternetHost,
    InternetJoin(Invite),
}

/// Single-use bearer metadata, never an address or a URL.
#[derive(Clone, PartialEq)]
pub struct Invite(String);

impl std::fmt::Debug for Invite {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("[private invitation]")
    }
}

impl Invite {
    fn parse(input: &str) -> Result<Self, &'static str> {
        let code = input.trim();
        if code.len() != 32 || !code.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("Use all 32 characters of your friend’s code.");
        }
        Ok(Self(code.to_ascii_lowercase()))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Host,
    Join,
}

impl Way {
    pub fn guest(&self) -> bool {
        matches!(
            self,
            Self::Join(_) | Self::Tailscale(Role::Join, _) | Self::InternetJoin(_)
        )
    }

    pub fn internet_join(code: &str) -> Result<Self, &'static str> {
        Invite::parse(code).map(Self::InternetJoin)
    }

    pub fn tailscale(role: Role, address: &str) -> Result<Self, &'static str> {
        let peer = address
            .trim()
            .parse::<std::net::Ipv4Addr>()
            .ok()
            .filter(|ip| tailscale_address(*ip))
            .ok_or("Use the 100.x.x.x address shown in Tailscale.")?;
        Ok(Self::Tailscale(role, peer))
    }
}

// A syntax/range check only. Routing and tunnel verification are required
// separately before the network worker can open a link.
fn tailscale_address(ip: std::net::Ipv4Addr) -> bool {
    let [a, b, _, _] = ip.octets();
    a == 100
        && (64..=127).contains(&b)
        && !matches!(
            ip.octets(),
            [100, 64, 0, 0] | [100, 127, 255, 255] | [100, 100, 100, 100]
        )
}

const OTHER_VERSION: &str = "Your friend has another version of Firn";

/// What the player is told.
#[derive(Clone, Debug, PartialEq)]
pub struct Company {
    pub line: String,
    /// Where the other skier is, while skiing together.
    pub at: Option<DVec3>,
}

/// The ground under a skier: the same `world` is the same ground and snow.
#[derive(Clone, Debug, PartialEq)]
pub struct Grounds {
    pub world: u64,
    pub place: String,
    pub weather: u8,
}

/// The other side, once it has said who it is.
struct Peer {
    greeting: Greeting,
    away: bool,
}

pub struct Net {
    link: Box<dyn Link>,
    /// What to say while nobody is there.
    alone: String,
    open: bool,
    /// When clothes and skis were last made, and which.
    dressed: Option<(f64, SkiPreset, Look)>,
    /// Those are the ones of whoever is there now. Nobody is seen in another's.
    own_clothes: bool,
    peer: Option<Peer>,
    /// Why nobody can be let in.
    trouble: Option<&'static str>,
    partner: Partner,
    pub(crate) fitting: crate::character::draw::Fitting,
    /// Which ground of the game the grounds were worked out for, and when.
    grounds: Option<(u64, f64, Grounds)>,
    greeted: Option<(f64, Greeting)>,
    away_at: f64,
    voice: Voice,
    seen: bool,
    tracks: Tracks,
    spray: spray::Spray,
}

/// Turns the player's own run into moments to send.
#[derive(Default)]
struct Voice {
    on: bool,
    stretch: u16,
    /// Tick the stretch began with, the last one looked at, and which start of the
    /// ride that was.
    from: u64,
    last: u64,
    start: u64,
    knocks: Knocks,
    next: f64,
}

impl Voice {
    fn moment(&mut self, game: &GameSession, now: f64) -> Option<Moment> {
        let s = game.ride.snapshot();
        let start = game.ride.start().0;
        let restart = game.last_snapshot.events.contains(&SimEvent::Restart);
        if !self.on || restart || start != self.start || s.tick < self.last {
            *self = Self {
                on: true,
                stretch: self.stretch.wrapping_add(1),
                from: s.tick,
                start,
                next: now,
                ..Self::default()
            };
        }
        self.last = s.tick;
        self.knocks.note(&game.last_snapshot.events);
        if now < self.next {
            return None;
        }
        self.next = (self.next + 1. / RATE).max(now);
        Some(Moment {
            stretch: self.stretch,
            time: (s.tick - self.from).min(u64::from(u32::MAX)) as u32,
            knocks: std::mem::take(&mut self.knocks),
            skier: s.clone(),
        })
    }
}

impl Knocks {
    fn note(&mut self, events: &[SimEvent]) {
        for event in events {
            match event {
                SimEvent::Landing { speed } => self.landing = self.landing.max(*speed),
                SimEvent::BodyImpact { speed, .. } => self.body = self.body.max(*speed),
                SimEvent::Crash { .. } => self.crash = true,
                SimEvent::BackUp => self.up = true,
                SimEvent::Trick { trick, landed } => self.trick = Some((*trick, *landed)),
                _ => {}
            }
        }
    }
}

impl Net {
    #[cfg(not(target_arch = "wasm32"))]
    pub fn open(way: &Way) -> Result<Self, String> {
        Ok(match way {
            #[cfg(any(
                all(feature = "grpc", not(target_arch = "wasm32")),
                target_os = "macos",
                target_os = "windows"
            ))]
            Way::InternetHost | Way::InternetJoin(_) => {
                let (code, line) = match way {
                    Way::InternetJoin(code) => (Some(code.clone()), "Joining your friend online…"),
                    _ => (None, "Waiting for your friend online"),
                };
                let link = internet::Room::open(code)?;
                Self::new(Box::new(link), line.into())
            }
            #[cfg(not(any(
                all(feature = "grpc", not(target_arch = "wasm32")),
                target_os = "macos",
                target_os = "windows"
            )))]
            Way::InternetHost | Way::InternetJoin(_) => {
                return Err("Internet play is unavailable in this build.".into());
            }
            Way::Host => {
                let (link, at) = tcp::Tcp::host(tcp::PORT)?;
                println!(
                    "Hosting. Start the game on the other computer with --join {}",
                    at.ip()
                );
                Self::new(
                    Box::new(link),
                    format!("Waiting for a friend at {}", at.ip()),
                )
            }
            Way::Join(address) => {
                let link = tcp::Tcp::join(address)?;
                Self::new(Box::new(link), format!("Looking for a friend at {address}"))
            }
            Way::Tailscale(role, peer) => {
                if !HAS_TAILSCALE {
                    return Err(
                        "Play over Tailscale needs macOS or Windows. Local play is available here."
                            .into(),
                    );
                }
                let link = tcp::Tcp::tailscale(*role, *peer)?;
                let status = match role {
                    Role::Host => "Waiting for your friend on Tailscale",
                    Role::Join => "Joining your friend on Tailscale",
                };
                Self::new(Box::new(link), status.into())
            }
        })
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn invitation(&self) -> Option<&str> {
        self.link.invitation()
    }

    pub fn new(link: Box<dyn Link>, alone: String) -> Self {
        Self {
            link,
            alone,
            open: false,
            dressed: None,
            own_clothes: false,
            peer: None,
            trouble: None,
            partner: Partner::default(),
            fitting: Default::default(),
            grounds: None,
            greeted: None,
            away_at: 0.,
            voice: Voice::default(),
            seen: false,
            tracks: Tracks::default(),
            spray: Default::default(),
        }
    }

    /// Listens, speaks and moves the other skier on. `now` is any clock, in
    /// seconds.
    pub fn frame(&mut self, game: &GameSession, now: f64) -> Company {
        let ground = game.ride.ground();
        let stale = |(g, at, _): &(u64, f64, Grounds)| *g != ground || now - at >= AGAIN;
        if self.grounds.as_ref().is_none_or(stale) {
            if self.grounds.as_ref().is_some_and(|(g, ..)| *g != ground) {
                self.partner.clear();
                self.tracks.part();
            }
            self.grounds = Some((ground, now, game.grounds()));
        }
        let jumped = game.last_snapshot.events.contains(&SimEvent::Restart);
        self.tracks.look(&game.ride, jumped);
        self.listen(game, now);
        self.speak(game, now);
        // Feedback freezes a ski run in place without changing which screens show a friend.
        self.seen = (game.screen == Screen::Skiing && !game.scout_from_overview)
            || game.screen.pauses_run();
        if self.seen {
            self.partner.animator.fitting = self.fitting;
            self.partner.wind(game.ride.air(), game.last_view.eye);
            self.partner.step(now, &*game.ride.hill);
        } else {
            self.partner.clear();
        }
        let at = self.partner.at().filter(|_| self.seen);
        Company {
            line: self.line(game),
            at,
        }
    }

    /// The other skier for the picture about to be drawn.
    pub fn shown(&self, game: &GameSession) -> Vec<Shown> {
        if !self.seen {
            return vec![];
        }
        let own = match game.camera.mode {
            // It flies by itself, away from the player.
            Mode::Scout => game.last_view.eye,
            _ => game.last_snapshot.com,
        };
        self.partner
            .shown(game.last_view.eye, own)
            .into_iter()
            .collect()
    }

    /// Bytes sent so far.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn sent(&self) -> u64 {
        self.link.sent()
    }

    fn same_world(&self) -> bool {
        match (&self.peer, &self.grounds) {
            (Some(peer), Some((.., own))) => peer.greeting.world == own.world,
            _ => false,
        }
    }

    pub fn nearby(&self) -> Option<(f64, &firn_sim::snapshot::Snapshot)> {
        (self.seen && self.same_world()).then(|| self.partner.snapshot())
    }

    /// Snow that the other skier has thrown since the last picture.
    pub fn spray(&mut self, game: &GameSession) -> Vec<(f64, Thrown)> {
        let Some((peer, s)) = self.peer.as_ref().zip(self.partner.whole()) else {
            return vec![];
        };
        if !self.seen || !self.same_world() {
            return vec![];
        }
        let Some(sim) = game.ride.sim() else {
            return vec![];
        };
        let (snow, eye) = ((&*game.ride.hill, &sim.snow), game.last_view.eye);
        let time = game.last_snapshot.time;
        self.spray.throw(s, peer.greeting.skis, snow, eye, time)
    }

    /// Brings the tracks of the other skier into the snow of the player. Call after
    /// [`Net::frame`] when showing live movement. Queued cuts wait during pause.
    pub fn follow(&mut self, ride: &mut Ride) {
        self.tracks.follow(ride, true);
    }

    /// Compare the same line with and without a visible second skier in a render benchmark.
    #[cfg(any(test, not(target_arch = "wasm32")))]
    pub(crate) fn draw_for_comparison(&mut self, ride: &mut Ride) {
        self.tracks.follow(ride, false);
    }

    fn listen(&mut self, game: &GameSession, now: f64) {
        for _ in 0..BATCH {
            let Some(event) = self.link.next() else { break };
            match event {
                Event::Opened => {
                    self.forget();
                    // It may be somebody else, or a game that counts from one again.
                    self.partner = Partner::default();
                    self.own_clothes = false;
                    self.tracks.meet();
                    // Only a greeting shows that another version is no more.
                    self.trouble = self.trouble.filter(|t| *t == OTHER_VERSION);
                    self.open = true;
                }
                Event::Closed => self.forget(),
                Event::Failed(why) => {
                    self.forget();
                    self.trouble = Some(why);
                }
                Event::Message(bytes) if self.open => match Message::read(&bytes) {
                    Ok(message) => self.hear(message, game, now),
                    // The other one has to hear this too, so the link ends it.
                    Err(Bad::Version) => {
                        self.trouble = Some(OTHER_VERSION);
                    }
                    Err(Bad::Nonsense) => {
                        self.link.hang_up();
                        self.forget();
                    }
                },
                Event::Message(_) => {}
            }
        }
    }

    /// Nobody is there any more. Whoever was fades out.
    fn forget(&mut self) {
        self.open = false;
        self.peer = None;
        self.greeted = None;
        self.partner.leave();
        self.tracks.part();
    }

    fn hear(&mut self, message: Message, game: &GameSession, now: f64) {
        match (message, &mut self.peer) {
            (Message::Greeting(greeting), peer) => {
                self.trouble = None;
                let new = (greeting.skis, greeting.look);
                let made = |(_, skis, look): (f64, SkiPreset, Look)| (skis, look) == new;
                let same = self.dressed.is_some_and(made);
                let may = self.dressed.is_none_or(|(at, ..)| now - at >= CHANGE);
                if !same && may {
                    self.dressed = Some((now, new.0, new.1));
                }
                if (same || may) && !(same && self.own_clothes) {
                    // Otherwise it will be said again.
                    self.own_clothes = true;
                    self.partner.wear(greeting.look);
                }
                if (peer.as_ref()).is_some_and(|p| p.greeting.world != greeting.world) {
                    self.tracks.part();
                }
                let away = peer.as_ref().is_none_or(|p| p.away);
                *peer = Some(Peer {
                    greeting: *greeting,
                    away,
                });
            }
            // The greeting was dropped while this game did not look. It comes again.
            (_, None) => {}
            (Message::Away, Some(peer)) => {
                peer.away = true;
                self.partner.leave();
            }
            (Message::Have(have), Some(_)) => {
                if self.same_world() {
                    self.tracks.told(have, now);
                }
            }
            (Message::Cuts(cuts), Some(_)) => {
                if self.same_world() {
                    self.tracks.hear(cuts, &*game.ride.hill, now);
                }
            }
            (Message::Skier(moment), Some(peer)) => {
                peer.away = false;
                let skis = (self.dressed.filter(|_| self.own_clothes)).map(|(_, skis, _)| skis);
                if let Some(skis) = skis.filter(|_| self.same_world()) {
                    let place = Trace::new(&moment, now);
                    if self.partner.hear(*moment, skis, now) {
                        self.tracks.seen(place);
                    }
                }
            }
        }
    }

    fn speak(&mut self, game: &GameSession, now: f64) {
        let Some((.., grounds)) = &self.grounds else {
            return;
        };
        if !self.open {
            self.voice.on = false;
            return;
        }
        let greeting = Greeting {
            world: grounds.world,
            place: grounds.place.clone(),
            weather: grounds.weather,
            skis: game.settings.ski,
            look: game.settings.look,
        };
        let said = |(at, last): &(f64, Greeting)| now - at < AGAIN && *last == greeting;
        if !self.greeted.as_ref().is_some_and(said) {
            let message = Message::Greeting(Box::new(greeting.clone()));
            self.link.send(message.bytes());
            self.greeted = Some((now, greeting));
        }
        if game.screen == Screen::Skiing && !game.scout_from_overview && !game.note_open {
            // Without the same ground under them a pose means nothing.
            if !self.same_world() {
                self.voice.on = false;
            } else if let Some(moment) = self.voice.moment(game, now) {
                self.link.send(Message::Skier(Box::new(moment)).bytes());
            }
            self.away_at = 0.;
        } else {
            self.voice.on = false;
            if now >= self.away_at {
                self.away_at = now + AWAY_AGAIN;
                self.link.send(Message::Away.bytes());
            }
        }
        if !self.same_world() {
            self.partner.leave();
            self.tracks.part();
        } else if let Some(sim) = game.ride.sim() {
            let (cuts, have) = self.tracks.say(sim.setup.ski, now);
            let cuts = cuts.into_iter().map(Message::Cuts);
            for message in cuts.chain(have.map(Message::Have)) {
                self.link.send(message.bytes());
            }
        }
    }

    fn line(&self, game: &GameSession) -> String {
        let Some(peer) = &self.peer else {
            return match self.trouble {
                Some(trouble) => trouble.into(),
                None if game.note_open => "Waiting for a friend".into(),
                None => self.alone.clone(),
            };
        };
        if self.same_world() {
            return if peer.away {
                "Your friend is in the menus".into()
            } else if let Some((trick, landed)) = self.partner.trick() {
                let how = match landed {
                    Landed::Clean => "clean",
                    Landed::Sketchy => "sketchy",
                    Landed::Bail => "bail",
                };
                format!("Your friend: {}, {how}", trick.name())
            } else {
                "With a friend".into()
            };
        }
        let theirs = &peer.greeting;
        let own = self.grounds.as_ref().map(|(.., g)| g);
        if own.is_some_and(|g| g.place == theirs.place && g.weather == theirs.weather) {
            return "Your friend has other snow settings, so you cannot meet".into();
        }
        // Only names this game knows are shown, never what was sent.
        if theirs.place != firn_world::HOME {
            return "Ask your friend to start on Alderhorn with the same version of Firn".into();
        }
        let weather = game.weather_presets.get(usize::from(theirs.weather));
        let weather = weather.map_or("Custom", |w| &w.name);
        format!("Your friend is on Alderhorn. Choose {weather} to meet")
    }
}

#[cfg(test)]
pub(crate) mod tests;
