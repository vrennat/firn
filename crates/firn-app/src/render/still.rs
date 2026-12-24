//! Reconstruct the three attributes explicitly for photographic stills.
//! On Metal, hardware interpolation varies between draws on very thin
//! faces even with single-sample rendering. Keep the rasterizer for
//! coverage, but pass only integer corner IDs through the varying stage.
use super::*;
pub(super) struct Still {
    layout: BindGroupLayout,
    land: RenderPipeline,
    peaks: RenderPipeline,
}
impl Renderer {
    pub fn freeze(&mut self, g: &Gpu) {
        let d = &g.device;
        let read = BindingType::Buffer {
            ty: BufferBindingType::Storage { read_only: true },
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let layout = layout(d, &[read; 3]);
        let scene = self.terrain.get_bind_group_layout(0);
        let pl = stages(d, &[&scene, &self.light.layout, &layout]);
        let m = shader(
            d,
            concat!(
                include_str!("../light.wgsl"),
                include_str!("../snow.wgsl"),
                include_str!("../range.wgsl"),
                include_str!("still.wgsl")
            ),
        );
        let make = |v, f, cmp, write| {
            pipeline_culled(
                d,
                &m,
                Some(&pl),
                v,
                Some((f, HDR.into())),
                &[],
                Some((cmp, write)),
                4,
                Some(Face::Back),
            )
        };
        self.still = Some(Still {
            layout,
            land: make(
                "landFace",
                "stillLand",
                CompareFunction::GreaterEqual,
                false,
            ),
            peaks: make("peakFace", "stillPeaks", CompareFunction::Greater, true),
        });
    }
    pub fn thaw(&mut self) {
        self.still = None;
    }
}
impl Still {
    pub fn draw(&self, d: &Device, p: &mut RenderPass, clip: &Clip, range: &crate::range::Range) {
        let (v, i, count) = range.mesh.as_ref().unwrap();
        let group = bind(
            d,
            &self.layout,
            &[
                clip.index.as_entire_binding(),
                v.as_entire_binding(),
                i.as_entire_binding(),
            ],
        );
        p.set_pipeline(&self.land);
        p.set_bind_group(2, &group, &[]);
        clip.rings(|r, l| p.draw(r, l..l + 1));
        p.set_pipeline(&self.peaks);
        p.draw(0..*count, 0..1);
    }
}
