//! A short, local step of air transport on top of the ballistic spray. Rebuild
//! both the impulse and the snow at the requested time, even on a replay seek.
//! The two half-float volumes exchange roles between dispatches. Neither holds
//! history between pictures.
use super::*;

pub(super) struct Powder {
    pub kicks: Buffer,
    pub lit: TextureView,
    stages: [ComputePipeline; 3],
    swap: [BindGroup; 2],
    until: f64,
    #[cfg(test)]
    pub volume: Texture,
}

impl Powder {
    pub fn new(d: &Device, shared: &BindGroupLayout, module: &ShaderModule) -> Self {
        // Three signed momentum components and optical depth, all fixed point.
        // Two additional cells hold the occupied bounds for the view rays.
        let kicks = buffer(
            d,
            (2 + CELLS.iter().product::<usize>()) * 16,
            BufferUsages::STORAGE,
        );
        let volume = || {
            let [width, height, depth_or_array_layers] = CELLS.map(|n| n as u32);
            d.create_texture(&TextureDescriptor {
                label: Some("powder"),
                size: Extent3d {
                    width,
                    height,
                    depth_or_array_layers,
                },
                dimension: TextureDimension::D3,
                format: TextureFormat::Rgba16Float,
                usage: TextureUsages::TEXTURE_BINDING
                    | TextureUsages::STORAGE_BINDING
                    | TextureUsages::COPY_SRC,
                mip_level_count: 1,
                sample_count: 1,
                view_formats: &[],
            })
        };
        let field = volume();
        let lit = field.create_view(&Default::default());
        let moving = volume().create_view(&Default::default());
        let sampler = d.create_sampler(&SamplerDescriptor {
            min_filter: FilterMode::Linear,
            mag_filter: FilterMode::Linear,
            ..Default::default()
        });
        let maps = d.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("powder transport"),
            entries: &[
                BindingType::Texture {
                    sample_type: TextureSampleType::Float { filterable: true },
                    view_dimension: TextureViewDimension::D3,
                    multisampled: false,
                },
                BindingType::Sampler(SamplerBindingType::Filtering),
                BindingType::StorageTexture {
                    access: StorageTextureAccess::WriteOnly,
                    format: TextureFormat::Rgba16Float,
                    view_dimension: TextureViewDimension::D3,
                },
            ]
            .into_iter()
            .enumerate()
            .map(|(i, ty)| BindGroupLayoutEntry {
                binding: i as u32,
                visibility: ShaderStages::COMPUTE,
                ty,
                count: None,
            })
            .collect::<Vec<_>>(),
        });
        let swap = [(&moving, &lit), (&lit, &moving)].map(|(src, dst)| {
            bind(
                d,
                &maps,
                &[
                    BindingResource::TextureView(src),
                    BindingResource::Sampler(&sampler),
                    BindingResource::TextureView(dst),
                ],
            )
        });
        let layout = stages(d, &[shared, &maps]);
        let stages = ["gatherPowder", "carryPowder", "lightPowder"].map(|entry| {
            d.create_compute_pipeline(&ComputePipelineDescriptor {
                label: Some(entry),
                layout: Some(&layout),
                module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        });
        Self {
            kicks,
            lit,
            stages,
            swap,
            until: f64::NEG_INFINITY,
            #[cfg(test)]
            volume: field,
        }
    }

    pub fn clear(&mut self) {
        self.until = f64::NEG_INFINITY;
    }

    pub fn thrown(&mut self, data: &[Seed]) {
        for seed in data {
            let shares = seed[5];
            if shares.z > shares.y {
                // The breaking sheet lasts at most 1.25 times its hold.
                // By a second only the sparse dust sprites remain.
                let duration = (1.25 * seed[6].x).max(1.);
                self.until = self.until.max(f64::from(seed[0].w + duration));
            }
        }
    }

    pub fn active(&self, c: &Settings, time: f64) -> bool {
        enabled(c) && time < self.until
    }

    pub fn transport(&self, pass: &mut ComputePass) {
        let [x, y, z] = CELLS.map(|n| (n as u32).div_ceil(4));
        for (i, stage) in self.stages.iter().enumerate() {
            pass.set_pipeline(stage);
            pass.set_bind_group(1, &self.swap[i % 2], &[]);
            pass.dispatch_workgroups(x, y, z);
        }
    }
}

fn enabled(c: &Settings) -> bool {
    !c.medium && !c.low && c.snow_layers.powder
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::GraphicsTier;

    #[test]
    fn powder_is_high_only_and_can_be_isolated() {
        let mut c = Settings::default();
        for (tier, expected) in [
            (GraphicsTier::Low, false),
            (GraphicsTier::Medium, false),
            (GraphicsTier::High, true),
        ] {
            tier.apply(&mut c);
            assert_eq!(enabled(&c), expected);
        }
        c.snow_layers.powder = false;
        assert!(!enabled(&c));
    }
}
