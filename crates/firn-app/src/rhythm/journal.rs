//! One line for the session log about each hill, landing and fall. A player may
//! choose to share that log, so nothing here names the song or its file. The
//! seed rebuilds the hill for whoever has the same song.
use super::{Slope, player::LEAD};
use firn_sim::{
    sim::FallCause,
    snapshot::{SimEvent, SkierMode, Snapshot},
};
use glam::DVec3;

#[derive(Default)]
pub(super) struct Journal {
    pub(super) lines: Vec<String>,
    // The last moment on their feet, and whether a fall awaits its cause.
    upright: Option<Moment>,
    fell: bool,
}

impl Journal {
    pub(super) fn new(hill: &Slope) -> Self {
        let line = format!(
            "afterglow_hill seed={} jumps={} rails={}",
            hill.seed,
            hill.flights.len(),
            hill.forks.len()
        );
        Self {
            lines: vec![line],
            ..Self::default()
        }
    }

    pub(super) fn tick(&mut self, hill: &Slope, s: &Snapshot) {
        if s.mode == SkierMode::Crashed {
            self.fell |= self.upright.is_some();
            return;
        }
        let now = Moment::of(s);
        for event in &s.events {
            if let SimEvent::Landing { speed } = event {
                let at = now.told(hill);
                let bank = hill.wave().z;
                let [beat, strong] = hill
                    .off_beat(s.time)
                    .map(|off| off.map_or("none".into(), |off| format!("{off:+.3}")));
                self.lines.push(format!(
                    "afterglow_landing {at} impact_mps={speed:.1} bank_m={bank:.2} beat_s={beat} strong_s={strong}"
                ));
            }
        }
        self.upright = Some(now);
    }

    /// The simulation knows the cause once its frame is done.
    pub(super) fn cause(&mut self, hill: &Slope, cause: Option<FallCause>) {
        if std::mem::take(&mut self.fell)
            && let Some(at) = self.upright.take()
        {
            let at = at.told(hill);
            let cause = cause.map_or("Unknown".into(), |c| format!("{c:?}"));
            self.lines
                .push(format!("afterglow_fall {at} cause={cause}"));
        }
    }
}

struct Moment {
    time: f64,
    z: f64,
    velocity: DVec3,
    skis: DVec3,
    turned: [f64; 2],
}

impl Moment {
    fn of(s: &Snapshot) -> Self {
        Self {
            time: s.time - LEAD,
            z: s.com.z,
            velocity: s.velocity,
            skis: s.skis[0].pose.forward() + s.skis[1].pose.forward(),
            turned: s.trick.turned,
        }
    }

    fn told(&self, hill: &Slope) -> String {
        let jump = hill.flights.partition_point(|f| f.lip <= self.z);
        let lip = jump.checked_sub(1).map_or(0., |i| hill.flights[i].lip);
        let off = self.skis.with_y(0.).angle_between(self.velocity.with_y(0.));
        let [spin, flip] = self.turned.map(f64::to_degrees);
        format!(
            "seed={} music_s={:.3} jump={jump} past_lip_m={:.1} speed_mps={:.1} ski_deg={:.0} spin_deg={spin:.0} flip_deg={flip:.0}",
            hill.seed,
            self.time,
            self.z - lip,
            self.velocity.length(),
            off.to_degrees(),
        )
    }
}
