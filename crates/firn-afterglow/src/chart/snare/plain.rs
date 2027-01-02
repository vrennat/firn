//! The plain beat: a snare on every second beat and a kick half way from each to
//! the next. Another kick may be under the snare. Both drums are about equally
//! loud in the body of the sound, so only the middle tells them apart.
use super::{Attacks, FILL, HOP, HZ, Hit, LOUDEST, QUIET, REACH, Train, hit, peak, scaled};
use super::{search, slots};
use std::ops::Range;

/// Two beats at 70 to 184 a minute.
const PERIODS: Range<usize> = HZ * 65 / 100..HZ * 173 / 100;
/// Measure a period to a quarter of a step. At a fast pace anything coarser
/// drifts off the drum within one look.
const PARTS: usize = 4;
/// The kick half way is at least this loud beside the loudest bass.
const KICK: f32 = 0.7;
/// The middle half way is no louder than this beside the snare.
const OTHER: f32 = 0.57;
/// A drum this close to the loudest one may be the snare itself.
const AS_LOUD: f32 = 0.85;
/// Leave out a stretch whose pace is half or double that of the song.
const SAME_PACE: Range<f64> = 0.6..1.7;

struct Look {
    centre: usize,
    train: Train<f64>,
}

/// Add the hits of the plain beat to the ones found so far. Where both have an
/// answer, this one has checked the kick and goes first.
pub(super) fn add(attacks: &Attacks, crack: &[f32], hits: &mut Vec<Hit>) {
    let centres = (HOP / 2..attacks.middle.len()).step_by(HOP);
    let mut looks: Vec<Look> = centres.filter_map(|at| look(attacks, at)).collect();
    let mut paces: Vec<f64> = looks.iter().map(|look| look.train.period).collect();
    let gaps = hits.windows(2).map(|h| (h[1].at - h[0].at) * HZ as f64);
    paces.extend(gaps.filter(|gap| (PERIODS.start as f64..PERIODS.end as f64).contains(gap)));
    paces.sort_by(f64::total_cmp);
    let Some(&usual) = paces.get(paces.len() / 2) else {
        return;
    };
    looks.retain(|look| SAME_PACE.contains(&(look.train.period / usual)));

    let mut plain = Vec::new();
    for (i, look) in looks.iter().enumerate() {
        // A chance find does not go on into the next few seconds.
        let before = i.checked_sub(1).is_some_and(|i| look.goes_on(&looks[i]));
        if !before && !looks.get(i + 1).is_some_and(|next| look.goes_on(next)) {
            continue;
        }
        let here = look.centre - HOP / 2..look.centre + HOP / 2;
        let Train { period, first } = look.train;
        for slot in slots(first % period, period, here.end).filter(|i| here.contains(i)) {
            hit(slot, crack, &mut plain);
        }
    }
    hits.retain(|hit| {
        let away = |h: &Hit| (hit.at - h.at).abs();
        let Some(near) = plain.iter().map(away).min_by(f64::total_cmp) else {
            return true;
        };
        // A little further on the count still holds, and a hit beside it is wrong.
        let steps = near * HZ as f64 / usual;
        near > REACH as f64 / HZ as f64 / 2.
            && (steps > 32. || (steps - steps.round()).abs() < 0.08)
    });
    hits.extend(plain);
    hits.sort_by(|a, b| a.at.total_cmp(&b.at));
}

impl Look {
    fn goes_on(&self, other: &Look) -> bool {
        let period = self.train.period;
        let off = ((other.train.first - self.train.first) / period).rem_euclid(1.);
        other.centre.abs_diff(self.centre) <= FILL * HOP
            && (other.train.period - period).abs() <= 2.
            && off.min(1. - off) < 0.12
    }
}

fn look(attacks: &Attacks, centre: usize) -> Option<Look> {
    let start = centre.saturating_sub(REACH);
    let end = (centre + REACH).min(attacks.middle.len());
    let middle = &attacks.middle[start..end];
    let bass = &attacks.bass[start..end];
    let train = search(&scaled(middle, LOUDEST)?, PERIODS, PARTS)?;
    // With a drum on every beat the train can be that of the beat. Ask first
    // whether only every second one is the snare.
    let periods = [2. * train.period, train.period];
    let mut fitting = periods.into_iter().filter(|p| *p < PERIODS.end as f64);
    fitting.find_map(|period| {
        let mean = |part: &[f32], step: f64| {
            let (mut sum, mut count) = (0., 0_f32);
            for i in slots(step % period, period, part.len()) {
                sum += peak(part, i, 2);
                count += 1.;
            }
            sum / count.max(1.)
        };
        let loudest = |part: &[f32]| {
            (0..period as usize)
                .map(|step| (step as f64, mean(part, step as f64)))
                .max_by(|a, b| a.1.total_cmp(&b.1))
        };
        let (_, kick) = loudest(bass)?;
        let (strongest, snare) = loudest(middle)?;
        // The train can also be that of a pickup before the snare.
        let first = [train.first, strongest].into_iter().find(|first| {
            let half = first + period / 2.;
            mean(bass, half) > QUIET.max(KICK * kick)
                && mean(middle, *first) > AS_LOUD * snare
                && mean(middle, half) < OTHER * snare
        })?;
        Some(Look {
            centre,
            train: Train {
                period,
                first: start as f64 + first,
            },
        })
    })
}
