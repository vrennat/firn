//! Finish a stop on a runout or set the edges across a slope.
use super::Skier;
use crate::math::{G, fabs, fmax, lerp, smoothstep};
use glam::DVec3;

impl Skier {
    pub(super) fn hold_stop(&mut self, (start, before): (DVec3, DVec3), dt: f64) {
        let n = self.control.sense.normal;
        // Full purchase through 8 degrees, fading out by 12.
        let gentle = smoothstep(0.978148, 0.990268, n.y);
        let loaded = self.skis.iter().filter(|ski| ski.report.load > 20.).count();
        if n.y <= 0.
            || self.grind.touching()
            || self.ride.on()
            || self.tricks.pivoting()
            || loaded == 0
        {
            return;
        }
        // Keep compression and stance changes. Remove only travel along
        // the slope, equally from every mass, without reversing direction.
        let travel = |v: DVec3| v - DVec3::Y * (v.dot(n) / n.y);
        let slide = travel(self.velocity());
        let speed = slide.length();
        let slow = smoothstep(13., 8., speed);
        if slow == 0. || gentle == 0. && speed >= 3.5 {
            return;
        }
        let pull = (-DVec3::Y).reject_from(n);
        let down = pull.normalize_or_zero();
        let [(along_l, (ice_l, left)), (along_r, (ice_r, right))] = [0, 1].map(|i| {
            let ski = self.feet[i]
                .pose
                .forward()
                .reject_from(n)
                .normalize_or_zero();
            let along = ski.dot(down);
            (fabs(along), self.skis[i].hold_downhill(along))
        });
        // On ice require the edges and bases to carry the downhill pull.
        let weight = self.mass() * G;
        let spare = (left + right) / weight - pull.length();
        let purchase = smoothstep(0., 0.04, spare);
        let grip = lerp(1., purchase, 0.5 * (ice_l + ice_r));
        // Set both edges across the hill only near rest. Fade the hold
        // as either ski turns downhill or the edges run out of purchase.
        let across = smoothstep(0.34, 0.10, fmax(along_l, along_r)) * smoothstep(3.5, 2., speed);
        // The downhill ski can carry the skier by itself if it has
        // enough grip. Keep the two-ski rule on a runout.
        let runout = if loaded == 2 {
            gentle * grip * slow
        } else {
            0.
        };
        let set = across * purchase * if loaded == 2 { 1. } else { 1. - gentle };
        let hold = fmax(runout, set);
        if hold == 0. {
            return;
        }
        // Top up only the shortfall in the last part of a stop. Keep
        // enough purchase to hold still once both skis have settled.
        let target = (travel(before).length() - 1.6 * dt).max(0.);
        let limit = fmax(2.75, (1. - gentle) * set * (left + right) / self.mass());
        let take = (speed - target).clamp(0., limit * dt);
        let brake = take / speed.max(1e-8);
        let share = hold * brake.max(smoothstep(0.02, 0.01, speed));
        let drift = travel(self.com() - start);
        let [left, right] = &mut self.feet;
        for body in [&mut self.upper, &mut self.pelvis, left, right] {
            body.pose.p -= drift * share;
            body.velocity -= slide * share;
        }
    }
}
