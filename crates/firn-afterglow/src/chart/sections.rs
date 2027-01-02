//! Compare the bars on either side of a beat, not individual peaks.
//! Similar passages can bring a colour back later in the same track.
use super::{Accent, HZ};
use glam::{DVec4, Vec3, Vec4, Vec4Swizzles};

#[derive(Clone, Copy)]
pub(super) struct Section {
    pub at: f64,
    pub palette: usize,
}

// Matched pairs for the valley and the aurora hem, in linear light.
// Keep the opening on blue ice. Give the first change a sunlit rim
// even on tracks that alternate between just two passages.
const POLAR: [[Vec3; 2]; 5] = [
    [Vec3::new(0.007, 0.136, 0.94), Vec3::new(0.023, 0.94, 0.79)],
    [Vec3::new(0.001, 0.23, 0.51), Vec3::new(0.96, 0.54, 0.033)],
    [Vec3::new(0.18, 0.037, 0.91), Vec3::new(0.044, 0.79, 1.08)],
    [Vec3::new(0.002, 0.30, 0.36), Vec3::new(0.31, 1.01, 0.035)],
    [Vec3::new(0.060, 0.044, 0.83), Vec3::new(1.04, 0.29, 0.007)],
];

pub(super) fn palette(sections: &[Section], at: f64) -> [Vec3; 2] {
    // Start drawing the eye up just before the change. The centre
    // of the dissolve falls on the measured attack.
    let i = sections.partition_point(|s| s.at < at - 1.32).max(1);
    let Some(previous) = sections.get(i - 1) else {
        return POLAR[0];
    };
    let from = POLAR[previous.palette];
    let Some(next) = sections.get(i) else {
        return from;
    };
    let t = (0.5 + (at - next.at) as f32 / 2.64).clamp(0., 1.);
    let s = t * t * (3. - 2. * t);
    std::array::from_fn(|k| from[k].lerp(POLAR[next.palette][k], s))
}

pub(super) fn read(
    levels: &[[f32; 3]],
    rise: &[f32],
    floor: f32,
    beats: &[f64],
    accents: &[Accent],
) -> Vec<Section> {
    let end = levels.len();
    if end == 0 {
        return Vec::new();
    }
    let mut integral = Vec::with_capacity(end + 1);
    let mut sum = DVec4::ZERO;
    integral.push(sum);
    for (bands, &attack) in levels.iter().zip(rise) {
        let v = (Vec3::from_array(*bands) - floor).max(Vec3::ZERO);
        sum += v.extend(attack.min(2.)).as_dvec4();
        integral.push(sum);
    }
    // Keep balance, mean level and attack density independent. An
    // equally loud switch from bass to high strings must still register.
    let tone = |lo: usize, hi: usize| {
        let mean = ((integral[hi] - integral[lo]) / (hi - lo).max(1) as f64).as_vec4();
        let level = mean.xyz().element_sum();
        let color = mean.xyz() / (level + floor);
        Vec4::new(
            color.x,
            1.6 * color.z,
            (level / floor).ln_1p() * 0.24,
            mean.w.sqrt() * 0.61,
        )
    };
    let mut choices = beats
        .iter()
        .copied()
        .chain(accents.iter().map(|a| a.at))
        .map(|t| {
            let i = (t * HZ as f64).round() as usize;
            let at = beats.partition_point(|&b| b < t);
            let step = match (
                at.checked_sub(4).and_then(|j| beats.get(j)),
                beats.get(at + 4),
            ) {
                (Some(a), Some(b)) => ((b - a) * HZ as f64).round() as usize,
                _ => 4 * HZ,
            }
            .clamp(3 * HZ, 5 * HZ);
            let delta = |w: usize| tone(i, (i + w).min(end)) - tone(i.saturating_sub(w), i);
            let short = delta(step / 2);
            let long = delta(step);
            // Opposing changes at these scales usually mean a fill.
            let change = (0.42 * short + 0.58 * long).length();
            (i, change)
        })
        .filter(|&(i, c)| i >= 3 * HZ && i + 3 * HZ <= end && c > 0.105)
        .collect::<Vec<_>>();
    choices.sort_unstable_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    let mut cuts = vec![0];
    for (i, _) in choices {
        if !cuts[1..].iter().any(|&at| i.abs_diff(at) < 6 * HZ) {
            cuts.push(i);
        }
    }
    cuts.sort_unstable();
    cuts.push(end);

    // Match against earlier passages with a different predecessor.
    // A drum fill cannot reassign the colour of an entire earlier verse.
    let mut themes: Vec<(Vec4, usize)> = Vec::new();
    let mut previous = usize::MAX;
    let mut fresh = 0;
    let mut sections = Vec::new();
    for window in cuts.windows(2) {
        let start = window[0];
        let signature = tone(start, window[1]);
        let similar = themes
            .iter()
            .filter(|(_, swatch)| *swatch != previous)
            .map(|(old, swatch)| (old.distance(signature), *swatch))
            .filter(|(d, _)| *d < 0.105)
            .min_by(|a, b| a.0.total_cmp(&b.0));
        let palette = if let Some((_, p)) = similar {
            p
        } else {
            if fresh == previous {
                fresh = (fresh + 1) % POLAR.len();
            }
            let p = fresh;
            fresh = (fresh + 1) % POLAR.len();
            themes.push((signature, p));
            p
        };
        sections.push(Section {
            at: start as f64 / HZ as f64,
            palette,
        });
        previous = palette;
    }
    sections
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reprise_recalls_its_palette_and_a_crossfade_starts_before_the_change() {
        let a = [0.32, 0.12, 0.04];
        let b = [0.03, 0.08, 0.37];
        let mut bands = vec![a; 24 * HZ];
        bands[8 * HZ..16 * HZ].fill(b);
        let beats = (0..48).map(|i| i as f64 * 0.5).collect::<Vec<_>>();
        let rise = vec![0.; bands.len()];
        let form = read(&bands, &rise, 0.0003, &beats, &[]);
        assert_eq!(form.len(), 3);
        assert_eq!(form[1].at, 8.);
        assert_eq!(form[2].at, 16.);
        let start = palette(&form, 2.);
        let middle = palette(&form, 12.);
        // A verse and chorus may be the only two distinct passages.
        assert!(start[1].y > start[1].x);
        assert!(middle[1].x > middle[1].y && middle[1].x > middle[1].z);
        assert_eq!(start, palette(&form, 21.));
        assert_ne!(start, palette(&form, 7.4));
        let mut old = start;
        for n in 2 * 60..24 * 60 {
            let view = palette(&form, n as f64 / 60.);
            assert!(view[1].distance(old[1]) < 0.014);
            old = view;
        }
        bands.fill(a);
        let steady = read(&bands, &rise, 0.0003, &beats, &[]);
        assert_eq!(steady.len(), 1);
        assert_eq!(palette(&steady, 0.), palette(&steady, 23.999));
        assert_eq!(palette(&[], 0.), POLAR[0]);
    }
}
