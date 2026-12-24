//! Lines that skis leave on a curved wall. The map of tracks is seen from above
//! and has no room for them where a wall is steep, so these are thin strips of
//! their own that take over there.
use crate::render::shader;
use bytemuck::{Pod, Zeroable};
use firn_sim::{snapshot::Snapshot, terrain::Terrain};
use glam::Vec3;
use wgpu::*;

/// Points that are kept for each ski: a good handful of laps.
const POINTS: usize = 4096;
/// Metres between two of them, and how far apart they are still one line.
const STEP: f32 = 0.16;
const GAP: f32 = 1.2;
/// Half the width of a flat ski's line, m.
const HALF: f64 = 0.042;
/// Height of the line over the snow, m.
const LIFT: f64 = 0.012;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
struct Point {
    /// Place, and how dark the line is there, 0 to 1.
    at: [f32; 4],
    /// Half the width, across the line, and 1 if it goes on from the point
    /// before, 0 if a line begins here and -1 for none.
    side: [f32; 4],
}

struct Line {
    buffer: Buffer,
    last: Option<Vec3>,
    /// Points ever written.
    count: usize,
}

pub struct WallTracks {
    pipeline: RenderPipeline,
    lines: [Line; 2],
    ground: Option<u64>,
}

impl WallTracks {
    pub fn new(d: &Device, forward: &PipelineLayout) -> Self {
        let source = concat!(include_str!("light.wgsl"), include_str!("wall_tracks.wgsl"));
        let module = shader(d, source);
        let point = |attributes| {
            Some(VertexBufferLayout {
                array_stride: size_of::<Point>() as u64,
                step_mode: VertexStepMode::Instance,
                attributes,
            })
        };
        // The colour below shines through, only darker.
        let blend = BlendState {
            color: BlendComponent {
                src_factor: BlendFactor::Zero,
                dst_factor: BlendFactor::Src,
                operation: BlendOperation::Add,
            },
            alpha: BlendComponent {
                src_factor: BlendFactor::Zero,
                dst_factor: BlendFactor::One,
                operation: BlendOperation::Add,
            },
        };
        let pipeline = crate::render::pipeline_culled(
            d,
            &module,
            Some(forward),
            "track",
            Some((
                "pressed",
                ColorTargetState {
                    format: crate::post::HDR,
                    blend: Some(blend),
                    write_mask: ColorWrites::ALL,
                },
            )),
            // Every strip goes from one point to the one after it.
            &[
                point(&vertex_attr_array![0 => Float32x4, 1 => Float32x4]),
                point(&vertex_attr_array![2 => Float32x4, 3 => Float32x4]),
            ],
            Some((CompareFunction::GreaterEqual, false)),
            4,
            None,
        );
        let lines = [0, 1].map(|_| Line {
            buffer: d.create_buffer(&BufferDescriptor {
                label: Some("wall tracks"),
                size: ((POINTS + 1) * size_of::<Point>()) as u64,
                usage: BufferUsages::VERTEX | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            last: None,
            count: 0,
        });
        Self {
            pipeline,
            lines,
            ground: None,
        }
    }

    /// Follows the skis. `wiped` is fresh snow everywhere.
    pub fn update(
        &mut self,
        q: &Queue,
        s: &Snapshot,
        hill: &dyn Terrain,
        ground: u64,
        wiped: bool,
    ) {
        if self.ground.replace(ground) != Some(ground) || wiped {
            for line in &mut self.lines {
                (line.last, line.count) = (None, 0);
            }
        }
        for (ski, line) in s.skis.iter().zip(&mut self.lines) {
            let on = (ski.attached && ski.load > 20.)
                .then(|| hill.spot(ski.pose.p))
                .flatten()
                .filter(|spot| spot.normal.y < 0.85 && spot.off < 0.3);
            let Some(spot) = on else {
                line.last = None;
                continue;
            };
            let at = spot.at + spot.normal * LIFT;
            let place = at.as_vec3();
            let far = line.last.map_or(f32::INFINITY, |p| p.distance(place));
            if far < STEP {
                continue;
            }
            // Where the ground is less steep the map of tracks shows them.
            let steep = 1. - smooth(0.5, 0.8, spot.normal.y);
            let dark = steep * (ski.load / 260.).min(1.);
            let across = spot.normal.cross(ski.pose.forward()).normalize_or_zero();
            // An edged ski cuts a thinner line.
            let half = HALF * (1. - 0.55 * smooth(0.1, 0.5, ski.edge_angle.abs()));
            let joined = far < GAP;
            line.push(
                q,
                Point {
                    at: place.extend(dark as f32).to_array(),
                    side: (across * half)
                        .as_vec3()
                        .extend(f32::from(u8::from(joined)))
                        .to_array(),
                },
            );
            line.last = Some(place);
        }
    }

    pub fn draw(&self, p: &mut RenderPass) {
        for line in &self.lines {
            let n = line.count.min(POINTS);
            if n < 2 {
                continue;
            }
            p.set_pipeline(&self.pipeline);
            p.set_vertex_buffer(0, line.buffer.slice(..));
            p.set_vertex_buffer(1, line.buffer.slice(size_of::<Point>() as u64..));
            p.draw(0..6, 0..n as u32 - u32::from(line.count <= POINTS));
        }
    }
}

impl Line {
    fn push(&mut self, q: &Queue, p: Point) {
        let size = size_of::<Point>();
        let i = self.count % POINTS;
        q.write_buffer(&self.buffer, (i * size) as u64, bytemuck::bytes_of(&p));
        if i == 0 {
            // The last strip of the ring ends at its first point.
            q.write_buffer(&self.buffer, (POINTS * size) as u64, bytemuck::bytes_of(&p));
        }
        // The oldest point does not hang on the newest.
        let none = Point {
            side: [0., 0., 0., -1.],
            ..Point::default()
        };
        let after = (self.count + 1) % POINTS;
        if self.count >= POINTS {
            q.write_buffer(
                &self.buffer,
                (after * size) as u64,
                bytemuck::bytes_of(&none),
            );
        }
        self.count += 1;
    }
}

fn smooth(a: f64, b: f64, x: f64) -> f64 {
    let t = ((x - a) / (b - a)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}
