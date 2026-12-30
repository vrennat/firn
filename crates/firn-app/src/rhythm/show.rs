//! Optional HDR pass after the real geometry and before Firn's usual post
//! processing. A quiet run on a regular mountain bypasses the pass. On the
//! generated ridge the static landscape stays, with reactive layers off.
use super::{
    GameSession, Line,
    lights::{History, Lights},
    recording::{Exposures, Recording},
};
use crate::{
    post::{HDR, Targets},
    render::{Gpu, attachment, bind, buffer, pipeline, shader, texture},
};
use wgpu::*;

#[derive(Default)]
pub(crate) struct Show {
    history: History,
    lights: Option<Lights>,
    pass: Option<Pass>,
}

struct Pass {
    pipeline: RenderPipeline,
    params: Buffer,
    bound: Option<Bound>,
}

struct Bound {
    id: u64,
    scene: TextureView,
    group: BindGroup,
}

impl Show {
    pub(super) fn frame(&mut self, g: &GameSession, line: Option<&Line>) {
        self.lights = if let Some(line) = line.filter(|_| !g.settings.reduced_motion) {
            Some(self.history.next(&g.ride, &g.last_snapshot, line))
        } else {
            self.history = History::default();
            None
        };
    }

    pub(super) fn stage(&mut self, stage: &super::Stage, line: &Line, quiet: bool) {
        let mut lights = self.history.next(&stage.ride, &stage.snap, line);
        lights.course(stage, line, quiet);
        self.lights = Some(lights);
    }

    pub(super) fn record(&self, recording: &mut Recording) {
        if let Some(lights) = self.lights {
            recording
                .lights
                .expose(recording.buffer.record_time(), lights);
        }
    }

    pub(super) fn review(&mut self, game: &GameSession, recording: &Recording) {
        if let crate::ride::Hill::Descent(hill) = &game.ride.hill {
            hill.seek(game.last_snapshot.time);
        }
        let time = game
            .last_replay_frame
            .as_ref()
            .map_or(f64::INFINITY, |f| f.replay_time);
        // The first solver tick may precede the first redraw of the ridge.
        self.lights = recording
            .lights
            .at(time)
            .or_else(|| recording.lights.earliest());
    }

    // Dropping a track during a normal run uses the mountain's recorder.
    // Its replay can extend back before the song, when the snow was unlit.
    pub(super) fn mountain(&mut self, game: &GameSession, line: &Line, frames: &mut Exposures) {
        if game.settings.reduced_motion {
            self.frame(game, None);
        } else if super::live(game) {
            self.frame(game, Some(line));
            if let Some(lights) = self.lights {
                frames.expose(game.replay_buffer.record_time(), lights);
            }
        } else if matches!(game.screen, super::Screen::Pause | super::Screen::Replay) {
            let time = game
                .last_replay_frame
                .as_ref()
                .map_or(game.replay_buffer.record_time(), |f| f.replay_time);
            self.lights = frames.at(time);
        } else {
            self.frame(game, None);
        }
    }

    #[cfg(test)]
    pub(super) fn exposure(&self) -> Option<&[u8]> {
        self.lights.as_ref().map(bytemuck::bytes_of)
    }

    pub(super) fn fit(&mut self, skis: [[glam::Vec3; 3]; 2]) {
        if let Some(lights) = &mut self.lights {
            self.history.fit(lights, skis);
        }
    }

    pub fn resolve<'a>(&'a mut self, gpu: &Gpu, t: &'a Targets, frame: &Buffer) -> &'a TextureView {
        let Some(lights) = &self.lights else {
            return &t.hdr;
        };
        let pass = self.pass.get_or_insert_with(|| Pass::new(&gpu.device));
        if pass.bound.as_ref().is_none_or(|b| b.id != t.id) {
            pass.bind(&gpu.device, t, frame);
        }
        gpu.queue
            .write_buffer(&pass.params, 0, bytemuck::bytes_of(lights));
        &pass.bound.as_ref().unwrap().scene
    }

    pub fn draw(&self, encoder: &mut CommandEncoder, t: &Targets) {
        let (Some(lights), Some(pass)) = (&self.lights, &self.pass) else {
            return;
        };
        let bound = pass.bound.as_ref().unwrap();
        let mut draw = encoder.begin_render_pass(&RenderPassDescriptor {
            label: Some("Afterglow"),
            color_attachments: &[attachment(&t.hdr, None, LoadOp::Clear(Color::TRANSPARENT))],
            ..Default::default()
        });
        draw.set_pipeline(&pass.pipeline);
        draw.set_bind_group(0, &bound.group, &[]);
        draw.draw(0..lights.vertices(), 0..1);
    }
}

impl Pass {
    fn new(d: &Device) -> Self {
        let shader = shader(
            d,
            concat!(
                include_str!("../light.wgsl"),
                include_str!("../render/afterglow.wgsl"),
                include_str!("../render/prism.wgsl"),
                include_str!("../render/spectrum.wgsl"),
                include_str!("../render/frost.wgsl")
            ),
        );
        let mut state = ColorTargetState::from(HDR);
        state.blend = Some(BlendState::PREMULTIPLIED_ALPHA_BLENDING);
        Self {
            pipeline: pipeline(
                d,
                &shader,
                None,
                "emit",
                Some(("afterglow", state)),
                &[],
                None,
                1,
            ),
            params: buffer(d, size_of::<Lights>(), BufferUsages::UNIFORM),
            bound: None,
        }
    }

    fn bind(&mut self, d: &Device, t: &Targets, frame: &Buffer) {
        let scene = texture(
            d,
            "Afterglow input",
            t.size[0],
            t.size[1],
            1,
            HDR,
            1,
            TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
        )
        .create_view(&Default::default());
        let group = bind(
            d,
            &self.pipeline.get_bind_group_layout(0),
            &[
                frame.as_entire_binding(),
                BindingResource::TextureView(&scene),
                BindingResource::TextureView(&t.depth),
                self.params.as_entire_binding(),
            ],
        );
        self.bound = Some(Bound {
            id: t.id,
            scene,
            group,
        });
    }
}

#[test]
#[ignore = "requires a graphics adapter"]
fn afterglow_pipeline() {
    let g = pollster::block_on(Gpu::new(&Instance::default(), None));
    let mut pass = Pass::new(&g.device);
    let targets = Targets::new(&g.device, [512, 288]);
    let camera = buffer(&g.device, 8192, BufferUsages::UNIFORM);
    pass.bind(&g.device, &targets, &camera);
}
