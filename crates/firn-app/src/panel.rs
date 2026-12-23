//! Native tuning tools. A and B are in-memory snapshots of both files.
use crate::{
    camera,
    render::{Gpu, Renderer, attachment},
    settings,
};
use egui::{Color32, Ui};
use firn_sim::snapshot::Snapshot;
use ron::Value;
use std::collections::VecDeque;
use wgpu::{LoadOp, TextureView};
use winit::window::Window;

fn fields(ui: &mut Ui, name: &str, value: &mut Value) -> bool {
    let mut edited = false;
    match value {
        Value::Map(map) => {
            for (k, v) in map.iter_mut() {
                let key = if let Value::String(s) = k {
                    s.clone()
                } else {
                    format!("{k:?}")
                };
                ui.push_id(&key, |ui| {
                    edited |= fields(ui, &key, v);
                });
            }
        }
        Value::Seq(seq) => {
            ui.horizontal_wrapped(|ui| {
                ui.label(name);
                for item in seq {
                    edited |= fields(ui, "", item);
                }
            });
        }
        Value::Option(Some(x)) => edited = fields(ui, name, x),
        Value::Bool(b) => edited = ui.checkbox(b, name).changed(),
        Value::String(s) => {
            ui.horizontal(|ui| {
                ui.label(name);
                edited = ui.text_edit_singleline(s).changed();
            });
        }
        Value::Number(n) => {
            let mut x = n.into_f64();
            let float = matches!(n, ron::value::Number::F32(_) | ron::value::Number::F64(_));
            ui.horizontal(|ui| {
                if !name.is_empty() {
                    ui.label(name);
                }
                let speed = if float {
                    (x.abs() * 0.01).clamp(0.0001, 0.25)
                } else {
                    1.
                };
                if ui.add(egui::DragValue::new(&mut x).speed(speed)).changed() {
                    *value = if float {
                        Value::from(x)
                    } else if x >= 0. {
                        Value::from(x as u64)
                    } else {
                        Value::from(x as i64)
                    };
                    edited = true;
                }
            });
        }
        other => {
            ui.label(format!("{name} {other:?}"));
        }
    }
    edited
}
fn as_value<T: serde::Serialize>(item: &T) -> Option<Value> {
    ron::from_str(&ron::to_string(item).ok()?).ok()
}
fn editor<T: serde::Serialize + serde::de::DeserializeOwned>(
    ui: &mut Ui,
    name: &str,
    item: &mut T,
) {
    ui.collapsing(name, |ui| {
        if let Some(mut value) = as_value(item)
            && value.clone().into_rust::<T>().is_ok()
        {
            if fields(ui, name, &mut value)
                && let Ok(new) = value.into_rust()
            {
                *item = new;
            }
        } else {
            // Value has no enum representation. Preserve the type's RON syntax.
            let id = ui.make_persistent_id(name);
            let mut raw = ui
                .data_mut(|d| d.get_temp::<String>(id))
                .unwrap_or_else(|| ron::to_string(item).unwrap_or_default());
            if ui.text_edit_multiline(&mut raw).changed() {
                ui.data_mut(|d| d.insert_temp(id, raw.clone()));
            }
            match ron::from_str(&raw) {
                Ok(new) => {
                    if ui.button("Apply").clicked() {
                        *item = new;
                    }
                }
                Err(e) => {
                    ui.label(e.to_string());
                }
            }
        }
    });
}
#[derive(Default)]
struct Tools {
    slots: [Option<(settings::Settings, camera::Settings)>; 2],
    samples: VecDeque<[f32; 3]>,
    gpu: Option<[f32; 5]>,
    debug: bool,
}
impl Tools {
    fn show(
        &mut self,
        ctx: &egui::Context,
        r: &mut Renderer,
        c: &mut camera::Settings,
        dt: f64,
        s: &Snapshot,
    ) {
        egui::Window::new("FIRN    /    TUNING")
            .default_width(330.)
            .vscroll(true)
            .show(ctx, |ui| {
                ui.monospace(format!(
                    "Frame {:5.2} ms    Clip fill {:5.2} ms",
                    dt * 1000.,
                    r.fill_ms
                ));
                if let Some(timer) = &r.timer {
                    if let Some(ms) = timer.sample() {
                        self.gpu = Some([
                            ms[0] + ms[1],
                            ms[2],
                            ms[5],
                            ms[3],
                            ms[6..].iter().sum::<f32>() + ms[4],
                        ]);
                    }
                    if let Some(times) = self.gpu {
                        for (label, v) in ["Sun", "Depth", "Occlusion", "Forward", "Tracks + FX"]
                            .iter()
                            .zip(times)
                        {
                            ui.monospace(format!("{label:14} {v:6.2} ms"));
                        }
                    }
                } else {
                    ui.label("GPU timestamps unavailable");
                }
                let colors = [Color32::LIGHT_BLUE, Color32::GOLD, Color32::LIGHT_GREEN];
                ui.colored_label(colors[0], format!("Speed   {:.1} m/s", s.velocity.length()));
                ui.colored_label(
                    colors[1],
                    format!("Edge    {:+.1}°", s.skis[0].edge_angle.to_degrees()),
                );
                ui.colored_label(colors[2], format!("Load    {:.0} N", s.skis[0].load));
                let (rect, _) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), 74.),
                    egui::Sense::hover(),
                );
                let pen = ui.painter_at(rect);
                pen.rect_filled(rect, 4., Color32::from_rgb(12, 23, 49));
                for k in 0..3 {
                    let points: Vec<_> = self
                        .samples
                        .iter()
                        .enumerate()
                        .map(|(i, a)| {
                            egui::pos2(
                                rect.left() + i as f32 / 179. * rect.width(),
                                rect.bottom() - a[k].clamp(0., 1.) * rect.height(),
                            )
                        })
                        .collect();
                    pen.add(egui::Shape::line(points, egui::Stroke::new(1.5, colors[k])));
                }
                ui.horizontal(|ui| {
                    for (slot, key) in self.slots.iter_mut().zip(["A", "B"]) {
                        if ui.button(format!("Save {key}")).clicked() {
                            *slot = Some((r.cfg, *c));
                        }
                        if ui
                            .add_enabled(slot.is_some(), egui::Button::new(format!("Use {key}")))
                            .clicked()
                            && let Some(pair) = *slot
                        {
                            (r.cfg, *c) = pair;
                        }
                    }
                });
                ui.checkbox(&mut self.debug, "Show ski nodes and load vectors");
                editor(ui, "Rendering", &mut r.cfg);
                editor(ui, "Camera", c);
            });
    }
}
pub struct Panel {
    state: egui_winit::State,
    ctx: egui::Context,
    paint: egui_wgpu::Renderer,
    tools: Tools,
}
impl Panel {
    pub fn new(g: &Gpu, window: &Window, format: wgpu::TextureFormat) -> Self {
        let ctx = egui::Context::default();
        let state = egui_winit::State::new(
            ctx.clone(),
            egui::ViewportId::ROOT,
            window,
            Some(window.scale_factor() as f32),
            None,
            None,
        );
        let paint = egui_wgpu::Renderer::new(&g.device, format, Default::default());
        Self {
            state,
            ctx,
            paint,
            tools: Tools::default(),
        }
    }
    pub fn event(&mut self, window: &Window, event: &winit::event::WindowEvent) -> bool {
        self.state.on_window_event(window, event).consumed
    }
    pub fn draw(
        &mut self,
        g: &Gpu,
        window: &Window,
        target: &TextureView,
        r: &mut Renderer,
        c: &mut camera::Settings,
        s: &Snapshot,
        view: camera::View,
        dt: f64,
    ) {
        if self.tools.samples.len() == 180 {
            self.tools.samples.pop_front();
        }
        self.tools.samples.push_back([
            (s.velocity.length() / 40.) as f32,
            (0.5 + s.skis[0].edge_angle * 0.32) as f32,
            (s.skis[0].load / 1600.) as f32,
        ]);
        let raw = self.state.take_egui_input(window);
        let output = self.ctx.run_pass(raw, |ctx| {
            self.tools.show(ctx, r, c, dt, s);
            if self.tools.debug {
                let bounds = ctx.content_rect();
                let matrix = view.matrix(bounds.aspect_ratio());
                let pixel = |world: glam::DVec3| {
                    let p = matrix * (world - view.eye).as_vec3().extend(1.);
                    bounds.center()
                        + egui::vec2(p.x * bounds.width(), -p.y * bounds.height())
                            * (0.5 / p.w.max(0.01))
                };
                let pen = ctx.debug_painter();
                for ski in &s.skis {
                    for node in ski.nodes {
                        let world = ski.pose.point(glam::DVec3::new(0., node.height, node.s));
                        pen.circle_filled(pixel(world), 2., Color32::GOLD);
                    }
                    pen.line_segment(
                        [
                            pixel(ski.pose.p),
                            pixel(ski.pose.p + ski.pose.up() * ski.load * 0.001),
                        ],
                        (2., Color32::LIGHT_GREEN),
                    );
                }
            }
        });
        self.state
            .handle_platform_output(window, output.platform_output);
        let desc = egui_wgpu::ScreenDescriptor {
            size_in_pixels: window.inner_size().into(),
            pixels_per_point: output.pixels_per_point,
        };
        let jobs = self.ctx.tessellate(output.shapes, output.pixels_per_point);
        let mut enc = g.device.create_command_encoder(&Default::default());
        for (id, image) in &output.textures_delta.set {
            for delta in image {
                self.paint.update_texture(&g.device, &g.queue, *id, delta);
            }
        }
        let buffers = self
            .paint
            .update_buffers(&g.device, &g.queue, &mut enc, &jobs, &desc);
        {
            let pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[attachment(target, None, LoadOp::Load)],
                ..Default::default()
            });
            self.paint.render(&mut pass.forget_lifetime(), &jobs, &desc);
        }
        g.queue.submit(buffers.into_iter().chain([enc.finish()]));
        for id in &output.textures_delta.free {
            self.paint.free_texture(id);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn editable_files_round_trip() {
        let v = as_value(&settings::Settings::default()).unwrap();
        v.into_rust::<settings::Settings>().unwrap();
        as_value(&camera::Settings::default())
            .unwrap()
            .into_rust::<camera::Settings>()
            .unwrap();
    }
}
