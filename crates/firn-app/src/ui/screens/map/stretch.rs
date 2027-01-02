/// The steepest sustained stretch, indexed by the samples on the run profile.
/// A single bump or the slope at the start can misrepresent the whole run.
pub(super) struct Stretch {
    pub samples: std::ops::RangeInclusive<usize>,
    pub start_m: f64,
    pub degrees: f64,
    pub metres: f64,
}

pub(super) fn steepest(profile: &crate::game::RunProfile) -> Option<Stretch> {
    let step = profile.length_m / (profile.heights.len() - 1) as f64;
    if step <= 0. {
        return None;
    }
    let n = (100. / step).round().clamp(2., 16.) as usize;
    let (start, drop) = profile
        .heights
        .windows(n + 1)
        .map(|a| f64::from(a[0] - a[n]))
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(&b.1))?;
    let metres = step * n as f64;
    Some(Stretch {
        samples: start..=start + n,
        start_m: step * start as f64,
        degrees: (drop.max(0.) / metres).atan().to_degrees(),
        metres,
    })
}

#[test]
fn a_steep_middle_section_uses_the_same_samples_on_the_line_and_profile() {
    let mut profile = crate::game::RunProfile {
        length_m: 640.,
        heights: std::array::from_fn(|i| 500. - ((i as f32 - 25.).clamp(0., 10.) * 10.)),
    };
    let part = steepest(&profile).unwrap();
    assert_eq!(part.samples, 25..=35);
    assert_eq!((part.start_m, part.metres), (250., 100.));
    assert!((part.degrees - 45.).abs() < 0.001);
    profile.length_m = 0.;
    assert!(steepest(&profile).is_none());
}
