//! Compose the entire selected run between the run list and the right edge.
//! The profile used for framing is also the line drawn by the menu.
use super::{Camera, View};
use firn_sim::terrain::Terrain;
use firn_world::World;
use glam::{DVec2, DVec3};
use std::sync::Arc;

const FOV: f64 = 54.;

#[derive(Clone)]
pub(super) struct Overview {
    aspect: f64,
    list_end: f64,
    routes: Arc<[Vec<DVec3>]>,
    shot: Option<(DVec3, DVec3)>,
}

impl Default for Overview {
    fn default() -> Self {
        Self {
            aspect: 16. / 9.,
            list_end: 0.36,
            routes: Arc::default(),
            shot: None,
        }
    }
}

fn routes(world: &World) -> Arc<[Vec<DVec3>]> {
    world
        .drop_points()
        .iter()
        .enumerate()
        .map(|(i, drop)| {
            let mut points = vec![drop.position + DVec3::Y * 0.65];
            let mut end = None;
            let mut line = world.mountain().route(i).peekable();
            while let Some((x, z)) = line.next() {
                let last = line.peek().is_none();
                if !last
                    && end.is_some_and(|p: DVec2| p.distance_squared(DVec2::new(x, z)) < 14. * 14.)
                {
                    continue;
                }
                end = Some(DVec2::new(x, z));
                points.push(DVec3::new(x, world.height(x, z) + 0.65, z));
            }
            points
        })
        .collect()
}

impl Overview {
    fn frame(&self, line: &[DVec3], face: DVec3, orbit: DVec2) -> (DVec3, DVec3) {
        let first = line[0];
        let last = line[line.len() - 1];
        let fall = (last - first)
            .with_y(0.)
            .normalize_or(face.with_y(0.).normalize_or(DVec3::Z));
        let centre = (first + last) * 0.5;
        // Look diagonally up the run, keeping switchbacks and park lanes in view.
        let yaw = 0.91 + 0.58 * orbit.x;
        let pitch = 0.68 + 0.22 * orbit.y;
        let from = fall * yaw.cos() + DVec3::Y.cross(fall) * yaw.sin();
        let forward = -from * pitch.cos() - DVec3::Y * pitch.sin();
        let right = forward.cross(DVec3::Y).normalize();
        let up = right.cross(forward);

        // At depth z a point must lie between the two screen rays times z.
        // Each point gives an interval for the camera offset. Moving back
        // widens them all, until even the tightest two intervals overlap.
        let top = (FOV.to_radians() * 0.5).tan();
        let left = (self.list_end + 0.068).min(0.64);
        let low = DVec2::new((2. * left - 1.) * self.aspect, -0.64) * top;
        let high = DVec2::new(0.876 * self.aspect, 0.69) * top;
        let mut lower = DVec2::splat(f64::NEG_INFINITY);
        let mut upper = DVec2::splat(f64::INFINITY);
        let mut range = 260_f64;
        for &p in line {
            let d = p - centre;
            let z = d.dot(forward);
            let across = DVec2::new(d.dot(right), d.dot(up));
            lower = lower.max(across - high * z);
            upper = upper.min(across - low * z);
            range = range.max(90. - z);
        }
        let distance = range.max(((lower - upper) / (high - low)).max_element());
        let pan = 0.5 * ((lower + upper) - (low + high) * distance);
        let target = centre + right * pan.x + up * pan.y;
        (target - forward * distance, target)
    }
}

impl Camera {
    pub fn leave_overview(&mut self) {
        self.overview.routes = Arc::default();
        self.overview.shot = None;
    }

    pub fn overview_layout(&mut self, aspect: f32, list_end: f32) {
        self.overview.aspect = f64::from(aspect.max(0.1));
        self.overview.list_end = f64::from(list_end.clamp(0., 0.6));
    }

    pub fn overview_route(&self, drop: usize) -> &[DVec3] {
        self.overview.routes.get(drop).map_or(&[], Vec::as_slice)
    }

    pub fn overview_view(
        &mut self,
        world: &World,
        drop_index: usize,
        orbit: DVec2,
        dt: f64,
    ) -> View {
        let o = &mut self.overview;
        if o.routes.is_empty() {
            o.routes = routes(world);
        }
        let i = drop_index.min(o.routes.len().saturating_sub(1));
        let (mut eye, mut target) = if let Some(route) = o.routes.get(i) {
            o.frame(route, world.drop_points()[i].facing, orbit)
        } else {
            let mid = world.size() * 0.5;
            let at = DVec3::new(mid, world.height(mid, mid), mid);
            (at + DVec3::new(0., 240., 0.3 * world.size()), at)
        };
        if let Some((from, at)) = o.shot
            && !self.reduced_motion
        {
            let alpha = 1. - (-dt.clamp(0., 0.05) * 4.5).exp();
            eye = from.lerp(eye, alpha);
            target = at.lerp(target, alpha);
        }
        eye.y = eye.y.max(world.height(eye.x, eye.z) + 32.);
        o.shot = Some((eye, target));
        View {
            eye,
            direction: (target - eye).normalize_or(-DVec3::Z),
            fov: FOV,
            ..View::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preview_includes_the_finish_and_keeps_the_run_clear_of_the_list() {
        let world = World::build(firn_world::mountain("alderhorn").unwrap()).unwrap();
        let mut camera = Camera {
            reduced_motion: true,
            ..Camera::default()
        };
        for (aspect, list_end) in [(16. / 9., 0.37), (4. / 3., 0.48), (21. / 9., 0.28)] {
            camera.overview_layout(aspect, list_end);
            for (i, drop) in world.drop_points().iter().enumerate() {
                let (x, z) = world.mountain().route(i).last().unwrap();
                for orbit in [DVec2::ZERO, -DVec2::X, DVec2::X, DVec2::Y, -DVec2::Y] {
                    let view = camera.overview_view(&world, i, orbit, 0.);
                    let line = camera.overview_route(i);
                    let end = line.last().unwrap();
                    assert_eq!((end.x, end.z), (x, z));
                    for &p in line {
                        let (u, v) = view.project_uv(p, aspect).unwrap();
                        assert!(
                            (list_end + 0.05..=0.96).contains(&u) && (0.12..=0.85).contains(&v),
                            "{} {aspect} {orbit} at {p}: {u},{v}",
                            drop.name
                        );
                    }
                }
            }
        }
    }
}
