//! Optional 60 Hz offscreen film for comparing one take across builds.
//! Every frame has 800 stereo samples from the same mix used by the game.
//! Store both streams uncompressed so rendering time never changes the clock.
use crate::audio::{SoundEvent, SoundState, Synth};
use crate::{camera::View, ride::Ride};
use firn_sim::snapshot::Snapshot;
use std::{fs::File, io::Write, path::Path};

pub(super) fn mix(
    synth: &mut Synth,
    s: &Snapshot,
    ride: &Ride,
    mut state: SoundState,
    samples: &mut [f32],
) {
    state.volumes = crate::settings::Volumes::default().to_mix(false);
    synth.set_state(state);
    for ev in &s.events {
        if let Some(cue) = SoundEvent::from_sim_event(ev, s, state.head_yaw, &*ride.hill) {
            synth.push_event(cue);
        }
    }
    synth.render(samples);
}

pub(super) struct Film {
    image: File,
    audio: File,
    log: File,
    synth: Synth,
}

impl Film {
    pub(super) fn create(out: &Path) -> Result<Self, String> {
        let open = |name| File::create(out.join(name)).map_err(|e| e.to_string());
        let mut log = open("frames.csv")?;
        writeln!(log, "seconds,mode,speed,vertical,sluff_kg,near_m,peak,rms")
            .map_err(|e| e.to_string())?;
        Ok(Self {
            image: open("frames.rgba")?,
            audio: open("sound.f32le")?,
            log,
            synth: Synth::new(48000., Default::default()),
        })
    }

    pub(super) fn frame(
        &mut self,
        rgba: &[u8],
        ride: &Ride,
        s: &Snapshot,
        view: View,
        storm: f32,
    ) -> std::io::Result<()> {
        let state =
            SoundState::on_hill(s, ride, ride.sim().map(|sim| &sim.tiles.sluff), view, storm);
        let mut samples = [0_f32; 1600];
        mix(&mut self.synth, s, ride, state, &mut samples);
        self.image.write_all(rgba)?;
        self.audio.write_all(bytemuck::cast_slice(&samples))?;
        let flow = &ride.sim().unwrap().tiles.sluff;
        let nearest = flow
            .fingers
            .iter()
            .filter(|f| f.mass > 0.)
            .map(|f| f.position.distance(s.com))
            .min_by(f64::total_cmp)
            .unwrap_or(-1.);
        let peak = samples.iter().fold(0_f32, |p, x| p.max(x.abs()));
        let rms = (samples.iter().map(|x| x * x).sum::<f32>() / samples.len() as f32).sqrt();
        writeln!(
            self.log,
            "{:.6},{:?},{:.3},{:.3},{:.3},{nearest:.3},{peak:.7},{rms:.7}",
            s.time,
            s.mode,
            s.velocity.length(),
            s.velocity.y,
            flow.mass()
        )
    }
}
