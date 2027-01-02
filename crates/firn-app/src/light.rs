use crate::render::*;
use firn_sim::transition::{Form, Shape};
use glam::{DVec3, Mat4, Vec3, Vec4};
use wgpu::*;

pub fn layout(d: &Device, types: &[BindingType]) -> BindGroupLayout {
    let entries: Vec<_> = types
        .iter()
        .enumerate()
        .map(|(i, ty)| BindGroupLayoutEntry {
            binding: i as u32,
            visibility: ShaderStages::VERTEX_FRAGMENT,
            ty: *ty,
            count: None,
        })
        .collect();
    d.create_bind_group_layout(&BindGroupLayoutDescriptor {
        label: None,
        entries: &entries,
    })
}
pub fn uniform() -> BindingType {
    BindingType::Buffer {
        ty: BufferBindingType::Uniform,
        has_dynamic_offset: false,
        min_binding_size: None,
    }
}
pub fn tex(array: bool, depth: bool) -> BindingType {
    BindingType::Texture {
        sample_type: if depth {
            TextureSampleType::Depth
        } else {
            TextureSampleType::Float { filterable: false }
        },
        view_dimension: if array {
            TextureViewDimension::D2Array
        } else {
            TextureViewDimension::D2
        },
        multisampled: false,
    }
}
pub fn stages(d: &Device, groups: &[&BindGroupLayout]) -> PipelineLayout {
    d.create_pipeline_layout(&PipelineLayoutDescriptor {
        label: None,
        bind_group_layouts: &groups.iter().copied().map(Some).collect::<Vec<_>>(),
        immediate_size: 0,
    })
}
/// The Test Hill: far below any mountain, and no map.
const OPEN: Vec4 = Vec4::new(-1870., 3200., 0., 0.);
const ENV_SIZE: u32 = 64;
const ENV_MIPS: u32 = 5; // 64, 32, 16, 8, 4

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct EnvParams {
    sun: Vec4,
    direct: Vec4,
    ambient: Vec4,
    mood: Vec4,
    sky: [Vec4; 32],
}

pub struct Light {
    pub views: [TextureView; 3],
    atlas: TextureView,
    clear: TextureView,
    env_cube: TextureView,
    env_sampler: Sampler,
    env_bake: ComputePipeline,
    env_prefilter: ComputePipeline,
    env_bufs: [Buffer; ENV_MIPS as usize],
    env_groups: [BindGroup; ENV_MIPS as usize],
    env_key: Option<(i32, [i32; 4], [i32; 3], [i32; 3])>,
    pub layout: BindGroupLayout,
    pub group: BindGroup,
    pub place: Vec4,
    pub trees: f32,
}
/// How far the shadow maps reach to each side, m. The first is smaller around a plinth.
pub const MAPS: [f32; 3] = [11., 64., 240.];

/// The first shadow map that something within `r` of `p` can fall into, with `p` seen
/// from the eye, or `MAPS.len()`. The ones after it are larger and hold it too.
pub fn first_map(sun: Vec3, p: Vec3, r: f32) -> usize {
    let x = sun.cross(Vec3::Y).normalize();
    let y = x.cross(sun);
    let off = x.dot(p).abs().max(y.dot(p).abs()) - r - 0.5;
    MAPS.iter().position(|m| off < *m).unwrap_or(MAPS.len())
}

/// The full-height, moonward lip and the plane its shadow sweeps out.
/// Only a straight, steep pipe has a single sharp edge across its floor.
pub fn moon_rim(shape: &Shape, eye: DVec3, moon: Vec3) -> Option<[Vec4; 3]> {
    let Form::Pipe {
        floor,
        length,
        wander: None,
        twin: None,
    } = shape.plan.form
    else {
        return None;
    };
    if shape.plan.wall.steep < 80. {
        return None;
    }
    let down = shape.heading();
    let left = DVec3::Y.cross(down);
    let ray = moon.as_dvec3();
    let across = ray.dot(left);
    if across.abs() < 0.1 {
        return None;
    }
    let (start, end) = shape.plan.ends;
    let half = (length - start - end) * 0.5;
    let a = start + half;
    // Let the two-metre penumbra fade on the rounded ends. In the
    // first tenth of either taper the lip drops by less than 1%.
    let fade = (0.1 * start.min(end)).min(2.);
    // The silhouette is on the rounded crown, between the wall and deck.
    let b = 0.5 * (floor + shape.curve.lip_u + shape.curve.top_u) * across.signum();
    let (x, z) = shape.world(a, b);
    let y = shape.floor(a) + shape.stands(a, b) * shape.curve.height;
    let centre = DVec3::new(x, y, z) - eye;
    let tangent = down.with_y(shape.floor(1.) - shape.floor(0.));
    let normal = tangent.cross(ray).normalize() * across.signum();
    Some([
        centre.as_vec3().extend((half + fade) as f32),
        down.as_vec3().extend((ray.dot(down) / across) as f32),
        normal.as_vec3().extend((2. * b) as f32),
    ])
}

impl Light {
    pub fn new(d: &Device) -> Self {
        let shadow = texture(
            d,
            "sun",
            1536,
            1536,
            3,
            TextureFormat::Depth32Float,
            1,
            TextureUsages::TEXTURE_BINDING | TextureUsages::RENDER_ATTACHMENT,
        );
        let atlas = shadow.create_view(&Default::default());
        let views = std::array::from_fn(|i| {
            shadow.create_view(&TextureViewDescriptor {
                dimension: Some(TextureViewDimension::D2),
                base_array_layer: i as u32,
                array_layer_count: Some(1),
                ..Default::default()
            })
        });
        let env_tex = d.create_texture(&TextureDescriptor {
            label: Some("alpine env"),
            size: Extent3d {
                width: ENV_SIZE,
                height: ENV_SIZE,
                depth_or_array_layers: 6,
            },
            dimension: TextureDimension::D2,
            format: TextureFormat::Rgba16Float,
            mip_level_count: ENV_MIPS,
            sample_count: 1,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::STORAGE_BINDING,
            view_formats: &[],
        });
        let env_cube = env_tex.create_view(&TextureViewDescriptor {
            dimension: Some(TextureViewDimension::Cube),
            ..Default::default()
        });
        let env_mip0 = env_tex.create_view(&TextureViewDescriptor {
            dimension: Some(TextureViewDimension::Cube),
            base_mip_level: 0,
            mip_level_count: Some(1),
            ..Default::default()
        });
        let env_sampler = d.create_sampler(&SamplerDescriptor {
            label: Some("env sampler"),
            min_filter: FilterMode::Linear,
            mag_filter: FilterMode::Linear,
            mipmap_filter: MipmapFilterMode::Linear,
            ..Default::default()
        });
        let env_module = d.create_shader_module(ShaderModuleDescriptor {
            label: Some("env.wgsl"),
            source: ShaderSource::Wgsl(include_str!("env.wgsl").into()),
        });
        let bake_layout = d.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("env bake"),
            entries: &[
                BindGroupLayoutEntry {
                    binding: 0,
                    visibility: ShaderStages::COMPUTE,
                    ty: uniform(),
                    count: None,
                },
                BindGroupLayoutEntry {
                    binding: 1,
                    visibility: ShaderStages::COMPUTE,
                    ty: BindingType::StorageTexture {
                        access: StorageTextureAccess::WriteOnly,
                        format: TextureFormat::Rgba16Float,
                        view_dimension: TextureViewDimension::D2Array,
                    },
                    count: None,
                },
            ],
        });
        let prefilter_layout = d.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("env prefilter"),
            entries: &[
                BindGroupLayoutEntry {
                    binding: 0,
                    visibility: ShaderStages::COMPUTE,
                    ty: uniform(),
                    count: None,
                },
                BindGroupLayoutEntry {
                    binding: 1,
                    visibility: ShaderStages::COMPUTE,
                    ty: BindingType::StorageTexture {
                        access: StorageTextureAccess::WriteOnly,
                        format: TextureFormat::Rgba16Float,
                        view_dimension: TextureViewDimension::D2Array,
                    },
                    count: None,
                },
                BindGroupLayoutEntry {
                    binding: 2,
                    visibility: ShaderStages::COMPUTE,
                    ty: BindingType::Texture {
                        sample_type: TextureSampleType::Float { filterable: true },
                        view_dimension: TextureViewDimension::Cube,
                        multisampled: false,
                    },
                    count: None,
                },
                BindGroupLayoutEntry {
                    binding: 3,
                    visibility: ShaderStages::COMPUTE,
                    ty: BindingType::Sampler(SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let env_bake = d.create_compute_pipeline(&ComputePipelineDescriptor {
            label: Some("bake_env"),
            layout: Some(&stages(d, &[&bake_layout])),
            module: &env_module,
            entry_point: Some("bake_env"),
            compilation_options: Default::default(),
            cache: None,
        });
        let env_prefilter = d.create_compute_pipeline(&ComputePipelineDescriptor {
            label: Some("prefilter_env"),
            layout: Some(&stages(d, &[&prefilter_layout])),
            module: &env_module,
            entry_point: Some("prefilter_env"),
            compilation_options: Default::default(),
            cache: None,
        });
        let env_bufs: [Buffer; ENV_MIPS as usize] =
            std::array::from_fn(|_| buffer(d, size_of::<EnvParams>(), BufferUsages::UNIFORM));
        let env_groups = std::array::from_fn(|mip| {
            let out_view = env_tex.create_view(&TextureViewDescriptor {
                dimension: Some(TextureViewDimension::D2Array),
                base_mip_level: mip as u32,
                mip_level_count: Some(1),
                base_array_layer: 0,
                array_layer_count: Some(6),
                ..Default::default()
            });
            if mip == 0 {
                bind(
                    d,
                    &bake_layout,
                    &[
                        env_bufs[mip].as_entire_binding(),
                        BindingResource::TextureView(&out_view),
                    ],
                )
            } else {
                bind(
                    d,
                    &prefilter_layout,
                    &[
                        env_bufs[mip].as_entire_binding(),
                        BindingResource::TextureView(&out_view),
                        BindingResource::TextureView(&env_mip0),
                        BindingResource::Sampler(&env_sampler),
                    ],
                )
            }
        });
        let layout = layout(
            d,
            &[
                tex(true, true),
                BindingType::Sampler(SamplerBindingType::Comparison),
                tex(false, false),
                BindingType::Texture {
                    sample_type: TextureSampleType::Float { filterable: true },
                    view_dimension: TextureViewDimension::Cube,
                    multisampled: false,
                },
                BindingType::Sampler(SamplerBindingType::Filtering),
            ],
        );
        let clear = texture(
            d,
            "open sky",
            1,
            1,
            1,
            TextureFormat::R8Unorm,
            1,
            TextureUsages::TEXTURE_BINDING,
        );
        let clear = clear.create_view(&Default::default());
        let group = Self::bind_map(d, &layout, &atlas, &clear, &env_cube, &env_sampler);
        Self {
            clear,
            views,
            atlas,
            env_cube,
            env_sampler,
            env_bake,
            env_prefilter,
            env_bufs,
            env_groups,
            env_key: None,
            layout,
            group,
            place: OPEN,
            trees: -1.,
        }
    }
    /// Re-bakes and GGX-prefilters the alpine environment cubemap when sky lighting changes.
    #[allow(clippy::too_many_arguments)]
    pub fn update_env(
        &mut self,
        q: &Queue,
        enc: &mut CommandEncoder,
        sun: Vec3,
        storm: f32,
        night: f32,
        direct: Vec3,
        ambient: Vec3,
        sky: &[Vec4; 32],
    ) {
        let qv = |v: Vec3| {
            [
                (v.x * 200.).round() as i32,
                (v.y * 200.).round() as i32,
                (v.z * 200.).round() as i32,
            ]
        };
        // Cache the cube at the same precision as the other sky inputs.
        let key = (
            (night * 200.).round() as i32,
            [
                (sun.x * 200.).round() as i32,
                (sun.y * 200.).round() as i32,
                (sun.z * 200.).round() as i32,
                (storm * 200.).round() as i32,
            ],
            qv(direct),
            qv(ambient),
        );
        if self.env_key == Some(key) {
            return;
        }
        self.env_key = Some(key);
        for mip in 0..ENV_MIPS as usize {
            let size = (ENV_SIZE >> mip).max(1);
            let rough = mip as f32 / (ENV_MIPS - 1) as f32;
            let params = EnvParams {
                sun: sun.extend(storm),
                direct: direct.extend(rough),
                ambient: ambient.extend(size as f32),
                // As `daylight` in light.wgsl.
                mood: Vec4::X * (1. - 0.895 * night),
                sky: *sky,
            };
            q.write_buffer(&self.env_bufs[mip], 0, bytemuck::bytes_of(&params));
        }
        {
            let mut pass = enc.begin_compute_pass(&ComputePassDescriptor {
                label: Some("bake env"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.env_bake);
            pass.set_bind_group(0, &self.env_groups[0], &[]);
            pass.dispatch_workgroups(ENV_SIZE.div_ceil(8), ENV_SIZE.div_ceil(8), 6);
        }
        {
            let mut pass = enc.begin_compute_pass(&ComputePassDescriptor {
                label: Some("prefilter env"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.env_prefilter);
            for mip in 1..ENV_MIPS as usize {
                let size = (ENV_SIZE >> mip).max(1);
                pass.set_bind_group(0, &self.env_groups[mip], &[]);
                pass.dispatch_workgroups(size.div_ceil(8), size.div_ceil(8), 6);
            }
        }
    }
    /// No distant shadows: for a hill without a baked map.
    pub fn open_sky(&mut self, d: &Device) {
        self.group = Self::bind_map(
            d,
            &self.layout,
            &self.atlas,
            &self.clear,
            &self.env_cube,
            &self.env_sampler,
        );
        self.place = OPEN;
        self.trees = -1.;
    }
    /// The map holds blocked sunlight, forest, pistes and sky-view occlusion
    /// over a square of `size` metres whose valley lies `lift` metres higher
    /// than `firn_world::VALLEY`.
    pub fn baked(&mut self, d: &Device, map: &TextureView, lift: f32, size: f32, trees: u8) {
        self.group = Self::bind_map(
            d,
            &self.layout,
            &self.atlas,
            map,
            &self.env_cube,
            &self.env_sampler,
        );
        self.place = Vec4::new(lift, size, 1. / size, 1. / size);
        self.trees = f32::from(trees) / 255.;
    }
    fn bind_map(
        d: &Device,
        l: &BindGroupLayout,
        atlas: &TextureView,
        map: &TextureView,
        env_cube: &TextureView,
        env_sampler: &Sampler,
    ) -> BindGroup {
        let cmp = d.create_sampler(&SamplerDescriptor {
            compare: Some(CompareFunction::GreaterEqual),
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            ..Default::default()
        });
        bind(
            d,
            l,
            &[
                BindingResource::TextureView(atlas),
                BindingResource::Sampler(&cmp),
                BindingResource::TextureView(map),
                BindingResource::TextureView(env_cube),
                BindingResource::Sampler(env_sampler),
            ],
        )
    }
    pub fn matrices(sun: Vec3, eye: Vec3, near_radius: f32) -> [Mat4; 3] {
        let x = sun.cross(Vec3::Y).normalize();
        let y = x.cross(sun);
        let elev = sun.y.max(0.18);
        let specs = [
            // At a low sun angle a single row spans a long strip of snow.
            // Spend more rows on the near slope, keeping the full width.
            (
                near_radius,
                near_radius * (0.46 + 0.54 * elev),
                (420. / elev).min(1400.),
            ),
            (MAPS[1], MAPS[1], (520. / elev).min(1600.)),
            (MAPS[2], MAPS[2], (900. / elev).min(2200.)),
        ];
        specs.map(|(width, height, depth_span)| {
            let row = |axis: Vec3, radius: f32| {
                let u = axis.dot(eye) / radius;
                (axis / radius).extend(u - (u * 768.).round() / 768.)
            };
            Mat4::from_rows(
                row(x, width),
                row(y, height),
                (sun / depth_span).extend(0.5),
                Vec4::W,
            )
        })
    }
}

/// Single scattering through exponential layers, with a quadratic
/// curvature term along the view ray. Sample densely near the horizon.
pub fn skylight(elevation: f32) -> [Vec4; 32] {
    let rayleigh = Vec3::new(0.0058, 0.0135, 0.0331);
    let aerosol = Vec3::splat(0.004);
    std::array::from_fn(|i| {
        let y = (i as f32 / 31.).powi(2);
        let step = (45. / (y + 0.055)) / 32.;
        let mut optical = Vec3::ZERO;
        let mut sky = Vec3::ZERO;
        for j in 0..32 {
            let d = (j as f32 + 0.5) * step;
            let h = d * y + d * d * (1. - y * y) / (2. * 6371.);
            let molecular = rayleigh * (-h / 8.).exp();
            let dust = aerosol * (-h / 1.2).exp();
            let cell = (molecular + dust) * step;
            let light = (molecular * 8. + dust * 1.2) / elevation.max(0.045);
            sky += (-light - optical - cell * 0.5).exp() * cell;
            optical += cell;
        }
        sky.extend(0.)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moon_shadow_follows_the_lip_from_either_side_of_the_pipe() {
        let plan = r#"(
            name: "Pipe", at: (120, 90, 1850), bearing: 180, pitch: 16.7,
            form: Pipe(floor: 5.2, length: 269),
            wall: (height: 6.7, radius: 6.6, steep: 82),
            deck: 9, ends: (24, 26),
        )"#;
        let pipe = Shape::new(ron::from_str(plan).unwrap()).unwrap();
        let eye = DVec3::new(120., 1820., 190.);
        for side in [-1., 1.] {
            let moon = Vec3::new(0.646 * side, 0.37, 0.664).normalize();
            let [lip, axis, plane] = moon_rim(&pipe, eye, moon).unwrap();
            // Keep the full fade at both joins, but stop while the
            // plane still describes the rounded lip to within 1%.
            let centre = eye + lip.truncate().as_dvec3();
            let (a, b) = pipe.local(centre.x, centre.z);
            let reach = f64::from(lip.w);
            assert_eq!(reach - 2., 109.5);
            for end in [a - reach, a + reach] {
                let height = pipe.stands(end, b) / pipe.stands(a, b);
                assert!((0.99..1.).contains(&height));
            }
            assert!((plane.w * side - 19.8).abs() < 0.1);
            assert!(plane.truncate().dot(moon).abs() < 1e-5);
            // The ray over the lip just skims the floor about 2 m off centre.
            let floor = DVec3::new(120., pipe.floor(100.), 190.);
            let clearance = |x: f32| {
                let p = (floor - eye).as_vec3() + Vec3::X * side * x;
                (p - lip.truncate()).dot(plane.truncate())
            };
            assert!(clearance(1.8) > 0. && clearance(2.1) < 0.);
            assert!((axis.w * moon.x - moon.z).abs() < 1e-5);
        }
        assert!(moon_rim(&pipe, eye, Vec3::Z).is_none());
    }

    #[test]
    fn low_sun_gives_the_near_slope_more_rows_without_moving_the_grid() {
        let sun = Vec3::new(0.86, 0.19, 0.47).normalize();
        let up = sun.cross(Vec3::Y).normalize().cross(sun);
        let eye = Vec3::new(1023.65, 2022.48, 1618.47);
        let near = |eye| Light::matrices(sun, eye, MAPS[0])[0];
        let m = near(eye);
        // One row used to cover more than 14 mm in the light's plane.
        assert!((m * (up * 0.009).extend(0.)).y * 768. > 1.);
        let point = eye + up * 2.;
        let row = |p| (near(p) * (point - p).extend(1.)).y * 768.;
        let moved = row(eye + up * 0.013) - row(eye);
        assert!((moved - moved.round()).abs() < 0.04);
    }

    #[test]
    fn whatever_falls_into_a_shadow_map_is_drawn_into_it() {
        let sun = Vec3::new(0.6, 0.35, -0.5).normalize();
        let eye = Vec3::new(1312.7, 2204.1, 655.3);
        let maps = Light::matrices(sun, eye, MAPS[0]);
        let mut held = [0; 3];
        for i in 0..4000 {
            let part = |k: f32| (i as f32 * k).sin();
            let far = [20., 90., 300.][i % 3];
            let p = Vec3::new(part(1.7), 0.3 * part(2.3), part(0.9)) * far;
            let first = first_map(sun, p, 2.);
            for (k, map) in maps.iter().enumerate() {
                let at = map.project_point3(p);
                if at.x.abs().max(at.y.abs()) < 1. + 2. / MAPS[k] {
                    held[k] += 1;
                    assert!(first <= k, "{p} is left out of map {k}");
                }
            }
        }
        assert!(held.iter().all(|n| *n > 50), "{held:?}");
        assert_eq!(first_map(sun, Vec3::X * 900., 2.), MAPS.len());
    }
}
