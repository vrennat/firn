//! Trigger Turns. The pull under each finger comes from what its ski is
//! supporting. Never feed the trigger position back into its own motor.

use super::triggers::{TriggerConfig, TriggerFeel};
use firn_sim::{
    grind::Matter,
    snapshot::{SimEvent, SkierMode, Snapshot},
};

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Support {
    slope: [f32; 2],
    washing: bool,
    knock: f32,
    level: [f32; 2],
}

fn unit(x: f64) -> f32 {
    if x.is_finite() {
        x.clamp(0., 1.) as f32
    } else {
        0.
    }
}

impl Support {
    pub fn step(
        &mut self,
        i: usize,
        snap: &Snapshot,
        c: &TriggerConfig,
        gain: f32,
        dt: f32,
    ) -> TriggerFeel {
        let ski = &snap.skis[i];
        let rail = &snap.grind;
        let load = if rail.on { rail.load[i] } else { ski.load };
        if gain <= 1e-4
            || snap.mode != SkierMode::Skiing
            || !ski.attached
            || !load.is_finite()
            || load <= 0.
        {
            *self = Self::default();
            return TriggerFeel::Loose;
        }

        // Beyond a single boot's normal share there is still room for
        // compression in the bottom of a turn and for short impacts.
        let support = unit(load / 900.);
        let slip = ski.slip_speed.abs() as f32;
        let hard = unit(ski.hardness);
        // Light contact during a roll can straddle the 25 N threshold
        // for several frames. Relax through the normal pressure filter.
        // A ski entirely off the ground still lets go immediately above.
        let (top, bottom) = if load < 25. {
            self.washing = false;
            self.knock = 0.;
            (0., 0.)
        } else if rail.on {
            self.washing = false;
            self.knock = 0.;
            let rigidity = match rail.matter {
                Matter::Steel => 1.,
                Matter::Wood => 0.76,
                Matter::Plastic => 0.55,
            };
            (
                0.06 + 0.27 * support * rigidity,
                0.12 + 0.76 * support * rigidity,
            )
        } else {
            // Normal compression lives deep in the pull. A loaded edge
            // approaching its limit pushes back much earlier in the stroke.
            let bite = unit(ski.side_force.abs() / 550.);
            let limit = unit((ski.grip_used - 0.66) / 0.32) * (3. * bite).min(1.);
            let soft = unit(ski.sinkage / 0.18) * (1. - hard);
            // A DualSense has eight force levels. Give the first part of the
            // pull three steps of load range so the two boots can be told
            // apart before the skier commits to a deep turn.
            let transfer = unit((load - 130.) / 630.);
            let top = 0.02 + 0.41 * transfer + 0.12 * bite + 0.19 * limit;
            let bottom = 0.075 + (0.61 + 0.12 * hard - 0.22 * soft) * support + 0.16 * bite;
            // A ski moving sideways in deep snow is quiet. Use hysteresis
            // on hard slip so small changes don't keep switching modes.
            let stop = usize::from(self.washing);
            self.washing = load > if self.washing { 65. } else { 110. }
                && hard >= c.scrape_hardness - 0.04 * stop as f32
                && slip > c.scrape[stop];
            for event in &snap.events {
                let kick = match *event {
                    SimEvent::CrustBreak { ski } if ski == i => 0.78,
                    SimEvent::TrackCatch { ski, strength } if ski == i => 0.62 * unit(strength),
                    _ => continue,
                };
                self.knock = self.knock.max(kick);
            }
            (top, bottom.max(top + 0.07))
        };

        // Follow real weight transfers quickly. Keep the longer release
        // through feather-light contact when rolling across the bases.
        let tau = c.response.max(0.01) * if load >= 25. && !rail.on { 0.55 } else { 1. };
        let a = 1. - (-dt / tau).exp();
        for (x, to) in self.slope.iter_mut().zip([top, bottom]) {
            *x += a * (to - *x);
        }
        let kick = self.knock;
        self.knock = (kick - dt * 10.).max(0.);
        if self.washing && kick <= 0.08 {
            let hz = c.shake_hz[0] + c.shake_hz[1] * (slip - c.scrape[0]).max(0.);
            let amp = c.shake * (0.5 + 0.8 * support) * gain;
            TriggerFeel::Shake(
                (amp * 20.).round().clamp(1., 20.) / 20.,
                (hz / 4.).round().clamp(2., 10.) * 4.,
            )
        } else {
            // One quantisation step is 5%. Keep a small dead band around
            // the last steady pull. A knock must never leave one trigger
            // in a higher band after its impulse dies away.
            let pull = [0, 1].map(|j| {
                let x = self.slope[j] * gain;
                if (self.level[j] - x).abs() >= 0.035 {
                    self.level[j] = (x * 20.).round() / 20.;
                }
                let extra = kick * [0.44, 0.57][j] * gain;
                (self.level[j] + (extra * 20.).round() / 20.).min(1.)
            });
            if pull[1] <= 0. {
                TriggerFeel::Loose
            } else {
                TriggerFeel::Firm(pull)
            }
        }
    }
}
