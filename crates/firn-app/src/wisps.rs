//! Smoke from chimneys and steam from hot springs.
use crate::{
    light::{Light, stages},
    post::HDR,
    render::*,
};
use firn_sim::{air::Air, terrain::Terrain};
use firn_world::scenery::{Haze, Plume};
use glam::{DVec3, Vec2, Vec4};
use wgpu::*;

/// Segments along a plume.
const SEGMENTS: u32 = 22;
/// Beyond this a plume is not drawn, m for one of size 1.
const FAR: f32 = 1500.;

pub struct Wisps {
    pipe: RenderPipeline,
    plumes: Vec<(Plume, DVec3, Vec2)>,
    instances: Buffer,
    count: u32,
}

/// Rise, drift, seconds and opacity, then first and last radius and whiteness.
fn course(what: Haze) -> [[f32; 4]; 2] {
    match what {
        Haze::Smoke => [[10., 16., 9., 0.78], [0.32, 2.2, 0.25, 0.]],
        Haze::Steam => [[8., 11., 7., 0.95], [0.73, 3.3, 1., 0.]],
    }
}

impl Wisps {
    pub fn new(d: &Device, scene: &BindGroupLayout, light: &Light) -> Self {
        let module = shader(
            d,
            &format!(
                "const SEGMENTS: f32 = {SEGMENTS}.;\n{}{}",
                include_str!("light.wgsl"),
                include_str!("wisps.wgsl")
            ),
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
                "stream",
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
    pub fn place(&mut self, d: &Device, hill: Option<&firn_world::World>) {
        self.plumes.clear();
        let Some(world) = hill else {
            return;
        };
        let plumes = world.plumes();
        for &(plume, p) in plumes {
            let slope = if plume.what == Haze::Steam {
                let s = world.surface(p.x, p.z);
                Vec2::new(s.dhdx as f32, s.dhdz as f32)
            } else {
                Vec2::ZERO
            };
            self.plumes.push((plume, p, slope));
        }
        self.instances = buffer(d, 64 * plumes.len().max(1), BufferUsages::VERTEX);
    }
    pub fn update(&mut self, q: &Queue, eye: DVec3, air: &Air, time: f64) {
        let mut list: Vec<(f32, [Vec4; 4])> = vec![];
        for (k, (plume, foot, slope)) in self.plumes.iter().enumerate() {
            let p = (foot + DVec3::Y * plume.height - eye).as_vec3();
            let size = plume.size as f32;
            if p.length() < FAR * size {
                let [path, mut body] = course(plume.what);
                body[3] = k as f32 * 0.37 + 0.11;
                // Each leans over as a gust gets to it. A light air even on a still day.
                let wind = air.at(*foot, time);
                let wind = wind.as_vec3() * 0.12;
                let wind =
                    (Vec2::new(wind.x, wind.z) + Vec2::new(0.35, 0.12)).clamp_length_max(1.6);
                let wind = Vec4::new(wind.x, wind.y, slope.x, slope.y);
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
            p.draw(0..6 * (SEGMENTS + 1), 0..self.count);
        }
    }
}
