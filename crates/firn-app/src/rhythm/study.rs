//! Deterministic runs on the real Freight Yard hill. Only the start mark
//! and the stick inputs are staged. No sample, track or saved run is needed.
use super::{Chart, GameSession, Line, decode::Song, line::Move, player::LEAD};
use crate::settings::UserSettings;
use firn_sim::{
    input::{Buttons, InputFrame},
    sim::Spawn,
    skier::Grab,
    snapshot::SkierMode,
};
use glam::{DVec2, DVec3};

mod capture;
mod descent;
mod import;
mod route;

const RATE: u32 = 48_000;
const HZ: usize = 60;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Run {
    Carve,
    Rail,
    Air,
    Flow,
}

impl Run {
    fn start(self, drop: Spawn) -> Spawn {
        let (x, z, speed) = match self {
            Self::Carve => (0., 2., 9.),
            // The run-in falls across the hill. Start uphill of the
            // centreline so a neutral skier reaches the box.
            Self::Rail => (-13.2, 20., 9.),
            Self::Air => (13., 395., 20.),
            Self::Flow => return drop,
        };
        Spawn {
            x: drop.x + x,
            z: drop.z + z,
            speed,
            heading: DVec3::Z,
        }
    }

    fn length(self) -> usize {
        match self {
            Self::Carve => 11,
            Self::Rail => 7,
            Self::Air => 8,
            Self::Flow => 31,
        }
    }

    fn ticks(self) -> &'static [f64] {
        // Seconds on the run clock, including silent lead. The last two
        // fixtures target the rail entry, pop, launch, grab and touchdown.
        match self {
            Self::Carve => &[1.8, 2.8, 3.8, 4.8, 5.8, 6.8, 7.8, 8.8, 9.8],
            Self::Rail => &[1.9, 2.8, 3.7, 4.52, 5.25],
            Self::Air => &[1.84, 3.02, 3.72, 5.04, 6.12],
            Self::Flow => &[
                1.8, 2.92, 3.82, 5.1, 6.40, 7.18, 7.95, 8.69, 9.94, 10.86, 11.94, 13.68, 15.28,
                16.4, 18.0, 19.15, 20., 21., 21.73, 22.46, 24.1, 25.25, 26.41, 27.50, 28.36, 29.57,
            ],
        }
    }

    fn clicks(self) -> Song {
        let rate = RATE as usize;
        let mut frames = vec![[0; 2]; self.length() * rate - (LEAD * rate as f64) as usize];
        let mut noise = 6123_u32;
        for (i, &at) in self.ticks().iter().enumerate() {
            let big = match self {
                Self::Carve => i >= 4,
                Self::Rail => i >= 2,
                Self::Air => (1..=3).contains(&i),
                Self::Flow => matches!(i, 5..=7 | 11..=13 | 17..=19 | 23..=25),
            };
            // A short filtered noise click. Longer, louder transients
            // exercise the section detector independently of turn speed.
            let n = if big { rate / 9 } else { rate / 29 };
            let start = ((at - LEAD) * rate as f64).round() as usize;
            let mut x = 0.;
            for (j, pair) in frames[start..start + n].iter_mut().enumerate() {
                noise ^= noise << 13;
                noise ^= noise >> 17;
                noise ^= noise << 5;
                let white = (noise as i32) as f64 / i32::MAX as f64;
                let low = i % 2 == 1;
                x += (white - x) * if low { 0.044 } else { 0.85 };
                let envelope = (-4. * j as f64 / n as f64).exp();
                let gain = if low { 44_000. } else { 13_000. };
                *pair = [(x * gain * envelope * if big { 1. } else { 0.42 }) as i16; 2];
            }
        }
        Song { rate: RATE, frames }
    }
}

/// Two seconds down a ridge. The results come with the next frame.
pub(crate) fn song_at_its_end(playlist: &[&str]) -> (GameSession, super::Rhythm) {
    let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
    game.apply_command(crate::game::UiCommand::DropTestHill);
    let frames = vec![[0; 2]; 8_000 * 2];
    let chart = Chart::read(&Song { rate: 8000, frames });
    let (mut stage, mut line) = super::Stage::course(chart, 2.);
    for i in 0..=120 {
        let time = f64::from(i) / 60. - LEAD;
        stage.advance(&mut line, time, InputFrame::default(), false);
    }
    let rhythm = super::Rhythm {
        song: Some((line, super::Player::played(2. + super::stage::RUN_OUT))),
        stage: Some(Box::new(stage)),
        track: Some(super::recent::Track::File {
            path: "song.wav".into(),
            video: None,
        }),
        queue: playlist
            .iter()
            .map(|path| super::recent::Track::File {
                path: path.into(),
                video: None,
            })
            .collect(),
        ..Default::default()
    };
    (game, rhythm)
}

impl super::Rhythm {
    /// Songs still on the playlist. One leaves it as soon as it is started,
    /// whether or not it can be loaded.
    pub(crate) fn listed(&self) -> usize {
        self.queue.len()
    }

    /// The song that is on. Without an artist it is a file of the player's own.
    pub(crate) fn plays(&mut self, title: &str, artist: &str) {
        self.track = Some(if artist.is_empty() {
            super::recent::Track::File {
                path: format!("music/{title}.mp3").into(),
                video: None,
            }
        } else {
            super::recent::Track::Installed {
                slot: 1,
                title: title.into(),
                artist: artist.into(),
            }
        });
    }
}

/// The next song has just finished loading.
pub(crate) fn load_next(rhythm: &mut super::Rhythm) {
    let (_, mut next) = song_at_its_end(&[]);
    let (line, _) = next.song.take().unwrap();
    let player = super::Player::played(-LEAD);
    let (stage, track) = (next.stage.take(), next.track.take().unwrap());
    let task = std::thread::spawn(|| Ok((line, player, stage, track)));
    while !task.is_finished() {
        std::thread::yield_now();
    }
    rhythm.cancel = Default::default();
    rhythm.launch = true;
    rhythm.loading = Some(super::Import { task, slot: None });
}

fn session() -> GameSession {
    let mut g = GameSession::new_sync(UserSettings::default(), true).unwrap();
    g.settings.run.drop_index = g
        .drop_infos
        .iter()
        .position(|p| p.name == "Freight Yard")
        .unwrap();
    g.drop_in_sync().unwrap();
    g
}

fn ski(
    g: &mut GameSession,
    run: Run,
    phase: f64,
    mut observe: impl FnMut(usize, &mut GameSession, &Line),
) -> Line {
    // Restarting a fixture changes ride.spawn(). Always measure marks from
    // the mountain's Freight Yard drop, even after another run.
    let drop =
        crate::ride::drop_spawn(g.ride.hill.world().unwrap(), g.settings.run.drop_index).unwrap();
    g.restart_with_tuning((g.ride.place().to_owned(), run.start(drop)));
    let chart = Chart::read(&run.clicks());
    assert_eq!(chart.accents.len(), run.ticks().len());
    let mut line = Line::new(chart, run.length() as f64 - LEAD);
    let mut release = false;
    let mut route = route::Route::default();
    for frame in 1..=HZ * run.length() {
        let t = frame as f64 / HZ as f64;
        let s = &g.last_snapshot;
        let input =
            |turn, forward| InputFrame::from_axes(turn, forward, 0.15, 0., Buttons::default());
        release |= s.trick.due;
        let controls = match run {
            Run::Carve => input(((t - phase) * std::f64::consts::PI).cos() * 0.36, 0.),
            Run::Rail => {
                let turn = if s.grind.on && t < 4.1 { 0.99 } else { 0. };
                let flick = if (3.74..4.36).contains(&t) {
                    -1.
                } else if (4.36..4.48).contains(&t) {
                    1.
                } else {
                    0.
                };
                input(turn, 0.).with_body(flick, 0.)
            }
            Run::Air if s.mode == SkierMode::Airborne && !release => {
                input(0., -1.).with_body(0., -1.)
            }
            Run::Air => input(0., 0.),
            Run::Flow => route.input(s, t, drop),
        };
        g.step_frame(1. / HZ as f64, controls, DVec2::ZERO, Default::default());
        assert_ne!(
            g.last_snapshot.mode,
            SkierMode::Crashed,
            "{run:?} at {t:.3}s"
        );
        line.step(t - LEAD, &g.last_snapshot);
        observe(frame, g, &line);
    }
    line
}

#[test]
fn freight_yard() {
    let mut game = session();
    for (run, phase) in [
        (Run::Flow, 0.),
        (Run::Carve, 0.),
        (Run::Carve, 0.35),
        (Run::Carve, -0.35),
        (Run::Rail, 0.),
        (Run::Air, 0.),
    ] {
        let mut shifted = [-0.35, 0.35].map(|offset| {
            let mut chart = Chart::read(&run.clicks());
            for accent in &mut chart.accents {
                accent.at += offset;
            }
            Line::new(chart, run.length() as f64 - LEAD)
        });
        let mut linked = Vec::new();
        let mut last = None;
        let line = ski(&mut game, run, phase, |_, g, line| {
            for other in &mut shifted {
                other.step(line.time, &g.last_snapshot);
            }
            if let Some(link) = line.last
                && Some(link.action) != last
            {
                linked.push(link.action);
                last = Some(link.action);
            }
            if let Some(hit) = line.last
                && hit.at == line.time
            {
                println!(
                    "{run:?} {phase:.2} {:.3} {:?} {:+.0} ms xz {:.2}",
                    line.time + LEAD,
                    hit.action,
                    hit.offset * 1e3,
                    hit.point
                );
            }
            g.take_pending_spray();
        });
        println!(
            "{run:?} {phase:.2} {} hits · best {} · {} pts · {linked:?}",
            line.hits, line.best, line.score
        );
        assert!(line.score > 0);
        for other in shifted {
            assert_eq!(
                (other.hits, other.best, other.score),
                (line.hits, line.best, line.score)
            );
        }
        let dock = [Move::Grind, Move::Slide, Move::Pop, Move::Land];
        match run {
            Run::Carve => {
                for right in [false, true] {
                    assert!(linked.contains(&Move::Carve { right }));
                }
            }
            Run::Rail => assert_eq!(linked, dock),
            Run::Flow => {
                assert!(linked.windows(dock.len()).any(|moves| moves == dock));
                let tricks: Vec<_> = linked
                    .iter()
                    .filter_map(|action| match action {
                        Move::Trick(t) => Some((t.spins, t.flips, t.grab)),
                        _ => None,
                    })
                    .collect();
                assert_eq!(
                    tricks,
                    [
                        (1, 0, Some(Grab::Tail)),
                        (-1, 0, Some(Grab::Mute)),
                        (0, -1, Some(Grab::Mute)),
                    ]
                );
            }
            Run::Air => {
                assert!(linked.contains(&Move::Grab));
                assert!(linked.iter().any(|a| {
                    matches!(a, Move::Trick(trick) if trick.flips == -1 && trick.grab.is_some())
                }));
            }
        }
    }
}
