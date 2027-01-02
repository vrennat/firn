//! From the stance into a fall and back to it.
use firn_sim::math::{Pose, smoothstep};
use firn_sim::snapshot::{RAGDOLL_BODIES, SimEvent, SkierMode, Snapshot};

use super::CharacterTuning;

/// How far the skier is drawn as the fall has them. A restart in the middle of a
/// fall eases back into the stance like any other end of it, so all of this
/// outlasts a run.
#[derive(Clone, Copy, Debug)]
pub(super) struct Tumble {
    weight: f64,
    /// Seconds in which the stance of a skier comes back after a fall.
    settle: f64,
    at_pin: bool,
    /// The body in the fall, as it was last seen.
    pub rag: [Pose; RAGDOLL_BODIES],
}

impl Tumble {
    pub fn new(tune: &CharacterTuning) -> Self {
        Self {
            weight: 0.,
            settle: tune.ragdoll_blend_secs,
            at_pin: false,
            rag: [Pose::IDENTITY; RAGDOLL_BODIES],
        }
    }

    /// The simulation has taken the skier out of the fall.
    pub fn leave(&mut self, s: &Snapshot, restarted: bool) {
        // A pin restart teleports the boots. Start a fresh crouch there.
        self.at_pin = restarted || (self.rag[0].p - s.pelvis.p).length() > 1.4;
    }

    pub fn step(&mut self, s: &Snapshot, tune: &CharacterTuning, dt: f64) {
        let blend_secs = tune.ragdoll_blend_secs.max(0.01);
        if s.mode == SkierMode::Crashed {
            self.at_pin = false;
            self.settle = blend_secs;
            self.weight = (self.weight + dt / blend_secs).min(1.0);
            self.rag = s.ragdoll;
        } else {
            if s.events.contains(&SimEvent::BackUp) {
                // On the skis by themselves: no cut to hide.
                self.settle = tune.rise_blend_secs;
            }
            self.weight = (self.weight - dt / self.settle.max(0.01)).max(0.0);
        }
    }

    /// Something of the fall is still to be seen.
    pub fn going(&self) -> bool {
        self.weight > 0.
    }

    /// Share of the fall and of its end, whichever way it ends.
    pub fn blend(&self) -> f64 {
        smoothstep(0., 1., self.weight)
    }

    /// Share of the crouch in which the skier starts again at a pin.
    pub fn rise(&self) -> f64 {
        if self.at_pin { self.blend() } else { 0. }
    }

    /// Share of the body as the fall has it.
    pub fn fall(&self) -> f64 {
        self.blend() - self.rise()
    }
}
