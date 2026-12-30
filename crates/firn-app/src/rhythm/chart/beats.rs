//! A separate pulse for lighting and landings. Big changes in the music
//! still build the jumps, even if there is no reliable metre underneath.
use super::HZ;

const HOP: usize = 3 * HZ;
const RADIUS: usize = 5 * HZ;
const MIN: usize = 36;
const MAX: usize = 84;

pub(super) struct Stroke {
    pub at: f64,
    pub strength: f32,
    pub bass: f32,
    pub bright: f32,
}

/// Preserve the small syncopated hits that a steady grid misses.
/// They only move detail on the banks. The beat and score stay put.
pub(super) fn strokes(rise: &[f32], levels: &[[f32; 3]]) -> Vec<Stroke> {
    let mut strokes = Vec::new();
    let mut next = 0;
    for (i, &peak) in rise.iter().enumerate() {
        if i < next || peak < 0.18 {
            continue;
        }
        let window = &rise[i.saturating_sub(9)..(i + 10).min(rise.len())];
        if window.iter().any(|&v| v > peak) {
            continue;
        }
        let bed = window.iter().sum::<f32>() / window.len() as f32;
        if peak < 2. * bed {
            continue;
        }
        let [bass, mid, high] = levels[i];
        let power = (bass + mid + high).max(1e-7);
        strokes.push(Stroke {
            at: i as f64 / HZ as f64,
            strength: (peak / (0.66 + bed)).min(1.),
            bass: bass / power,
            bright: high / power,
        });
        next = i + 16;
    }
    strokes
}

pub(super) fn read(levels: &[[f32; 3]], floor: f32) -> Vec<f64> {
    let mut onset = Vec::with_capacity(levels.len());
    for (i, now) in levels.iter().enumerate() {
        // Relative change in the low band is more useful for a drive
        // than the absolute level of a sustained loud passage.
        let prev = &levels[i.saturating_sub(5)..i.saturating_sub(1)];
        let mut power = 0.;
        for (k, weight) in [0.57, 0.18, 0.25].into_iter().enumerate() {
            let bed = prev.iter().map(|v| v[k]).fold(0., f32::max);
            let scale = (floor * 9.).max(0.0006);
            power += weight * ((now[k] + scale) / (bed + scale)).ln().clamp(0., 2.);
        }
        onset.push(power);
    }
    // Smooth the evidence over 50 ms. The time of a pulse comes from
    // the nearby attack, not the completion of a smoothing window.
    let mut signal = (0..onset.len())
        .map(|i| {
            onset[i.saturating_sub(2)..(i + 3).min(onset.len())]
                .iter()
                .sum::<f32>()
        })
        .collect::<Vec<_>>();
    for from in (0..signal.len()).step_by(HOP) {
        let to = (from + HOP).min(signal.len());
        let mean = signal[from..to].iter().sum::<f32>() / (to - from) as f32;
        for value in &mut signal[from..to] {
            *value = ((*value - mean * 0.85).max(0.) / mean.max(0.105)).min(6.);
        }
    }

    let mut beats = Vec::new();
    for from in (0..signal.len()).step_by(HOP) {
        let to = (from + HOP).min(signal.len());
        let centre = (from + to) / 2;
        let start = centre.saturating_sub(RADIUS);
        let end = (centre + RADIUS).min(signal.len());
        let Some((phase, stride)) = pattern(&signal[start..end]) else {
            continue;
        };
        let mut clock = start as f64 + phase;
        while clock < to as f64 {
            if clock >= from as f64 {
                let i = (clock.round() as usize).min(onset.len() - 1);
                let best = (i.saturating_sub(4)..(i + 5).min(onset.len()))
                    .max_by(|&a, &b| onset[a].total_cmp(&onset[b]))
                    .unwrap();
                // Bridge a weak hit in a train, never bridge a rest.
                let active = signal[i] > 0.13
                    || levels[i.saturating_sub(7)..(i + 8).min(levels.len())]
                        .iter()
                        .any(|v| v[0] + v[1] + v[2] > (floor * 22.).max(0.012));
                let at = if onset[best] > 0.056 {
                    best as f64
                } else {
                    clock
                };
                let time = at / HZ as f64;
                if active && beats.last().is_none_or(|t| time - t >= 0.349) {
                    beats.push(time);
                }
            }
            clock += stride;
        }
    }
    // Ignore isolated predictions left over from the previous passage.
    let connected = |a: f64, b: f64| (a - b).abs() < 0.92;
    (0..beats.len())
        .filter(|&i| {
            (i > 0 && connected(beats[i], beats[i - 1]))
                || (i + 1 < beats.len() && connected(beats[i], beats[i + 1]))
        })
        .map(|i| beats[i])
        .collect()
}

/// A short attack at boot contact and a longer tail. Bound the pulse to
/// local details, leaving the broad colour change to the section detector.
pub(super) fn envelope(beats: &[f64], now: f64) -> f32 {
    let past = beats.partition_point(|&at| at < now);
    let after = if past > 0 {
        (now - beats[past - 1]) / 0.29
    } else {
        1.
    };
    let before = beats.get(past).map_or(1., |&t| (t - now) / 0.070);
    let x = before.min(after).clamp(0., 1.) as f32;
    1. - x * x * (3. - 2. * x)
}

fn pattern(q: &[f32]) -> Option<(f64, f64)> {
    if q.len() < MIN * 5 {
        return None;
    }
    let energy = q.iter().map(|&x| x * x).sum::<f32>();
    if energy < 1. {
        return None;
    }
    let corr = |lag: usize| {
        q.iter()
            .zip(q.iter().skip(lag))
            .map(|(a, b)| a * b)
            .sum::<f32>()
            / energy
    };
    let rate = |lag: usize| corr(lag) + 0.6 * corr(lag * 2) + 0.4 * corr(lag * 3);
    let (period, confidence) = (MIN..=MAX)
        .map(|p| (p, rate(p)))
        .max_by(|a, b| a.1.total_cmp(&b.1))?;
    if confidence < 0.66 {
        return None;
    }
    // Refine to a fractional bin so the approaches at opposite ends
    // of the window land on the same part of the pulse.
    // A count-in or a trailing rest is not evidence against the metre.
    let first = q.iter().position(|&v| v > 0.44)?;
    let last = q.iter().rposition(|&v| v > 0.44)?;
    let mut best = (0., 0., 0.);
    for delta in -3..=3 {
        let stride = period as f64 + f64::from(delta) * 0.2;
        for phase in 0..period {
            let mut slot = phase as f64;
            let mut sum = 0.;
            let mut seen = 0;
            let mut count = 0;
            while let Some(&v) = q.get(slot.round() as usize) {
                sum += v;
                seen += usize::from(v > 0.44);
                count += usize::from((first..=last).contains(&(slot.round() as usize)));
                slot += stride;
            }
            if sum > best.0 && seen >= 5 && seen * 2 >= count {
                best = (sum, phase as f64, stride);
            }
        }
    }
    (best.0 > 0.).then_some((best.1, best.2))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_impulses_reach_the_skis_without_losing_every_other_step() {
        for step in [39., 47.6, 53.5, 66.] {
            let mut levels = vec![[0.; 3]; 2100];
            let mut ticks = Vec::new();
            for j in 0..26 {
                let t = (31. + j as f64 * step).round() as usize;
                levels[t] = [if j % 3 == 0 { 0.09 } else { 0.27 }, 0.06, 0.05];
                ticks.push(t as f64 / 100.);
            }
            let beats = read(&levels, 0.001);
            assert!(beats.len() >= ticks.len() - 1, "period {step}, {beats:?}");
            for &at in &beats {
                assert!(ticks.iter().any(|t| (t - at).abs() < 0.011), "{step} {at}");
                assert!(envelope(&beats, at) > 0.99);
                assert!(envelope(&beats, at + 0.29) < 0.01);
            }
            assert!(beats.last().unwrap() <= ticks.last().unwrap());
        }
    }

    #[test]
    fn follows_a_tempo_change_and_leaves_the_rest_empty() {
        let mut levels = vec![[0.; 3]; 3400];
        for i in (30..1300).step_by(49).chain((1750..3300).step_by(62)) {
            levels[i] = [0.2, 0.1, 0.01];
        }
        let beats = read(&levels, 0.001);
        assert!(beats.iter().filter(|&&t| t < 13.).count() >= 23);
        assert!(beats.iter().filter(|&&t| t > 17.).count() >= 22);
        assert!(beats.iter().all(|&t| !(13. ..17.).contains(&t)));
        assert!(read(&vec![[0.02; 3]; 2100], 0.001).is_empty());
        assert!(read(&[], 0.001).is_empty());
    }
}
