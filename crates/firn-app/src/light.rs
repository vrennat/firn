use crate::render::*;
use glam::{Mat4, Vec3, Vec4};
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
pub struct Light {
    pub views: [TextureView; 3],
    atlas: TextureView,
    clear: TextureView,
    pub layout: BindGroupLayout,
    pub group: BindGroup,
    pub place: Vec4,
    pub trees: f32,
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
        let layout = layout(
            d,
            &[
                tex(true, true),
                BindingType::Sampler(SamplerBindingType::Comparison),
                tex(false, false),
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
        let group = Self::bind_map(d, &layout, &atlas, &clear);
        Self {
            clear,
            views,
            atlas,
            layout,
            group,
            place: OPEN,
            trees: -1.,
        }
    }
    /// No distant shadows: for a hill without a baked map.
    pub fn open_sky(&mut self, d: &Device) {
        self.group = Self::bind_map(d, &self.layout, &self.atlas, &self.clear);
        self.place = OPEN;
        self.trees = -1.;
    }
    /// The map holds blocked sunlight, forest, pistes and sky-view occlusion
    /// over a square of `size` metres that lies `lift` metres higher than the
    /// first mountain.
    pub fn baked(&mut self, d: &Device, map: &TextureView, lift: f32, size: f32, trees: u8) {
        self.group = Self::bind_map(d, &self.layout, &self.atlas, map);
        self.place = Vec4::new(lift, size, 1. / size, 1. / size);
        self.trees = f32::from(trees) / 255.;
    }
    fn bind_map(
        d: &Device,
        l: &BindGroupLayout,
        atlas: &TextureView,
        map: &TextureView,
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
            ],
        )
    }
    pub fn matrices(sun: Vec3, eye: Vec3, near_radius: f32) -> [Mat4; 3] {
        let x = sun.cross(Vec3::Y).normalize();
        let y = x.cross(sun);
        let elev = sun.y.max(0.18);
        let specs = [
            (near_radius, (420. / elev).min(1400.)),
            (64., (520. / elev).min(1600.)),
            (240., (900. / elev).min(2200.)),
        ];
        specs.map(|(radius, depth_span)| {
            let row = |axis: Vec3| {
                let u = axis.dot(eye) / radius;
                (axis / radius).extend(u - (u * 768.).round() / 768.)
            };
            Mat4::from_rows(row(x), row(y), (sun / depth_span).extend(0.5), Vec4::W)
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
