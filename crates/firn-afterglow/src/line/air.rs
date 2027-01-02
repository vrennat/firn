//! Keep a single flight from the last loaded sample to the settled catch.
use super::{Bends, Move};
use firn_sim::{
    skier::{Landed, Trick},
    snapshot::{SkierMode, Snapshot},
};
use glam::DVec2;

#[derive(Default)]
pub(super) struct Air {
    lip: Option<Lip>,
    flight: Option<Flight>,
    catch: Option<Catch>,
}

struct Lip {
    across: f64,
    sign: f64,
}

struct Flight {
    at: f64,
    lip: Option<Lip>,
    pop: bool,
    launched: bool,
    grabbed: bool,
    spun: bool,
    trick: bool,
}

struct Catch {
    at: f64,
    stable_since: f64,
    point: DVec2,
    transfer: f64,
    trick: bool,
}

impl Air {
    pub(super) fn approach(&mut self, s: &Snapshot, arc: Option<Bends>, turn: Option<f64>) {
        // Sim confirms air after 120 ms unloaded. Freeze the actual
        // departure position during that interval, including on a bank.
        if s.skis.iter().all(|ski| ski.load <= 20.) {
            return;
        }
        self.lip = turn.and_then(|sign| {
            // A regular mountain has no ridge axis for measuring a
            // transfer. The carve can still link to a takeoff.
            let Some(arc) = arc else {
                return Some(Lip { across: 0., sign });
            };
            let across = arc.near(s.com.x, s.com.z) - s.com.x;
            let lateral = arc.tangent(s.com.z) * s.velocity.z - s.velocity.x;
            (sign * lateral > 1.).then_some(Lip { across, sign })
        });
    }

    pub(super) fn leaving_rail(&self, now: f64) -> bool {
        self.flight
            .as_ref()
            .is_some_and(|f| f.pop && now - f.at < 0.30)
    }

    pub(super) fn lift(&mut self, now: f64, pop: bool) {
        // A pop precedes the solver's Takeoff event for the same air.
        if !pop && self.leaving_rail(now) {
            return;
        }
        self.catch = None;
        self.flight = Some(Flight {
            at: now,
            lip: self.lip.take(),
            pop,
            launched: false,
            grabbed: false,
            spun: false,
            trick: false,
        });
    }

    pub(super) fn flying(&mut self, now: f64, s: &Snapshot) -> Option<Move> {
        let f = self.flight.as_mut()?;
        f.trick |= s.trick.on || s.trick.grab.is_some();
        // Leave short hops over box noses to the rail. An early grab
        // or spin mustn't cost the rider the takeoff they carved into.
        if !f.pop && !f.launched && f.lip.is_some() && now - f.at >= 0.20 {
            f.launched = true;
            return Some(Move::Launch);
        }
        if !f.grabbed && s.trick.grab.is_some() {
            f.grabbed = true;
            return Some(Move::Grab);
        }
        if !f.spun
            && s.trick.on
            && s.trick
                .turned
                .iter()
                .any(|angle| angle.abs() >= std::f64::consts::PI)
        {
            f.spun = true;
            return Some(Move::Spin);
        }
        None
    }

    pub(super) fn touch(&mut self, now: f64, point: DVec2, s: &Snapshot, arc: Option<Bends>) {
        let Some(f) = self.flight.take() else { return };
        if !(f.pop || f.launched || f.trick) {
            return;
        }
        // Subtract the valley bend at both contacts. Boot positions
        // change during a flip, even when the rider never moves across.
        let transfer = if let (Some(lip), Some(arc)) = (f.lip, arc) {
            // Also over the crown into the next valley.
            let travel = crate::slope::off((arc.x(s.com.z) - s.com.x - lip.across) * lip.sign, 0.);
            if travel >= 3. && now - f.at >= 0.25 {
                travel
            } else {
                0.
            }
        } else {
            0.
        };
        self.catch = Some(Catch {
            at: now,
            stable_since: now,
            point,
            transfer,
            trick: f.trick,
        });
    }

    pub(super) fn settle(
        &mut self,
        now: f64,
        s: &Snapshot,
        verdict: Option<(Trick, Landed)>,
    ) -> Option<(Move, DVec2, f64)> {
        let catch = self.catch.as_mut()?;
        // Trick verdicts arrive after contact. A straight air has no
        // verdict, so require the skis to be riding cleanly on snow.
        if now - catch.at > 1.2
            || s.mode != SkierMode::Skiing
            || s.grind.on
            || matches!(verdict, Some((_, Landed::Sketchy | Landed::Bail)))
        {
            self.catch = None;
            return None;
        }
        let action = if let Some((trick, Landed::Clean)) = verdict {
            Move::Trick(trick)
        } else {
            if catch.trick {
                return None;
            }
            if s.skis
                .iter()
                .any(|ski| ski.load > 20. && ski.slip_angle.abs() > 0.32)
            {
                self.catch = None;
                return None;
            }
            if s.skis.iter().all(|ski| ski.load <= 20.) {
                catch.stable_since = now;
            }
            if now - catch.stable_since < 0.20 || s.skis[0].load + s.skis[1].load < 90. {
                return None;
            }
            Move::Land
        };
        let catch = self.catch.take()?;
        Some((action, catch.point, catch.transfer))
    }
}
