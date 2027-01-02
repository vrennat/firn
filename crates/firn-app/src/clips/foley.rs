//! Each exposure carries its own replay controls. A fresh effects mixer on the
//! writer thread never sees an output device, music player or live audio bus.
use crate::{
    audio::{DEFAULT_SAMPLE_RATE, EventQueue, SoundEvent, SoundState, Synth},
    game::GameSession,
};

pub(super) const RATE: u32 = DEFAULT_SAMPLE_RATE as u32;
pub(super) const SAMPLES: usize = (RATE / super::FPS * 2) as usize;
const _: () = assert!(RATE.is_multiple_of(super::FPS));

pub(super) struct Cues {
    state: SoundState,
    events: EventQueue,
}

impl Cues {
    pub fn at(game: &GameSession) -> Self {
        let s = &game.last_snapshot;
        let mut state = SoundState::on_hill(
            s,
            &game.ride,
            game.replay.tiles.as_ref().map(|tiles| &tiles.sluff),
            game.last_view,
            game.ride.weather(s.time).murk as f32,
        );
        state.volumes = crate::settings::Volumes::default().to_mix(false);
        // ReplayPlayer emits only impulses crossed this tick, including in
        // slow motion. A seek to the first frame emits none.
        let mut events = EventQueue::new();
        for event in &s.events {
            if let Some(cue) =
                SoundEvent::from_sim_event(event, s, state.head_yaw, &*game.ride.hill)
                && !events.push(cue)
            {
                break;
            }
        }
        Self { state, events }
    }

    pub fn render(mut self, synth: &mut Synth, index: usize, count: usize) -> [i16; SAMPLES] {
        synth.set_state(self.state);
        while let Some(event) = self.events.pop() {
            synth.push_event(event);
        }
        let mut pcm = [0.; SAMPLES];
        synth.render(&mut pcm);
        // A selection can start and end in a hard carve. Taper the outer
        // five milliseconds without moving any of the sound in time.
        const FADE: usize = RATE as usize / 200;
        if index == 0 || index + 1 == count {
            let frames = pcm.as_chunks_mut::<2>().0;
            for i in 0..FADE {
                let pos = if index == 0 { i } else { frames.len() - 1 - i };
                for ear in &mut frames[pos] {
                    *ear *= i as f32 / FADE as f32;
                }
            }
        }
        pcm.map(|v| (v * i16::MAX as f32).round() as i16)
    }
}
