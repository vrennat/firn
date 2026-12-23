//! Analytic two-bone inverse kinematics with pole vector, soft extension
//! limiting (no knee/elbow pop), and reach clamping.

use glam::{DQuat, DVec3};

use super::skeleton::limb_frame;

/// Output of [`solve_two_bone`].
#[derive(Clone, Copy, Debug)]
pub struct TwoBoneSolution {
    /// World position of the mid joint (knee or elbow).
    pub mid: DVec3,
    /// Effective world position of the end joint (ankle or wrist), after soft
    /// limiting and reach clamping.
    pub end: DVec3,
    /// Orientation of the upper bone (local `-Y` toward `mid`, local `+Z`
    /// toward `forward_dir`).
    pub upper_q: DQuat,
    /// Orientation of the lower bone (local `-Y` toward `end`, local `+Z`
    /// toward `forward_dir`).
    pub lower_q: DQuat,
    /// Flexion angle at the mid joint in radians (`0` = straight, `PI` = folded).
    pub bend_angle: f64,
    /// True if the requested target exceeded `soft_ratio * (l1 + l2)`.
    pub clamped: bool,
}

/// Softly compresses `dist` above `soft_start = soft_ratio * max_reach` using
/// a C2-continuous `tanh` knee so limb angular velocity never spikes at full
/// extension.
#[inline]
pub fn soft_reach_distance(
    dist: f64,
    min_reach: f64,
    max_reach: f64,
    soft_ratio: f64,
) -> (f64, bool) {
    let min_r = min_reach.max(1e-4);
    let max_r = max_reach.max(min_r + 1e-4);
    let ratio = soft_ratio.clamp(0.5, 1.0);
    let soft_start = (ratio * max_r).max(min_r);

    if dist < min_r {
        return (min_r, true);
    }
    if dist <= soft_start || ratio >= 0.9999 {
        let d = dist.min(max_r);
        return (d, dist > max_r);
    }
    let margin = (max_r - soft_start).max(1e-6);
    let excess = dist - soft_start;
    let d = soft_start + margin * (excess / margin).tanh();
    (d.clamp(min_r, max_r), true)
}

/// Analytic two-bone IK solver.
///
/// - `root`: hip or shoulder position.
/// - `target`: desired ankle or wrist position.
/// - `pole_dir`: preferred direction from the root-target chord toward the
///   mid joint (forward for knees, backward/outward for elbows).
/// - `l1`, `l2`: upper and lower bone lengths (must be positive).
/// - `soft_ratio`: fraction of max reach where soft extension starts (e.g. `0.94`).
///   Pass `1.0` when exact hard clamping up to `max_reach` is desired (e.g.
///   when the pelvis was already dropped softly).
/// - `pole_is_forward`: `true` for legs (local `+Z` faces knee pole),
///   `false` for arms (local `-Z` faces elbow pole, so `+Z` faces forward).
pub fn solve_two_bone(
    root: DVec3,
    target: DVec3,
    pole_dir: DVec3,
    l1: f64,
    l2: f64,
    soft_ratio: f64,
    pole_is_forward: bool,
) -> TwoBoneSolution {
    let l1 = l1.max(1e-4);
    let l2 = l2.max(1e-4);

    let to_target = target - root;
    let raw_dist = to_target.length();
    let dir = if raw_dist > 1e-9 && raw_dist.is_finite() {
        to_target / raw_dist
    } else {
        // Degenerate coincident target: point straight down.
        DVec3::NEG_Y
    };

    let min_reach = (l1 - l2).abs() + 1e-3;
    // Keep a tiny clearance below l1 + l2 so acos stays away from its singularity.
    let max_reach = (l1 + l2) * 0.9992;
    let (d, clamped) = soft_reach_distance(raw_dist, min_reach, max_reach, soft_ratio);

    let end = root + dir * d;

    // Law of cosines for angle at root and interior angle at mid joint.
    let cos_root = ((l1 * l1 + d * d - l2 * l2) / (2.0 * l1 * d)).clamp(-1.0, 1.0);
    let sin_root = (1.0 - cos_root * cos_root).max(0.0).sqrt();

    let cos_mid_int = ((l1 * l1 + l2 * l2 - d * d) / (2.0 * l1 * l2)).clamp(-1.0, 1.0);
    let bend_angle = core::f64::consts::PI - cos_mid_int.acos();

    // Project pole_dir perpendicular to the root -> target chord.
    let safe_pole = if pole_dir.is_finite() && pole_dir.length_squared() > 1e-12 {
        pole_dir.normalize()
    } else {
        DVec3::Z
    };
    let mut perp = safe_pole - dir * safe_pole.dot(dir);
    if perp.length_squared() < 1e-10 {
        // Pole is parallel to root->target: choose a deterministic orthogonal fallback.
        let fallback = if dir.z.abs() < 0.9 {
            DVec3::Z
        } else {
            DVec3::X
        };
        perp = fallback - dir * fallback.dot(dir);
    }
    let bend_axis = perp.normalize();

    let mid = root + dir * (l1 * cos_root) + bend_axis * (l1 * sin_root);

    let forward_hint = if pole_is_forward {
        bend_axis
    } else {
        -bend_axis
    };
    let upper_q = limb_frame(mid - root, forward_hint);
    let lower_q = limb_frame(end - mid, forward_hint);

    TwoBoneSolution {
        mid,
        end,
        upper_q,
        lower_q,
        bend_angle,
        clamped,
    }
}

/// Computes the minimum pelvis drop distance along `drop_dir` (unit vector,
/// roughly downward) so that both hip sockets satisfy `|hip_i - boot_i| <= r_allow_i`,
/// using the C2 soft-extension curve to avoid knee pop near full extension.
///
/// Returns `(pelvis_offset, max_required_pull)`.
pub fn pelvis_soft_drop(
    pelvis_p: DVec3,
    pelvis_q: DQuat,
    hip_local: [DVec3; 2],
    boots: [DVec3; 2],
    max_leg_len: f64,
    soft_ratio: f64,
) -> DVec3 {
    let drop_dir = -(pelvis_q * DVec3::Y).normalize_or_zero();
    let drop_dir = if drop_dir.length_squared() < 1e-9 {
        DVec3::NEG_Y
    } else {
        drop_dir
    };

    let min_r = 0.05;
    let max_r = max_leg_len * 0.992;

    let mut drop = 0.0f64;
    let mut allowed = [max_r; 2];
    for i in 0..2 {
        let hip = pelvis_p + pelvis_q * hip_local[i];
        let v = hip - boots[i];
        let dist = v.length();
        let (r_allow, clamped) = soft_reach_distance(dist, min_r, max_r, soft_ratio);
        allowed[i] = r_allow;
        if clamped && dist > r_allow {
            // Solve |v + t * drop_dir|^2 = r_allow^2 for smallest t >= 0.
            // Note: moving pelvis by +t * drop_dir changes (hip - boot) to v + t * drop_dir.
            let b = v.dot(drop_dir); // negative when hip is above boot
            let c = v.length_squared() - r_allow * r_allow;
            let disc = b * b - c;
            let t = if disc >= 0.0 {
                (-b - disc.sqrt()).max(0.0)
            } else {
                // Closest approach along drop_dir.
                (-b).max(0.0)
            };
            drop = drop.max(t);
        }
    }

    let mut offset = drop_dir * drop;

    // If a boot is still out of reach laterally after vertical drop (extreme split),
    // pull the pelvis the minimum distance toward the out-of-reach boot(s).
    for _ in 0..3 {
        let mut worst_excess = 0.0;
        let mut pull = DVec3::ZERO;
        for i in 0..2 {
            let hip = pelvis_p + offset + pelvis_q * hip_local[i];
            let v = hip - boots[i];
            let dist = v.length();
            let r_max = allowed[i].min(max_r);
            if dist > r_max + 1e-6 {
                let excess = dist - r_max;
                if excess > worst_excess {
                    worst_excess = excess;
                }
                pull -= (v / dist) * excess;
            }
        }
        if worst_excess <= 1e-6 {
            break;
        }
        offset += pull;
    }

    offset
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ik_exact_reach_inside_workspace() {
        let root = DVec3::new(0.1, 1.0, 0.0);
        let target = DVec3::new(0.14, 0.28, 0.05);
        let l1 = 0.45;
        let l2 = 0.45;
        let sol = solve_two_bone(root, target, DVec3::Z, l1, l2, 0.94, true);

        assert!(!sol.clamped);
        assert!((sol.end - target).length() < 1e-12);
        assert!(((sol.mid - root).length() - l1).abs() < 1e-12);
        assert!(((sol.end - sol.mid).length() - l2).abs() < 1e-12);
        // Bone local -Y aligns with segment direction.
        let upper_dir = sol.upper_q * DVec3::NEG_Y;
        let lower_dir = sol.lower_q * DVec3::NEG_Y;
        assert!((upper_dir - (sol.mid - root).normalize()).length() < 1e-12);
        assert!((lower_dir - (sol.end - sol.mid).normalize()).length() < 1e-12);
    }

    #[test]
    fn ik_pole_direction_steers_mid_joint() {
        let root = DVec3::new(0.0, 1.0, 0.0);
        let target = DVec3::new(0.0, 0.35, 0.0);
        for pole in [
            DVec3::Z,
            DVec3::NEG_Z,
            DVec3::X,
            DVec3::new(0.4, 0.0, 0.9).normalize(),
        ] {
            let sol = solve_two_bone(root, target, pole, 0.45, 0.45, 0.95, true);
            let chord_mid = root.lerp(target, 0.5);
            let offset = (sol.mid - chord_mid).normalize();
            assert!(
                offset.dot(pole) > 0.999,
                "pole {pole:?} gave mid offset {offset:?}"
            );
        }
    }

    #[test]
    fn ik_soft_extension_prevents_pop() {
        let root = DVec3::new(0.0, 1.0, 0.0);
        let l1 = 0.45;
        let l2 = 0.45;
        let max_len = l1 + l2;
        let mut prev_bend: Option<f64> = None;
        let mut max_dbend = 0.0f64;

        // Sweep smoothly past full extension from 0.70 m to 1.20 m.
        for i in 0..500 {
            let dist = 0.70 + f64::from(i) * 0.001;
            let target = root + DVec3::NEG_Y * dist;
            let sol = solve_two_bone(root, target, DVec3::Z, l1, l2, 0.92, true);
            assert!((sol.end - root).length() < max_len);
            assert!(sol.bend_angle > 0.01, "knee fully locked at dist {dist}");
            if let Some(prev) = prev_bend {
                let db = (sol.bend_angle - prev).abs();
                max_dbend = max_dbend.max(db);
            }
            prev_bend = Some(sol.bend_angle);
        }
        // Per 1 mm sweep, bend angle change stays tiny (no pop/singularity).
        assert!(
            max_dbend < 0.02,
            "excessive bend jump near full extension: {max_dbend}"
        );
    }

    #[test]
    fn ik_handles_degenerate_inputs() {
        let root = DVec3::new(1.0, 2.0, 3.0);
        // 1. Target == root.
        let s1 = solve_two_bone(root, root, DVec3::Z, 0.45, 0.45, 0.94, true);
        assert!(s1.mid.is_finite() && s1.end.is_finite() && s1.upper_q.is_finite());

        // 2. Pole parallel to target vector.
        let s2 = solve_two_bone(
            root,
            root + DVec3::NEG_Y * 0.6,
            DVec3::NEG_Y,
            0.45,
            0.45,
            0.94,
            true,
        );
        assert!(s2.mid.is_finite() && s2.lower_q.is_finite());

        // 3. Zero pole vector and huge unreachable target.
        let s3 = solve_two_bone(
            root,
            root + DVec3::new(100.0, -50.0, 20.0),
            DVec3::ZERO,
            0.45,
            0.45,
            0.94,
            false,
        );
        assert!(s3.mid.is_finite() && s3.end.is_finite() && s3.clamped);
        assert!((s3.end - root).length() < 0.90);
    }
}
