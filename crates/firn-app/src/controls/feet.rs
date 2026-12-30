//! Map a pair of thumbs into the skier's existing balance and trick inputs.
//! Keep gestures here, upstream of the 1 kHz recording. The simulation only
//! needs the resulting steering and the requests to each leg.

use crate::settings::SkiControls;
use firn_sim::math::smoothstep;
use glam::DVec2;

#[derive(Clone, Copy, Default)]
pub(super) struct Footwork {
    layout: SkiControls,
    fingers: FingerSpin,
    recently_turning: f64,
    inward: f64,
    release_brake: bool,
    release_slide: bool,
    release_pop: bool,
    crouch: f64,
    air: Option<Flight>,
    // A gesture can start on the very frame on which the boots let go.
    grounded: Option<[DVec2; 2]>,
}

// A held carve is still a carve over a lip. Only a new, one-finger
// squeeze can spin. Letting go of a two-finger squeeze unevenly cannot.
#[derive(Clone, Copy, Default)]
struct FingerSpin {
    armed: bool,
    held: f64,
}

impl FingerSpin {
    fn read(&mut self, [lt, rt]: [f64; 2], aloft: bool, looking: bool) -> f64 {
        let delta = rt - lt;
        let neutral = lt.max(rt) < 0.14;
        if neutral {
            self.held = 0.;
            self.armed = !looking;
        } else if !aloft || looking || lt.min(rt) > 0.20 {
            self.armed = false;
        }
        // A spin held through touchdown must not throw the skier into
        // another turn. The opposite finger can still start a fresh carve.
        if !aloft {
            if self.held * delta > 0. {
                return 0.;
            }
            self.held = 0.;
            return delta * smoothstep(0., 0.045, delta.abs());
        }
        if self.armed && delta.abs() > 0.60 && self.held == 0. {
            self.held = delta.signum();
        }
        if self.armed && self.held * delta > 0. {
            delta
        } else {
            0.
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Flight {
    launch: DVec2,
    spin: bool,
    pitch: bool,
    grab_ready: bool,
    paired_flick: bool,
    reaching: bool,
}

/// All axes after the player's deadzone. Same signs as InputFrame.
#[derive(Clone, Copy, Default)]
pub(super) struct Axes {
    pub turn: f64,
    pub stance: f64,
    pub go: f64,
    pub brake: f64,
    pub body: DVec2,
    pub pressure: f64,
    pub split: f64,
    pub lead: f64,
    /// A deliberate spin request independent of steering on the snow.
    pub spin_request: bool,
    pub slide: bool,
}

// On a circular stick the per-axis deadzone leaves a full diagonal
// barely above the trick threshold. Give the weaker axis a little more
// travel near a firm diagonal, leaving trim and single-axis throws alone.
fn trick_stick(stick: DVec2) -> DVec2 {
    let axes = stick.abs();
    let high = axes.max_element();
    let low = axes.min_element();
    if high <= 0.6 || low <= 0.52 * high {
        return stick;
    }
    let amount = smoothstep(0.76, 0.91, stick.length()) * smoothstep(0.52, 0.69, low / high);
    let target = (0.84 * high).max(0.63).min(high);
    stick.signum() * axes.lerp(axes.max(DVec2::splat(target)), amount)
}

impl Footwork {
    pub fn map(
        &mut self,
        layout: SkiControls,
        aloft: bool,
        left: DVec2,
        right: DVec2,
        triggers: [f64; 2],
        stop: bool,
        looking: bool,
        dt: f64,
    ) -> Axes {
        let [lt, rt] = triggers;
        if layout != self.layout {
            *self = Self {
                layout,
                ..Self::default()
            };
        }
        if layout == SkiControls::Classic {
            let left = if aloft { trick_stick(left) } else { left };
            return Axes {
                turn: left.x,
                stance: left.y,
                go: rt,
                brake: lt,
                body: right,
                ..Axes::default()
            };
        }
        let trigger_turns = layout == SkiControls::TriggerTurns;
        // Keep the same roles as the skier leaves the snow. In Trigger
        // Turns the pop hand flies the trick and the pivot hand grabs.
        let (motion, reach) = if trigger_turns {
            (right, if looking { DVec2::ZERO } else { left })
        } else {
            (left, right)
        };
        let turn = if trigger_turns {
            self.fingers.read(triggers, aloft, looking)
        } else if looking {
            left.x
        } else {
            (left.x + right.x) * 0.5
        };
        let shared = |a: f64, b: f64| {
            if a * b > 0. {
                a.signum() * a.abs().min(b.abs())
            } else {
                0.
            }
        };
        let (go, brake, lift) = if trigger_turns {
            // The right thumb owns the pop from crouch to takeoff. A pitch
            // held through touchdown must return to centre before loading it.
            self.release_pop =
                looking || motion.y.abs() > 0.17 && (self.release_pop || self.air.is_some());
            let lift = if self.release_pop || aloft {
                0.
            } else {
                motion.y
            };
            if !aloft {
                self.crouch = if lift < -0.5 && motion.x.abs() < 0.4 {
                    0.25
                } else {
                    (self.crouch - dt.clamp(0., 0.05)).max(0.)
                };
            }
            (0., f64::from(stop), lift)
        } else {
            let inward = motion.x.min(-reach.x);
            let last = self.air.is_some();
            // Releasing a grab into the landing must not throw in a brake.
            if !aloft && last && inward > 0.12 {
                self.release_brake = true;
            }
            self.release_brake &= inward > 0.10;
            let wedge = self.wedge(
                motion.x * reach.x > 0. && turn.abs() > 0.28,
                inward,
                stop,
                aloft,
                dt.clamp(0., 0.05),
            );
            (rt, lt.max(wedge), shared(motion.y, reach.y))
        };
        let mut axes = Axes {
            turn,
            go,
            brake,
            body: DVec2::new(0., lift),
            ..Axes::default()
        };
        if aloft {
            let air = self.air.get_or_insert_with(|| {
                let [l, r] = self.grounded.take().unwrap_or([motion, reach]);
                Flight {
                    launch: l,
                    // The trick thumb can take over immediately. Keep a
                    // paired carve out of the trick input until the motion
                    // thumb releases or reverses, even if the other lets go first.
                    spin: l.x.abs() < 0.17 || r.x.abs() < 0.17 && !looking,
                    // Finishing a pop straight up is not a front flip.
                    pitch: l.y.abs() < 0.17
                        || self.crouch == 0. && r.length_squared() < 0.20 * 0.20 && !looking,
                    grab_ready: r.length_squared() < 0.20 * 0.20,
                    paired_flick: shared(l.y, r.y).abs() > 0.52 && r.x.abs() < 0.32,
                    reaching: false,
                }
            });
            air.update(&mut axes, motion, reach, looking);
            if trigger_turns && turn.abs() > axes.turn.abs() {
                axes.turn = turn;
                axes.spin_request = turn.abs() > 0.6;
            }
            self.crouch = 0.;
        } else {
            // Re-arm at centre after a grab or after looking around.
            self.release_slide =
                looking || reach.x.abs() > 0.10 && (self.release_slide || self.air.is_some());
            self.air = None;
            self.grounded = Some([motion, reach]);
            let free = 1. - brake;
            if trigger_turns {
                // Trim the held edge in either direction. A light thumb
                // alone cannot start a turn or reverse the turning finger.
                const TRIM: f64 = 0.45;
                let x = if !self.release_slide && reach.x.abs() > reach.y.abs() {
                    reach.x
                } else {
                    0.
                };
                let carve = free * (1. - smoothstep(TRIM, 0.80, x.abs()));
                axes.turn = (turn + 0.5 * x * turn.abs() * carve).clamp(-1., 1.);
                axes.pressure = -axes.turn * (0.55 + 0.45 * lt.min(rt)) * carve;
                // Ease the skis across as the outside leg unloads. At full
                // throw the finger sets the edge of the pivot as before.
                if x.abs() > TRIM {
                    let pivot = (x.abs() - TRIM) / (1. - TRIM);
                    axes.body.x = x.signum() * pivot * pivot;
                    axes.slide = true;
                }
            } else if !looking {
                axes.split = (motion.x - reach.x).clamp(-1., 1.) * free;
                axes.lead = (motion.y - reach.y).clamp(-1., 1.) * free;
            }
        }
        axes
    }

    fn wedge(&mut self, turning: bool, inward: f64, stop: bool, aloft: bool, dt: f64) -> f64 {
        // One thumb crossing centre a few frames early between carves is
        // common. A wedge from neutral or the shoulder brake acts at once.
        self.recently_turning = if turning {
            0.30
        } else {
            (self.recently_turning - dt).max(0.)
        };
        self.inward = if inward > 0.17 {
            (self.inward + dt).min(0.3)
        } else {
            0.
        };
        if stop {
            1.
        } else if aloft || self.release_brake || self.recently_turning > 0. && self.inward < 0.13 {
            0.
        } else {
            smoothstep(0.17, 0.91, inward)
        }
    }
}

impl Flight {
    fn update(&mut self, axes: &mut Axes, motion: DVec2, reach: DVec2, looking: bool) {
        // A spin held over a lip with a centred grab stick is already
        // independent. Averaging the pair would cap a full spin request at 50%.
        // A fast reversal can cross centre between two controller samples.
        let released = |a: f64, b: f64| b.abs() < 0.17 || a * b < 0. && b.abs() > 0.25;
        self.spin |= released(self.launch.x, motion.x);
        self.pitch |= released(self.launch.y, motion.y);
        let stick = if self.spin && self.pitch {
            trick_stick(motion)
        } else {
            motion
        };
        axes.turn = if self.spin { stick.x } else { 0. };
        axes.spin_request = !looking && axes.turn.abs() > 0.6 && reach.x.abs() < 0.17;
        if self.pitch {
            axes.stance = stick.y;
        }
        if reach.length_squared() < 0.20 * 0.20 {
            self.grab_ready = true;
            self.reaching = false;
        }
        let independent = (motion - reach).abs().max_element() >= 0.32;
        // Rolling sideways out of a paired pop is a fresh grab. No trip
        // through the centre of the stick is needed for that gesture.
        self.grab_ready |= self.paired_flick && reach.x.abs() > 0.6 && independent;
        self.reaching |= self.grab_ready && reach.length_squared() > 0.52 * 0.52 && independent;
        // A crouch flick or a pair of thumbs held for a spin cannot also grab.
        if self.reaching {
            axes.body = reach;
        } else if self.grab_ready {
            axes.body = DVec2::ZERO;
        }
    }
}
