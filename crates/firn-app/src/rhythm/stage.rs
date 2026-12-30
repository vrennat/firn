//! One disposable skier, snowpack and chase camera. Keep them out of the
//! ordinary run, so leaving a track cannot touch the drop, pin or replay.
use super::{Chart, Line, Slope, player::LEAD, slope::PACE};
use crate::{
    camera::{Shot, View},
    game::GameSession,
    render::{Gpu, Renderer},
    ride::Ride,
};
use firn_sim::{
    input::{Buttons, InputFrame},
    sim::Spawn,
    snapshot::{SkierMode, Snapshot},
    terrain::Terrain,
};
use glam::DVec3;
use std::sync::Arc;

// Show the actual tumble before fading to the current section.
const REJOIN: f64 = 1.24;
const FADE: f64 = 0.39;

pub(crate) struct Stage {
    pub(super) recording: super::recording::Recording,
    pub ride: Ride,
    pub snap: Snapshot,
    pub view: View,
    pub(super) hill: Arc<Slope>,
    pub(super) seed: f32,
    chase: Chase,
    assist: super::assist::Assist,
    pulse: super::pulse::Pulse,
    pub(crate) clock: f64,
    down: f64,
    restart: bool,
    release_until: Option<f64>,
    cut: bool,
    pub(super) fade: f32,
}

impl Stage {
    pub(super) fn course(mut chart: Chart, duration: f64) -> (Self, Line) {
        let hill = Slope::new(&mut chart, duration);
        let seed = chart
            .accents
            .iter()
            .take(16)
            .map(|a| a.at as f32 + 2. * a.bright)
            .sum::<f32>()
            .fract();
        let hill = Arc::new(hill);
        let mut ride = Ride::on_hill(
            crate::ride::Hill::Descent(hill.clone()),
            Slope::spawn(),
            Default::default(),
            Default::default(),
            Default::default(),
        );
        Slope::tune(ride.sim_mut().unwrap());
        let line = Line::new(chart, duration);
        // A replacement track can finish loading while paused. Frame the
        // start before any simulation step. Leave the playing chase fresh
        // so its first step still honours the chosen motion setting.
        let view = Chase::default().follow(&hill, ride.snapshot(), &line, 0., true);
        let stage = Self {
            recording: super::recording::Recording::new(ride.snapshot()),
            snap: ride.snapshot().clone(),
            ride,
            hill,
            seed,
            view,
            chase: Chase::default(),
            assist: Default::default(),
            pulse: Default::default(),
            clock: -LEAD,
            down: 0.,
            restart: false,
            release_until: None,
            cut: true,
            fade: 0.,
        };
        (stage, line)
    }

    pub fn feedback(&self, strength: f32) -> crate::haptics::mix::HapticFrame {
        self.pulse.frame(self.clock, strength)
    }

    pub(super) fn clear_pulse(&mut self) {
        self.pulse = Default::default();
    }

    pub(super) fn let_go(&self) -> bool {
        self.release_until.is_some()
    }

    pub fn controls(&self) -> (bool, bool, bool) {
        let light = self.snap.skis.iter().all(|k| k.load < 1.) && self.snap.grind.stance == 0.;
        let aloft =
            self.snap.mode == SkierMode::Airborne || (self.snap.mode == SkierMode::Skiing && light);
        // Classify new W/S presses near the lip as trick input. A
        // sustained approach key still means accelerate or brake.
        let aloft = aloft
            || self
                .hill
                .flights
                .iter()
                .any(|f| (-7. ..5.).contains(&(f.lip - self.snap.com.z)));
        let skier = &self.ride.sim().unwrap().skier;
        (
            skier.tricks.in_switch(),
            aloft,
            aloft && skier.control.flight.left > 1.1,
        )
    }

    fn rejoin(&mut self) {
        let z = self.ride.snapshot().time * PACE;
        // Rejoin alongside any box, avoiding a spawn inside its nose.
        let x = if self
            .hill
            .rails()
            .iter()
            .any(|rail| (rail.at(0.).p.z - 20. ..rail.at(rail.length()).p.z + 2.).contains(&z))
        {
            3.6
        } else {
            0.
        };
        let x = x + self.hill.arc.x(z);
        let heading = DVec3::new(self.hill.arc.tangent(z), 0., 1.);
        let slope = self.hill.surface(x, z).dhdz;
        self.ride.restart(Some(Spawn {
            x,
            z,
            heading,
            speed: PACE * (heading.length_squared() + slope * slope).sqrt(),
        }));
        self.snap = self.ride.snapshot().clone();
        self.recording.rejoin(&self.snap);
        // Restart drops Ride's sub-tick remainder. The next audio frame
        // should include that fraction, even after repeated restarts.
        self.clock = self.snap.time - LEAD;
        self.chase = Chase::default();
        self.assist = Default::default();
        self.clear_pulse();
        if self.down >= REJOIN {
            self.fade = 1.;
        }
        self.down = 0.;
        self.release_until = None;
        self.cut = true;
    }

    pub(super) fn advance(
        &mut self,
        line: &mut Line,
        time: f64,
        mut input: InputFrame,
        reduced: bool,
    ) {
        let restart = input.buttons.has(Buttons::RESTART);
        input.buttons.0 &= !(Buttons::RESTART.0 | Buttons::SET_PIN.0 | Buttons::RUN_START.0);
        if self.down >= REJOIN || restart && !self.restart {
            self.rejoin();
            line.step(self.clock, &self.snap);
        }
        self.restart = restart;
        let dt = (time - self.clock).clamp(0., 0.25);
        self.fade = (self.fade - (dt * 2.8) as f32).max(0.);
        // Device presentation time is authoritative. Subdivide a slow
        // redraw so Ride's 50 ms frame limit never throws away a beat.
        let before = self.clock;
        let end = self.clock + dt;
        self.snap.events.clear();
        let mut events = Vec::new();
        let mut due = false;
        let steering = Some((input.steer(), self.hill.arc));
        while end - self.clock > 1e-9 {
            let piece = (end - self.clock).min(0.05);
            self.clock += piece;
            // Grade the contact and sample release cues on the solver
            // clock. A redraw can group several events or miss a cue.
            self.snap = self.ride.advance_driven(
                piece,
                |ride| self.assist.guide(ride.sim(), input),
                |snap| {
                    self.recording.buffer.record(snap, &[], &[]);
                    line.riding(snap.time - LEAD, snap, steering);
                    due |= snap.mode == SkierMode::Airborne && snap.trick.due;
                },
            );
            events.append(&mut self.snap.events);
            if self.snap.mode == SkierMode::Crashed {
                self.down += piece;
            } else {
                self.down = 0.;
            }
        }
        self.pulse.listen(before, self.clock, &events, line);
        self.snap.events = events;
        let held = [input.steer(), input.stance(), input.body(), input.side()]
            .iter()
            .any(|v| v.abs() > 0.1);
        if !held || self.snap.mode != SkierMode::Airborne {
            self.release_until = None;
        } else if due {
            // Hold the first cue long enough to read. Do not extend it
            // every tick, or keep asking after the player has let go.
            self.release_until.get_or_insert(self.clock + 0.25);
        } else if self.release_until.is_some_and(|until| self.clock >= until) {
            self.release_until = None;
        }
        if self.down > REJOIN - FADE {
            self.fade = ease((self.down - REJOIN + FADE) / FADE) as f32;
        }
        self.view = self.chase.follow(&self.hill, &self.snap, line, dt, reduced);
    }

    pub fn draw(
        &mut self,
        game: &GameSession,
        renderer: &mut Renderer,
        gpu: &Gpu,
        target: &wgpu::TextureView,
        size: [u32; 2],
    ) {
        if let Some(spray) = self.recording.restore_spray.take() {
            renderer.emit_spray(gpu, &*self.hill, true, &spray);
            renderer.new_skier();
        }
        if self.cut {
            renderer.camera_cut();
            renderer.new_skier();
        }
        renderer.others.clear();
        renderer.stand(&[]);
        renderer.route_flags(&[], 0);
        renderer.set_finishes(None, false, &[]);
        renderer.set_dof(0., 0.);
        renderer.wear(&game.settings.look);
        renderer.model = None;
        // A grab can pull the rendered boot away from the unconstrained
        // ski pose. Join the light to the solved tail, even when inverted.
        renderer.wind(self.ride.air());
        renderer.worn(false);
        renderer.animate(&self.snap, &*self.hill);
        let ends = [0, 1].map(|i| {
            [0, 3, 6].map(|seg| {
                renderer
                    .part(crate::character::Bone::ski_bone(i, seg))
                    .as_vec3()
            })
        });
        renderer.afterglow.fit(ends);
        renderer.afterglow.record(&mut self.recording);
        let (hill, _, spray) = self.ride.snow();
        let thrown = spray.drain_timed(self.snap.time).collect::<Vec<_>>();
        self.recording.buffer.record_spray(&thrown);
        renderer.emit_spray(gpu, &**hill, self.cut, &thrown);
        self.cut = false;
        renderer.draw(gpu, target, size, &mut self.ride, &self.snap, self.view);
        self.recording.marks(&self.ride.take_replay_marks());
    }
}

fn ease(u: f64) -> f64 {
    let x = u.clamp(0., 1.);
    x * x * (3. - 2. * x)
}

#[derive(Default)]
struct Chase {
    ready: bool,
    yaw: f64,
    rise: f64,
    roll: f64,
    fov: f64,
    boom: f64,
    lead: f64,
}

impl Chase {
    fn follow(&mut self, hill: &Slope, s: &Snapshot, line: &Line, dt: f64, reduced: bool) -> View {
        let pos = s.com;
        let v = s.velocity;
        let mut side = 0.;
        let mut high = 0.;
        let mut pull = 0.;
        let mut burst = 0.;
        if let Some((i, f)) = hill
            .flights
            .iter()
            .enumerate()
            .find(|(_, f)| pos.z >= f.lip - 70. && pos.z < f.catch + 26.)
        {
            let u = (pos.z - f.lip) / (f.catch - f.lip);
            high = ease(u * 3.1) * ease((1. - u) * 3.);
            side = if i % 2 == 0 { 1. } else { -1. };
            let seconds = (pos.z - f.lip) / PACE;
            pull = ease((seconds + 1.8) / 1.4) * ease(-seconds / 0.4);
            burst = ease((seconds + 0.32) / 0.68) * ease((1.35 - seconds) / 0.92);
        }
        let music = line.chart.light(line.time);
        let turn = (v.x / PACE).clamp(-0.52, 0.52);
        let grade = (v.y / PACE).clamp(-0.63, 0.34);
        let steer = s.control.stick.clamp(-1., 1.);
        let move_camera = if reduced { 0. } else { 1. };
        let sweep = move_camera * (side * high * 1.03 + 0.19 * s.grind.stance);
        let yaw = turn * 0.72 + sweep;
        let roll = move_camera * (-0.08 * steer - 0.125 * sweep);
        let boom = if reduced || s.mode == SkierMode::Crashed {
            5.45
        } else {
            3.94 + 0.72 * high + 0.76 * burst - 0.32 * pull
        };
        let rise = if reduced {
            2.32
        } else {
            1.04 - grade * boom + 0.72 * high
        };
        let fov = if reduced {
            60.
        } else {
            70. + f64::from(music.section) * 5. - 8. * pull + 10. * burst - 8. * high
        };
        let lead = if reduced {
            0.74
        } else {
            0.88 - 0.7 * high + 0.28 * pull
        };
        let ready = self.ready;
        let follow = |old: f64, target: f64, rate: f64| {
            if !ready {
                target
            } else {
                target + (old - target) * (-dt * rate).exp()
            }
        };
        self.ready = true;
        self.yaw = follow(self.yaw, yaw, 6.);
        self.rise = follow(self.rise, rise, 5.);
        self.boom = follow(self.boom, boom, 8.);
        self.roll = follow(self.roll, roll, 5.);
        self.fov = follow(self.fov, fov, 6.);
        self.lead = follow(self.lead, lead, 5.);
        let mut eye = pos
            + DVec3::new(
                -self.yaw.sin() * self.boom,
                self.rise,
                -self.yaw.cos() * self.boom,
            );
        eye.y = eye.y.max(hill.height(eye.x, eye.z) + 0.76);
        let aim = pos + DVec3::new(turn * 0.6, self.lead, 0.26);
        View {
            eye,
            direction: (aim - eye).normalize(),
            roll: self.roll,
            fov: self.fov,
            shot: Shot {
                // The world sweeps past at the lip. Give a fast spin
                // a shorter exposure so the helmet and boots stay distinct.
                shutter: if reduced {
                    0.
                } else {
                    1. / (235. + 410. * high)
                },
                ..Shot::default()
            },
        }
    }
}
