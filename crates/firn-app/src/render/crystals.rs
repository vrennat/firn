//! The grains near enough to see their edges. Each workgroup looks at one
//! decimetre square of snow, then only the grains in sight reach the rasterizer.
use super::{HDR, pipeline, stages};
use glam::Vec3;
use wgpu::{util::DeviceExt, *};

pub(super) struct Crystals {
    scatter: ComputePipeline,
    output: BindGroup,
    placed: Buffer,
    shapes: Buffer,
    facets: RenderPipeline,
}

// A side of the square of workgroups, a side of one group, and the indirect
// draw at the head of the instance buffer. One thread can add at most one grain.
const GROUPS: u32 = 40;
const SIDE: u32 = 8;
const SITES: u32 = (GROUPS * SIDE).pow(2);
const DRAW: u64 = size_of::<util::DrawIndirectArgs>() as u64;
const STRIDE: u64 = 48;

/// The compute pass needs the same height, track and material maps as land().
pub(super) fn scene_layout(d: &Device, types: &[BindingType]) -> BindGroupLayout {
    let entries: Vec<_> = types
        .iter()
        .enumerate()
        .map(|(i, &ty)| BindGroupLayoutEntry {
            binding: i as u32,
            visibility: ShaderStages::VERTEX_FRAGMENT | ShaderStages::COMPUTE,
            ty,
            count: None,
        })
        .collect();
    d.create_bind_group_layout(&BindGroupLayoutDescriptor {
        label: Some("snow"),
        entries: &entries,
    })
}

impl Crystals {
    pub(super) fn new(
        d: &Device,
        module: &ShaderModule,
        scene: &BindGroupLayout,
        painted: &PipelineLayout,
    ) -> Self {
        // Group 1 slots 0..5 are the shadow maps and sky for drawing.
        let layout = d.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("surface crystals"),
            entries: &[BindGroupLayoutEntry {
                binding: 5,
                visibility: ShaderStages::COMPUTE,
                ty: BindingType::Buffer {
                    ty: BufferBindingType::Storage { read_only: false },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let scatter = d.create_compute_pipeline(&ComputePipelineDescriptor {
            label: Some("settle ice"),
            layout: Some(&stages(d, &[scene, &layout])),
            module,
            entry_point: Some("settleIce"),
            compilation_options: Default::default(),
            cache: None,
        });
        let placed = d.create_buffer(&BufferDescriptor {
            label: Some("ice instances"),
            size: DRAW + u64::from(SITES) * STRIDE,
            usage: BufferUsages::STORAGE
                | BufferUsages::VERTEX
                | BufferUsages::INDIRECT
                | BufferUsages::COPY_DST,
            mapped_at_creation: true,
        });
        let draw = util::DrawIndirectArgs {
            vertex_count: VERTICES as u32,
            ..Default::default()
        };
        placed
            .get_mapped_range_mut(..DRAW)
            .unwrap()
            .copy_from_slice(draw.as_bytes());
        placed.unmap();
        let output = d.create_bind_group(&BindGroupDescriptor {
            label: Some("grains in view"),
            layout: &layout,
            entries: &[BindGroupEntry {
                binding: 5,
                resource: placed.as_entire_binding(),
            }],
        });
        let shapes = d.create_buffer_init(&util::BufferInitDescriptor {
            label: Some("ice facets"),
            contents: bytemuck::cast_slice(&forms()),
            usage: BufferUsages::VERTEX,
        });
        // A clear face transmits the already lit surface underneath. Keep
        // its material mask for the post pass, including inside tracks.
        let facet_light = ColorTargetState {
            format: HDR,
            blend: Some(BlendState::PREMULTIPLIED_ALPHA_BLENDING),
            write_mask: ColorWrites::COLOR,
        };
        let facets = pipeline(
            d,
            module,
            Some(painted),
            "iceVertex",
            Some(("iceLight", facet_light)),
            &[
                Some(VertexBufferLayout {
                    array_stride: STRIDE,
                    step_mode: VertexStepMode::Instance,
                    attributes: &vertex_attr_array![0=>Float32x4,1=>Float32x4,2=>Float32x4],
                }),
                Some(VertexBufferLayout {
                    array_stride: size_of::<Corner>() as u64,
                    step_mode: VertexStepMode::Vertex,
                    attributes: &vertex_attr_array![
                        3 => Float32x3, 4 => Float32x3, 5 => Float32x3, 6 => Float32x3,
                        7 => Float32x3, 8 => Float32x3, 9 => Float32x3, 10 => Float32x3
                    ],
                }),
            ],
            Some((CompareFunction::Greater, true)),
            4,
        );
        Self {
            scatter,
            output,
            placed,
            shapes,
            facets,
        }
    }

    pub(super) fn place(&self, enc: &mut CommandEncoder, scene: &BindGroup, frozen: bool) {
        // For a still, reserve one slot per lattice site and clear the
        // rejected sites too. Live frames only need an empty draw count.
        if frozen {
            enc.clear_buffer(&self.placed, DRAW, None);
        } else {
            enc.clear_buffer(&self.placed, 4, Some(4));
        }
        let mut pass = enc.begin_compute_pass(&ComputePassDescriptor::default());
        pass.set_pipeline(&self.scatter);
        pass.set_bind_group(0, scene, &[]);
        pass.set_bind_group(1, &self.output, &[]);
        pass.dispatch_workgroups(GROUPS, GROUPS, 1);
    }

    pub(super) fn draw(&self, pass: &mut RenderPass, frozen: bool) {
        pass.set_pipeline(&self.facets);
        pass.set_vertex_buffer(0, self.placed.slice(DRAW..));
        pass.set_vertex_buffer(1, self.shapes.slice(..));
        if frozen {
            pass.draw(0..VERTICES as u32, 0..SITES);
        } else {
            pass.draw_indirect(&self.placed, 0);
        }
    }
}

// Four shapes with the same face count share a draw. Flat normals keep each
// glint on its facet, even on triangles narrower than a pixel.
type Corner = [[Vec3; 2]; 4];
const VERTICES: usize = 6 * 4 * 3;
fn forms() -> [Corner; VERTICES] {
    let mut out = [[[Vec3::ZERO; 2]; 4]; VERTICES];
    let radial = |i: usize| {
        let (s, c) = (i as f32 * std::f32::consts::FRAC_PI_3).sin_cos();
        Vec3::new(c, 0., s)
    };
    for i in 0..6 {
        let (a, b) = (radial(i), radial((i + 1) % 6));
        let side = a.cross(Vec3::Y);
        let hub = Vec3::Y * 0.16;
        let tip = a * 0.98 + Vec3::Y * 0.035;
        let wing = |side: Vec3| {
            [
                a * 0.32 + Vec3::Y * 0.085,
                a * 0.66 + side * 0.34,
                a * 0.57 + Vec3::Y * 0.07,
            ]
        };
        let star = [
            [hub, a * 0.20 + side * 0.16, tip],
            [hub, a * 0.20 - side * 0.16, tip],
            wing(side),
            wing(-side),
        ];
        // A broad plate, a hexagonal column on its side, and a broken
        // grain with different lengths and heights at each corner.
        let cut = |top: Vec3, bottom: Vec3, rim: &dyn Fn(usize, Vec3) -> [Vec3; 2]| {
            let [p, r] = rim(i, a);
            let [q, s] = rim((i + 1) % 6, b);
            [[top, p, q], [p, q, r], [r, q, s], [bottom, r, s]]
        };
        let plate = cut(Vec3::Y * 0.11, Vec3::NEG_Y * 0.14, &|_, r| {
            [r * 0.76 + Vec3::Y * 0.20, r * 0.90 - Vec3::Y * 0.04]
        });
        let needle = cut(Vec3::X, Vec3::NEG_X, &|_, r| {
            let edge = Vec3::new(0., r.x, r.z) * 0.16;
            [edge + Vec3::X * 0.87, edge - Vec3::X * 0.70]
        });
        let fragment = cut(Vec3::new(0.1, 0.50, 0.05), Vec3::NEG_Y * 0.25, &|j, r| {
            let length = [0.61, 0.91, 0.39, 0.81, 0.54, 0.68][j];
            let height = [0.46, 0.18, 0.21, 0.36, 0.24, 0.45][j];
            [
                r * (length * 0.81) + Vec3::Y * height,
                r * length - Vec3::Y * 0.05,
            ]
        });
        for (kind, faces) in [star, plate, needle, fragment].into_iter().enumerate() {
            for (j, [p, q, r]) in faces.into_iter().enumerate() {
                let n = (q - p).cross(r - p).normalize();
                for (k, v) in [p, q, r].into_iter().enumerate() {
                    out[12 * i + 3 * j + k][kind] = [v, n];
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_ice_facet_has_area_and_a_single_unit_normal() {
        let shapes = forms();
        let (faces, remainder) = shapes.as_chunks::<3>();
        assert!(remainder.is_empty());
        for face in faces {
            for kind in 0..4 {
                let [[a, n], [b, m], [c, l]] = [0, 1, 2].map(|i| face[i][kind]);
                assert!(a.length_squared() <= 1.00001);
                assert_eq!([m, l], [n, n]);
                let normal = (b - a).cross(c - a);
                assert!(normal.length() > 0.001);
                assert!(normal.normalize().dot(n) > 0.9999);
            }
        }
    }

    #[test]
    fn ice_dispatch_and_draw_agree_on_counts_and_offsets() {
        use wgpu::naga::{TypeInner, front::wgsl::parse_str};
        let source = super::super::whole(super::super::GROUND);
        let module = parse_str(&source).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
        let pass = module
            .entry_points
            .iter()
            .find(|e| e.name == "settleIce")
            .unwrap();
        assert_eq!(pass.workgroup_size, [SIDE, SIDE, 1]);
        let (_, draw) = module
            .types
            .iter()
            .find(|(_, t)| t.name.as_deref() == Some("IceDraw"))
            .unwrap();
        let TypeInner::Struct { members, .. } = &draw.inner else {
            panic!("expected draw and buffer")
        };
        let visible = &members[4];
        assert_eq!(visible.offset as u64, DRAW);
        let TypeInner::Array { stride, .. } = &module.types[visible.ty].inner else {
            panic!("expected grain array")
        };
        assert_eq!(u64::from(*stride), STRIDE);
        assert_eq!(
            members[1].offset as usize,
            std::mem::offset_of!(util::DrawIndirectArgs, instance_count)
        );
    }
}
