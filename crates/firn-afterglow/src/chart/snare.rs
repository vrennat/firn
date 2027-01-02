//! The snare. Kick and snare take turns, so each comes back every two beats and
//! stands out from what is played in between. Look for that train of hits
//! itself: the beat of a busy song can run at another pace. Then tell the two
//! apart over a whole passage. The snare is the sharp one with less bass.
mod plain;

use super::HZ;
use crate::{Cancel, Song};
use std::ops::Range;

pub(super) struct Hit {
    pub at: f64,
    pub strength: f32,
}

/// Two beats at 80 to 158 a minute.
const PERIODS: Range<usize> = HZ * 76 / 100..HZ * 150 / 100;
/// Listen this far to either side, and do so this often.
const REACH: usize = 5 * HZ;
const HOP: usize = 2 * HZ;
/// A passage goes on over a fill of this many looks.
const FILL: usize = 3;
/// How much the train has to stand out from the hits around it. Music cut up
/// and shuffled gets this far about one time in twenty.
const CLEAR: f32 = 0.1;
/// So many looks to either side settle which drum is the snare.
const NEARBY: usize = 4;
/// How different the two drums have to be, or nobody can tell which is which.
const APART: f32 = 0.12;
/// Fill in no more than this many periods between two hits.
const LONGEST: f64 = 24.;
/// A hit may be this early or late.
const LOOSE: usize = 3;
/// A snare is at least this loud beside the loudest drum in the middle.
const HEARD: f32 = 0.6;
/// A hat has less than this in the middle beside its crack, however loud it is.
const THIN: f32 = 0.24;
/// This many louder moments count as no more than full.
const LOUDEST: usize = 4;
/// Nothing on this scale is a drum.
const QUIET: f32 = 0.004;

/// How much louder each moment is than the one before it, in three parts of the
/// sound: the bass of a kick, the body of any drum, and the crack of a snare.
struct Attacks {
    bass: Vec<f32>,
    body: Vec<f32>,
    crack: Vec<f32>,
    /// Where a snare is loudest and neither kick nor hat is.
    middle: Vec<f32>,
}

#[derive(Clone, Copy)]
struct Train<T = usize> {
    period: T,
    first: T,
}

struct Look {
    /// The moments this look decides on, and where its train has a hit.
    here: Range<usize>,
    train: Train,
    /// How much more that hit sounds like a snare than the one in between.
    snare: f32,
    /// How loud the middle is at each step from one hit of the train to the next.
    round: Vec<f32>,
}

pub(super) fn read(song: &Song, cancel: &Cancel) -> Result<Vec<Hit>, &'static str> {
    let band = |over, under| attacks(song, over, under, cancel);
    let attacks = Attacks {
        bass: band(0., 90.)?,
        body: band(100., 1000.)?,
        crack: band(400., 9000.)?,
        middle: band(400., 2000.)?,
    };
    Ok(find(&attacks))
}

/// Both edges are twice as steep as those of the chart, or the kick would come
/// through everywhere.
fn attacks(song: &Song, over: f32, under: f32, cancel: &Cancel) -> Result<Vec<f32>, &'static str> {
    let rate = song.rate as usize;
    let keep = |hz: f32| 1. - (-std::f32::consts::TAU * hz / rate as f32).exp();
    let (over, under) = (keep(over), keep(under));
    let (mut below, mut above) = ([0_f32; 2], [0_f32; 2]);
    let count = song.frames.len() * HZ / rate;
    let mut levels = Vec::with_capacity(count);
    for i in 0..count {
        cancel.check()?;
        let block = &song.frames[i * rate / HZ..(i + 1) * rate / HZ];
        let mut power = 0.;
        for &[left, right] in block {
            let mut x = (f32::from(left) + f32::from(right)) / 65536.;
            for low in &mut below {
                *low += over * (x - *low);
                x -= *low;
            }
            for low in &mut above {
                *low += under * (x - *low);
                x = *low;
            }
            power += x * x;
        }
        levels.push((power / block.len() as f32).sqrt());
    }
    Ok((0..count)
        .map(|i| {
            let before = &levels[i.saturating_sub(5)..i.saturating_sub(1)];
            (levels[i] - before.iter().copied().fold(0., f32::max)).max(0.)
        })
        .collect())
}

fn find(attacks: &Attacks) -> Vec<Hit> {
    let mut passages: Vec<Vec<Look>> = Vec::new();
    let mut last = None;
    for (i, centre) in (HOP / 2..attacks.body.len()).step_by(HOP).enumerate() {
        let Some(look) = look(attacks, centre) else {
            continue;
        };
        let goes_on = last.is_some_and(|last| i - last <= FILL)
            && passages
                .last()
                .and_then(|p| p.last())
                .is_some_and(|before| before.train.period.abs_diff(look.train.period) <= 2);
        last = Some(i);
        if goes_on {
            passages.last_mut().unwrap().push(look);
        } else {
            passages.push(vec![look]);
        }
    }
    let scale = scaled(&attacks.crack, attacks.crack.len() / HZ).unwrap_or_default();
    let mut hits = Vec::new();
    // A chance find does not go on into the next few seconds.
    for passage in passages.iter().filter(|p| p.len() > 1) {
        mark(passage, &scale, &mut hits);
    }
    plain::add(attacks, &scale, &mut hits);
    hits.retain(|hit| {
        let at = (hit.at * HZ as f64).round() as usize;
        peak(&attacks.middle, at, LOOSE) > THIN * peak(&attacks.crack, at, LOOSE)
    });
    fill(&mut hits, &scale);
    hits
}

/// Between two sure hits the snare keeps its pace. Count it through, and add the
/// beats on which a drum is really played.
fn fill(hits: &mut Vec<Hit>, crack: &[f32]) {
    let middle = |mut of: Vec<f64>| {
        of.sort_by(f64::total_cmp);
        of.get(of.len() / 2).copied()
    };
    let near = PERIODS.start as f64 / HZ as f64..PERIODS.end as f64 / HZ as f64;
    let gaps = hits.windows(2).map(|h| h[1].at - h[0].at);
    let Some(period) = middle(gaps.filter(|gap| near.contains(gap)).collect()) else {
        return;
    };
    let Some(usual) = middle(hits.iter().map(|h| f64::from(h.strength)).collect()) else {
        return;
    };
    let mut more = Vec::new();
    for pair in hits.windows(2) {
        let gap = pair[1].at - pair[0].at;
        let steps = (gap / period).round();
        // Has the count slipped? A break with another beat in it ends off the
        // pace by half a period.
        let off = (gap / period - steps).abs();
        if !(2. ..=LONGEST).contains(&steps) || off > (0.02 * steps).min(0.2) {
            continue;
        }
        for step in 1..steps as usize {
            let slot = ((pair[0].at + gap * step as f64 / steps) * HZ as f64).round() as usize;
            let around = slot.saturating_sub(LOOSE)..(slot + LOOSE + 1).min(crack.len());
            let Some(at) = around.max_by(|&a, &b| crack[a].total_cmp(&crack[b])) else {
                continue;
            };
            if f64::from(crack[at]) > 0.5 * usual {
                more.push(Hit {
                    at: at as f64 / HZ as f64,
                    strength: crack[at],
                });
            }
        }
    }
    hits.extend(more);
    hits.sort_by(|a, b| a.at.total_cmp(&b.at));
}

fn look(attacks: &Attacks, centre: usize) -> Option<Look> {
    let start = centre.saturating_sub(REACH);
    let end = (centre + REACH).min(attacks.body.len());
    let train = train(&scaled(&attacks.body[start..end], LOUDEST)?)?;
    let between = (train.first + train.period / 2) % train.period;
    // From -1 to 1: does the train have more of this than the hits in between?
    let more = |part: &[f32]| {
        let part = &part[start..end];
        let mean = |from: usize| {
            let slots = (from..part.len()).step_by(train.period);
            let count = slots.len() as f32;
            slots.map(|i| peak(part, i, 2)).sum::<f32>() / count
        };
        let (on, off) = (mean(train.first), mean(between));
        (on - off) / (on + off).max(QUIET)
    };
    Some(Look {
        here: centre - HOP / 2..centre + HOP / 2,
        train: Train {
            first: start + train.first,
            ..train
        },
        snare: more(&attacks.crack) - more(&attacks.bass),
        round: (0..train.period)
            .map(|step| {
                let slots = (train.first + step..end - start).step_by(train.period);
                let count = slots.len().max(1) as f32;
                slots
                    .map(|i| peak(&attacks.middle[start..end], i, 2))
                    .sum::<f32>()
                    / count
            })
            .collect(),
    })
}

/// Settle over a stretch of the passage which of the two drums is the snare.
fn mark(passage: &[Look], crack: &[f32], hits: &mut Vec<Hit>) {
    // Some looks find the kick and others the snare. Count them all from the
    // drum that the first look found.
    let mut same = true;
    let mut sides = Vec::with_capacity(passage.len());
    for (i, look) in passage.iter().enumerate() {
        if let Some(before) = i.checked_sub(1).map(|i| &passage[i]) {
            let period = look.train.period;
            // The hit before this look, counted on by the look before it.
            let steps = look.here.start.saturating_sub(before.train.first) / before.train.period;
            let at = before.train.first + steps * before.train.period;
            let off = (look.train.first % period + period - at % period) % period;
            same ^= (period / 4..period - period / 4).contains(&off);
        }
        sides.push(same);
    }
    let near_looks = |i: usize| i.saturating_sub(NEARBY)..(i + NEARBY + 1).min(passage.len());
    for (i, look) in passage.iter().enumerate() {
        // A passage can drop a beat, so ask only the looks nearby.
        let near = near_looks(i);
        let count = near.len() as f32;
        let lean = near
            .map(|i| {
                if sides[i] {
                    passage[i].snare
                } else {
                    -passage[i].snare
                }
            })
            .sum::<f32>()
            / count;
        if lean.abs() < APART {
            continue;
        }
        let Train { period, mut first } = look.train;
        // What is played from one hit of this drum to the next, nearby.
        let round: Vec<f32> = (0..period)
            .map(|step| {
                let alike = near_looks(i).filter(|&j| sides[j] == sides[i]);
                alike.filter_map(|j| passage[j].round.get(step)).sum()
            })
            .collect();
        let top = round.iter().copied().fold(0., f32::max);
        let step = if sides[i] == (lean > 0.) {
            0
        } else {
            // This is the kick. The snare is about half way to the next one, but
            // a rhythm can push it. Listen for it there.
            (period * 3 / 8..=period * 5 / 8)
                .max_by(|&a, &b| round[a].total_cmp(&round[b]))
                .unwrap()
        };
        // No drum there, only a hat or nothing.
        if peak(&round, step, 2) < HEARD * top {
            continue;
        }
        first += step;
        for slot in look.here.clone().filter(|i| i % period == first % period) {
            hit(slot, crack, hits);
        }
    }
}

/// The drum played at this moment, give or take a little.
fn hit(slot: usize, crack: &[f32], hits: &mut Vec<Hit>) {
    let near = slot.saturating_sub(LOOSE)..(slot + LOOSE + 1).min(crack.len());
    let Some(at) = near.max_by(|&a, &b| crack[a].total_cmp(&crack[b])) else {
        return;
    };
    let (at, strength) = (at as f64 / HZ as f64, crack[at]);
    if strength > 0.25 && hits.last().is_none_or(|h| at - h.at > 0.5) {
        hits.push(Hit { at, strength });
    }
}

fn peak(level: &[f32], at: usize, reach: usize) -> f32 {
    level[at.saturating_sub(reach)..(at + reach + 1).min(level.len())]
        .iter()
        .copied()
        .fold(0., f32::max)
}

/// The loudest attacks count as one, so a single crash does not hide the rest.
fn scaled(attack: &[f32], loudest: usize) -> Option<Vec<f32>> {
    let mut sorted = attack.to_vec();
    sorted.sort_by(f32::total_cmp);
    let top = *sorted.iter().nth_back(loudest)?;
    (top > QUIET).then(|| attack.iter().map(|a| (a / top).min(1.)).collect())
}

fn train(level: &[f32]) -> Option<Train> {
    search(level, PERIODS, 1).map(|train| Train {
        period: train.period as usize,
        first: train.first as usize,
    })
}

/// Every moment of a train up to the end.
fn slots(first: f64, period: f64, end: usize) -> impl Iterator<Item = usize> {
    (0..)
        .map(move |i| (first + f64::from(i) * period).round() as usize)
        .take_while(move |&i| i < end)
}

/// The train that stands out most, with its period to this part of a step.
fn search(level: &[f32], periods: Range<usize>, parts: usize) -> Option<Train<f64>> {
    let near: Vec<f32> = (0..level.len()).map(|i| peak(level, i, 2)).collect();
    let others: Vec<usize> = (0..level.len())
        .filter(|&i| level[i] > 0.15 && level[i] == peak(level, i, LOOSE))
        .collect();
    let mut best = CLEAR;
    let mut found = None;
    let mut on: Vec<f32> = Vec::new();
    for period in periods.start * parts..periods.end * parts {
        let period = period as f64 / parts as f64;
        for first in (0..period as usize).step_by(2) {
            let first = first as f64;
            on.clear();
            on.extend(slots(first, period, level.len()).map(|i| near[i]));
            // The quiet ones alone cannot do better than all of them together.
            if on.len() < 6 || on.iter().sum::<f32>() <= best * on.len() as f32 {
                continue;
            }
            // All but a few have to be there.
            on.sort_by(f32::total_cmp);
            let most = &on[..on.len() * 3 / 4];
            let mean = most.iter().sum::<f32>() / most.len() as f32;
            if mean <= best {
                continue;
            }
            let (mut sum, mut count) = (0., 0);
            for &i in &others {
                let off = (i as f64 - first).rem_euclid(period);
                if off.min(period - off) > LOOSE as f64 {
                    sum += level[i];
                    count += 1;
                }
            }
            let stands_out = mean - sum / count.max(1) as f32;
            if stands_out > best {
                best = stands_out;
                found = Some(Train { period, first });
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    // Kick on one and three, snare on two and four, hats on every eighth.
    // Without a snare, the kick is on every beat.
    fn song(beat: usize, snare: f32, rate: usize) -> Song {
        let mut frames = vec![[0_i16; 2]; 30 * rate];
        let mut rng = firn_sim::math::Pcg32::new(1, 1);
        for (n, start) in (rate / 2..frames.len())
            .step_by(beat * rate / HZ / 2)
            .enumerate()
        {
            for (i, frame) in frames[start..].iter_mut().take(rate / 8).enumerate() {
                let t = i as f32 / rate as f32;
                let noise = rng.range(-1., 1.) as f32;
                let tone = |hz: f32| (std::f32::consts::TAU * hz * t).sin();
                let x = match n % 4 {
                    n if n == 0 || n == 2 && snare == 0. => 0.6 * tone(55.) * (-t * 20.).exp(),
                    2 => snare * (tone(210.) + noise) * (-t * 30.).exp(),
                    _ => 0.05 * noise * (-t * 200.).exp(),
                };
                *frame = [(x * 32000.) as i16; 2];
            }
        }
        Song {
            rate: rate as u32,
            frames,
        }
    }

    fn hits(song: &Song) -> Vec<Hit> {
        read(song, &Cancel::default()).unwrap()
    }

    #[test]
    fn finds_the_backbeat_at_any_tempo_and_nothing_else() {
        for beat in [40, 52, 60, 70] {
            let hits = hits(&song(beat, 0.3, 22050));
            // The first and the last seconds do not hold enough of the train.
            assert!(hits.len() >= 2400 / (2 * beat), "{beat}: {}", hits.len());
            for hit in &hits {
                let late = (hit.at * HZ as f64 - 50. - beat as f64).rem_euclid(2. * beat as f64);
                assert!(
                    late < 3. || late > 2. * beat as f64 - 2.,
                    "{beat}: {}",
                    hit.at
                );
            }
        }
    }

    #[test]
    fn a_song_without_one_stays_dark() {
        assert!(hits(&song(52, 0., 22050)).is_empty());
        for level in [0, 9000] {
            let frames = vec![[level; 2]; 22050 * 20];
            assert!(
                hits(&Song {
                    rate: 22050,
                    frames
                })
                .is_empty()
            );
        }
        assert!(
            hits(&Song {
                rate: 22050,
                frames: vec![]
            })
            .is_empty()
        );
    }

    #[test]
    fn a_missed_hit_is_filled_in_only_where_a_drum_plays() {
        let mut crack = vec![0.; 3000];
        for at in [100, 200, 300, 400, 501, 800, 900] {
            crack[at] = 0.8;
        }
        let sure = |at: f64| Hit { at, strength: 0.8 };
        let mut hits: Vec<_> = [1., 2., 3., 8., 9.].map(sure).into();
        fill(&mut hits, &crack);
        let at: Vec<f64> = hits.iter().map(|h| h.at).collect();
        assert_eq!(at, [1., 2., 3., 4., 5.01, 8., 9.]);
    }

    #[test]
    fn a_hit_is_on_the_snare_or_there_is_none() {
        let check = |made: crate::chart::made::Made| {
            for pace in [70, 84, 100, 120, 128, 150, 160, 170, 180] {
                let beat = 60. / f64::from(pace);
                let hits = hits(&made.play(beat));
                for hit in &hits {
                    // Two beats on, everything comes round again. Count in sixteenths.
                    let place = (hit.at - 1.) / beat * 4.;
                    let near = |&snare: &f64| {
                        let off = (place - snare).rem_euclid(8.);
                        off.min(8. - off) * beat / 4. < 0.05
                    };
                    let right = made.snare.iter().any(near);
                    assert!(right, "{} {pace}: {:.2}", made.name, place % 8.);
                }
                let found = hits.len() as f64 * beat / 33.;
                let clear = made.clear.contains(&pace);
                assert!(!clear || found > 0.38, "{} {pace}: {found:.2}", made.name);
            }
        };
        std::thread::scope(|all| {
            for made in crate::chart::made::TRICKY {
                all.spawn(move || check(made));
            }
        });
    }
}
