//! Totals for the run in progress, shown on the pause screen.

use firn_sim::snapshot::{SimEvent, SkierMode, Snapshot};
use glam::DVec3;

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

#[test]
fn stats_accumulate_and_start_over_on_restart() {
    let mut snap = Snapshot::default();
    let mut stats = RunStats::default();
    snap.time = 5.0;
    snap.com = DVec3::new(0.0, 100.0, 0.0);
    stats.record(&snap);
    snap.time = 6.0;
    snap.com = DVec3::new(0.0, 97.0, 4.0);
    snap.velocity = DVec3::new(0.0, -3.0, 4.0);
    stats.record(&snap);
    assert_eq!(
        (stats.time, stats.distance, stats.vertical, stats.top_speed),
        (1.0, 5.0, 3.0, 5.0)
    );
    snap.mode = SkierMode::Crashed;
    snap.velocity *= 9.0;
    stats.record(&snap);
    assert_eq!(stats.top_speed, 5.0);
    snap.events.push(SimEvent::Restart);
    stats.record(&snap);
    assert_eq!((stats.time, stats.distance), (0.0, 0.0));
}
