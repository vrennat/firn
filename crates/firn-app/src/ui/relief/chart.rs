//! Perspective map of the place chooser's terrain. The contour texture,
//! route ink and pointer all use the same triangles.
use super::*;
use egui::{Painter, TextureId, Vec2, vec2};
use std::sync::Arc;

pub struct Projection<'a> {
    model: &'a Relief,
    view: View,
    pub px: f32,
}

#[derive(Clone)]
struct Surface {
    view: View,
    mesh: Arc<Mesh>,
}

impl Relief {
    // Match the diagonal between the east and south posts in surface().
    fn level(&self, q: DVec2) -> f64 {
        let g = &self.ground;
        let cell = q.clamp(DVec2::ZERO, self.size()) / g.step;
        let i = (cell.x as usize).min(g.across - 2);
        let j = (cell.y as usize).min(g.rows() - 2);
        let f = cell - dvec2(i as f64, j as f64);
        let k = j * g.across + i;
        let h = |n| f64::from(g.heights[n]);
        let (a, b, c, d) = (h(k), h(k + 1), h(k + g.across), h(k + g.across + 1));
        if f.x + f.y <= 1. {
            a + (b - a) * f.x + (c - a) * f.y
        } else {
            d + (c - d) * (1. - f.x) + (b - d) * (1. - f.y)
        }
    }

    fn surface_point(&self, p: DVec2) -> DVec3 {
        dvec3(p.x, self.level(p), p.y)
    }
}

impl<'a> Projection<'a> {
    pub fn fit(room: Rect, model: &'a Relief, focus: DVec2, zoom: f64, turn: f64) -> Self {
        // Ink covers both faces, but a tap lands on the nearest ridge. Estimate
        // the climb over the divide from the north rim to an interior peak.
        let g = &model.ground;
        let rim = g.heights[..g.across]
            .iter()
            .copied()
            .fold(f32::MIN, f32::max);
        let climb = (model.high - f64::from(rim)).atan2(model.camera_span() / 3.);
        let overview = (48. + climb.to_degrees()).min(71.);
        // Turn halfway toward the overhead marking view when looking across
        // or up the back side. Zoom closes the remaining gap continuously.
        let front = DVec2::from_angle(turn).rotate(DVec2::Y);
        let facing = 0.5 + 0.5 * front.y.max(0.).powi(2);
        let wide = 1. - zoom.log2() / 24_f64.log2();
        let pitch = (84. - (84. - overview) * facing * wide).to_radians();
        let mut view = model.camera(front, dvec2(pitch.sin(), pitch.cos()));
        let mut bounds = Rect::NOTHING;
        let size = model.size();
        let foot = model.foot();
        for x in [0., size.x] {
            for z in [0., size.y] {
                bounds.extend_with(view.at(dvec3(x, foot, z)));
            }
        }
        // Include interior summits as well as all four edges.
        let stride = (g.across.min(g.rows()) / 48).max(1);
        for j in (0..g.rows()).step_by(stride).chain([g.rows() - 1]) {
            for i in (0..g.across).step_by(stride).chain([g.across - 1]) {
                bounds.extend_with(view.at(model.raw_post(j * g.across + i)));
            }
        }
        let scale = (room.width() / bounds.width()).min(room.height() / bounds.height())
            * 0.968
            * zoom as f32;
        view.scale = scale.into();
        let offset = |start: f32, end: f32, want: f32, space: f32| {
            let lo = space * 0.5 - end * scale;
            let hi = -space * 0.5 - start * scale;
            if lo < hi {
                (-want).clamp(lo, hi)
            } else {
                (lo + hi) * 0.5
            }
        };
        let p = view.at(model.surface_point(focus));
        view.middle = room.center()
            + vec2(
                offset(bounds.left(), bounds.right(), p.x, room.width()),
                offset(bounds.top(), bounds.bottom(), p.y, room.height()),
            );
        // The scale bar measures horizontal distance at the focus.
        let here = model.surface_point(focus);
        let r = view.right();
        let px = view.at(here).distance(view.at(here + dvec3(r.x, 0., r.y)));
        Self { model, view, px }
    }

    pub fn at(&self, p: DVec2) -> Pos2 {
        self.view.at(self.model.surface_point(p))
    }

    pub fn direction(&self, along: DVec2) -> Vec2 {
        vec2(
            self.view.right().dot(along) as f32,
            (self.view.front.dot(along) * self.view.down.x) as f32,
        )
    }

    /// Intersect a ray with the height field from the viewer's side.
    /// A ridge in front of a valley wins. Extend the boundary height
    /// outside the model for dragging, but never accept a click there.
    pub fn point(&self, p: Pos2) -> DVec2 {
        let view = &self.view;
        let d = (p - view.middle) / view.scale as f32;
        let on_plane = view.right() * f64::from(d.x) + view.front * (f64::from(d.y) * view.down.x);
        let point = view.centre + dvec3(on_plane.x, -f64::from(d.y) * view.down.y, on_plane.y);
        let v = point - view.eye;
        let eye = dvec2(view.eye.x, view.eye.z);
        let slope = dvec2(v.x, v.z) / v.y.min(-1.);
        let at = |y| eye + slope * (y - view.eye.y);
        let mut top = self.model.high + 0.01;
        let bottom = self.model.low - 0.01;
        let steps = (((top - bottom) * slope.length() * 2.0 / self.model.ground.step).ceil()
            as usize)
            .clamp(1, 1024);
        let step = (top - bottom) / steps as f64;
        for _ in 0..steps {
            let mut low = top - step;
            if low <= self.model.level(at(low)) {
                for _ in 0..20 {
                    let mid = (top + low) * 0.5;
                    if mid > self.model.level(at(mid)) {
                        top = mid
                    } else {
                        low = mid
                    }
                }
                return at(0.5 * (top + low));
            }
            top = low;
        }
        at(bottom)
    }

    pub fn paint(&self, p: &Painter, texture: TextureId) {
        let key = egui::Id::unique("relief_surface");
        let cached = p.ctx().data(|d| d.get_temp::<Surface>(key));
        let mesh = match cached {
            Some(old) if old.view == self.view && old.mesh.texture_id == texture => old.mesh,
            _ => {
                let mesh = Arc::new(self.model.surface(&self.view, 1, Some(texture)));
                p.ctx().data_mut(|d| {
                    d.insert_temp(
                        key,
                        Surface {
                            view: self.view,
                            mesh: mesh.clone(),
                        },
                    )
                });
                mesh
            }
        };
        self.model.paint_table_shadow(p, &self.view);
        p.add(Shape::Mesh(mesh));
        self.model.paint_sides(p, &self.view, 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::places::places;

    #[test]
    fn a_route_point_can_be_picked_on_a_rotated_or_zoomed_hill() {
        let room = Rect::from_min_size(pos2(279., 22.), vec2(456., 448.));
        let mut samples = 0;
        let mut worst = 0_f64;
        for name in ["alderhorn", "kiln", "sidetrack", crate::settings::TEST_HILL] {
            let place = places().iter().find(|p| p.id == name).unwrap();
            let hill = place.relief.as_ref().unwrap();
            for (_, line) in &place.lines {
                for &p in line.iter().step_by((line.len() / 8).max(1)) {
                    for (zoom, turn) in [
                        (1., 0.),
                        (1., 0.52),
                        (1., -std::f64::consts::FRAC_PI_2),
                        (1., std::f64::consts::FRAC_PI_2),
                        (1., std::f64::consts::PI),
                        (5., -0.42),
                        (24., 2.8),
                    ] {
                        let view = Projection::fit(room, hill, p, zoom, turn);
                        let at = view.at(p);
                        assert!(room.contains(at), "{name} {zoom}x at {p}: {at:?}");
                        let got = view.point(at);
                        let miss = p.distance(got);
                        assert!(
                            miss < 0.05,
                            "{name} {zoom}x {turn} lost {p} to {got} by {miss} m"
                        );
                        worst = worst.max(miss);
                        samples += 1;
                    }
                }
            }
        }
        println!("{samples} samples, largest pick error {worst:.5} m");
    }

    #[test]
    fn a_visible_ridge_hides_a_mark_behind_it() {
        let size = 17;
        let ground = firn_world::Miniature {
            across: size,
            step: 1.,
            heights: (0..size * size)
                .map(|k| if k / size == 10 { 7. } else { 0. })
                .collect(),
            cover: vec![Default::default(); size * size],
        };
        let model = Relief::new(ground, DVec2::Y);
        let view = Projection::fit(
            Rect::from_min_size(Pos2::ZERO, vec2(800., 600.)),
            &model,
            dvec2(8., 8.),
            1.,
            0.,
        );
        let behind = dvec2(8., 7.);
        let hit = view.point(view.at(behind));
        assert!(hit.y > 10. && model.level(hit) > 1., "{hit}");
        assert!(view.at(hit).distance(view.at(behind)) < 0.01);
        let outside = view.point(pos2(1., 1.));
        assert_ne!(outside.clamp(DVec2::ZERO, model.size()), outside);
    }
}
