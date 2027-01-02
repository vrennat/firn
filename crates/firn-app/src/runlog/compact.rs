//! A replay for a bug report carries the simulation inputs, not the full
//! frame dump. Re-encode typed metadata and never forward arbitrary columns.
use super::{FORMAT, Header, MOST_OF_FRAME, MOST_TICKS, Start, Strip, finite, read_input};
use std::fmt::Write as _;

const MAX_BYTES: usize = 16 << 20;

pub(crate) fn known_place(place: &str) -> bool {
    place == crate::settings::TEST_HILL || firn_world::mountain(place).is_some()
}

#[derive(Default)]
pub(crate) struct Tape {
    text: String,
    started: bool,
    ticks: usize,
    changes: usize,
    last_change: Option<usize>,
    bump: Option<usize>,
    /// Where the last whole frame ends. A crash can cut the next one short.
    end: usize,
}

impl Tape {
    // Callers discard the entire tape after any rejected input.
    pub(crate) fn push(&mut self, line: &str) -> Option<()> {
        if line.len() > 64 * 1024 {
            return None;
        }
        let out = &mut self.text;
        if let Some(row) = line.strip_prefix("# ") {
            if self.changes != 0 {
                return None;
            }
            if out.is_empty() {
                let mut h: Header = ron::from_str(row).ok()?;
                if h.version != FORMAT
                    || !known_place(&h.place)
                    || !h.snow.sound()
                    || !finite(&h.skier)
                    || !finite(&h.setup)
                {
                    return None;
                }
                h.picture = None;
                h.build = h.build.filter(|b| crate::version::is_build(b));
                writeln!(out, "# {}\ntick,time,input", ron::to_string(&h).ok()?).ok()?;
            } else {
                let start: Start = ron::from_str(row).ok()?;
                if !finite(&start) {
                    return None;
                }
                writeln!(out, "# {}", ron::to_string(&start).ok()?).ok()?;
                self.started = true;
            }
        } else if line.starts_with("tick,") {
            return Some(());
        } else if !self.started {
            return None;
        } else if let Some(row) = line.strip_prefix('+') {
            let (n, value) = row.split_once(' ')?;
            let n = n.parse::<usize>().ok()?;
            if n >= MOST_OF_FRAME
                || self.changes >= MOST_OF_FRAME
                || self.last_change.is_some_and(|v| n < v)
            {
                return None;
            }
            self.changes += 1;
            self.last_change = Some(n);
            let change = if let Some(raw) = value.strip_prefix("pin ") {
                let pin: Option<firn_sim::sim::Spawn> = ron::from_str(raw).ok()?;
                if !finite(&pin) {
                    return None;
                }
                format!("pin {}", ron::to_string(&pin).ok()?)
            } else if let Some(raw) = value.strip_prefix("bump ") {
                let bump: firn_sim::sim::Bump = ron::from_str(raw).ok()?;
                if !bump.sound() || self.bump == Some(n) {
                    return None;
                }
                self.bump = Some(n);
                format!("bump {}", ron::to_string(&bump).ok()?)
            } else if let Some(ms) = value.strip_prefix("sky ") {
                let phase = ms
                    .parse::<u32>()
                    .ok()
                    .filter(|&p| p < crate::ride::sky::PERIOD)?;
                format!("sky {phase}")
            } else if value == "clear" {
                "clear".into()
            } else {
                Strip::from_code(value)?.code()
            };
            writeln!(out, "+{n} {change}").ok()?;
        } else {
            let mut cols = line.split(',');
            let tick = cols.next()?.parse::<u64>().ok()?;
            let time = cols.next()?.parse::<f64>().ok()?;
            let inputs = cols.next()?;
            if !time.is_finite()
                || !inputs
                    .bytes()
                    .all(|b| b.is_ascii_digit() || b"-;*/".contains(&b))
            {
                return None;
            }
            let mut count = 0;
            for part in inputs.split(';') {
                let (n, _) = read_input(part)?;
                if n == 0 || n > MOST_OF_FRAME - count {
                    return None;
                }
                count += n;
            }
            if tick == 0 {
                if self.bump.is_some() {
                    return None;
                }
            } else {
                if self.last_change.is_some_and(|n| n >= count) {
                    return None;
                }
                self.ticks += count;
            }
            self.changes = 0;
            self.last_change = None;
            self.bump = None;
            writeln!(out, "{tick},{time:.3},{inputs}").ok()?;
            self.end = out.len();
        }
        (out.len() <= MAX_BYTES && self.ticks <= MOST_TICKS).then_some(())
    }

    pub(crate) fn finish(mut self) -> Option<String> {
        self.text.truncate(self.end);
        (self.ticks > 0).then_some(self.text)
    }
}
