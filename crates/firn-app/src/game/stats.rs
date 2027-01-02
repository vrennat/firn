//! Totals for the run in progress, shown on the pause screen.

use firn_sim::grind::Exit;
use firn_sim::sim::TICK;
use firn_sim::skier::{Landed, Trick};
use firn_sim::snapshot::{SimEvent, SkierMode, Snapshot};
use glam::DVec3;

/// What one run adds up between two starts. A restart, a lift or a drop begins an empty one.
#[derive(Default)]
pub struct Segment {
    pub stats: RunStats,
    pub(crate) travel: super::map::Travel,
    pub score: super::score::Score,
    pub slide: Option<Slide>,
    /// The last trick and how long its line still shows, s.
    pub trick_note: Option<(Trick, Landed, f32)>,
    pub crash_timer: f64,
    /// Seconds left of the fade after the water has set the skier ashore.
    pub ashore: f64,
    pub restart_hold_progress: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RunStats {
    /// Simulated seconds since the run started.
    pub time: f64,
    /// Path length, m.
    pub distance: f64,
    /// Height lost since the start, m.
    pub vertical: f64,
    /// Fastest speed while on their feet, m/s.
    pub top_speed: f64,
    start: Option<(f64, f64)>,
    last: DVec3,
}

impl RunStats {
    /// Adds one frame. A restart begins a new run at that position.
    pub fn record(&mut self, snap: &Snapshot) {
        if snap.events.iter().any(|e| matches!(e, SimEvent::Restart)) {
            *self = Self::default();
        }
        let Some((time, height)) = self.start else {
            self.start = Some((snap.time, snap.com.y));
            self.last = snap.com;
            return;
        };
        self.time = snap.time - time;
        self.vertical = (height - snap.com.y).max(0.0);
        self.distance += snap.com.distance(self.last);
        self.last = snap.com;
        if snap.mode != SkierMode::Crashed {
            self.top_speed = self.top_speed.max(snap.velocity.length());
        }
    }
}

/// A single slide. Keep it through a stance swap, but do not count
/// distance in the air, riding the approach, or bouncing after the end.
#[derive(Clone, Copy, Debug, Default)]
pub struct Slide {
    pub rail: Option<usize>,
    pub metres: f64,
    pub exit: Option<(Exit, f64)>,
}

impl Slide {
    pub fn tick(slot: &mut Option<Self>, snap: &Snapshot) {
        if snap.mode == SkierMode::Crashed
            || slot.is_some_and(|s| s.exit.is_some_and(|(_, at)| snap.time - at >= 1.15))
        {
            *slot = None;
        }
        for event in &snap.events {
            match *event {
                SimEvent::Restart => *slot = None,
                SimEvent::RailOn { .. } if slot.is_none_or(|s| s.exit.is_some()) => {
                    *slot = Some(Self::default());
                }
                SimEvent::RailOff { exit, .. } => {
                    if let Some(slide) = slot {
                        slide.exit = Some((exit, snap.time));
                    }
                }
                _ => {}
            }
        }
        if let Some(slide) = slot
            && slide.exit.is_none()
            && snap.grind.on
        {
            slide.metres += snap.grind.speed.abs() * TICK;
        }
    }
}

#[test]
fn only_loaded_ticks_count_toward_one_continuous_slide() {
    use firn_sim::grind::Matter;
    let mut snap = Snapshot::default();
    let mut note = None;
    let matter = Matter::Steel;
    snap.grind.speed = 12.;
    let on = SimEvent::RailOn { matter, speed: 12. };
    for event in [on, on] {
        snap.events = vec![event];
        snap.grind.on = true;
        Slide::tick(&mut note, &snap);
        snap.events.clear();
        snap.grind.on = false;
        Slide::tick(&mut note, &snap);
    }
    snap.events.push(SimEvent::RailOff {
        matter,
        exit: Exit::Pop,
    });
    Slide::tick(&mut note, &snap);
    assert_eq!(note.unwrap().metres, 24. * TICK);
    assert_eq!(note.unwrap().exit.unwrap().0, Exit::Pop);
    snap.events = vec![SimEvent::Restart];
    Slide::tick(&mut note, &snap);
    assert!(note.is_none());
}
