//! Map a pair of thumbs into the skier's existing balance and trick inputs.
//! Keep gestures here, upstream of the 1 kHz recording. The simulation only
//! needs the resulting steering and the requests to each leg.

use crate::settings::SkiControls;
use firn_sim::math::smoothstep;
use glam::DVec2;

#[derive(Clone, Copy, Default)]
pub(super) struct Footwork {
    layout: SkiControls,
    dual: f64,
    recently_turning: f64,
    inward: f64,
    release_brake: bool,
    air: Option<Flight>,
    // A gesture can start on the very frame on which the boots let go.
    grounded: Option<[DVec2; 2]>,
}

#[derive(Clone, Copy, Default)]
struct Flight {
    launch: f64,
    spin: bool,
    pitch: bool,
    grab_ready: bool,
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
            return Axes {
                turn: left.x,
                stance: left.y,
                go: rt,
                brake: lt,
                body: right,
                ..Axes::default()
            };
        }
        let feet = layout == SkiControls::TwoFeet;
        // With the camera in the right hand keep steering with the left.
        let turn = if looking {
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
        let lift = if feet {
            shared(left.y, right.y)
        } else {
            right.y
        };
        let (go, brake) = if feet {
            let inward = left.x.min(-right.x);
            let last = self.air.is_some();
            // Releasing a grab into the landing must not throw in a brake.
            if !aloft && last && inward > 0.12 {
                self.release_brake = true;
            }
            self.release_brake &= inward > 0.10;
            self.triggers(
                lt.min(rt),
                turn.abs() > 0.28 && left.x * right.x > 0.,
                inward,
                stop,
                aloft,
                dt.clamp(0., 0.05),
            )
        } else {
            (rt, lt)
        };
        let mut axes = Axes {
            turn,
            go,
            brake,
            stance: if feet { 0. } else { left.y },
            body: DVec2::new(0., lift),
            ..Axes::default()
        };
        if aloft {
            let air = self.air.get_or_insert_with(|| {
                let [l, r] = self.grounded.take().unwrap_or([left, right]);
                Flight {
                    launch: (l.x + r.x) * 0.5,
                    spin: l.x.abs() < 0.17 && r.x.abs() < 0.17,
                    pitch: l.y.abs() < 0.17,
                    grab_ready: r.length_squared() < 0.20 * 0.20,
                    reaching: false,
                }
            });
            air.update(&mut axes, left, right, feet);
        } else {
            self.air = None;
            self.grounded = Some([left, right]);
            let free = 1. - brake;
            if feet {
                axes.pressure = (rt - lt) * free;
            }
            if !looking {
                // Roll the boots about the common turn. Twin Edges lets
                // either thumb make a small symmetric turn on its own.
                let both = if feet {
                    1.
                } else {
                    smoothstep(0.02, 0.16, left.x.abs().min(right.x.abs()))
                };
                axes.split = (left.x - right.x).clamp(-1., 1.) * free * both;
                if feet {
                    axes.lead = (left.y - right.y).clamp(-1., 1.) * free;
                }
            }
        }
        axes
    }

    fn triggers(
        &mut self,
        squeeze: f64,
        turning: bool,
        inward: f64,
        stop: bool,
        aloft: bool,
        dt: f64,
    ) -> (f64, f64) {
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
        let brake = if stop {
            1.
        } else if aloft || self.release_brake || self.recently_turning > 0. && self.inward < 0.13 {
            0.
        } else {
            smoothstep(0.17, 0.91, inward)
        };
        // A pressure transfer can briefly put both triggers at full
        // travel. Require sustained common pressure for speed.
        self.dual = if squeeze > 0.62 && brake <= 0.05 && !aloft {
            (self.dual + dt).min(0.2)
        } else {
            0.
        };
        let go = smoothstep(0.10, 0.18, self.dual) * smoothstep(0.62, 0.92, squeeze);
        (go, brake)
    }
}

impl Flight {
    fn update(&mut self, axes: &mut Axes, left: DVec2, right: DVec2, feet: bool) {
        // Carry a paired carve through takeoff. Once the sticks recenter
        // the left thumb rotates and the right reaches for a grab.
        self.spin |= (left.x.abs() < 0.17 && right.x.abs() < 0.17)
            || (axes.turn * self.launch <= 0. && axes.turn.abs() > 0.25);
        if self.spin {
            axes.turn = left.x;
        }
        self.pitch |= left.y.abs() < 0.17;
        if !feet || self.pitch {
            axes.stance = left.y;
        }
        if right.length_squared() < 0.20 * 0.20 {
            self.grab_ready = true;
            self.reaching = false;
        }
        let independent = (left - right).abs().max_element() >= 0.32;
        self.reaching |= self.grab_ready && right.length_squared() > 0.52 * 0.52 && independent;
        // A crouch flick or a pair of thumbs held for a spin cannot also grab.
        if self.reaching {
            axes.body = right;
        } else if self.grab_ready {
            axes.body = DVec2::ZERO;
        }
    }
}
