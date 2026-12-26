//! Smoke from chimneys, steam and snow blown off a crest.
use crate::{
    light::{Light, stages},
    post::HDR,
    render::*,
};
use firn_sim::{air::Air, math::smoothstep};
use firn_world::scenery::{Haze, Plume};
use glam::{DVec3, Vec2, Vec4};
use wgpu::*;

/// Puffs in a plume.
const PUFFS: u32 = 22;
/// Beyond this a plume is not drawn, m for one of size 1.
const FAR: f32 = 1500.;

pub struct Wisps {
    pipe: RenderPipeline,
    plumes: Vec<(Plume, DVec3)>,
    instances: Buffer,
    count: u32,
}

/// Rise, drift, seconds and opacity, then first and last radius and whiteness.
fn course(what: Haze) -> [[f32; 4]; 2] {
    match what {
        Haze::Smoke => [[9., 13., 11., 0.8], [0.35, 2.4, 0.3, 0.]],
        Haze::Steam => [[9., 9., 9., 0.8], [0.9, 4.2, 1., 0.]],
        Haze::Spindrift => [[2.2, 30., 5., 0.6], [0.9, 5., 1., 0.]],
    }
}

impl Wisps {
    pub fn new(d: &Device, scene: &BindGroupLayout, light: &Light) -> Self {
        let module = shader(
            d,
            concat!(include_str!("light.wgsl"), include_str!("wisps.wgsl")),
        );
        let mut target = ColorTargetState::from(HDR);
        // The alpha of the picture means something else.
        target.blend = Some(BlendState {
            alpha: BlendComponent {
                src_factor: BlendFactor::Zero,
                dst_factor: BlendFactor::One,
                operation: BlendOperation::Add,
            },
            ..BlendState::ALPHA_BLENDING
        });
        let instance = VertexBufferLayout {
            array_stride: 64,
            step_mode: VertexStepMode::Instance,
            attributes: &vertex_attr_array![0=>Float32x4,1=>Float32x4,2=>Float32x4,3=>Float32x4],
        };
        Self {
            pipe: pipeline(
                d,
                &module,
                Some(&stages(d, &[scene, &light.layout])),
                "puff",
                Some(("wisp", target)),
                &[Some(instance)],
                Some((CompareFunction::GreaterEqual, false)),
                4,
            ),
            plumes: vec![],
            instances: buffer(d, 64, BufferUsages::VERTEX),
            count: 0,
        }
    }
    pub fn place(&mut self, d: &Device, plumes: Vec<(Plume, DVec3)>) {
        self.instances = buffer(d, 64 * plumes.len().max(1), BufferUsages::VERTEX);
        self.plumes = plumes;
    }
    pub fn update(&mut self, q: &Queue, eye: DVec3, air: &Air, time: f64) {
        let mut list: Vec<(f32, [Vec4; 4])> = vec![];
        for (k, (plume, foot)) in self.plumes.iter().enumerate() {
            let p = (foot + DVec3::Y * plume.height - eye).as_vec3();
            let size = plume.size as f32;
            if p.length() < FAR * size {
                let [mut path, mut body] = course(plume.what);
                body[3] = k as f32 * 0.37 + 0.11;
                // Each leans over as a gust gets to it. A light air even on a still day.
                let wind = air.at(*foot, time);
                if plume.what == Haze::Spindrift {
                    // The wind is as fast on a summit, which is that much larger.
                    path[2] *= (size / 3.).max(1.);
                    // It takes a wind to lift snow off a crest.
                    path[3] *= smoothstep(3., 9., wind.length()) as f32;
                    if path[3] == 0. {
                        continue;
                    }
                }
                let wind = wind.as_vec3() * 0.12;
                let wind =
                    (Vec2::new(wind.x, wind.z) + Vec2::new(0.35, 0.12)).clamp_length_max(1.6);
                let wind = Vec4::new(wind.x, wind.y, PUFFS as f32, 0.);
                list.push((p.length(), [p.extend(size), path.into(), body.into(), wind]));
            }
        }
        // Far ones first, so that near ones cover them.
        list.sort_by(|a, b| b.0.total_cmp(&a.0));
        let data: Vec<_> = list.iter().map(|l| l.1).collect();
        self.count = data.len() as u32;
        if self.count > 0 {
            q.write_buffer(&self.instances, 0, bytemuck::cast_slice(&data));
        }
    }
    /// The frame and the light are bound already.
    pub fn draw(&self, p: &mut RenderPass) {
        if self.count > 0 {
            p.set_pipeline(&self.pipe);
            p.set_vertex_buffer(0, self.instances.slice(..));
            p.draw(0..6 * PUFFS, 0..self.count);
        }
    }
}
