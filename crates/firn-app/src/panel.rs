//! Native tuning tools: per-ski live telemetry graphs (load, side force, grip,
//! edge), live `SkierTuning` and `SnowTuning` editing, A/B parameter slots with
//! one-key swap restarting from the same state, and input recording to/from file.

use crate::{
    camera,
    render::Renderer,
    ride::{RecordedRun, Ride},
    settings,
};
use egui::{Color32, Pos2, Stroke, Ui, pos2, vec2};
use firn_sim::{sim::Spawn, skier::SkierTuning, snapshot::Snapshot, snow::SnowTuning};
use ron::Value;
use std::collections::VecDeque;

const RECORDING_PATH: &str = "recording.ron";
const HISTORY_LEN: usize = 200;

/// One sample of per-ski telemetry for the four live graphs.
#[derive(Clone, Copy, Default)]
struct SkiSample {
    load: [f32; 2],
    side: [f32; 2],
    grip: [f32; 2],
    edge_deg: [f32; 2],
}

/// Complete A/B comparison snapshot restarted from the exact same `Spawn`.
#[derive(Clone)]
struct SlotSnapshot {
    skier: SkierTuning,
    snow: SnowTuning,
    render: settings::Settings,
    camera: camera::Settings,
    /// The place and where the skier stood there.
    start: (String, Spawn),
}

/// Actions requested from the tuning panel back to the shell.
#[derive(Clone, Debug, Default)]
pub struct PanelActions {
    pub swap_ab: bool,
    pub apply_slot: Option<usize>,
    pub rebake_snow: bool,
    pub start_record: bool,
    pub stop_record: bool,
    pub save_record: bool,
    pub load_and_play: bool,
    pub stop_playback: bool,
    pub skier_edited: bool,
    pub snow_edited: bool,
}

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
                if !name.is_empty() {
                    ui.label(name);
                }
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
) -> bool {
    let mut changed = false;
    ui.collapsing(name, |ui| {
        if let Some(mut value) = as_value(item)
            && value.clone().into_rust::<T>().is_ok()
        {
            if fields(ui, name, &mut value)
                && let Ok(new) = value.into_rust()
            {
                *item = new;
                changed = true;
            }
        } else {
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
                        changed = true;
                    }
                }
                Err(e) => {
                    ui.label(e.to_string());
                }
            }
        }
    });
    changed
}

/// Native live tuning, telemetry graphs, A/B slot switcher, and input recorder.
pub struct TuningPanel {
    slots: [Option<SlotSnapshot>; 2],
    active_slot: usize,
    samples: VecDeque<SkiSample>,
    gpu: Option<[f32; crate::timing::NAMES.len()]>,
    pub debug: bool,
    pub record_path: String,
    pub status: String,
}

impl Default for TuningPanel {
    fn default() -> Self {
        Self {
            slots: [None, None],
            active_slot: 0,
            samples: VecDeque::with_capacity(HISTORY_LEN),
            gpu: None,
            debug: false,
            record_path: RECORDING_PATH.to_string(),
            status: String::new(),
        }
    }
}

impl TuningPanel {
    pub fn record_sample(&mut self, s: &Snapshot) {
        if self.samples.len() == HISTORY_LEN {
            self.samples.pop_front();
        }
        self.samples.push_back(SkiSample {
            load: [s.skis[0].load as f32, s.skis[1].load as f32],
            side: [s.skis[0].side_force as f32, s.skis[1].side_force as f32],
            grip: [s.skis[0].grip_used as f32, s.skis[1].grip_used as f32],
            edge_deg: [
                s.skis[0].edge_angle.to_degrees() as f32,
                s.skis[1].edge_angle.to_degrees() as f32,
            ],
        });
    }

    pub fn save_slot(
        &mut self,
        idx: usize,
        skier: &SkierTuning,
        snow: &SnowTuning,
        render: settings::Settings,
        cam: camera::Settings,
        start: (String, Spawn),
    ) {
        let i = idx.min(1);
        // Keep the same starting spawn across A and B when one already exists so
        // A/B comparisons always restart from the exact same spot.
        let start = self.slots[1 - i]
            .as_ref()
            .map_or(start, |other| other.start.clone());
        self.slots[i] = Some(SlotSnapshot {
            skier: skier.clone(),
            snow: snow.clone(),
            render,
            camera: cam,
            start,
        });
        self.active_slot = i;
        self.status = format!("Saved Slot {}", if i == 0 { "A" } else { "B" });
    }

    /// One-key A/B swap (`F2`): switches between slots A and B and returns the
    /// slot to apply plus the shared `Spawn` to restart from.
    pub fn swap_ab(
        &mut self,
        skier: &mut SkierTuning,
        snow: &mut SnowTuning,
        render: &mut settings::Settings,
        cam: &mut camera::Settings,
    ) -> Option<(String, Spawn)> {
        let next = 1 - self.active_slot;
        let start = self.apply_slot(next, skier, snow, render, cam)?;
        self.status = format!(
            "Swapped to Slot {} & restarted",
            if next == 0 { "A" } else { "B" }
        );
        Some(start)
    }

    pub fn apply_slot(
        &mut self,
        idx: usize,
        skier: &mut SkierTuning,
        snow: &mut SnowTuning,
        render: &mut settings::Settings,
        cam: &mut camera::Settings,
    ) -> Option<(String, Spawn)> {
        let i = idx.min(1);
        let slot = self.slots[i].as_ref()?.clone();
        self.active_slot = i;
        *skier = slot.skier;
        *snow = slot.snow;
        *render = slot.render;
        *cam = slot.camera;
        self.status = format!("Loaded Slot {} & restarted", if i == 0 { "A" } else { "B" });
        Some(slot.start)
    }

    /// Saves a `RecordedRun` to `self.record_path`.
    pub fn save_recording_to_file(&mut self, rec: &RecordedRun) {
        match ron::to_string(rec) {
            Ok(text) => match std::fs::write(&self.record_path, text) {
                Ok(()) => self.status = format!("Saved {}", self.record_path),
                Err(e) => self.status = format!("Save error: {e}"),
            },
            Err(e) => self.status = format!("Encode error: {e}"),
        }
    }

    /// Loads a `RecordedRun` from `self.record_path`.
    pub fn load_recording_from_file(
        &mut self,
        ride: &Ride,
        mountain: Option<(u64, crate::game::WeatherKey)>,
    ) -> Option<RecordedRun> {
        match std::fs::read_to_string(&self.record_path) {
            Ok(text) => match ron::from_str::<RecordedRun>(&text) {
                Ok(rec) => {
                    self.status = format!("Playing {}", self.record_path);
                    Some(rec)
                }
                Err(e) => {
                    // Old files stored only sim input. They require the original
                    // terrain and live tuning to be selected by the player.
                    if let Ok(recording) = ron::from_str::<firn_sim::sim::Recording>(&text) {
                        let sim = ride.sim()?;
                        self.status = "Legacy recording uses current terrain and tuning".into();
                        return Some(RecordedRun {
                            place: ride.place().into(),
                            pin: None,
                            recording,
                            skier: sim.skier.tune.clone(),
                            snow: sim.snow.clone(),
                            mountain,
                            strips: Vec::new(),
                            length: 0,
                        });
                    }
                    self.status = format!("Parse error: {e}");
                    None
                }
            },
            Err(e) => {
                self.status = format!("Read error: {e}");
                None
            }
        }
    }

    /// Draws the tuning window and optional 3D debug overlay inside an active egui pass.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        r: &mut Renderer,
        c: &mut camera::Settings,
        skier_tune: &mut SkierTuning,
        snow_tune: &mut SnowTuning,
        ride: &Ride,
        dt: f64,
        s: &Snapshot,
        view: camera::View,
    ) -> PanelActions {
        self.record_sample(s);
        let mut actions = PanelActions::default();

        egui::Window::new("FIRN  /  TUNING (F1 toggle  •  F2 A/B swap)")
            .default_width(370.)
            .default_pos(pos2(ctx.content_rect().right() - 390., 20.))
            .vscroll(true)
            .show(ctx, |ui| {
                ui.monospace(format!(
                    "Frame {:5.2} ms  •  Clip {:5.2} ms  •  Speed {:4.1} m/s",
                    dt * 1000.,
                    r.fill_ms,
                    s.velocity.length()
                ));
                if let Some(timer) = &r.timer {
                    if let Some(ms) = timer.sample() {
                        self.gpu = Some(ms);
                    }
                    if let Some(times) = self.gpu {
                        ui.collapsing("GPU pass intervals", |ui| {
                            for (label, v) in crate::timing::NAMES.iter().zip(times) {
                                if v > 0. {
                                    ui.monospace(format!("{label:16} {v:7.3} ms"));
                                }
                            }
                        });
                    }
                }

                ui.separator();
                // Per-ski live telemetry graphs (Left = cyan, Right = gold).
                ui.horizontal(|ui| {
                    ui.colored_label(Color32::from_rgb(56, 224, 255), "■ LEFT SKI");
                    ui.colored_label(Color32::from_rgb(255, 186, 48), "■ RIGHT SKI");
                });
                draw_dual_graph(
                    ui,
                    "Load (N)",
                    &self.samples,
                    |x| x.load,
                    0.0,
                    1800.0,
                    format!("L:{:4.0}  R:{:4.0} N", s.skis[0].load, s.skis[1].load),
                );
                draw_dual_graph(
                    ui,
                    "Side Force (N)",
                    &self.samples,
                    |x| x.side,
                    -1200.0,
                    1200.0,
                    format!(
                        "L:{:+5.0}  R:{:+5.0} N",
                        s.skis[0].side_force, s.skis[1].side_force
                    ),
                );
                draw_dual_graph(
                    ui,
                    "Grip Used (0..1)",
                    &self.samples,
                    |x| x.grip,
                    0.0,
                    1.05,
                    format!("L:{:.2}  R:{:.2}", s.skis[0].grip_used, s.skis[1].grip_used),
                );
                draw_dual_graph(
                    ui,
                    "Edge Angle (°)",
                    &self.samples,
                    |x| x.edge_deg,
                    -70.0,
                    70.0,
                    format!(
                        "L:{:+4.1}°  R:{:+4.1}°",
                        s.skis[0].edge_angle.to_degrees(),
                        s.skis[1].edge_angle.to_degrees()
                    ),
                );

                ui.separator();
                // A/B Parameter Slots with one-key swap & identical-state restart.
                ui.label(egui::RichText::new("A/B COMPARISON SLOTS").strong());
                ui.horizontal(|ui| {
                    for (idx, key) in [(0, "A"), (1, "B")] {
                        if ui.button(format!("Save {key}")).clicked() {
                            let spawn = ride.sim().map_or_else(|| ride.spawn(), |sim| sim.here());
                            let place = ride.place().to_owned();
                            self.save_slot(idx, skier_tune, snow_tune, r.cfg, *c, (place, spawn));
                        }
                        if ui
                            .add_enabled(
                                self.slots[idx].is_some(),
                                egui::Button::new(format!("Run {key}")),
                            )
                            .clicked()
                        {
                            actions.apply_slot = Some(idx);
                        }
                    }
                    if ui
                        .add_enabled(
                            self.slots[0].is_some() && self.slots[1].is_some(),
                            egui::Button::new("Swap [F2]"),
                        )
                        .clicked()
                    {
                        actions.swap_ab = true;
                    }
                });

                ui.separator();
                // Exact Input Recording & Playback.
                ui.label(egui::RichText::new("INPUT RECORDING (EXACT PLAYBACK)").strong());
                ui.horizontal(|ui| {
                    ui.label("File");
                    ui.text_edit_singleline(&mut self.record_path);
                });
                ui.horizontal(|ui| {
                    if ride.is_recording() {
                        if ui.button("■ Stop Rec").clicked() {
                            actions.stop_record = true;
                        }
                    } else if ui.button("● Record").clicked() {
                        actions.start_record = true;
                    }
                    if ui
                        .add_enabled(ride.last_recording().is_some(), egui::Button::new("Save"))
                        .clicked()
                    {
                        actions.save_record = true;
                    }
                    if ride.is_playing_back() {
                        if ui.button("■ Stop Play").clicked() {
                            actions.stop_playback = true;
                        }
                    } else if ui.button("▶ Load & Play").clicked() {
                        actions.load_and_play = true;
                    }
                });
                if let Some((cur, total)) = ride.playback_progress() {
                    ui.monospace(format!("Playback tick {cur} / {total}"));
                }
                if !self.status.is_empty() {
                    ui.colored_label(Color32::from_rgb(130, 224, 255), &self.status);
                }

                ui.separator();
                ui.checkbox(&mut self.debug, "Show ski nodes and load vectors");

                if editor(ui, "Skier Tuning", skier_tune) {
                    actions.skier_edited = true;
                }
                if editor(ui, "Snow Tuning", snow_tune) {
                    actions.snow_edited = true;
                }
                if ui.button("Re-bake Mountain Snowpack").clicked() {
                    actions.rebake_snow = true;
                }
                editor(ui, "Rendering", &mut r.cfg);
                editor(ui, "Camera", c);
            });

        if self.debug {
            let bounds = ctx.content_rect();
            let matrix = view.matrix(bounds.aspect_ratio());
            let pixel = |world: glam::DVec3| -> Option<Pos2> {
                let p = matrix * (world - view.eye).as_vec3().extend(1.);
                if p.w <= 0.05 {
                    return None;
                }
                Some(
                    bounds.center()
                        + vec2(p.x * bounds.width(), -p.y * bounds.height()) * (0.5 / p.w),
                )
            };
            let pen = ctx.debug_painter();
            for ski in &s.skis {
                for node in ski.nodes {
                    let world = ski.pose.point(glam::DVec3::new(0., node.height, node.s));
                    if let Some(pt) = pixel(world) {
                        pen.circle_filled(pt, 2.2, Color32::GOLD);
                    }
                }
                if let (Some(a), Some(b)) = (
                    pixel(ski.pose.p),
                    pixel(ski.pose.p + ski.pose.up() * ski.load * 0.001),
                ) {
                    pen.line_segment([a, b], Stroke::new(2., Color32::LIGHT_GREEN));
                }
            }
        }

        actions
    }
}

fn draw_dual_graph(
    ui: &mut Ui,
    title: &str,
    samples: &VecDeque<SkiSample>,
    extract: impl Fn(&SkiSample) -> [f32; 2],
    min_v: f32,
    max_v: f32,
    readout: String,
) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(title).size(11.5).strong());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.monospace(egui::RichText::new(readout).size(10.5));
        });
    });
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 44.), egui::Sense::hover());
    let pen = ui.painter_at(rect);
    pen.rect_filled(rect, 3., Color32::from_rgb(10, 20, 42));
    // Zero line if signed range.
    if min_v < 0.0 && max_v > 0.0 {
        let zy = rect.bottom() - ((0.0 - min_v) / (max_v - min_v)) * rect.height();
        pen.line_segment(
            [pos2(rect.left(), zy), pos2(rect.right(), zy)],
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(110, 145, 195, 90)),
        );
    }
    let colors = [
        Color32::from_rgb(56, 224, 255),
        Color32::from_rgb(255, 186, 48),
    ];
    let denom = (max_v - min_v).max(1e-4);
    for ski in 0..2 {
        let pts: Vec<Pos2> = samples
            .iter()
            .enumerate()
            .map(|(i, sample)| {
                let v = extract(sample)[ski];
                let norm = ((v - min_v) / denom).clamp(0.0, 1.0);
                pos2(
                    rect.left() + i as f32 / (HISTORY_LEN - 1) as f32 * rect.width(),
                    rect.bottom() - norm * rect.height(),
                )
            })
            .collect();
        if pts.len() >= 2 {
            pen.add(egui::Shape::line(pts, Stroke::new(1.5, colors[ski])));
        }
    }
    ui.add_space(3.0);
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
        as_value(&SkierTuning::default())
            .unwrap()
            .into_rust::<SkierTuning>()
            .unwrap();
        as_value(&SnowTuning::default())
            .unwrap()
            .into_rust::<SnowTuning>()
            .unwrap();
    }

    #[test]
    fn ab_slot_swap_restarts_from_same_spawn() {
        let mut panel = TuningPanel::default();
        let spawn = Spawn {
            x: 100.0,
            z: 200.0,
            heading: glam::DVec3::Z,
            speed: 5.0,
        };
        let mut skier = SkierTuning::default();
        let mut snow = SnowTuning::default();
        let mut render = settings::Settings::default();
        let mut cam = camera::Settings::default();

        skier.most_edge = 1.05;
        panel.save_slot(0, &skier, &snow, render, cam, (String::new(), spawn));

        skier.most_edge = 1.25;
        let other_spawn = Spawn { x: 999.0, ..spawn };
        panel.save_slot(1, &skier, &snow, render, cam, (String::new(), other_spawn));

        let sp = panel
            .swap_ab(&mut skier, &mut snow, &mut render, &mut cam)
            .expect("slot A must exist");
        assert_eq!(
            sp,
            (String::new(), spawn),
            "both A and B must restart from identical spawn"
        );
        assert!((skier.most_edge - 1.05).abs() < 1e-9);

        let sp2 = panel
            .swap_ab(&mut skier, &mut snow, &mut render, &mut cam)
            .expect("slot B must exist");
        assert_eq!(sp2, (String::new(), spawn));
        assert!((skier.most_edge - 1.25).abs() < 1e-9);
    }

    #[test]
    fn legacy_inputs_load_with_current_tuning() {
        let ride = Ride::real_test_hill(
            firn_sim::test_hill::Lane::Groomed,
            Default::default(),
            Default::default(),
            Default::default(),
        );
        let mut rec = firn_sim::sim::Recording::new(ride.spawn(), Default::default());
        rec.push(Default::default());
        let mut panel = TuningPanel {
            record_path: format!("legacy-test-{}.ron", std::process::id()),
            ..Default::default()
        };
        std::fs::write(&panel.record_path, ron::to_string(&rec).unwrap()).unwrap();
        let loaded = panel.load_recording_from_file(&ride, None);
        std::fs::remove_file(&panel.record_path).unwrap();
        assert_eq!(loaded.unwrap().recording, rec);
    }
}
