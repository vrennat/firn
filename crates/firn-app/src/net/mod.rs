//! Skiing with a friend or on the shared mountain. Each machine simulates its own skier.
//! The other skier arrives as poses and a separate stream of snow cuts.
//!
//! - [`wire`]: what is said, as bytes. Nothing in it knows how they travel.
//! - [`Link`]: local, Tailscale and opt-in internet play.
//! - [`partner`]: the other skier as drawn here.
//! - [`Net`]: puts them together once a frame. The other skier's tracks change the snow.
//!
//! See `docs/multiplayer.md`.

mod contact;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod https;
#[cfg(not(target_arch = "wasm32"))]
mod internet;
pub mod local;
mod mountain;
mod partner;
mod visitor;
use mountain::Mountain;
use visitor::Visitor;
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
pub(crate) const BATCH: usize = 64;

/// What a [`Link`] reports, in the order it happened.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// A replacement stream is pending.
    #[cfg(not(target_arch = "wasm32"))]
    Rejoining,
    /// Somebody new is there.
    Opened,
    Message(Vec<u8>),
    Closed,
    /// Nobody could be reached, and why. It is tried again.
    Failed(&'static str),
}

/// Carries messages between games. It finds and keeps the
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
    /// Only the shared mountain assigns a seat, after opening the stream.
    fn seat(&self) -> Option<u8> {
        None
    }
    /// Only a waiting online host has a code. Never put this in Company or a log.
    fn invitation(&self) -> Option<&str> {
        None
    }
}

/// Full means full. Never split an online group over hidden copies of the hill.
const CAPACITY: usize = 16;
pub const HAS_MOUNTAIN: bool = cfg!(not(target_arch = "wasm32"));
pub const HAS_INTERNET: bool = cfg!(not(target_arch = "wasm32"));
pub const HAS_TAILSCALE: bool = cfg!(any(target_os = "macos", target_os = "windows"));

/// How to find the other game from the title screen or command line.
#[derive(Clone, Debug, PartialEq)]
pub enum Way {
    Host,
    Join(String),
    Tailscale(Role, std::net::Ipv4Addr),
    Mountain,
    InternetHost,
    InternetJoin(Invite),
}

/// In-memory invite, never an address or a URL.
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

pub(crate) const OTHER_VERSION: &str = "Your friend has another version of Firn";

// Version 3 combines the mountain and snow in one number. It has no
// separate build number, so the only build we can show is our own.
static OTHER_WORLD: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    format!(
        "Different versions or snow settings.\nUse the same Firn build. Yours is {}.",
        *crate::version::SCREEN_LABEL
    )
});

#[derive(Clone, Copy)]
pub(crate) struct Landing {
    pub trick: firn_sim::skier::Trick,
    pub landed: Landed,
    /// Fraction of the display time elapsed on the receiving game.
    pub phase: f32,
}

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
    /// A hint for the invited guest's first drop, valid for this frame only.
    lobby_at: Option<DVec3>,
}

pub struct Net {
    link: Box<dyn Link>,
    /// What to say while nobody is there.
    alone: String,
    open: bool,
    repeat_host: bool,
    #[cfg(not(target_arch = "wasm32"))]
    rejoining_invite: bool,
    friend: Visitor,
    /// Even a close and another arrival in one frame end a local caption.
    fresh_link: bool,
    mountain: Option<Mountain>,
    /// Why nobody can be let in.
    trouble: Option<&'static str>,
    /// Which ground of the game the grounds were worked out for, and when.
    grounds: Option<(u64, f64, Grounds)>,
    greeted: Option<(f64, Greeting)>,
    away_at: f64,
    voice: Voice,
    seen: bool,
}

/// Turns the player's own run into moments to send.
#[derive(Default)]
struct Voice {
    on: bool,
    stretch: u16,
    /// Tick the stretch began with, the last one looked at, and which start of the
    /// ride that was.
    from: u64,
    phase: u32,
    last: u64,
    start: u64,
    knocks: Knocks,
    next: f64,
}

impl Voice {
    // The first tick may have an offset. Even across the minute mark,
    // only simulation ticks set the spacing of two consecutive poses.
    fn stamp(&self) -> u32 {
        let elapsed = self.last.saturating_sub(self.from);
        self.phase
            .saturating_add(elapsed.min(u64::from(u32::MAX)) as u32)
    }

    fn moment(&mut self, game: &GameSession, now: f64) -> Option<Moment> {
        let s = game.ride.snapshot();
        let start = game.ride.start().0;
        let restart = game.last_snapshot.events.contains(&SimEvent::Restart);
        if !self.on || restart || start != self.start || s.tick < self.last {
            *self = Self {
                on: true,
                stretch: self.stretch.wrapping_add(1),
                from: s.tick,
                phase: (now.rem_euclid(60.) * 1000.).round() as u32,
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
            time: self.stamp(),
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
                SimEvent::WaterEntry { velocity, .. } => {
                    self.body = self.body.max(velocity.length());
                }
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
    fn hosting(link: Box<dyn Link>) -> Self {
        let mut net = Self::new(link, "Waiting for a friend".into());
        net.repeat_host = true;
        net
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn open(way: &Way) -> Result<Self, String> {
        Ok(match way {
            Way::Mountain => Self::shared(Box::new(internet::Room::shared()?)),
            Way::InternetHost => Self::hosting(Box::new(internet::Room::group()?)),
            Way::InternetJoin(code) => Self::new(
                Box::new(internet::Room::join(code.clone())?),
                "Joining your friend online…".into(),
            ),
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
            repeat_host: false,
            #[cfg(not(target_arch = "wasm32"))]
            rejoining_invite: false,
            friend: Visitor::default(),
            fresh_link: true,
            mountain: None,
            trouble: None,
            grounds: None,
            greeted: None,
            away_at: 0.,
            voice: Voice::default(),
            seen: false,
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn shared(link: Box<dyn Link>) -> Self {
        let mut net = Self::new(link, "Joining Alderhorn…".into());
        net.mountain = Some(Mountain::default());
        net
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn failure(&self) -> Option<&'static str> {
        self.trouble
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn rejoining(&self) -> bool {
        self.rejoining_invite && self.trouble.is_none() && self.invitation().is_none()
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn group_departed(&self) -> bool {
        !self.open && self.trouble.is_some()
    }

    /// Only the invited guest consumes this. listen checks the host's
    /// mountain, preset and stock snow fingerprint before accepting a peer.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn group_host(&self) -> Option<(&Greeting, bool)> {
        let peer = self.friend.peer.as_ref()?;
        (self.open && self.mountain.is_none() && self.trouble.is_none())
            .then_some((&peer.greeting, !peer.away))
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn arrival_position(&self) -> Option<DVec3> {
        let (_, skiing) = self.group_host()?;
        if skiing && self.same_world() {
            self.friend.peer.as_ref()?.lobby_at
        } else {
            None
        }
    }

    pub(crate) fn seat(&self) -> Option<u8> {
        self.link
            .seat()
            .filter(|_| self.open && self.mountain.is_some())
    }

    /// Listens, speaks and moves the other skier on. `now` is any clock, in
    /// seconds.
    pub fn frame(&mut self, game: &GameSession, now: f64) -> Company {
        self.frame_with(game, now, |_| Default::default())
    }

    /// Apply arrivals after reading the latest poses, before following tracks.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn play_frame(
        &mut self,
        game: &mut GameSession,
        now: f64,
        can_drop: bool,
        fit: impl Fn(usize) -> crate::character::draw::Fitting,
    ) {
        game.company = Some(self.frame_with(game, now, fit));
        let private = self
            .group_host()
            .map(|(_, skiing)| skiing)
            .filter(|_| !game.lobby.shared);
        if std::mem::take(&mut self.fresh_link) || private.is_none() {
            game.forget_friend();
        }
        if let Some(skiing) = private {
            game.lobby.friend.get_or_insert_default().landing =
                if skiing && self.seen && self.same_world() {
                    self.friend.partner.trick()
                } else {
                    None
                };
        }
        let active = self.open
            && self.seen
            && can_drop
            && game.screen == Screen::Skiing
            && !game.scout_from_overview
            && !game.note_open
            && !game.on_ridge()
            && !game.ride.began_with_playback()
            && !game.last_snapshot.events.contains(&SimEvent::Restart);
        let world = self
            .grounds
            .as_ref()
            .filter(|_| active)
            .map(|(_, _, g)| g.world);
        if let Some(mountain) = &mut self.mountain {
            mountain.meet(&mut game.ride, world, self.voice.stamp());
        } else {
            self.friend.meet(&mut game.ride, world, self.voice.stamp());
        }
        if self.mountain.is_none() && game.group_skiing() && !game.on_ridge() {
            // Only an accepted one-to-one pose, before camera-distance fading.
            let partner = &self.friend.partner;
            if !self
                .group_host()
                .is_some_and(|(_, skiing)| skiing && self.same_world())
            {
                game.record_friend(None);
            } else if let Some(s) = partner.whole() {
                // A late packet skips a sample. An explicit departure above
                // always breaks the track, even if the guest returns quickly.
                game.record_friend(Some((s, partner.animator.requested)));
            }
        }
        game.shared_arrival(self);
        game.group_arrival(self, can_drop);
        game.lobby
            .receive_invite(self.invitation(), crate::clipboard::copy);
    }

    pub(crate) fn frame_with(
        &mut self,
        game: &GameSession,
        now: f64,
        fit: impl Fn(usize) -> crate::character::draw::Fitting,
    ) -> Company {
        self.seen = (game.screen == Screen::Skiing && !game.scout_from_overview)
            || game.screen.pauses_run();
        if self.mountain.is_some() {
            return self.shared_frame(game, now, fit);
        }
        let ground = game.ride.ground();
        // A host can choose a preset before inviting. The title backdrop
        // may still have yesterday's snow, and loading uses a temporary hill.
        let selected = game.lobby.invited()
            && !game.lobby.guest
            && matches!(
                game.screen,
                Screen::Title | Screen::Together | Screen::Loading { .. }
            );
        let stale = |(g, at, own): &(u64, f64, Grounds)| {
            *g != ground
                || now - at >= AGAIN
                || selected
                    && (own.place != game.settings.run.place
                        || usize::from(own.weather) != game.settings.run.weather_index)
        };
        if self.grounds.as_ref().is_none_or(stale) {
            if self.grounds.as_ref().is_some_and(|(g, ..)| *g != ground) {
                self.friend.partner.clear();
                self.friend.tracks.part();
            }
            let own = if selected && game.snow_tune == Default::default() {
                game.preset_grounds(&game.settings.run.place, game.settings.run.weather_index)
            } else {
                None
            };
            self.grounds = Some((ground, now, own.unwrap_or_else(|| game.grounds())));
        }
        if game.lobby.invited() {
            self.seen &= game.group_run();
        }
        let sharing = self.share_run(game);
        self.seen &= sharing;
        if sharing && (!self.repeat_host || self.open) {
            let jumped = game.last_snapshot.events.contains(&SimEvent::Restart);
            self.friend.tracks.look(&game.ride, jumped);
        }
        self.listen(game, now);
        self.speak(game, now);
        if self.seen {
            self.friend.step(game, now, fit(1), self.voice.stamp());
        } else {
            self.friend.partner.clear();
        }
        let at = self.friend.partner.at().filter(|_| {
            self.seen
                && (!game.lobby.invited()
                    || self.same_world() && self.friend.peer.as_ref().is_some_and(|p| !p.away))
        });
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
        if let Some(mountain) = &self.mountain {
            return mountain.shown(game.last_view.eye, own);
        }
        self.friend
            .partner
            .shown(game.last_view.eye, own)
            .into_iter()
            .collect()
    }

    /// Bytes sent so far.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn sent(&self) -> u64 {
        self.link.sent()
    }

    pub(crate) fn same_world(&self) -> bool {
        self.grounds
            .as_ref()
            .is_some_and(|(.., own)| self.friend.same_world(own.world))
    }

    pub fn nearby(&self) -> impl Iterator<Item = (f64, &firn_sim::snapshot::Snapshot)> {
        self.numbered().map(|(_, other)| other)
    }

    // A departure must not renumber everyone still on the mountain.
    pub(crate) fn numbered(
        &self,
    ) -> impl Iterator<Item = (u8, (f64, &firn_sim::snapshot::Snapshot))> {
        let pair = (self.seen && self.same_world()).then(|| (0, self.friend.partner.snapshot()));
        pair.into_iter().chain(
            self.mountain
                .iter()
                .filter(|_| self.seen)
                .flat_map(Mountain::nearby),
        )
    }

    /// Snow that other skiers have thrown since the last picture.
    pub fn spray(&mut self, game: &GameSession) -> Vec<(f64, Thrown)> {
        let Some((.., own)) = &self.grounds else {
            return vec![];
        };
        if !self.seen {
            return vec![];
        }
        if let Some(mountain) = &mut self.mountain {
            return mountain.spray(game, own.world);
        }
        self.friend.spray(game, own.world)
    }

    /// Brings the tracks of the other skier into the snow of the player. Call after
    /// [`Net::frame`] when showing live movement. Queued cuts wait during pause.
    pub fn follow(&mut self, ride: &mut Ride) {
        if let Some(mountain) = &mut self.mountain {
            mountain.follow(ride);
        } else {
            self.friend.tracks.follow(ride, true);
        }
    }

    /// Compare the same line with and without a visible second skier in a render benchmark.
    #[cfg(any(test, not(target_arch = "wasm32")))]
    pub(crate) fn draw_for_comparison(&mut self, ride: &mut Ride) {
        self.friend.tracks.follow(ride, false);
    }

    fn listen(&mut self, game: &GameSession, now: f64) {
        if let Some(peer) = &mut self.friend.peer {
            peer.lobby_at = None;
        }
        for _ in 0..BATCH {
            let Some(event) = self.link.next() else {
                return;
            };
            match event {
                Event::Opened => {
                    self.forget();
                    // It may be somebody else, or a game that counts from one again.
                    self.friend.partner = Partner::default();
                    self.friend.own_clothes = false;
                    self.friend.tracks.meet();
                    self.away_at = 0.;
                    // Only a greeting shows that another version is no more.
                    self.trouble = self.trouble.filter(|t| *t == OTHER_VERSION);
                    self.open = true;
                }
                #[cfg(not(target_arch = "wasm32"))]
                Event::Rejoining => {
                    self.forget();
                    self.friend = Visitor::default();
                    self.voice = Voice::default();
                    self.trouble = None;
                    self.rejoining_invite = true;
                }
                Event::Closed => {
                    self.forget();
                    if self.repeat_host {
                        // VACANT is a live host, even when a replacement
                        // already queued its greeting before this frame.
                        self.trouble = None;
                    } else if game.lobby.invited() {
                        self.trouble = Some("Your friend left the group");
                    }
                }
                Event::Failed(why) => {
                    self.forget();
                    self.trouble = Some(why);
                }
                Event::Message(bytes) if self.open => match Message::read(&bytes) {
                    Ok(message) => self.hear_pair(message, game, now),
                    // The other one has to hear this too, so the link ends it.
                    Err(Bad::Version) => {
                        if game.lobby.invited() {
                            self.forget();
                        }
                        self.trouble = Some(OTHER_VERSION);
                    }
                    Err(Bad::Nonsense) => {
                        self.link.hang_up();
                        self.forget();
                        if game.lobby.invited() {
                            self.trouble = Some("Lost connection to your friend");
                        }
                    }
                },
                Event::Message(_) => {}
            }
        }
        // A full batch may still leave an Away or a new mountain queued.
        // Require a new pose before the lobby starts a guest automatically.
        if !self.seen
            && game.lobby.group_guest()
            && let Some(peer) = &mut self.friend.peer
        {
            peer.away = true;
            peer.lobby_at = None;
        }
    }

    /// A recording can have its own snow and tuning. Stay connected, but keep
    /// both sets of tracks separate until the next live start.
    fn share_run(&self, game: &GameSession) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        if game.ride.began_with_playback() {
            return false;
        }
        !game.lobby.invited() || self.seen
    }

    fn hear_pair(&mut self, message: Message, game: &GameSession, now: f64) {
        if let Message::Greeting(hello) = &message {
            if game.lobby.invited()
                && game.lobby.guest
                && game
                    .preset_grounds(&hello.place, usize::from(hello.weather))
                    .is_none_or(|own| own.world != hello.world)
            {
                self.friend.peer = None;
                self.friend.partner.clear();
                self.friend.tracks.part();
                self.trouble = Some(
                    if hello.place != crate::settings::TEST_HILL
                        && firn_world::mountain(&hello.place).is_none()
                    {
                        "Your host’s mountain is missing. Use the same Firn build."
                    } else if usize::from(hello.weather) >= game.weather_presets.len() {
                        "Use the same Firn build, a weather preset and default snow."
                    } else {
                        OTHER_WORLD.as_str()
                    },
                );
                return;
            }
            if game.lobby.invited()
                && let Some(peer) = &mut self.friend.peer
                && peer.greeting.world != hello.world
            {
                // A pose from the old mountain cannot start a move.
                peer.away = true;
                self.friend.partner.clear();
            }
            self.trouble = None;
            #[cfg(not(target_arch = "wasm32"))]
            {
                self.rejoining_invite = false;
            }
        }
        // The selected snow can be ahead of the menu backdrop.
        // Do not run remote animation or apply tracks to the lobby backdrop.
        if !self.share_run(game) {
            match message {
                Message::Skier(moment) => {
                    if game.lobby.invited()
                        && let Some(peer) = &mut self.friend.peer
                    {
                        peer.away = false;
                        peer.lobby_at = Some(moment.skier.com);
                    }
                    return;
                }
                Message::Have(_) | Message::Cuts(_) => return,
                _ => {}
            }
        }
        if let Some((.., own)) = &self.grounds {
            self.friend.hear(message, game, now, own.world);
        }
    }

    /// Nobody is there any more. Whoever was fades out.
    fn forget(&mut self) {
        self.fresh_link = true;
        self.open = false;
        self.friend.peer = None;
        self.greeted = None;
        if self.repeat_host {
            // A new guest gets no earlier snow, voice, spray or poses.
            // Discard pending remote cuts on follow, leaving the actual
            // snow already under the host's skis untouched.
            self.friend = Visitor::default();
            self.voice = Voice::default();
        } else {
            self.friend.partner.leave();
        }
        self.friend.tracks.part();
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
        let skiing = if game.lobby.invited() {
            game.group_skiing()
        } else {
            self.seen && game.screen == Screen::Skiing && !game.note_open
        };
        if skiing {
            // The guest needs a live signal even across a change of world.
            // Visitor still discards mismatched poses and cuts.
            if !self.same_world() && !game.lobby.invited() {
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
        if !self.same_world() || !self.share_run(game) {
            self.friend.partner.leave();
            self.friend.tracks.part();
        } else if let Some(sim) = game.ride.sim() {
            let (cuts, have) = self.friend.tracks.say(sim.setup.ski, now);
            let cuts = cuts.into_iter().map(Message::Cuts);
            for message in cuts.chain(have.map(Message::Have)) {
                self.link.send(message.bytes());
            }
        }
    }

    fn line(&self, game: &GameSession) -> String {
        let Some(peer) = &self.friend.peer else {
            return match self.trouble {
                Some(trouble) => trouble.into(),
                #[cfg(not(target_arch = "wasm32"))]
                None if self.rejoining_invite
                    && self.repeat_host
                    && self.link.invitation().is_none() =>
                {
                    "Reconnecting your invitation…".into()
                }
                #[cfg(not(target_arch = "wasm32"))]
                None if self.rejoining_invite && self.repeat_host => self.alone.clone(),
                #[cfg(not(target_arch = "wasm32"))]
                None if self.rejoining_invite => "Rejoining your friend…".into(),
                None if game.note_open => "Waiting for a friend".into(),
                None => self.alone.clone(),
            };
        };
        if game.lobby.invited() {
            if peer.away {
                return "Your friend is in the menus".into();
            }
            if !self.same_world() {
                return if game.lobby.guest {
                    "Your host is on different snow".into()
                } else {
                    "Waiting for your friend to join this run".into()
                };
            }
        }
        if self.same_world() {
            return if peer.away {
                "Your friend is in the menus".into()
            } else {
                "With a friend".into()
            };
        }
        let theirs = &peer.greeting;
        let own = self.grounds.as_ref().map(|(.., g)| g);
        if own.is_some_and(|g| g.place == theirs.place && g.weather == theirs.weather) {
            return OTHER_WORLD.clone();
        }
        // Only names this game knows are shown, never what was sent.
        let Some(place) = firn_world::mountain(&theirs.place) else {
            return "Ask your friend to start on Alderhorn with the same version of Firn".into();
        };
        let place = &place.name;
        let weather = game.weather_presets.get(usize::from(theirs.weather));
        let weather = weather.map_or("Custom", |w| &w.name);
        if let Some(own) = own
            && own.place != theirs.place
        {
            if own.weather == theirs.weather {
                return format!("Choose {place} on the main menu to meet your friend.");
            }
            return format!("Choose {place} and {weather} to meet your friend.");
        }
        format!("Your friend is on {place}. Choose {weather} to meet")
    }
}

#[cfg(test)]
pub(crate) mod tests;
