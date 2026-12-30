//! Two time scales for the light. Local details can answer an attack
//! immediately. A change of colour across the mountain needs a sustained
//! change in level, and can begin before it because the entire track is here.
use super::chart::HZ;
use glam::{Vec2, Vec3, Vec4};

#[derive(Clone, Copy, Default, Debug)]
pub(super) struct Energy {
    pub level: f32,
    pub pulse: f32,
    pub section: f32,
    pub bright: f32,
    /// Linear fade across long rests, independent of the accent detector.
    pub presence: f32,
    /// Smoothed local push and its accumulated angle through the track.
    pub gust: f32,
    pub phase: f32,
    /// Local bass, middle and high frequencies. Four bands each.
    pub spectrum: [Vec4; 3],
}

impl Energy {
    pub fn read(levels: &[[f32; 3]], rise: &[f32], floor: f32) -> Vec<Self> {
        let power = levels
            .iter()
            .map(|&[bass, mid, high]| {
                let bands = (Vec3::new(bass, mid, high) - Vec3::splat(floor)).max(Vec3::ZERO);
                let total = bands.element_sum();
                Vec2::new(total, bands.z + bands.y * 0.32)
            })
            .collect::<Vec<_>>();
        // Overlapping moving averages form a triangular window. Keeping
        // the mean centred gives about 1.5 s of foreshadowing on a lift.
        let wide = blur(&blur(&power, 3 * HZ / 4), 3 * HZ / 4);
        let mut distribution = wide
            .iter()
            .map(|v| v.x)
            .filter(|&x| x > 0.)
            .collect::<Vec<_>>();
        if distribution.is_empty() {
            return vec![Self::default(); levels.len()];
        }
        distribution.sort_unstable_by(f32::total_cmp);
        let high = distribution[distribution.len() * 95 / 100].max(1e-7);
        let low = (distribution[distribution.len() / 10] * 0.8).min(high * 0.65);
        let mut now = Self::default();
        let mut out = Vec::with_capacity(levels.len());
        let mut envelope = 0_f32;
        let mut peak = 0_f32;
        let mut reference = 2.2_f32;
        for ((v, window), &onset) in power.iter().zip(wide).zip(rise) {
            // Limit how quickly *all* of the wide field can change. Even
            // a row of impulses cannot blink the valley on and off.
            let a = ((window.x - low) / (high - low)).clamp(0., 1.);
            let target = a * a * (3. - 2. * a);
            now.section += (target - now.section).clamp(-0.009, 0.012);
            let bright = window.y / window.x.max(1e-7);
            now.bright += (bright - now.bright).clamp(-0.013, 0.013);
            // No thresholded on/off switch. Brief transient details decay
            // into one another. Only nearby ribbons use the short envelope.
            // A dense mix can get louder while its individual attacks
            // get smaller. Follow recent contrast over a few seconds.
            // The floor keeps background noise from lighting every pulse.
            reference = (reference * 0.995).max(onset).clamp(0.74, 2.2);
            peak = (peak * 0.925).max((onset / reference).min(1.));
            envelope = (envelope * 0.962).max((v.x / high).sqrt().min(1.));
            now.pulse += (peak - now.pulse) * if now.pulse < peak { 0.35 } else { 0.07 };
            now.level += (envelope - now.level) * if now.level < envelope { 0.21 } else { 0.025 };
            out.push(now);
        }
        // Hold through short gaps. Over a longer rest, return to daylight
        // and start rebuilding the view ahead of the next sound.
        let mut nearest = usize::MAX;
        for (v, e) in power.iter().zip(&mut out) {
            nearest = if v.x > 0. {
                0
            } else {
                nearest.saturating_add(1)
            };
            e.presence = presence(nearest);
        }
        nearest = usize::MAX;
        for (v, e) in power.iter().zip(&mut out).rev() {
            nearest = if v.x > 0. {
                0
            } else {
                nearest.saturating_add(1)
            };
            e.presence = e.presence.max(presence(nearest));
        }
        out
    }

    pub fn between(a: Self, b: Self, t: f32) -> Self {
        let mix = |x: f32, y: f32| x + (y - x) * t;
        Self {
            level: mix(a.level, b.level),
            pulse: mix(a.pulse, b.pulse),
            section: mix(a.section, b.section),
            bright: mix(a.bright, b.bright),
            presence: mix(a.presence, b.presence),
            gust: mix(a.gust, b.gust),
            phase: mix(a.phase, b.phase),
            spectrum: std::array::from_fn(|i| a.spectrum[i].lerp(b.spectrum[i], t)),
        }
    }
}

fn presence(distance: usize) -> f32 {
    ((2.4 - distance as f32 / HZ as f32) / 1.5).clamp(0., 1.)
}

fn blur(input: &[Vec2], radius: usize) -> Vec<Vec2> {
    let mut sum = glam::DVec2::ZERO;
    let mut backlog = Vec::with_capacity(input.len() + 1);
    backlog.push(sum);
    for &v in input {
        sum += v.as_dvec2();
        backlog.push(sum);
    }
    (0..input.len())
        .map(|i| {
            let lo = i.saturating_sub(radius);
            let hi = (i + radius + 1).min(input.len());
            ((backlog[hi] - backlog[lo]) / (2 * radius + 1) as f64).as_vec2()
        })
        .collect()
}

#[test]
fn short_accents_and_the_valley_move_at_separate_speeds() {
    let mut bands = vec![[0.; 3]; 1600];
    let mut attacks = vec![0.; bands.len()];
    for i in (100..1100).step_by(100) {
        bands[i] = if i < 550 {
            [0.05, 0., 0.]
        } else {
            [0.04, 0., 0.45]
        };
        attacks[i] = 2.;
    }
    let e = Energy::read(&bands, &attacks, 0.0003);
    assert!(e[405].pulse > 0.6 && e[495].pulse < 0.01);
    assert!(e[405].section < 0.22);
    assert!(e[585].section > e[445].section + 0.05, "anticipation");
    assert!(e[805].section > 0.85 && e[890].section > 0.8);
    assert!(e[805].bright > 0.6 && e[405].bright < 0.2);
    assert!(e[1599].section < 0.001 && e[1599].level < 0.001);
    for pair in e.windows(2) {
        assert!((pair[0].section - pair[1].section).abs() < 0.01201);
        assert!((pair[0].bright - pair[1].bright).abs() < 0.01301);
    }
}

#[test]
fn local_transients_stay_distinct_in_a_sustained_section() {
    let bands = vec![[0.3, 0.24, 0.18]; 1000];
    let mut rise = vec![0.; bands.len()];
    for i in (0..800).step_by(50) {
        rise[i] = if i < 200 { 2.0 } else { 0.66 };
    }
    let energy = Energy::read(&bands, &rise, 0.001);
    assert!(energy[605].pulse > 0.55);
    assert!(energy[645].pulse < 0.2);
    assert!(energy[605].section > 0.99 && energy[645].section > 0.99);
    assert!(energy[950].pulse < 0.001);
}
