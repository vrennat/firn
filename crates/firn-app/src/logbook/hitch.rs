//! Runs on the writer. A burst has one report, with the split for its worst frame.
use std::collections::VecDeque;
use std::fmt::Write as _;

#[derive(Clone, Copy, Default)]
pub struct Frame {
    pub ms: u64,
    pub tick: u64,
    pub ticks: u64,
    pub real: f32,
    pub refresh: f32,
    pub work: [f32; 2],
    pub stages: [f32; 4],
    pub ground: [f32; 2],
    pub sim: f32,
    pub input: f32,
    pub wait: f32,
    pub sleep: f32,
    pub present: f32,
    pub passes: Option<(&'static [&'static str], [f32; 20])>,
    pub tiles: u32,
    pub resized: bool,
}

impl Frame {
    fn parts(self) -> [f32; 6] {
        let [cpu, gpu] = self.work;
        let event = (self.real - cpu - self.wait - self.sleep).max(0.);
        [
            (cpu - self.present).max(0.),
            gpu,
            self.wait,
            self.present,
            event,
            self.sleep,
        ]
    }
}

#[derive(Default)]
struct Burst {
    start: u64,
    end: u64,
    count: u32,
    calm: u8,
    peak: Frame,
    before: [f32; 2],
    totals: [f32; 6],
    sum: f32,
}

#[derive(Default)]
pub struct Tracker {
    learned: usize,
    recent: VecDeque<(u64, f32, bool)>,
    usual: f32,
    burst: Burst,
    last: Option<u64>,
    reports: u32,
    pub omitted: u32,
    n: u32,
    within: u32,
    sum: f32,
    max: f32,
    end: u64,
}

impl Tracker {
    pub fn before(&self, ms: u64) -> String {
        let mut n = 0;
        let mut slow = 0;
        let mut max = 0f32;
        for &(at, real, late) in &self.recent {
            if at <= ms && ms - at <= 10000 {
                n += 1;
                slow += usize::from(late);
                max = max.max(real);
            }
        }
        format!("slow:{slow}/{n},max_ms:{max:.2},usual_ms:{:.2}", self.usual)
    }

    // Short bins keep the volume comparison on the session clock even across a pause.
    pub fn flush(&mut self, out: &mut String) {
        if self.n > 0 {
            let _ = writeln!(
                out,
                "{} frames n={} within={} total_ms={:.2} max_ms={:.2}",
                self.end, self.n, self.within, self.sum, self.max
            );
            self.n = 0;
            self.within = 0;
            self.sum = 0.;
            self.max = 0.;
        }
    }

    pub fn start_run(&mut self, run: &str, out: &mut String) {
        self.close(run, out);
        self.flush(out);
        self.learned = 0;
        self.usual = 0.;
        self.last = None;
        self.reports = 0;
    }

    pub fn record(&mut self, f: Frame, run: &str, out: &mut String) {
        let gap = f.ms.saturating_sub(self.end) > f.real.ceil() as u64 + 100;
        if gap {
            self.close(run, out);
        }
        let previous = self.end;
        let slow = self.learned >= 8 && f.real >= 1.25 * self.usual;
        if f.ms.saturating_sub(1) / 200 != previous.saturating_sub(1) / 200
            || slow != (self.burst.count > 0 && self.burst.calm == 0)
        {
            self.flush(out);
        }
        self.end = f.ms;
        self.n += 1;
        self.within += u32::from(f.real <= f.refresh + 0.005);
        self.sum += f.real;
        self.max = self.max.max(f.real);
        if !slow && self.burst.count == 0 {
            self.learned = (self.learned + 1).min(64);
            let weight = 1. / self.learned as f32;
            self.usual += (f.real.clamp(1., 100.) - self.usual) * weight;
        }
        while self
            .recent
            .front()
            .is_some_and(|x| f.ms.saturating_sub(x.0) > 10000)
        {
            self.recent.pop_front();
        }
        let b = &mut self.burst;
        if slow {
            if b.count == 0 {
                b.start = if gap {
                    f.ms.saturating_sub(f.real.round() as u64)
                } else {
                    previous
                };
            }
            b.calm = 0;
            b.end = f.ms;
            b.count += 1;
            b.sum += f.real;
            if f.real > b.peak.real {
                b.peak = f;
                b.before = [2, 1].map(|i| self.recent.iter().rev().nth(i - 1).map_or(0., |x| x.1));
            }
            for (sum, part) in b.totals.iter_mut().zip(f.parts()) {
                *sum += part;
            }
        } else if b.count > 0 {
            b.calm += 1;
            if b.calm == 4 {
                self.close(run, out);
            }
        }
        self.recent.push_back((f.ms, f.real, slow));
        // A change of pace can last for the rest of the run. Give a transient
        // slowdown (including the volume overlay) time to end before relearning.
        if self.burst.count > 1 && self.burst.end.saturating_sub(self.burst.start) >= 3000 {
            let level = self.burst.sum / self.burst.count as f32;
            self.close(run, out);
            self.usual = level;
        }
    }

    pub fn close(&mut self, run: &str, out: &mut String) {
        let b = std::mem::take(&mut self.burst);
        let duration = b.end.saturating_sub(b.start);
        let p = b.peak;
        let stretch = duration >= 500 && b.count > 1;
        if b.count == 0 || (!stretch && p.real <= self.usual * 1.8) {
            return;
        }
        if self.reports >= 200
            || (!stretch && self.last.is_some_and(|t| self.end.saturating_sub(t) < 1000))
        {
            self.omitted += 1;
            return;
        }
        self.reports += 1;
        self.last = Some(self.end);
        let kind = if stretch { "slow_stretch" } else { "hitch" };
        let (at, start, parts) = if stretch {
            (b.end, b.start, b.totals.map(|v| v / b.count as f32))
        } else {
            (p.ms, p.ms.saturating_sub(p.real.round() as u64), p.parts())
        };
        let _ = write!(
            out,
            "{} {kind} start_ms={} duration_ms={duration} frames={} mean_ms={:.2} usual_ms={:.2}",
            at,
            start,
            b.count,
            b.sum / b.count as f32,
            self.usual
        );
        for (key, sum) in ["cpu", "gpu", "wait", "present", "event", "sleep"]
            .into_iter()
            .zip(parts)
        {
            let _ = write!(out, " {key}_ms={:.2}", sum);
        }
        // A stretch reports averages above. Keep the peak on the same clock as its stages.
        if stretch {
            let [cpu, _, wait, present, event, _] = p.parts();
            let _ = write!(
                out,
                " peak_cpu_ms={cpu:.2} peak_wait_ms={wait:.2} peak_present_ms={present:.2} peak_event_ms={event:.2}"
            );
        }
        let _ = write!(out, " input_ms={:.2}", p.input);
        let [a, c] = b.before;
        let [skier, upload, encode, submit] = p.stages;
        let _ = write!(
            out,
            " run={run} tick={} peak_at={} frame_ms={:.2} prev_ms={a:.2},{c:.2} ticks={} sim_ms={:.2} skier_ms={skier:.2} upload_ms={upload:.2} encode_ms={encode:.2} submit_ms={submit:.2}",
            p.tick, p.ms, p.real, p.ticks, p.sim
        );
        let [rings, tracks] = p.ground;
        let _ = write!(out, " rings_ms={rings:.2} tracks_ms={tracks:.2}");
        let _ = write!(out, " events=tiles:{},resize:{}", p.tiles, p.resized);
        if let Some((names, passes)) = p.passes {
            out.push_str(" passes=");
            for (name, ms) in names.iter().zip(passes) {
                if ms >= 0.05 {
                    let _ = write!(out, "{}:{ms:.2},", name.replace(' ', "_"));
                }
            }
        }
        out.push('\n');
    }
}

#[test]
fn a_stretch_keeps_the_peak_separate_from_its_mean() {
    let mut tracker = Tracker::default();
    let mut log = String::new();
    let mut ms = 0;
    for dt in [8; 10].into_iter().chain([460, 60]) {
        ms += dt;
        let frame = Frame {
            ms,
            real: dt as f32,
            work: [dt as f32 - 5., 7.],
            input: dt as f32 - 10.,
            wait: 5.,
            ..Default::default()
        };
        tracker.record(frame, "none", &mut log);
    }
    tracker.close("none", &mut log);
    assert!(log.contains(" cpu_ms=255.00") && log.contains(" peak_cpu_ms=455.00"));
    assert!(log.contains(" input_ms=450.00"));
}
