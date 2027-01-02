//! A fall that carries the skier through the finish. It counts when it began in the
//! last stretch and the body or a ski goes through the arch in that same tumble.

use firn_sim::snapshot::{SimEvent, SkierMode, Snapshot};
use firn_world::{
    FinishGoal,
    finishes::{FALL_LASTS, FALL_REACH},
};
use glam::DVec3;

/// Whether the skier is down, a fall that begins with this tick included.
pub fn down(snap: &Snapshot) -> bool {
    snap.mode == SkierMode::Crashed
        || (snap.events.iter()).any(|e| matches!(e, SimEvent::Crash { .. }))
}

/// The fall in progress, followed from tick to tick.
#[derive(Clone, Debug, Default)]
pub struct Carried {
    /// Where and when the skier was last on their feet, or in the air. None if that is
    /// not known.
    upright: Option<(DVec3, f64)>,
    /// The body and both skis, a tick ago and now.
    parts: Option<[[DVec3; 3]; 2]>,
    down: bool,
    now: f64,
}

impl Carried {
    /// Takes in every tick, upright ones too.
    pub fn follow(&mut self, snap: &Snapshot) {
        let now = [snap.com, snap.skis[0].pose.p, snap.skis[1].pose.p];
        let before = self.parts.map_or(now, |p| p[1]);
        self.parts = Some([before, now]);
        self.down = down(snap);
        self.now = snap.time;
        if !self.down {
            self.upright = Some((snap.com, snap.time));
        }
    }

    /// Whether this fall can still count at a finish.
    pub fn near(&self, goal: &FinishGoal) -> bool {
        self.down
            && self.upright.is_some_and(|(at, since)| {
                (-FALL_REACH..0.0).contains(&goal.signed_along(at))
                    && self.now - since <= FALL_LASTS
            })
    }

    /// Whether the body or a ski went through the arch in this tick.
    pub fn through(&self, goal: &FinishGoal) -> bool {
        self.near(goal)
            && self
                .parts
                .is_some_and(|[before, now]| (0..3).any(|i| goal.crossed(before[i], now[i])))
    }
}
