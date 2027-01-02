//! Smoke from chimneys.
use crate::{
    light::{Light, stages},
    post::HDR,
    render::*,
};
use firn_sim::air::Air;
use glam::{DVec3, Vec2, Vec4};
use wgpu::*;

/// Segments along a plume.
const SEGMENTS: u32 = 22;
/// Beyond this a plume is not drawn, m for one of size 1.
const FAR: f32 = 1500.;

pub struct Wisps {
    pipe: RenderPipeline,
    /// Mouth of each chimney, and the size of its smoke.
    plumes: Vec<(DVec3, f64)>,
    instances: Buffer,
    count: u32,
}

fn source() -> String {
    format!(
        "const SEGMENTS: f32 = {SEGMENTS}.;\n{}{}",
        include_str!("light.wgsl"),
        include_str!("wisps.wgsl")
    )
}

impl Wisps {
    pub fn new(d: &Device, scene: &BindGroupLayout, light: &Light) -> Self {
        let module = shader(d, &source());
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
            array_stride: 32,
            step_mode: VertexStepMode::Instance,
            attributes: &vertex_attr_array![0=>Float32x4,1=>Float32x4],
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
            instances: buffer(d, 32, BufferUsages::VERTEX),
            count: 0,
        }
    }
    pub fn place(&mut self, d: &Device, hill: Option<&firn_world::World>) {
        self.plumes = hill.map_or_else(Vec::new, |world| world.smoke().to_vec());
        self.instances = buffer(d, 32 * self.plumes.len().max(1), BufferUsages::VERTEX);
    }
    pub fn update(&mut self, q: &Queue, eye: DVec3, air: &Air, time: f64) {
        let mut list: Vec<(f32, [Vec4; 2])> = vec![];
        for (k, &(foot, size)) in self.plumes.iter().enumerate() {
            let p = (foot - eye).as_vec3();
            let size = size as f32;
            if p.length() < FAR * size {
                let seed = k as f32 * 0.37 + 0.11;
                // Each leans over as a gust gets to it. A light air even on a still day.
                let wind = air.at(foot, time);
                let wind = wind.as_vec3() * 0.12;
                let wind =
                    (Vec2::new(wind.x, wind.z) + Vec2::new(0.35, 0.12)).clamp_length_max(1.6);
                let wind = Vec4::new(wind.x, wind.y, seed, 0.);
                list.push((p.length(), [p.extend(size), wind]));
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
            p.draw(0..6 * SEGMENTS, 0..self.count);
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn smoke_shader_validates_with_the_light() {
    use wgpu::naga::{
        front::wgsl::parse_str,
        valid::{Capabilities, ValidationFlags, Validator},
    };
    let source = whole(&source());
    let module = parse_str(&source).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
    Validator::new(ValidationFlags::all(), Capabilities::all())
        .validate(&module)
        .unwrap();
}
