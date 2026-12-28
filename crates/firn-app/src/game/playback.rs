//! The replay controls use viewing time, never the clip clock. Seeking or
//! looping a short run must not bring the controls back by itself.
use crate::replay::buffer::TimedEvent;
use firn_sim::snapshot::SimEvent;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Moment {
    Jump { takeoff: f64, landing: f64 },
    Fall(f64),
}

#[derive(Default)]
pub(crate) struct Playback {
    idle: f32,
    pub moments: Vec<Moment>,
}

impl Playback {
    /// The event stream also contains small hops over uneven snow. Show
    /// only sustained airtime, and never connect events across a restart.
    pub(super) fn new(events: &[TimedEvent]) -> Self {
        let mut moments = Vec::new();
        let mut air = None;
        for e in events {
            let now = e.record_time;
            match e.event {
                SimEvent::Takeoff => air = Some((now, e.segment_id)),
                SimEvent::Landing { .. } | SimEvent::Crash { .. } | SimEvent::RailOn { .. } => {
                    if let Some((takeoff, segment)) = air.take()
                        && segment == e.segment_id
                        && now - takeoff >= 0.32
                    {
                        moments.push(Moment::Jump {
                            takeoff,
                            landing: now,
                        });
                    }
                    if matches!(e.event, SimEvent::Crash { .. }) {
                        moments.push(Moment::Fall(now));
                    }
                }
                SimEvent::Restart | SimEvent::BackUp => air = None,
                _ => {}
            }
        }
        Self { idle: 0., moments }
    }

    pub fn wake(&mut self) {
        self.idle = 0.;
    }

    // A pad has no hover tooltip. Name the same markers during playback
    // and when the player steps through a paused clip.
    pub fn caption(&self, now: f64) -> &'static str {
        for moment in &self.moments {
            match *moment {
                Moment::Jump { takeoff, landing } if (takeoff..landing).contains(&now) => {
                    return "Jump";
                }
                Moment::Fall(t) if (t..t + 0.6).contains(&now) => return "Fall",
                _ => {}
            }
        }
        "Replay"
    }

    pub(super) fn advance(&mut self, dt: f32) {
        self.idle += dt;
    }

    pub fn opacity(&self, reduced_motion: bool) -> f32 {
        if reduced_motion {
            return if self.idle < 2.5 { 1. } else { 0. };
        }
        super::hints::ease((2.5 - self.idle) / 0.38)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mark_airtime_and_falls_once_across_a_clip_with_restarts() {
        let event = |record_time, segment_id, event| TimedEvent {
            record_time,
            segment_id,
            event,
        };
        use SimEvent::*;
        let clip = Playback::new(&[
            event(10., 0, Landing { speed: 2. }),
            event(11., 0, Takeoff),
            event(11.1, 0, Landing { speed: 0.5 }),
            event(12., 0, Takeoff),
            event(13., 0, Landing { speed: 3. }),
            event(14., 0, Takeoff),
            event(15., 1, Landing { speed: 5. }),
            event(16., 1, Takeoff),
            event(17., 1, Crash { energy: 80. }),
            event(17.1, 1, BindingRelease { ski: 0 }),
            event(
                17.2,
                1,
                BodyImpact {
                    position: Default::default(),
                    speed: 4.,
                },
            ),
        ]);
        assert_eq!(clip.caption(11.05), "Replay");
        assert_eq!(clip.caption(12.5), "Jump");
        assert_eq!(clip.caption(17.), "Fall");
        assert_eq!(clip.caption(17.8), "Replay");
        assert_eq!(
            clip.moments,
            [
                Moment::Jump {
                    takeoff: 12.,
                    landing: 13.
                },
                Moment::Jump {
                    takeoff: 16.,
                    landing: 17.
                },
                Moment::Fall(17.),
            ]
        );
    }

    #[test]
    fn a_quiet_replay_fades_only_once_and_respects_reduced_motion() {
        let mut p = Playback::default();
        p.advance(2.);
        assert_eq!(p.opacity(false), 1.);
        p.advance(0.3);
        assert!((0.1..0.9).contains(&p.opacity(false)));
        assert_eq!(p.opacity(true), 1.);
        p.advance(0.3);
        assert_eq!(p.opacity(false), 0.);
        assert_eq!(p.opacity(true), 0.);
        p.wake();
        assert_eq!(p.opacity(false), 1.);
    }
}
