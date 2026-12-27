//! What the graphics chip worked on every pass, and on a frame as a whole. Never
//! stalls the render thread for a readback.
//!
//! The chip begins the triangles of a pass while it still fills the pixels of the one
//! before, and those of a frame while it still draws the last frame. From its first to
//! its last clock a pass, or a frame, takes much longer than the work it adds. What is
//! told here is the time from the end of the work before.
use crate::render::Gpu;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU32, Ordering},
};
use wgpu::*;
const N: usize = 20;
#[cfg(not(target_arch = "wasm32"))]
pub const NAMES: [&str; N] = [
    "near shadow",
    "mid shadow",
    "prepass",
    "forward",
    "grooves",
    "ambient + shafts",
    "spawn",
    "bake grade",
    "bright",
    "down 1",
    "down 2",
    "down 3",
    "down 4",
    "up 4",
    "up 3",
    "up 2",
    "up 1",
    "grade",
    "far shadow",
    "spray",
];
/// The pass that ends every frame, see [`NAMES`].
const LAST: usize = 17;
/// Clocks at the start and end of the passes of two frames in a row.
type Clocks = [[u64; 2 * N]; 2];
/// Seconds of drawing without a word from the clock before it counts as silent and is
/// started again, and the longest time until the next try.
#[cfg(not(target_arch = "wasm32"))]
const SILENT: [f64; 2] = [0.5, 16.];

pub struct Timer {
    queries: QuerySet,
    resolve: Buffer,
    read: Buffer,
    /// Passes with a clock in the frame being recorded.
    active: std::cell::Cell<u32>,
    /// Frames recorded for the next readback, or [`READING`].
    frame: u32,
    /// The passes of either frame, once the chip is done with it.
    done: [Arc<AtomicU32>; 2],
    told: Arc<Mutex<Told>>,
    // A browser goes by late frames alone, whatever its clock says.
    #[cfg(not(target_arch = "wasm32"))]
    silence: Silence,
    /// Passes the log already told of that came back without a clock.
    #[cfg(not(target_arch = "wasm32"))]
    named: u32,
}

/// How long the clock has said nothing.
#[cfg(not(target_arch = "wasm32"))]
struct Silence {
    /// When the last frame was handed over, s.
    last: f64,
    /// Seconds of drawing since the clock spoke, and how many make up the next try.
    past: f64,
    next: f64,
    /// Tries since it spoke.
    tries: u32,
}

#[cfg(not(target_arch = "wasm32"))]
impl Silence {
    fn new(now: f64) -> Self {
        Self {
            last: now,
            past: 0.,
            next: SILENT[0],
            tries: 0,
        }
    }
    /// Takes a frame handed over `now`. Returns whether it is time to start the clock again.
    fn frame(&mut self, now: f64, spoke: bool) -> bool {
        // While the window is hidden nothing is drawn, and there is nothing to tell.
        let step = (now - self.last).clamp(0., 0.05);
        self.last = now;
        if spoke {
            *self = Self::new(now);
            return false;
        }
        self.past += step;
        let due = self.past >= self.next;
        if due {
            self.next = self.past + self.past.clamp(SILENT[0], SILENT[1]);
            self.tries += 1;
        }
        due
    }
    fn long(&self) -> bool {
        self.past >= SILENT[0]
    }
}

/// In place of a number of recorded frames, while a readback is on its way.
const READING: u32 = 3;

/// What the last readback said, ms.
#[derive(Default)]
struct Told {
    frame: Option<f32>,
    /// Nobody has asked for it yet.
    fresh: bool,
    /// It said something since the last frame.
    #[cfg(not(target_arch = "wasm32"))]
    spoke: bool,
    passes: Option<[f32; N]>,
    /// Passes that came back without a clock the last time.
    #[cfg(not(target_arch = "wasm32"))]
    dumb: u32,
    reading: bool,
}

/// Whether the clock of a pass came back.
fn there(from: u64, to: u64) -> bool {
    from != 0 && from <= to && to != u64::MAX
}

/// The passes of either frame that came back without one.
#[cfg(not(target_arch = "wasm32"))]
fn dumb(clocks: &Clocks, active: [u32; 2]) -> u32 {
    let lost = |frame: usize, i: usize| {
        let [from, to] = [0, 1].map(|end| clocks[frame][2 * i + end]);
        active[frame] & (1 << i) != 0 && !there(from, to)
    };
    let all = (0..N).filter(|&i| lost(0, i) || lost(1, i));
    all.fold(0, |all, i| all | 1 << i)
}

/// What the later of two frames added to the work of the chip, in ticks of its clock, and
/// each of its passes, if its clock was there. None if nothing can be told at all.
///
/// A pass can come back without its clock. The one that throws the snow does so on an M4
/// Pro whenever no snow is in the air, and on an M2 Max a pass that only wipes its picture
/// seems to. The passes after it had to wait for it, so the frame is as long as without
/// it. Only behind the last one is nothing left to tell when it was done: that one counts
/// for as much as it does as a rule, its `usual`.
fn work(clocks: &Clocks, active: [u32; 2], usual: Option<u64>) -> Option<(u64, [Option<u64>; N])> {
    let pairs = |frame: usize| {
        let on = (0..N).filter(move |i| active[frame] & (1 << i) != 0);
        on.map(move |i| (i, clocks[frame][2 * i], clocks[frame][2 * i + 1]))
            .filter(|&(_, from, to)| there(from, to))
    };
    // What comes on top of the last clock of a frame.
    let rest = |frame: usize| {
        let lost = active[frame] & (1 << LAST) != 0 && pairs(frame).all(|p| p.0 != LAST);
        if lost { usual } else { Some(0) }
    };
    let last = usize::from(active[1] != 0);
    let mut passes: Vec<_> = pairs(last).collect();
    passes.sort_unstable_by_key(|p| p.2);
    let before = if last == 1 {
        pairs(0)
            .map(|p| p.2)
            .max()
            .map_or(Some(0), |end| Some(end + rest(0)?))?
    } else {
        0
    };
    let first = passes.iter().map(|p| p.1).min()?;
    let mut at = before.max(first);
    let end = passes.last()?.2;
    let whole = end.saturating_sub(at) + rest(last)?;
    let mut own = std::array::from_fn(|i| (active[last] & (1 << i) == 0).then_some(0));
    for (i, from, to) in passes {
        own[i] = Some(to.saturating_sub(at.max(from)));
        at = at.max(to);
    }
    Some((whole, own))
}

/// The names of a set of passes as the log writes them.
#[cfg(not(target_arch = "wasm32"))]
fn names(passes: u32) -> String {
    let on = (0..N).filter(|i| passes & (1 << i) != 0);
    on.map(|i| NAMES[i].replace(' ', "_") + ",").collect()
}

impl Timer {
    #[cfg(not(target_arch = "wasm32"))]
    pub fn new(d: &Device) -> Option<Self> {
        if !d.features().contains(Features::TIMESTAMP_QUERY) {
            return None;
        }
        let queries = d.create_query_set(&QuerySetDescriptor {
            label: Some("pass durations"),
            ty: QueryType::Timestamp,
            count: N as u32 * 4,
        });
        let make = |usage| {
            d.create_buffer(&BufferDescriptor {
                label: None,
                size: size_of::<Clocks>() as u64,
                usage,
                mapped_at_creation: false,
            })
        };
        Some(Self {
            queries,
            resolve: make(BufferUsages::QUERY_RESOLVE | BufferUsages::COPY_SRC),
            read: make(BufferUsages::MAP_READ | BufferUsages::COPY_DST),
            active: Default::default(),
            frame: 0,
            done: Default::default(),
            told: Default::default(),
            #[cfg(not(target_arch = "wasm32"))]
            silence: Silence::new(crate::shell::now()),
            #[cfg(not(target_arch = "wasm32"))]
            named: 0,
        })
    }
    pub fn writes(&self, slot: u32) -> Option<RenderPassTimestampWrites<'_>> {
        if self.frame > 1 {
            return None;
        }
        self.active.set(self.active.get() | (1 << slot));
        let first = self.frame * 2 * N as u32 + slot * 2;
        Some(RenderPassTimestampWrites {
            query_set: &self.queries,
            beginning_of_pass_write_index: Some(first),
            end_of_pass_write_index: Some(first + 1),
        })
    }
    pub fn compute(&self, slot: u32) -> Option<ComputePassTimestampWrites<'_>> {
        let w = self.writes(slot)?;
        Some(ComputePassTimestampWrites {
            query_set: w.query_set,
            beginning_of_pass_write_index: w.beginning_of_pass_write_index,
            end_of_pass_write_index: w.end_of_pass_write_index,
        })
    }
    /// Call after a frame was handed to the chip.
    pub fn finish(&mut self, g: &Gpu) {
        let active = if self.frame < 2 {
            self.active.take()
        } else {
            0
        };
        // A frame without a pass to time is not one of the two.
        if active != 0 {
            let done = self.done[self.frame as usize].clone();
            // Metal can return a zero endpoint for the final pass when
            // resolving in the same submission. Wait for completion via
            // callback so that this never blocks the render thread.
            g.queue
                .on_submitted_work_done(move || done.store(active, Ordering::Release));
            self.frame += 1;
        }
        let _ = g.device.poll(PollType::Poll);
        #[cfg(not(target_arch = "wasm32"))]
        {
            let spoke = std::mem::take(&mut self.told.lock().unwrap().spoke);
            if self.silence.frame(crate::shell::now(), spoke) {
                self.start_again(g);
            }
        }
        if self.frame == READING {
            if !self.told.lock().unwrap().reading {
                self.frame = 0;
            }
        } else if self.done.iter().all(|d| d.load(Ordering::Acquire) != 0) {
            // Another thread that saves a picture may tell of the second frame first.
            self.resolve_ready(g);
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let new = self.told.lock().unwrap().dumb & !self.named;
            if new != 0 {
                crate::logbook::no_clock(&names(new));
                self.named |= new;
            }
        }
    }
    /// Whatever keeps the clock from telling, a new one does not have it. What the old one
    /// still says goes nowhere.
    #[cfg(not(target_arch = "wasm32"))]
    fn start_again(&mut self, g: &Gpu) {
        // Once for every silence, however often it is tried again.
        if self.silence.tries == 1 {
            let told = self.told.lock().unwrap();
            let said = format!(
                "gpu_clock_silent step={} reading={} without={}",
                self.frame,
                told.reading,
                names(told.dumb)
            );
            log::warn!("{said}");
            crate::logbook::error(&said);
        }
        let silence = std::mem::replace(&mut self.silence, Silence::new(0.));
        if let Some(new) = Self::new(&g.device) {
            *self = Self {
                silence,
                named: self.named,
                ..new
            };
        }
    }
    /// Reads back what the chip is done with, be it only one frame.
    pub fn resolve_ready(&mut self, g: &Gpu) {
        let active = [0, 1].map(|i| self.done[i].swap(0, Ordering::Acquire));
        if active[0] == 0 {
            return;
        }
        let mut enc = g.device.create_command_encoder(&Default::default());
        enc.resolve_query_set(&self.queries, 0..4 * N as u32, &self.resolve, 0);
        enc.copy_buffer_to_buffer(&self.resolve, 0, &self.read, 0, self.read.size());
        let (read, told) = (self.read.clone(), self.told.clone());
        let ms = g.queue.get_timestamp_period() * 1e-6;
        let usual = (self.told.lock().unwrap().passes).map(|p| (p[LAST] / ms) as u64);
        enc.map_buffer_on_submit(&self.read, MapMode::Read, .., move |ok| {
            let mut told = told.lock().unwrap();
            told.reading = false;
            if ok.is_err() {
                return;
            }
            if let Ok(view) = read.get_mapped_range(..) {
                let clocks: &[Clocks] = bytemuck::cast_slice(&view);
                let told = &mut *told;
                #[cfg(not(target_arch = "wasm32"))]
                {
                    told.dumb = dumb(&clocks[0], active);
                }
                if let Some((frame, passes)) = work(&clocks[0], active, usual) {
                    told.frame = Some(frame as f32 * ms);
                    told.fresh = true;
                    #[cfg(not(target_arch = "wasm32"))]
                    {
                        told.spoke = true;
                    }
                    let last = told.passes;
                    told.passes = Some(std::array::from_fn(|i| {
                        let last = last.map(|last| last[i]);
                        let Some(now) = passes[i].map(|now| now as f32 * ms) else {
                            return last.unwrap_or(0.);
                        };
                        last.map_or(now, |last| now * 0.18 + last * 0.82)
                    }));
                }
            }
            read.unmap();
        });
        self.told.lock().unwrap().reading = true;
        self.frame = READING;
        g.queue.submit([enc.finish()]);
    }
    /// The time the graphics chip worked on a frame, once for every measurement.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn take_span_ms(&self) -> Option<f32> {
        let mut told = self.told.lock().unwrap();
        std::mem::take(&mut told.fresh)
            .then_some(told.frame)
            .flatten()
    }
    /// Whether it has said nothing for so long that its last word counts for nothing.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn silent(&self) -> bool {
        self.silence.long()
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub fn span_ms(&self) -> Option<f32> {
        self.told.lock().unwrap().frame
    }
    /// What each pass added to the frame, evened out over the last few.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn sample(&self) -> Option<[f32; N]> {
        self.told.lock().unwrap().passes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn work_that_overlaps_counts_once() {
        let mut clocks: Clocks = [[0; 2 * N]; 2];
        let mut set = |frame: usize, pass: usize, from, to| {
            clocks[frame][2 * pass] = from;
            clocks[frame][2 * pass + 1] = to;
        };
        // Triangles of the later pass wait for the pixels of the one before.
        set(0, 3, 100, 500);
        set(0, 17, 110, 700);
        // The next frame starts while the first is still drawn.
        set(1, 3, 450, 1200);
        set(1, 17, 460, 1300);
        let both = (1 << 3) | (1 << 17);
        let own = |told: Option<(u64, [Option<u64>; N])>| {
            told.map(|(frame, passes)| (frame, passes[3].unwrap(), passes[17].unwrap()))
        };
        let two = own(work(&clocks, [both, both], None));
        assert_eq!(two, Some((600, 500, 100)));
        let one = own(work(&clocks, [both, 0], None));
        assert_eq!(one, Some((600, 400, 200)));
    }

    /// One pass without a clock silenced the whole measurement for minutes, and the picture
    /// stayed at half size. On the player's M2 Max that was, as it seems, the shade once it was
    /// only wiped.
    #[test]
    fn a_pass_without_a_clock_does_not_cost_the_frame() {
        let all = (1 << 3) | (1 << 5) | (1 << LAST);
        let mut clocks: Clocks = [[0; 2 * N]; 2];
        for (frame, start) in [(0, 1000), (1, 1600)] {
            for (pass, from, to) in [(5, 0, 50), (3, 10, 400), (LAST, 20, 600)] {
                clocks[frame][2 * pass] = start + from;
                clocks[frame][2 * pass + 1] = start + to;
            }
        }
        let whole = work(&clocks, [all, all], None).unwrap();
        assert_eq!((whole.0, whole.1[5]), (600, Some(50)));
        for bad in [0, u64::MAX] {
            let mut clocks = clocks;
            clocks[1][10] = bad;
            let (frame, passes) = work(&clocks, [all, all], None).unwrap();
            assert_eq!(dumb(&clocks, [all, all]), 1 << 5);
            assert_eq!(dumb(&clocks, [all, all & !(1 << 5)]), 0);
            // The 10 ticks before its second pass began are lost.
            assert_eq!((frame, passes[5], passes[3]), (590, None, Some(390)));
            // Nothing after the last pass tells when it was done.
            clocks[1][2 * LAST] = bad;
            assert_eq!(work(&clocks, [all, all], None), None);
            let (frame, _) = work(&clocks, [all, all], Some(200)).unwrap();
            assert_eq!(frame, 590);
            clocks[0][2 * LAST + 1] = 0;
            let (frame, _) = work(&clocks, [all, all], Some(200)).unwrap();
            assert_eq!(frame, 590);
        }
        assert_eq!(work(&[[0; 2 * N]; 2], [all, all], Some(200)), None);
    }

    #[test]
    fn a_silent_clock_is_noticed_and_tried_again_less_and_less() {
        let mut silence = Silence::new(0.);
        let (mut now, mut tries) = (0., vec![]);
        // The window is hidden for a minute.
        now += 60.;
        assert!(!silence.frame(now, false) && !silence.long());
        for _ in 0..120 * 40 {
            now += 1. / 120.;
            if silence.frame(now, false) {
                tries.push(silence.past);
                assert_eq!(silence.tries as usize, tries.len(), "the first is logged");
            }
            assert_eq!(silence.long(), silence.past >= 0.5);
        }
        assert!(
            (tries[0] - 0.5).abs() < 0.02 && tries.len() < 9,
            "{tries:?}"
        );
        silence.frame(now, true);
        assert!(!silence.long() && silence.tries == 0);
    }

    /// Every way it was ever thought to stop.
    #[test]
    #[ignore = "requires a WebGPU adapter"]
    fn the_clock_tells_again_whatever_stops_it() {
        let g = pollster::block_on(Gpu::new(&Instance::default(), None));
        let size = Extent3d {
            width: 512,
            height: 512,
            depth_or_array_layers: 1,
        };
        let picture = {
            let t = g.device.create_texture(&TextureDescriptor {
                label: None,
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: TextureFormat::Rgba8Unorm,
                usage: TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            });
            t.create_view(&Default::default())
        };
        let mut timer = Timer::new(&g.device).unwrap();
        // Until it tells something new, frames with these passes. Returns the seconds.
        let play = |timer: &mut Timer, passes: &[u32]| {
            let start = std::time::Instant::now();
            for _ in 0..400 {
                let mut enc = g.device.create_command_encoder(&Default::default());
                for &slot in passes {
                    // Wipes and nothing else.
                    drop(enc.begin_render_pass(&RenderPassDescriptor {
                        timestamp_writes: timer.writes(slot),
                        color_attachments: &[crate::render::attachment(
                            &picture,
                            None,
                            LoadOp::Clear(Color::RED),
                        )],
                        ..Default::default()
                    }));
                }
                g.queue.submit([enc.finish()]);
                timer.finish(&g);
                if timer.take_span_ms().is_some() {
                    return start.elapsed().as_secs_f64();
                }
                std::thread::sleep(std::time::Duration::from_millis(4));
            }
            panic!("it stays silent");
        };
        play(&mut timer, &[3, LAST as u32]);
        // A frame with nothing to time, first or second of the two.
        for _ in 0..2 {
            timer.finish(&g);
            play(&mut timer, &[3, LAST as u32]);
        }
        // A readback that never comes back.
        (timer.frame, timer.told.lock().unwrap().reading) = (READING, true);
        let took = play(&mut timer, &[3, LAST as u32]);
        assert!(took > 0.6 * SILENT[0], "it was not lost: {took}");
        // Word of the second frame before the first, which never comes.
        (timer.frame, timer.done[1]) = (2, Arc::new(AtomicU32::new(8)));
        timer.done[0] = Default::default();
        play(&mut timer, &[3, LAST as u32]);
    }
}
