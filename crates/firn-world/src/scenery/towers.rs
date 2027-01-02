//! Tower sites, measured along the horizontal projection of a lift.
use super::{RAMP, lerp};

/// Keep a surveyed line exactly even when possible. Otherwise pin the
/// two station ramps first and redistribute the whole intervening line.
pub(super) fn sites(long: f64, count: usize, clear: impl Fn(f64) -> bool) -> Vec<f64> {
    if count == 0 {
        return Vec::new();
    }
    let ramp = RAMP.min(long * 0.3);
    let towards = |top: bool| {
        let from = |d| if top { long - d } else { d };
        (0..(long / 2.) as usize)
            .flat_map(|m| [ramp + m as f64, ramp - m as f64])
            .filter(|&d| d >= 5. && d < long * 0.5)
            .map(from)
            .find(|&d| clear(d))
    };
    let (Some(first), Some(last)) = (towards(false), towards(true)) else {
        return Vec::new();
    };
    if count == 1 {
        return vec![first];
    }
    let even: Vec<_> = (0..count)
        .map(|i| lerp(first, last, i as f64 / (count - 1) as f64))
        .collect();
    if even.iter().all(|&d| clear(d)) {
        return even;
    }
    // A two metre survey keeps both shoulders of each crossing in play.
    let mut open = vec![first];
    let mut d = first + 2.;
    while d < last {
        if clear(d) {
            open.push(d);
        }
        d += 2.;
    }
    open.push(last);
    // A wide crossing can use more than one interval. Fit as many full
    // spans as the remaining ground permits and report any shortfall.
    // Leave at least half an interval, or 35 m on a full size lift.
    let pitch = (last - first) / (count - 1) as f64;
    let minimum = (0.5 * pitch).max(35.).min(pitch);
    let mut previous = first;
    let mut capacity = 2;
    for &d in &open {
        if d - previous >= minimum && last - d >= minimum {
            previous = d;
            capacity += 1;
        }
    }
    fit(&open, count.min(capacity), minimum)
}

/// For each possible next site, keep the best cost of reaching it with
/// this many towers. Squared errors share a detour between neighbours.
/// A longer span across a run is preferable to bunching at its edges.
fn fit(open: &[f64], count: usize, min: f64) -> Vec<f64> {
    let n = open.len();
    let pitch = (open[n - 1] - open[0]) / (count - 1) as f64;

    let mut previous = vec![f64::INFINITY; n];
    previous[0] = 0.;
    let mut via = Vec::new();
    for k in 1..count {
        let mut cost = vec![f64::INFINITY; n];
        let mut step = vec![0; n];
        let low = open[0] + min * k as f64 - 1e-8;
        let high = open[n - 1] - min * (count - 1 - k) as f64 + 1e-8;
        for (i, &at) in open.iter().enumerate() {
            if at < low || at > high {
                continue;
            }
            let mut j = open[..i].partition_point(|&p| at - p >= min);
            while j > 0 {
                j -= 1;
                let span = at - open[j];
                let error = (span - pitch).powi(2);
                if span > pitch && error >= cost[i] {
                    break;
                }
                let trial = previous[j] + error;
                if trial < cost[i] {
                    cost[i] = trial;
                    step[i] = j;
                }
            }
        }
        previous = cost;
        via.push(step);
    }
    debug_assert!(previous[n - 1].is_finite());
    let mut i = n - 1;
    let mut line = vec![open[i]];
    for step in via.iter().rev() {
        i = step[i];
        line.push(open[i]);
    }
    line.reverse();
    line
}

#[test]
fn a_blocked_mast_moves_both_neighbours() {
    let clear = |d: f64| !(180. ..=224.).contains(&d);
    let placed = sites(412., 7, clear);
    assert_eq!(placed.len(), 7);
    assert!(placed.iter().all(|&d| clear(d)));
    assert!(
        placed
            .windows(2)
            .all(|pair| (45. ..=76.).contains(&(pair[1] - pair[0])))
    );
}

#[test]
fn no_room_for_every_mast_leaves_a_countable_shortfall() {
    let placed = sites(434., 8, |d| !(68. ..=334.).contains(&d));
    assert_eq!(placed.len(), 5);
    assert!(placed.windows(2).all(|pair| pair[1] - pair[0] >= 35.));
}
