//! Dye on the snow of terrain parks, drawn by `dye.wgsl`.
use crate::{light::layout, render::*, ride::Ride};
use firn_world::park::paint::Paint;
use wgpu::*;

pub struct Dye {
    pub layout: BindGroupLayout,
    pub group: BindGroup,
    sampler: Sampler,
    /// Which hill the paint is for.
    ground: u64,
}

impl Dye {
    pub fn new(g: &Gpu) -> Self {
        let layout = layout(
            &g.device,
            &[
                BindingType::Texture {
                    sample_type: TextureSampleType::Float { filterable: true },
                    view_dimension: TextureViewDimension::D2,
                    multisampled: false,
                },
                BindingType::Sampler(SamplerBindingType::Filtering),
            ],
        );
        let sampler = g.device.create_sampler(&SamplerDescriptor {
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            ..Default::default()
        });
        let group = Self::upload(g, &layout, &sampler, &Self::none());
        Self {
            layout,
            group,
            sampler,
            ground: 0,
        }
    }

    /// Paints the hill about to be drawn.
    pub fn place(&mut self, g: &Gpu, ride: &Ride) {
        if self.ground == ride.ground() {
            return;
        }
        self.ground = ride.ground();
        let park = ride.hill.world().and_then(|w| w.park());
        let paint = park.map_or_else(Self::none, |p| p.paint());
        self.group = Self::upload(g, &self.layout, &self.sampler, &paint);
    }

    fn none() -> Paint {
        Paint {
            side: 1,
            cells: vec![[0; 2]],
        }
    }

    fn upload(g: &Gpu, layout: &BindGroupLayout, sampler: &Sampler, paint: &Paint) -> BindGroup {
        let side = paint.side as u32;
        let size = Extent3d {
            width: side,
            height: side,
            depth_or_array_layers: 1,
        };
        let texture = g.device.create_texture(&TextureDescriptor {
            label: Some("dye"),
            size,
            dimension: TextureDimension::D2,
            format: TextureFormat::Rg8Unorm,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            mip_level_count: 1,
            sample_count: 1,
            view_formats: &[],
        });
        g.queue.write_texture(
            texture.as_image_copy(),
            paint.cells.as_flattened(),
            TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(2 * side),
                rows_per_image: None,
            },
            size,
        );
        let view = texture.create_view(&Default::default());
        let items = [
            BindingResource::TextureView(&view),
            BindingResource::Sampler(sampler),
        ];
        bind(&g.device, layout, &items)
    }
}
